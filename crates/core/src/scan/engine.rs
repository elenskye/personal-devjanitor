//! The one entry point the app calls to scan a drive: picks the reader, falls back when the fast one
//! can't be used, builds the tree; plus the scan's summary / child rows as the page receives them and
//! saving / loading through `scan.db`.
//!
//! ```text
//! sandbox mode           → walk of the sandbox drive root (never the real disk)
//! real, NTFS fixed drive → MFT: in-process when already elevated, else through the helper (UAC once)
//!                          any failure (UAC refused, helper died, volume won't parse) → walk, `fallback` says why
//! real, anything else    → walk of `X:\`
//! ```

use super::helper::{self, HelperClient};
use super::store::{ScanMeta, Store};
use super::tree::{NodeId, Tree};
use super::{mft, walk, Entry, Progress, Source};
use crate::drives::Drive;
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

/// What to scan.
#[derive(Clone, Debug)]
pub struct ScanRequest {
    pub drive: Drive,
    pub mode: Mode,
    /// The fake drive's root (`Paths::sandbox_drive_root`); required in sandbox mode, ignored otherwise.
    pub sandbox_root: Option<PathBuf>,
    /// The volume's used bytes, for the gap (`None` in sandbox mode: the fake drive's numbers are logical).
    pub volume_used: Option<u64>,
}

/// The reader [`choose_source`] picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Walk(PathBuf),
    /// `in_process`: this process is elevated, no helper needed.
    Mft {
        letter: char,
        in_process: bool,
    },
}

pub struct ScanOutcome {
    pub tree: Tree,
    /// The reader that produced `tree` (after any fallback).
    pub source: Source,
    pub took_ms: u64,
    pub entries: u64,
    /// Walk: folders that could not be listed.
    pub denied: u64,
    /// The MFT was planned but not used: the failure's [`Error::code`] (`uacDenied`, `helper`, `ntfs`…).
    pub fallback: Option<&'static str>,
    /// MFT scans: clusters in use per the volume's $Bitmap, in bytes ([`mft::Stats::used_bytes`]).
    pub used_bytes: Option<u64>,
}

/// `C:` / `c` / `C:\` → `'C'`.
pub fn drive_letter(id: &str) -> Result<char> {
    let mut it = id.chars();
    let c = it.next().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase());
    let rest: String = it.collect();
    match c {
        Some(c) if matches!(rest.as_str(), "" | ":" | ":\\" | ":/") => Ok(c),
        _ => Err(Error::Refused(format!("not a drive: {id:?}"))),
    }
}

/// Pure source selection.
pub fn choose_source(req: &ScanRequest, elevated: bool) -> Result<Plan> {
    if req.mode == Mode::Sandbox {
        let root =
            req.sandbox_root.clone().ok_or_else(|| Error::Refused("sandbox scan without a sandbox root".into()))?;
        // A drive root here would mean a real disk; the sandbox drive is always a folder in the data dir.
        if root.parent().is_none() || !root.is_absolute() {
            return Err(Error::Refused(format!("not a sandbox drive root: {}", root.display())));
        }
        return Ok(Plan::Walk(root));
    }
    let letter = drive_letter(&req.drive.letter)?;
    Ok(if req.drive.fast { Plan::Mft { letter, in_process: elevated } } else { Plan::Walk(drive_root(letter)) })
}

fn drive_root(letter: char) -> PathBuf {
    PathBuf::from(format!("{letter}:\\"))
}

/// Walk threads: enough to keep an SSD busy, not so many they fight over a spinning disk.
fn walk_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8)
}

/// Scans one drive. `helper` is the app's helper connection: started here on first need, kept for
/// later scans, dropped when it broke.
pub fn scan_drive(
    req: &ScanRequest,
    helper: &mut Option<HelperClient>,
    progress: &mut dyn FnMut(Progress),
) -> Result<ScanOutcome> {
    let started = Instant::now();
    let plan = choose_source(req, helper::is_elevated())?;
    let (source, root, entries, denied, fallback, used_bytes) = match plan {
        Plan::Walk(root) => {
            let (entries, denied) = walk_entries(&root, progress)?;
            (Source::Walk, 0, entries, denied, None, None)
        }
        Plan::Mft { letter, in_process } => match mft_entries(letter, in_process, helper, progress) {
            Ok((entries, stats)) => (Source::Mft, mft::ROOT, entries, 0, None, stats.used_bytes),
            Err(e) => {
                let (entries, denied) = walk_entries(&drive_root(letter), progress)?;
                (Source::Walk, 0, entries, denied, Some(e.code()), None)
            }
        },
    };
    let n = entries.len() as u64;
    let tree = Tree::build(source, root, entries, req.volume_used);
    let took_ms = started.elapsed().as_millis() as u64;
    Ok(ScanOutcome { tree, source, took_ms, entries: n, denied, fallback, used_bytes })
}

fn walk_entries(root: &std::path::Path, progress: &mut dyn FnMut(Progress)) -> Result<(Vec<Entry>, u64)> {
    let mut entries = Vec::new();
    let stats = walk::read(root, walk_threads(), &mut |e| entries.push(e), progress)?;
    Ok((entries, stats.denied))
}

fn mft_entries(
    letter: char,
    in_process: bool,
    helper: &mut Option<HelperClient>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(Vec<Entry>, mft::Stats)> {
    let mut entries = Vec::new();
    if in_process {
        let stats = read_mft_here(letter, &mut |e| entries.push(e), progress)?;
        return Ok((entries, stats));
    }
    if helper.as_ref().is_none_or(HelperClient::is_broken) {
        *helper = None; // a broken one goes first (its drop reaps the old process)
        *helper = Some(HelperClient::start()?);
    }
    let Some(client) = helper.as_mut() else { unreachable!("set above") };
    let r = client.scan(letter, &mut |e| entries.push(e), progress);
    if client.is_broken() {
        *helper = None;
    }
    r.map(|stats| (entries, stats))
}

#[cfg(windows)]
fn read_mft_here(letter: char, sink: &mut dyn FnMut(Entry), progress: &mut dyn FnMut(Progress)) -> Result<mft::Stats> {
    let mut vol = mft::volume::open(letter)?;
    mft::read(&mut vol, sink, progress)
}

#[cfg(not(windows))]
fn read_mft_here(letter: char, sink: &mut dyn FnMut(Entry), progress: &mut dyn FnMut(Progress)) -> Result<mft::Stats> {
    let _ = (sink, progress);
    Err(Error::Ntfs(format!("{letter}: live volumes are read on Windows only")))
}

// ---- what the page receives ----

/// A finished scan as the page sees it (`scan://done`, `scan_summary`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub drive_id: String,
    pub source: Source,
    pub took_ms: u64,
    pub nodes: u64,
    pub files: u64,
    pub dirs: u64,
    pub alloc_bytes: u64,
    /// The volume's used bytes as Windows reports them (total − free).
    pub volume_used: Option<u64>,
    /// MFT scans: what the file system holds back beyond the clusters files use (`volume_used` minus
    /// the $Bitmap's in-use clusters): reserved clusters, not anything a file could be blamed for.
    pub reserved_bytes: Option<u64>,
    /// Used bytes the tree can't account for: the $Bitmap's in-use bytes − root allocated (MFT), else
    /// `volume_used` − root allocated.
    pub gap_bytes: u64,
    /// See [`ScanOutcome::fallback`]; `None` for a scan loaded from `scan.db`.
    pub fallback: Option<String>,
}

impl ScanSummary {
    /// `used_bytes`: [`ScanOutcome::used_bytes`] / [`ScanMeta::used_bytes`].
    pub fn new(
        drive_id: &str,
        took_ms: u64,
        tree: &Tree,
        used_bytes: Option<u64>,
        fallback: Option<&str>,
    ) -> ScanSummary {
        let root = tree.node(0);
        ScanSummary {
            drive_id: drive_id.to_owned(),
            source: tree.source,
            took_ms,
            nodes: tree.len() as u64,
            files: root.files,
            dirs: root.dirs,
            alloc_bytes: root.alloc,
            volume_used: tree.volume_used,
            reserved_bytes: tree.volume_used.zip(used_bytes).map(|(v, u)| v.saturating_sub(u)),
            gap_bytes: used_bytes.map_or_else(|| tree.gap_bytes(), |u| u.saturating_sub(root.alloc)),
            fallback: fallback.map(str::to_owned),
        }
    }
}

/// One row of a folder's listing (`scan_children`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildRow {
    pub id: NodeId,
    pub name: String,
    pub is_dir: bool,
    pub len: u64,
    pub alloc: u64,
    pub files: u64,
    pub dirs: u64,
    pub modified: u64,
    pub link_dup: bool,
}

/// The first `limit` children of `node`, largest first.
pub fn children(tree: &Tree, node: NodeId, limit: usize) -> Result<Vec<ChildRow>> {
    if node as usize >= tree.len() {
        return Err(Error::Refused(format!("no node {node}")));
    }
    Ok(tree
        .children(node)
        .iter()
        .take(limit)
        .map(|&id| {
            let n = tree.node(id);
            ChildRow {
                id,
                name: tree.name(id).to_owned(),
                is_dir: n.is_dir,
                len: n.len,
                alloc: n.alloc,
                files: n.files,
                dirs: n.dirs,
                modified: n.modified,
                link_dup: n.link_dup,
            }
        })
        .collect())
}

// ---- scan.db ----

/// What `scan.db` stores about `outcome` besides its nodes.
pub fn meta(drive_id: &str, outcome: &ScanOutcome) -> ScanMeta {
    let finished_at =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    ScanMeta {
        drive: drive_id.to_owned(),
        source: outcome.source,
        finished_at,
        took_ms: outcome.took_ms,
        nodes: outcome.tree.len() as u64,
        used_bytes: outcome.used_bytes,
    }
}

/// Replaces the drive's stored scan (`<data>\scan.db`).
pub fn save(paths: &Paths, meta: &ScanMeta, tree: &Tree) -> Result<()> {
    Store::open(&paths.scan_db_file())?.save(meta, tree)
}

/// The drive's stored scan, if any.
pub fn load(paths: &Paths, drive_id: &str) -> Result<Option<(ScanMeta, Tree)>> {
    let file = paths.scan_db_file();
    if !file.exists() {
        return Ok(None);
    }
    Store::open(&file)?.load(drive_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drives;

    fn req(mode: Mode, drive: Drive, sandbox_root: Option<PathBuf>) -> ScanRequest {
        ScanRequest { drive, mode, sandbox_root, volume_used: None }
    }

    fn real_drive(letter: &str, fast: bool) -> Drive {
        Drive {
            id: letter.into(),
            letter: letter.into(),
            label: String::new(),
            fs: if fast { "NTFS" } else { "exFAT" }.into(),
            total_bytes: 100,
            used_bytes: 50,
            removable: !fast,
            fast,
        }
    }

    #[test]
    fn sandbox_always_walks_the_fake_drive() {
        let t = crate::testutil::TempDir::new("engine");
        let paths = Paths::at(t.path(), Mode::Sandbox);
        let root = paths.sandbox_drive_root("C").unwrap();
        let c = drives::sandbox().remove(0);
        assert!(c.fast, "the fake C: claims NTFS");
        for elevated in [false, true] {
            let plan = choose_source(&req(Mode::Sandbox, c.clone(), Some(root.clone())), elevated).unwrap();
            assert_eq!(plan, Plan::Walk(root.clone()));
        }
        // no root, a relative root, or a drive root: refused, never the real disk
        assert!(matches!(choose_source(&req(Mode::Sandbox, c.clone(), None), false), Err(Error::Refused(_))));
        let rel = Some(PathBuf::from("drives/C"));
        assert!(matches!(choose_source(&req(Mode::Sandbox, c.clone(), rel), false), Err(Error::Refused(_))));
        let top = Some(PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }));
        assert!(matches!(choose_source(&req(Mode::Sandbox, c, top), false), Err(Error::Refused(_))));
    }

    #[test]
    fn real_mode_picks_mft_for_fast_drives() {
        let c = real_drive("C:", true);
        assert_eq!(
            choose_source(&req(Mode::Real, c.clone(), None), false).unwrap(),
            Plan::Mft { letter: 'C', in_process: false }
        );
        assert_eq!(
            choose_source(&req(Mode::Real, c, None), true).unwrap(),
            Plan::Mft { letter: 'C', in_process: true }
        );
        let e = real_drive("E:", false);
        assert_eq!(choose_source(&req(Mode::Real, e, None), true).unwrap(), Plan::Walk(PathBuf::from("E:\\")));
        // a sandbox root is ignored in real mode
        let d = real_drive("D:", false);
        let plan = choose_source(&req(Mode::Real, d, Some(PathBuf::from("/x"))), false).unwrap();
        assert_eq!(plan, Plan::Walk(PathBuf::from("D:\\")));
        assert!(choose_source(&req(Mode::Real, real_drive("CD:", true), None), false).is_err());
    }

    #[test]
    fn drive_letters() {
        for ok in ["C:", "c:", "C", "C:\\", "z:/"] {
            assert!(drive_letter(ok).is_ok(), "{ok}");
        }
        assert_eq!(drive_letter("d:").unwrap(), 'D');
        for bad in ["", ":", "1:", "CD:", "C:\\Windows", "中:"] {
            assert!(drive_letter(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mft_failure_off_windows_is_an_ntfs_error() {
        // (on Windows the in-process read needs admin and a real volume: covered by scancheck on CI)
        #[cfg(not(windows))]
        {
            let e = read_mft_here('C', &mut |_| {}, &mut |_| {}).unwrap_err();
            assert_eq!(e.code(), "ntfs");
            let mut helper = None;
            let e = mft_entries('C', false, &mut helper, &mut |_| {}).unwrap_err();
            assert_eq!(e.code(), "helper");
            assert!(helper.is_none());
        }
    }

    /// The whole sandbox path: fake drive → walk → tree → summary / rows → scan.db and back.
    #[test]
    fn sandbox_scan_end_to_end() {
        let t = crate::testutil::TempDir::new("engine-e2e");
        let paths = Paths::at(t.path(), Mode::Sandbox);
        paths.ensure().unwrap();
        let root = paths.sandbox_drive_root("C").unwrap();
        let manifest = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let c = drives::sandbox().remove(0);
        let req = ScanRequest { drive: c.clone(), mode: Mode::Sandbox, sandbox_root: Some(root), volume_used: None };
        let mut helper = None;
        let mut ticks = 0;
        let out = scan_drive(&req, &mut helper, &mut |_| ticks += 1).unwrap();
        assert!(helper.is_none(), "no helper in sandbox mode");
        assert_eq!((out.source, out.fallback, out.denied), (Source::Walk, None, 0));
        let on_disk = |k: crate::sandbox::spec::Kind| manifest.entries.iter().filter(|e| e.kind == k).count() as u64;
        let (files, dirs) = (on_disk(crate::sandbox::spec::Kind::File), on_disk(crate::sandbox::spec::Kind::Dir));
        assert_eq!(out.entries, files + dirs + 1, "every file and folder plus the root");

        let s = ScanSummary::new(&c.id, out.took_ms, &out.tree, out.used_bytes, out.fallback);
        assert_eq!((s.files, s.dirs, s.nodes), (files, dirs, out.entries));
        assert_eq!((s.volume_used, s.reserved_bytes, s.gap_bytes, s.fallback.as_deref()), (None, None, 0, None));
        let v = serde_json::to_value(&s).unwrap();
        for k in [
            "driveId",
            "source",
            "tookMs",
            "nodes",
            "files",
            "dirs",
            "allocBytes",
            "volumeUsed",
            "reservedBytes",
            "gapBytes",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v["source"], "walk");

        let rows = children(&out.tree, 0, 3).unwrap();
        assert!(!rows.is_empty() && rows.len() <= 3);
        assert!(rows.windows(2).all(|w| w[0].alloc >= w[1].alloc), "largest first");
        let v = serde_json::to_value(&rows[0]).unwrap();
        for k in ["id", "name", "isDir", "len", "alloc", "files", "dirs", "modified", "linkDup"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert!(children(&out.tree, out.tree.len() as NodeId, 10).is_err());

        assert!(load(&paths, &c.id).unwrap().is_none(), "nothing stored yet");
        save(&paths, &meta(&c.id, &out), &out.tree).unwrap();
        let (m, back) = load(&paths, &c.id).unwrap().unwrap();
        assert_eq!((m.drive.as_str(), m.source, m.nodes), (c.id.as_str(), Source::Walk, out.entries));
        assert_eq!(ScanSummary::new(&c.id, m.took_ms, &back, m.used_bytes, None), s);
    }

    #[test]
    fn gap_and_reserved_from_the_bitmap() {
        let entries = vec![
            Entry {
                id: 5,
                parent: 5,
                name: String::new(),
                is_dir: true,
                len: 0,
                alloc: 4096,
                modified: 0,
                attrs: crate::scan::attr::DIRECTORY,
                file_key: None,
            },
            Entry {
                id: 64,
                parent: 5,
                name: "f".into(),
                is_dir: false,
                len: 9000,
                alloc: 12288,
                modified: 0,
                attrs: 0,
                file_key: None,
            },
        ];
        let tree = Tree::build(Source::Mft, mft::ROOT, entries, Some(100_000));
        // MFT scan: volume used 100000 = 20480 in use per $Bitmap + 79520 reserved; the tree has 16384
        let s = ScanSummary::new("C:", 1, &tree, Some(20480), None);
        assert_eq!((s.alloc_bytes, s.reserved_bytes, s.gap_bytes), (16384, Some(79520), 4096));
        // no $Bitmap figure (a walk, or loaded from an older store): the gap is against volume used
        let s = ScanSummary::new("C:", 1, &tree, None, None);
        assert_eq!((s.reserved_bytes, s.gap_bytes), (None, 100_000 - 16384));
    }
}
