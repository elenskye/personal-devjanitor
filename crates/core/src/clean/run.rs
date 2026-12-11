//! `clean_run`: delete for good (not the Recycle Bin), item by item, then drop what is gone from the tree.
//!
//! Three steps, so the caller holds the drive's tree only briefly: [`plan`] (read the tree: which ids may
//! be cleaned, their paths), [`execute`] (no tree: re-check in use, delete), [`prune`] (write the tree:
//! drop what is no longer on disk, count what stayed). [`clean`] runs all three on a tree you own.
//!
//! Safety:
//! - Only targets of items the rules found in our own tree; protected / private re-checked per item.
//! - A cache folder loses its contents (one entry at a time, errors counted, the rest goes on); a project's
//!   folder goes whole. Links (symlinks, junctions) are unlinked, never followed: `remove_dir_all` doesn't
//!   follow them, and a target that is itself a link is only unlinked (a contents target that is a link is
//!   refused: its "contents" live elsewhere).
//! - Sandbox / rooted drives: every path must resolve inside the drive's folder (`Place::path_of`). Real
//!   drives: the path must resolve to itself (no link anywhere above it), so nothing outside the item's
//!   own path is touched.
//! - Real Recycle Bin: emptied through the shell (`SHEmptyRecycleBinW`), drive by drive.

use super::rules::{How, Rule};
use super::{holder, inuse::Snapshot, project_path, Found, Scope};
use crate::actions::Place;
use crate::error::{Error, Result};
use crate::protect::Protect;
use crate::scan::labels::Labels;
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipReason {
    InUse,
    Protected,
    Private,
    Gone,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DoneItem {
    pub id: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkippedItem {
    pub id: String,
    pub reason: SkipReason,
    /// Program name for `inUse`, the error for `failed`.
    pub detail: Option<String>,
    /// What stayed.
    pub bytes: u64,
}

/// `clean://progress`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanProgress {
    pub done: u64,
    pub total: u64,
    pub freed_bytes: u64,
    /// The item being cleaned (full path).
    pub at: Option<String>,
}

/// One item to clean.
#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub rule: &'static Rule,
    pub bytes: u64,
    pub how: How,
    /// (node, path relative to the drive root)
    pub targets: Vec<(NodeId, String)>,
    /// Proj items: the project's full path (in-use check).
    pub project: Option<String>,
    /// Full path of the item (progress).
    pub path: String,
}

/// What [`execute`] did to one job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub in_use: Option<String>,
    /// Nothing of it was on disk any more.
    pub gone: bool,
    pub errors: u64,
    /// Of `errors`: files another program has open (sharing violation): what is left is in use, not broken.
    pub locked: u64,
    pub first_error: Option<String>,
}

/// Another process has the file open (ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION).
fn is_locked(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33))
}

fn skip(id: &str, reason: SkipReason, detail: Option<String>, bytes: u64) -> SkippedItem {
    SkippedItem { id: id.to_owned(), reason, detail, bytes }
}

/// The page's `ids` against what the rules find now. Unknown ids are skipped as `gone` (or `private` /
/// `protected` when their node now is); admin items as `protected`; protected or private targets too.
pub fn plan(
    tree: &Tree,
    labels: &Labels,
    protect: &Protect,
    scope: &Scope,
    found: &[Found],
    ids: &[String],
) -> (Vec<Job>, Vec<SkippedItem>) {
    let mut jobs = Vec::new();
    let mut skipped = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let Some(f) = found.iter().find(|f| f.id() == *id) else {
            // left out by `find`: say why if the node still tells
            let node = id.rsplit_once(':').and_then(|(_, n)| n.parse::<NodeId>().ok());
            let live = node.filter(|&n| tree.is_live(n));
            let (reason, bytes) = match live {
                Some(n) if labels.private(n) || labels.holds_private(n) => (SkipReason::Private, tree.node(n).alloc),
                Some(n) if labels.lock(n) => (SkipReason::Protected, tree.node(n).alloc),
                _ => (SkipReason::Gone, 0),
            };
            skipped.push(skip(id, reason, None, bytes));
            continue;
        };
        if f.rule.admin {
            skipped.push(skip(id, SkipReason::Protected, Some("admin".into()), f.bytes));
            continue;
        }
        let targets: Vec<(NodeId, String)> = f.targets.iter().map(|&t| (t, tree.path(t))).collect();
        if targets.iter().any(|&(t, _)| labels.private(t) || labels.holds_private(t)) {
            skipped.push(skip(id, SkipReason::Private, None, f.bytes));
            continue;
        }
        let locked = |&(t, ref rel): &(NodeId, String)| labels.lock(t) || protect.is_protected(rel);
        if !f.rule.in_protected && targets.iter().any(locked) {
            skipped.push(skip(id, SkipReason::Protected, None, f.bytes));
            continue;
        }
        jobs.push(Job {
            id: id.clone(),
            rule: f.rule,
            bytes: f.bytes,
            how: f.how,
            targets,
            project: project_path(tree, scope.letter, f),
            path: crate::scan::engine::full_path(scope.letter, &tree.path(f.node)),
        });
    }
    (jobs, skipped)
}

/// Deletes one job's targets (after its in-use re-check). No tree needed.
pub fn execute(job: &Job, place: &Place, snap: &Snapshot) -> Outcome {
    let mut out = Outcome::default();
    if let Some(p) = snap.holder(job.rule, job.project.as_deref()) {
        out.in_use = Some(p);
        return out;
    }
    let fail = |out: &mut Outcome, msg: String| {
        out.errors += 1;
        out.first_error.get_or_insert(msg);
    };
    if job.rule.id == "recycle-bin" && place.root().is_none() {
        if let Err(e) = empty_recycle_bin(place.letter()) {
            fail(&mut out, e.to_string());
        }
        return out;
    }
    let mut present = 0;
    for (_, rel) in &job.targets {
        let path = match place.path_of(rel) {
            Ok(p) => p,
            Err(Error::Gone(_)) => continue,
            Err(e) => {
                fail(&mut out, e.to_string());
                continue;
            }
        };
        let md = match std::fs::symlink_metadata(&path) {
            Ok(md) => md,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                fail(&mut out, format!("{}: {e}", path.display()));
                continue;
            }
        };
        present += 1;
        if let Err(e) = no_link_above(place, &path) {
            fail(&mut out, e.to_string());
            continue;
        }
        match job.how {
            How::Whole => {
                if let Err(e) = delete_entry(&path) {
                    out.locked += u64::from(is_locked(&e));
                    fail(&mut out, format!("{}: {e}", path.display()));
                }
            }
            How::Contents => {
                if is_link(&md) || !md.is_dir() {
                    fail(&mut out, format!("{}: not a plain folder", path.display()));
                    continue;
                }
                let entries = match std::fs::read_dir(&path) {
                    Ok(rd) => rd,
                    Err(e) => {
                        fail(&mut out, format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                for entry in entries {
                    let p = match entry {
                        Ok(e) => e.path(),
                        Err(e) => {
                            fail(&mut out, format!("{}: {e}", path.display()));
                            continue;
                        }
                    };
                    if let Err(e) = delete_entry(&p) {
                        out.locked += u64::from(is_locked(&e));
                        fail(&mut out, format!("{}: {e}", p.display()));
                    }
                }
            }
        }
    }
    out.gone = present == 0 && out.errors == 0;
    out
}

/// Real drives: `path` must resolve to itself (no symlink / junction above it, so a delete can't land
/// outside the item's own path). Rooted drives: `Place::path_of` already holds it inside the drive's folder.
fn no_link_above(place: &Place, path: &Path) -> Result<()> {
    if place.root().is_some() {
        return Ok(());
    }
    let Some(parent) = path.parent() else { return Err(Error::Refused("the drive root".into())) };
    let real = parent.canonicalize().map_err(|e| Error::io(parent, e))?;
    let norm = |p: &Path| crate::actions::shell_path(p).trim_end_matches('\\').to_lowercase();
    if norm(&real) != norm(parent) {
        return Err(Error::Refused(format!("{} leads elsewhere ({})", parent.display(), real.display())));
    }
    Ok(())
}

/// A symlink, or on Windows also a junction / mount point (std reports every name-surrogate reparse point
/// as a symlink). Other reparse points (cloud placeholders, dedup) are plain items.
fn is_link(md: &std::fs::Metadata) -> bool {
    md.file_type().is_symlink()
}

/// Deletes one entry for good: a link is unlinked (its target untouched), a folder with everything in it
/// (links inside unlinked, not followed), a file (read-only ones too). A folder goes on past what it can't
/// delete (a file another program holds open), so everything else in it goes; the first error is returned.
pub fn delete_entry(path: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(path)?;
    if is_link(&md) {
        return unlink(path, &md);
    }
    if md.is_dir() {
        let mut first = None;
        for entry in std::fs::read_dir(path)? {
            if let Err(e) = entry.and_then(|e| delete_entry(&e.path())) {
                first.get_or_insert(e);
            }
        }
        return match first {
            Some(e) => Err(e),
            None => std::fs::remove_dir(path),
        };
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && md.permissions().readonly() => {
            let mut p = md.permissions();
            #[allow(clippy::permissions_set_readonly_false)] // Windows: the read-only attribute, nothing else
            p.set_readonly(false);
            std::fs::set_permissions(path, p)?;
            std::fs::remove_file(path)
        }
        r => r,
    }
}

#[cfg(windows)]
fn unlink(path: &Path, md: &std::fs::Metadata) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    // a directory link (junction, directory symlink) is removed as a directory, without touching its target
    if md.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        std::fs::remove_dir(path)
    } else {
        std::fs::remove_file(path)
    }
}

#[cfg(not(windows))]
fn unlink(path: &Path, _md: &std::fs::Metadata) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

/// Whether the item at `rel` is still on disk (unknown = yes).
fn on_disk(place: &Place, rel: &str) -> bool {
    match place.path_of(rel) {
        Err(Error::Gone(_)) => false,
        Err(_) => true,
        Ok(p) => !matches!(std::fs::symlink_metadata(&p), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
    }
}

/// What [`prune`] did to the tree for one job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub freed: u64,
    pub stayed: u64,
    /// Removed subtree roots with their node counts (for scan.db).
    pub removed: Vec<(NodeId, u64)>,
}

/// Drops from `tree` what of `job` is no longer on disk; counts what was freed and what stayed.
pub fn prune(tree: &mut Tree, place: &Place, job: &Job) -> Pruned {
    let mut out = Pruned::default();
    let drop = |tree: &mut Tree, id: NodeId, out: &mut Pruned| {
        if let Some(r) = tree.remove(id) {
            out.freed += r.alloc;
            out.removed.push((id, r.nodes));
        }
    };
    for (t, rel) in &job.targets {
        if !tree.is_live(*t) {
            continue;
        }
        if !on_disk(place, rel) {
            drop(tree, *t, &mut out);
            continue;
        }
        if job.how == How::Whole {
            out.stayed += tree.node(*t).alloc;
            continue;
        }
        // contents: walk what is still there
        let mut stack: Vec<(NodeId, String)> = vec![(*t, rel.clone())];
        while let Some((d, drel)) = stack.pop() {
            for c in tree.children(d).to_vec() {
                let crel = format!("{drel}\\{}", tree.name(c));
                if !on_disk(place, &crel) {
                    drop(tree, c, &mut out);
                } else if tree.node(c).is_dir {
                    stack.push((c, crel));
                }
            }
        }
        out.stayed += if job.rule.id == "recycle-bin" {
            // Emptying the Recycle Bin keeps each user's folder and its desktop.ini: not a failure.
            bin_leftovers(tree, *t)
        } else {
            tree.children(*t).iter().map(|&c| tree.node(c).alloc).sum()
        };
    }
    out
}

/// Allocated bytes of the files below `id` but the `desktop.ini`s.
fn bin_leftovers(tree: &Tree, id: NodeId) -> u64 {
    let mut sum = 0;
    let mut stack = vec![id];
    while let Some(d) = stack.pop() {
        for &c in tree.children(d) {
            if tree.node(c).is_dir {
                stack.push(c);
            } else if !tree.name(c).eq_ignore_ascii_case("desktop.ini") {
                sum += tree.node(c).alloc;
            }
        }
    }
    sum
}

/// The report lines of one job.
pub fn report(job: &Job, outcome: &Outcome, pruned: &Pruned) -> (Option<DoneItem>, Option<SkippedItem>) {
    if let Some(p) = &outcome.in_use {
        return (None, Some(skip(&job.id, SkipReason::InUse, Some(p.clone()), job.bytes)));
    }
    if outcome.gone && pruned.stayed == 0 {
        return (None, Some(skip(&job.id, SkipReason::Gone, None, 0)));
    }
    let done = (pruned.freed > 0 || (pruned.stayed == 0 && outcome.errors == 0))
        .then(|| DoneItem { id: job.id.clone(), bytes: pruned.freed });
    let failed = (pruned.stayed > 0 || outcome.errors > 0).then(|| {
        if outcome.errors > 0 && outcome.locked == outcome.errors {
            // Only files other programs hold open stayed (a running game's shader cache, an open temp file).
            return skip(&job.id, SkipReason::InUse, Some(format!("{} 个文件被占用", outcome.locked)), pruned.stayed);
        }
        let detail = outcome.first_error.clone().or_else(|| Some("still there".into()));
        skip(&job.id, SkipReason::Failed, detail, pruned.stayed)
    });
    (done, failed)
}

/// Everything [`clean`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub freed_bytes: u64,
    pub done: Vec<DoneItem>,
    pub skipped: Vec<SkippedItem>,
    pub removed: Vec<(NodeId, u64)>,
}

/// Plan, execute and prune on a tree you own (tests, tools). `found`: what the rules find in `tree` now.
#[allow(clippy::too_many_arguments)]
pub fn clean(
    tree: &mut Tree,
    labels: &Labels,
    protect: &Protect,
    scope: &Scope,
    place: &Place,
    snap: &Snapshot,
    ids: &[String],
    progress: &mut dyn FnMut(CleanProgress),
) -> Cleaned {
    let found = super::find(tree, labels, scope);
    let (jobs, skipped) = plan(tree, labels, protect, scope, &found, ids);
    let mut out = Cleaned { skipped, ..Cleaned::default() };
    let total = jobs.len() as u64;
    for (i, job) in jobs.iter().enumerate() {
        progress(CleanProgress { done: i as u64, total, freed_bytes: out.freed_bytes, at: Some(job.path.clone()) });
        let o = execute(job, place, snap);
        let p = prune(tree, place, job);
        out.freed_bytes += p.freed;
        let (d, s) = report(job, &o, &p);
        out.done.extend(d);
        out.skipped.extend(s);
        out.removed.extend(p.removed);
    }
    progress(CleanProgress { done: total, total, freed_bytes: out.freed_bytes, at: None });
    out
}

/// In-use of a found item right now (`clean_check`).
pub fn check(tree: &Tree, scope: &Scope, f: &Found, snap: &Snapshot) -> Option<String> {
    holder(tree, scope.letter, f, snap)
}

/// The drive's free bytes as Windows reports them; `None` off Windows.
pub fn free_bytes(letter: char) -> Option<u64> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
        let (mut total, mut free) = (0u64, 0u64);
        // SAFETY: `root` is NUL-terminated; out-pointers to live locals.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&raw mut total), Some(&raw mut free)) }
            .ok()
            .map(|()| free)
    }
    #[cfg(not(windows))]
    {
        let _ = letter;
        None
    }
}

#[cfg(windows)]
fn empty_recycle_bin(letter: char) -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
    // SAFETY: `root` is NUL-terminated and outlives the call.
    let r = unsafe {
        SHEmptyRecycleBinW(None, PCWSTR(root.as_ptr()), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND)
    };
    match r {
        Ok(()) => Ok(()),
        // E_UNEXPECTED: the bin was already empty
        Err(e) if e.code().0 as u32 == 0x8000_FFFF => Ok(()),
        Err(e) => Err(Error::io(format!("{letter}:\\$Recycle.Bin"), std::io::Error::other(e.message()))),
    }
}

#[cfg(not(windows))]
fn empty_recycle_bin(letter: char) -> Result<()> {
    Err(Error::Unsupported(format!("emptying the Recycle Bin of {letter}: needs Windows")))
}
