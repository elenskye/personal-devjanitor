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
//! - Age rules (Temp, dumps, what an update left): what was touched since the scan stays ([`touched_since`]).
//! - Admin items (a real drive): the elevated helper deletes them ([`admin_here`], its own copy of the rule
//!   table says where); it answers with what is left, since this process may not look in there itself.
//! - Stopping: `stop` is asked before each delete and, once true, has to stay true. What is gone stays gone; the
//!   item is marked [`Outcome::stopped`].
//! - Real Recycle Bin: emptied through the shell (`SHEmptyRecycleBinW`), drive by drive.

use super::rules::{self, Age, Find, How, Rule};
use super::{holder, inuse::Snapshot, project_path, Found, Scope};
use crate::actions::Place;
use crate::error::{Error, Result};
use crate::protect::Protect;
use crate::scan::labels::Labels;
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
    /// What the rule's age counts from (Unix ms).
    pub now_ms: i64,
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
    /// Targets left alone: touched since the scan, or a package Windows Installer has on record after all.
    pub kept: u64,
    pub first_error: Option<String>,
    /// Stopped before it was through.
    pub stopped: bool,
    /// Admin items, cleaned by the helper: what is still on disk (paths below the drive root, lower-case).
    pub left: Option<HashSet<String>>,
    /// The real Recycle Bin: the bytes in it just before it was emptied.
    pub binned: Option<u64>,
}

/// Another process has the file open (ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION).
fn is_locked(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33))
}

fn skip(id: &str, reason: SkipReason, detail: Option<String>, bytes: u64) -> SkippedItem {
    SkippedItem { id: id.to_owned(), reason, detail, bytes }
}

/// The page's `ids` against what the rules find now. Unknown ids are skipped as `gone` (or `private` /
/// `protected` when their node now is); protected or private targets too.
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
    let mut seen = HashSet::new();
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
            now_ms: scope.env.now_ms,
        });
    }
    (jobs, skipped)
}

/// Deletes one job's targets (after its in-use re-check). No tree needed.
pub fn execute(job: &Job, place: &Place, snap: &Snapshot, stop: &mut dyn FnMut() -> bool) -> Outcome {
    let mut out = Outcome::default();
    let delete: DeleteFn = if job.rule.admin { delete_pinned_unless } else { delete_entry_unless };
    if let Some(p) = snap.holder(job.rule, job.project.as_deref()) {
        out.in_use = Some(p);
        return out;
    }
    let fail = |out: &mut Outcome, msg: String| {
        out.errors += 1;
        out.first_error.get_or_insert(msg);
    };
    if job.rule.id == "recycle-bin" && place.root().is_none() {
        // the shell empties it in one go
        out.stopped = stop();
        if !out.stopped {
            out.binned = bin_bytes(place.letter());
            if let Err(e) = empty_recycle_bin(place.letter()) {
                fail(&mut out, e.to_string());
            }
        }
        return out;
    }
    let mut stopped = false;
    let mut stop = || {
        stopped = stopped || stop();
        stopped
    };
    let mut present = 0;
    for (_, rel) in &job.targets {
        if stop() {
            break;
        }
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
        if job.rule.age != Age::Any {
            let cutoff = job.now_ms - i64::from(job.rule.age.days()) * super::DAY_MS;
            // a fake drive's files were all created just now
            if touched_since(&path, cutoff, place.root().is_none()) {
                out.kept += 1;
                continue;
            }
            // a program still at work out of its old folder would lose the files it doesn't hold open
            if matches!(job.rule.age, Age::Each(_)) && md.is_dir() && !is_link(&md) && held(&path) {
                out.locked += 1;
                fail(&mut out, format!("{}: in use", path.display()));
                continue;
            }
        }
        match job.how {
            How::Whole => {
                // an admin delete compares each item's real path: its folder's own, then its name
                let path = if job.rule.admin {
                    match real_parent(place, &path) {
                        Ok(real) => real,
                        Err(e) => {
                            fail(&mut out, e.to_string());
                            continue;
                        }
                    }
                } else {
                    path
                };
                if let Err(e) = delete(&path, &mut stop) {
                    out.locked += u64::from(is_locked(&e));
                    fail(&mut out, format!("{}: {e}", path.display()));
                }
            }
            How::Contents => {
                if is_link(&md) || !md.is_dir() {
                    fail(&mut out, format!("{}: not a plain folder", path.display()));
                    continue;
                }
                // an admin delete compares each item's real path: start from the folder's own
                let path = if job.rule.admin {
                    match path.canonicalize() {
                        Ok(real) if place.root().is_some() || same_path(&real, &path) => real,
                        Ok(real) => {
                            fail(&mut out, format!("{} leads elsewhere ({})", path.display(), real.display()));
                            continue;
                        }
                        Err(e) => {
                            fail(&mut out, format!("{}: {e}", path.display()));
                            continue;
                        }
                    }
                } else {
                    path
                };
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
                    if let Err(e) = delete(&p, &mut stop) {
                        out.locked += u64::from(is_locked(&e));
                        fail(&mut out, format!("{}: {e}", p.display()));
                    }
                }
            }
        }
    }
    out.stopped = stopped;
    if job.rule.id == "recycle-bin" && !stopped {
        if let Err(e) = place.empty_bin() {
            fail(&mut out, e.to_string());
        }
    }
    out.gone = !stopped && present == 0 && out.errors == 0;
    out
}

/// Cleans the places of admin rule `rule_id` in this process (the elevated helper, or an app already
/// running as administrator). Nothing but that rule's own places on the Windows drive.
pub fn admin_here(letter: char, rule_id: &str, targets: &[String], stop: &mut dyn FnMut() -> bool) -> Result<Outcome> {
    let env = super::Env::for_mode(crate::mode::Mode::Real);
    if env.system != Some(letter) {
        return Err(Error::Refused(format!("{letter}: is not the Windows drive")));
    }
    let _rights = BackupRights::on();
    admin_at(&Place::real(letter), &env, rule_id, targets, stop)
}

/// `env`: this moment and Windows Installer's records as this process reads them (not what the UI says).
pub(super) fn admin_at(
    place: &Place,
    env: &super::Env,
    rule_id: &str,
    targets: &[String],
    stop: &mut dyn FnMut() -> bool,
) -> Result<Outcome> {
    let rule = rules::rule(rule_id)
        .filter(|r| r.admin)
        .ok_or_else(|| Error::Refused(format!("not an admin rule: {rule_id}")))?;
    if let Some(t) = targets.iter().find(|t| !rules::is_place(rule, t)) {
        return Err(Error::Refused(format!("{t}: not a place of {rule_id}")));
    }
    let orphan = |t: &String| {
        let name = t.rsplit('\\').next().unwrap_or("").to_lowercase();
        env.msi.as_ref().is_some_and(|known| !known.contains(&name))
    };
    let mine: Vec<&String> =
        targets.iter().filter(|t| !matches!(rule.find, Find::InstallerOrphans) || orphan(t)).collect();
    let job = Job {
        id: rule_id.to_owned(),
        rule,
        bytes: 0,
        how: rules::how(rule),
        targets: mine.iter().map(|t| (0, (*t).clone())).collect(),
        project: None,
        path: String::new(),
        now_ms: env.now_ms,
    };
    let mut out = execute(&job, place, &Snapshot::default(), stop);
    out.kept += (targets.len() - mine.len()) as u64;
    out.gone &= out.kept == 0;
    let mut left = HashSet::new();
    for t in targets {
        if let Ok(p) = place.path_of(t) {
            still_there(&p, t.to_lowercase(), &mut left);
        }
    }
    out.left = Some(left);
    Ok(out)
}

/// Something at or below `path` was changed (or, `created`, put there) after `cutoff_ms`. Links are not followed;
/// what can't be read says nothing (deleting it reports why).
fn touched_since(path: &Path, cutoff_ms: i64, created: bool) -> bool {
    let ms = |t: std::io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
    };
    let Ok(md) = std::fs::symlink_metadata(path) else { return false };
    if ms(md.modified()) > cutoff_ms || (created && ms(md.created()) > cutoff_ms) {
        return true;
    }
    md.is_dir()
        && !is_link(&md)
        && std::fs::read_dir(path).is_ok_and(|rd| rd.flatten().any(|e| touched_since(&e.path(), cutoff_ms, created)))
}

/// Something in the folder `path` is open in a program, runs as one, or is its current folder: each item is opened
/// for a moment for itself alone, nothing is changed. Links are not followed; what can't be opened for another
/// reason says nothing (deleting it reports why).
#[cfg(windows)]
pub(super) fn held(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_DATA,
    };
    let Ok(md) = std::fs::symlink_metadata(path) else { return false };
    if is_link(&md) {
        return false;
    }
    if md.is_dir() && std::fs::read_dir(path).is_ok_and(|rd| rd.flatten().any(|e| held(&e.path()))) {
        return true;
    }
    let open = |access: u32| {
        std::fs::OpenOptions::new()
            .access_mode(access)
            .share_mode(0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(path)
    };
    // a loaded DLL only refuses writing
    let r = match md.is_dir() {
        true => open(DELETE.0),
        false => match open((DELETE | FILE_WRITE_DATA).0) {
            Err(e) if !is_locked(&e) => open(DELETE.0),
            r => r,
        },
    };
    matches!(r, Err(e) if is_locked(&e))
}

#[cfg(not(windows))]
pub(super) fn held(_: &Path) -> bool {
    false
}

/// While it lives, this (elevated) process may list and delete what only SYSTEM or TrustedInstaller may touch: the
/// backup and restore rights an administrator has but must turn on. Without them such items just stay, with
/// their error.
pub(crate) struct BackupRights;

impl BackupRights {
    pub(crate) fn on() -> BackupRights {
        set_backup_rights(true);
        BackupRights
    }
}

impl Drop for BackupRights {
    fn drop(&mut self) {
        set_backup_rights(false);
    }
}

#[cfg(windows)]
fn set_backup_rights(on: bool) {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED,
        SE_RESTORE_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing; `token` is a live out-pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &raw mut token) }.is_err()
    {
        return;
    }
    // SAFETY: a fresh token handle we own from here on (closed on drop).
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let state = if on { SE_PRIVILEGE_ENABLED } else { TOKEN_PRIVILEGES_ATTRIBUTES(0) };
    for name in [SE_BACKUP_NAME, SE_RESTORE_NAME] {
        let mut p = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Attributes: state, ..Default::default() }],
        };
        // SAFETY: static names, live locals; no previous state asked for.
        unsafe {
            if LookupPrivilegeValueW(None, name, &raw mut p.Privileges[0].Luid).is_ok() {
                let _ = AdjustTokenPrivileges(HANDLE(token.as_raw_handle()), false, Some(&raw const p), 0, None, None);
            }
        }
    }
}

#[cfg(not(windows))]
fn set_backup_rights(_: bool) {}

/// `path` (as `rel`) and what is below it, links not followed. A folder that can't be listed is marked
/// `rel\*`: what is in it may all still be there.
fn still_there(path: &Path, rel: String, out: &mut HashSet<String>) {
    let Ok(md) = std::fs::symlink_metadata(path) else { return };
    if md.is_dir() && !is_link(&md) {
        match std::fs::read_dir(path) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    still_there(&e.path(), format!("{rel}\\{name}"), out);
                }
            }
            Err(_) => {
                out.insert(format!("{rel}\\*"));
            }
        }
    }
    out.insert(rel);
}

/// Real drives: `path` must resolve to itself (no symlink / junction above it, so a delete can't land
/// outside the item's own path). Rooted drives: `Place::path_of` already holds it inside the drive's folder.
fn no_link_above(place: &Place, path: &Path) -> Result<()> {
    if place.root().is_some() {
        return Ok(());
    }
    real_parent(place, path).map(drop)
}

/// `path` with its folder's real path. Real drives: that must be the folder itself.
pub(crate) fn real_parent(place: &Place, path: &Path) -> Result<PathBuf> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Error::Refused("the drive root".into()));
    };
    let real = parent.canonicalize().map_err(|e| Error::io(parent, e))?;
    if place.root().is_none() && !same_path(&real, parent) {
        return Err(Error::Refused(format!("{} leads elsewhere ({})", parent.display(), real.display())));
    }
    Ok(real.join(name))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| crate::actions::shell_path(p).trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// A symlink, or on Windows also a junction / mount point (std reports every name-surrogate reparse point
/// as a symlink). Other reparse points (cloud placeholders, dedup) are plain items.
fn is_link(md: &std::fs::Metadata) -> bool {
    md.file_type().is_symlink()
}

/// [`delete_entry_unless`] or [`delete_pinned_unless`].
type DeleteFn = fn(&Path, &mut dyn FnMut() -> bool) -> std::io::Result<()>;

/// Deletes one entry for good: a link is unlinked (its target untouched), a folder with everything in it
/// (links inside unlinked, not followed), a file (read-only ones too). A folder goes on past what it can't
/// delete (a file another program holds open), so everything else in it goes; the first error is returned.
pub fn delete_entry(path: &Path) -> std::io::Result<()> {
    delete_entry_unless(path, &mut || false)
}

/// [`delete_entry`] until `stop` says so: the rest stays, which is no error.
fn delete_entry_unless(path: &Path, stop: &mut dyn FnMut() -> bool) -> std::io::Result<()> {
    if stop() {
        return Ok(());
    }
    let md = std::fs::symlink_metadata(path)?;
    if is_link(&md) {
        return unlink(path, &md);
    }
    if md.is_dir() {
        let mut first = None;
        for entry in std::fs::read_dir(path)? {
            if let Err(e) = entry.and_then(|e| delete_entry_unless(&e.path(), stop)) {
                first.get_or_insert(e);
            }
        }
        return match first {
            Some(e) => Err(e),
            None if stop() => Ok(()),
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

/// [`delete_entry`] for the elevated helper, whose places ordinary programs may write to: each item is opened
/// without following a link, its real path compared with `path` (absolute, canonical), and deleted through
/// that handle. A folder swapped for a junction on the way thus never leads outside.
pub(crate) fn delete_pinned(path: &Path) -> std::io::Result<()> {
    delete_pinned_unless(path, &mut || false)
}

/// [`delete_pinned`] until `stop` says so, as [`delete_entry_unless`].
#[cfg(windows)]
fn delete_pinned_unless(path: &Path, stop: &mut dyn FnMut() -> bool) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FileDispositionInfoEx, GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE,
        FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    };
    if stop() {
        return Ok(());
    }
    let md = std::fs::symlink_metadata(path)?;
    if md.is_dir() && !is_link(&md) {
        let mut first = None;
        for entry in std::fs::read_dir(path)? {
            if let Err(e) = entry.and_then(|e| delete_pinned_unless(&e.path(), stop)) {
                first.get_or_insert(e);
            }
        }
        if let Some(e) = first {
            return Err(e);
        }
        if stop() {
            return Ok(());
        }
    }
    let f = std::fs::OpenOptions::new()
        .access_mode((DELETE | FILE_READ_ATTRIBUTES).0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    let h = HANDLE(f.as_raw_handle());
    let mut buf = vec![0u16; 32768];
    // SAFETY: `h` is open while `f` lives; the buffer's length goes with it.
    let n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, FILE_NAME_NORMALIZED) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(std::io::Error::last_os_error());
    }
    let real = String::from_utf16_lossy(&buf[..n]);
    if real.to_lowercase() != path.to_string_lossy().to_lowercase() {
        return Err(std::io::Error::other(format!("leads elsewhere ({real})")));
    }
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    // SAFETY: the struct this class takes, with its size.
    unsafe {
        SetFileInformationByHandle(
            h,
            FileDispositionInfoEx,
            &info as *const _ as *const _,
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    }
    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
}

#[cfg(not(windows))]
fn delete_pinned_unless(path: &Path, stop: &mut dyn FnMut() -> bool) -> std::io::Result<()> {
    delete_entry_unless(path, stop)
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
pub fn prune(tree: &mut Tree, place: &Place, job: &Job, outcome: &Outcome) -> Pruned {
    let mut out = Pruned::default();
    let there = |rel: &str| match &outcome.left {
        Some(left) => left.contains(&rel.to_lowercase()),
        None => on_disk(place, rel),
    };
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
        if !there(rel) {
            drop(tree, *t, &mut out);
            continue;
        }
        if job.how == How::Whole && ((outcome.errors == 0 && !outcome.stopped) || !tree.node(*t).is_dir) {
            out.stayed += tree.node(*t).alloc;
            continue;
        }
        // contents, or a folder that went only in part: walk what is still there
        let mut stack: Vec<(NodeId, String)> = vec![(*t, rel.clone())];
        while let Some((d, drel)) = stack.pop() {
            if outcome.left.as_ref().is_some_and(|l| l.contains(&format!("{}\\*", drel.to_lowercase()))) {
                continue;
            }
            for c in tree.children(d).to_vec() {
                let crel = format!("{drel}\\{}", tree.name(c));
                if !there(&crel) {
                    drop(tree, c, &mut out);
                } else if tree.node(c).is_dir {
                    stack.push((c, crel));
                }
            }
        }
        out.stayed += if job.how == How::Whole {
            tree.node(*t).alloc
        } else if job.rule.id == "recycle-bin" {
            // what went there since the scan has no nodes to look for: it went with an emptying that worked
            let binned = if outcome.errors == 0 && !outcome.stopped && outcome.in_use.is_none() {
                // unless Explorer emptied it before
                out.freed += tree.empty_binned().alloc.min(outcome.binned.unwrap_or(u64::MAX));
                0
            } else {
                tree.binned().alloc
            };
            // Emptying the Recycle Bin keeps each user's folder and its desktop.ini: not a failure.
            bin_leftovers(tree, *t) + binned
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
        if outcome.stopped {
            return skip(&job.id, SkipReason::Failed, Some("停了，没清完".into()), pruned.stayed);
        }
        if outcome.errors == 0 && outcome.kept > 0 {
            return skip(&job.id, SkipReason::InUse, Some(format!("{} 项刚动过，留着", outcome.kept)), pruned.stayed);
        }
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
        let o = execute(job, place, snap, &mut || false);
        let p = prune(tree, place, job, &o);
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
    space(letter).map(|(_, free)| free)
}

/// The drive's used bytes (total − free, as `drives::list` has them); `None` off Windows.
pub fn used_bytes(letter: char) -> Option<u64> {
    space(letter).map(|(total, free)| total.saturating_sub(free))
}

/// (total, free) bytes.
fn space(letter: char) -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let root = crate::win::to_wide(format!("{letter}:\\"));
        let (mut total, mut free) = (0u64, 0u64);
        // SAFETY: `root` is NUL-terminated; out-pointers to live locals.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&raw mut total), Some(&raw mut free)) }
            .ok()
            .map(|()| (total, free))
    }
    #[cfg(not(windows))]
    {
        let _ = letter;
        None
    }
}

/// What is in this user's Recycle Bin of the drive.
#[cfg(windows)]
fn bin_bytes(letter: char) -> Option<u64> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let root = crate::win::to_wide(format!("{letter}:\\"));
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: `root` is NUL-terminated; `info` is sized.
    unsafe { SHQueryRecycleBinW(PCWSTR(root.as_ptr()), &raw mut info) }.ok()?;
    u64::try_from(info.i64Size).ok()
}

#[cfg(not(windows))]
fn bin_bytes(_: char) -> Option<u64> {
    None
}

#[cfg(windows)]
fn empty_recycle_bin(letter: char) -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    let root = crate::win::to_wide(format!("{letter}:\\"));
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
