//! The one entry point the app calls to scan a drive: picks the reader, falls back when the fast one
//! can't be used, builds the tree; plus the scan's summary as the page receives it and saving /
//! loading through `scan.db`. (What the page asks of a finished tree: `query`.)
//!
//! ```text
//! sandbox mode           → walk of the sandbox drive root (never the real disk); sizes × the manifest's scale
//! real, NTFS fixed drive → MFT: in-process when already elevated, else through the helper (UAC once)
//!                          any failure (UAC refused, helper died, volume won't parse) → walk, `fallback` says why
//! real, anything else    → walk of `X:\`
//! ```
//!
//! Cancel: the caller's flag. The walk stops between folders; the MFT read through the helper is told
//! to stop and the helper stays connected. Either way the scan ends with [`Error::Cancelled`].

use super::helper::{self, HelperClient};
use super::store::{Changes, ScanMeta, Store, StoredScan};
use super::tree::{Sums, Tree};
use super::{mft, walk, Entry, Progress, Source};
use crate::drives::Drive;
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use serde::Serialize;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// What to scan.
#[derive(Clone, Debug)]
pub struct ScanRequest {
    pub drive: Drive,
    pub mode: Mode,
    /// The fake drive's root (`Paths::sandbox_drive_root`); required in sandbox mode, ignored otherwise.
    pub sandbox_root: Option<PathBuf>,
    /// The volume's used bytes, for the gap (sandbox mode: the fake drive's own).
    pub volume_used: Option<u64>,
    /// The app window (HWND) the UAC prompt for the helper belongs to.
    pub owner_window: Option<isize>,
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

/// What a scan is doing (`scan://progress` `phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Reading the drive.
    Read,
    /// Building the tree (no counts move).
    Build,
}

/// One progress report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tick {
    pub phase: Phase,
    pub progress: Progress,
    /// Walk: a folder being listed (full path, `C:\Users`); `None` for the MFT and the build.
    pub at: Option<String>,
}

pub struct ScanOutcome {
    pub tree: Tree,
    /// What `scan.db` keeps besides the nodes, and the summary's source.
    pub meta: ScanMeta,
    pub entries: u64,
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

/// `C` + `Users\me` → `C:\Users\me`; `C` + `` → `C:\`.
pub fn full_path(letter: char, rel: &str) -> String {
    format!("{letter}:\\{rel}")
}

/// A path relative to a walk root as a drive path's tail, `\`-separated on every OS.
fn rel_str(rel: &Path) -> String {
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("\\")
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Scans one drive. `helper` is the app's helper connection: started here on first need, kept for
/// later scans, dropped when it broke. `cancel` stops it ([`Error::Cancelled`]).
pub fn scan_drive(
    req: &ScanRequest,
    helper: &mut Option<HelperClient>,
    cancel: &AtomicBool,
    tick: &mut dyn FnMut(Tick),
) -> Result<ScanOutcome> {
    let started = Instant::now();
    let letter = drive_letter(&req.drive.letter)?;
    let plan = choose_source(req, helper::is_elevated())?;
    let mut volume_used = req.volume_used;
    let mut binned = Sums::default();
    let mut read_tick = |p: Progress, at: Option<String>| tick(Tick { phase: Phase::Read, progress: p, at });
    let (source, root, entries, denied, fallback, used_bytes) = match plan {
        Plan::Walk(root) => {
            // Sandbox: the fake drive's files are its logical sizes scaled down; scale them back up.
            let (scale, literal) = match req.mode {
                Mode::Sandbox => {
                    let m = crate::sandbox::load_manifest(&root)?
                        .ok_or_else(|| Error::Refused(format!("sandbox drive not built: {}", root.display())))?;
                    volume_used = crate::sandbox::used_now(&root)?;
                    binned = crate::sandbox::binned(&root, &m).0;
                    (Some(m.scale), crate::sandbox::literal_keys(&m))
                }
                Mode::Real => (None, Default::default()),
            };
            let (mut entries, denied) = walk_entries(&root, letter, scale, cancel, &mut read_tick)?;
            zero_literals(&mut entries, &literal);
            (Source::Walk, 0, entries, denied, None, None)
        }
        Plan::Mft { letter, in_process } => {
            match mft_entries(letter, in_process, helper, req.owner_window, cancel, &mut read_tick) {
                Ok((entries, stats)) => (Source::Mft, mft::ROOT, entries, (0, Vec::new()), None, stats.used_bytes),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => {
                    let (entries, denied) = walk_entries(&drive_root(letter), letter, None, cancel, &mut read_tick)?;
                    (Source::Walk, 0, entries, denied, Some(e.code().to_string()), None)
                }
            }
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    let n = entries.len() as u64;
    tick(Tick { phase: Phase::Build, progress: Progress { entries: n, ..Progress::default() }, at: None });
    let mut tree = Tree::build(source, root, entries, volume_used);
    tree.add_binned(&binned); // the sandbox's own bin is not on its fake drive
    let meta = ScanMeta {
        drive: req.drive.id.clone(),
        source,
        finished_at: now_ms(),
        took_ms: started.elapsed().as_millis() as u64,
        nodes: tree.live_len() as u64,
        used_bytes,
        fallback,
        denied_count: denied.0,
        denied: denied.1,
    };
    Ok(ScanOutcome { tree, meta, entries: n })
}

/// (count, first few full paths) of the folders the walk could not list.
type Denied = (u64, Vec<String>);

fn walk_entries(
    root: &Path,
    letter: char,
    scale: Option<u64>,
    cancel: &AtomicBool,
    tick: &mut dyn FnMut(Progress, Option<String>),
) -> Result<(Vec<Entry>, Denied)> {
    let mut entries = Vec::new();
    let logical = Cell::new(0u64);
    let stats = walk::read_with(
        root,
        walk::default_threads(),
        cancel,
        &mut |mut e| {
            if let Some(scale) = scale {
                e.len = e.len.saturating_mul(scale);
                e.alloc = e.len; // cluster rounding would blow a 1 KiB stand-in up to 4 GiB
                logical.set(logical.get() + e.alloc);
            }
            entries.push(e);
        },
        &mut |mut p, at| {
            if scale.is_some() {
                p.bytes = logical.get();
            }
            tick(p, Some(full_path(letter, &rel_str(at))));
        },
    )?;
    let denied = stats.denied_paths.iter().map(|p| full_path(letter, &rel_str(p))).collect();
    Ok((entries, (stats.denied, denied)))
}

/// Sandbox: the literal files (`sandbox::spec::literals`, real content for ENV detection) count 0.
fn zero_literals(entries: &mut [Entry], literal: &std::collections::HashSet<String>) {
    if literal.is_empty() {
        return;
    }
    let names: std::collections::HashSet<&str> = literal.iter().filter_map(|k| k.rsplit('\\').next()).collect();
    let at: std::collections::HashMap<u64, usize> = entries.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
    let hits: Vec<usize> = (0..entries.len())
        .filter(|&i| !entries[i].is_dir && names.contains(entries[i].name.to_lowercase().as_str()))
        .filter(|&i| {
            let mut parts = vec![entries[i].name.to_lowercase()];
            let mut cur = &entries[i];
            while let Some(&p) = at.get(&cur.parent).filter(|_| cur.parent != cur.id) {
                cur = &entries[p];
                if cur.parent != cur.id {
                    parts.push(cur.name.to_lowercase());
                }
            }
            parts.reverse();
            literal.contains(&parts.join("\\"))
        })
        .collect();
    for i in hits {
        entries[i].len = 0;
        entries[i].alloc = 0;
    }
}

fn mft_entries(
    letter: char,
    in_process: bool,
    helper: &mut Option<HelperClient>,
    owner: Option<isize>,
    cancel: &AtomicBool,
    tick: &mut dyn FnMut(Progress, Option<String>),
) -> Result<(Vec<Entry>, mft::Stats)> {
    let mut entries = Vec::new();
    let mut progress = |p| tick(p, None);
    if in_process {
        let r = read_mft_here(letter, cancel, &mut |e| entries.push(e), &mut progress);
        return match r {
            Err(_) if cancel.load(Ordering::Relaxed) => Err(Error::Cancelled),
            r => r.map(|stats| (entries, stats)),
        };
    }
    let client = HelperClient::ensure(helper, owner)?;
    let r = client.scan(letter, cancel, &mut |e| entries.push(e), &mut progress);
    if client.is_broken() {
        *helper = None;
    }
    r.map(|stats| (entries, stats))
}

#[cfg(windows)]
fn read_mft_here(
    letter: char,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Entry),
    progress: &mut dyn FnMut(Progress),
) -> Result<mft::Stats> {
    let mut vol = helper::Cancelable { inner: mft::volume::open(letter)?, cancel };
    mft::read(&mut vol, sink, progress)
}

#[cfg(not(windows))]
fn read_mft_here(
    letter: char,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Entry),
    progress: &mut dyn FnMut(Progress),
) -> Result<mft::Stats> {
    let _ = (sink, progress, cancel);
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
    /// Unix ms when the scan finished.
    pub finished_at: i64,
    /// Nodes in the tree (recycled ones no longer).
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
    /// The MFT was planned but the walk ran: why (an [`Error::code`]).
    pub fallback: Option<String>,
    /// Walk: folders that could not be listed, and the first few (full paths).
    pub denied_count: u64,
    pub denied: Vec<String>,
}

impl ScanSummary {
    pub fn new(meta: &ScanMeta, tree: &Tree) -> ScanSummary {
        let r = tree.node(0);
        let root = Sums { len: r.len, alloc: r.alloc, files: r.files, dirs: r.dirs };
        ScanSummary::of(meta, tree.live_len() as u64, tree.volume_used, &root)
    }

    fn of(meta: &ScanMeta, nodes: u64, volume_used: Option<u64>, root: &Sums) -> ScanSummary {
        ScanSummary {
            drive_id: meta.drive.clone(),
            source: meta.source,
            took_ms: meta.took_ms,
            finished_at: meta.finished_at,
            nodes,
            files: root.files,
            dirs: root.dirs,
            alloc_bytes: root.alloc,
            volume_used,
            reserved_bytes: volume_used.zip(meta.used_bytes).map(|(v, u)| v.saturating_sub(u)),
            gap_bytes: meta.used_bytes.or(volume_used).map_or(0, |u| u.saturating_sub(root.alloc)),
            fallback: meta.fallback.clone(),
            denied_count: meta.denied_count,
            denied: meta.denied.clone(),
        }
    }
}

// ---- scan.db ----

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

/// The summary of the drive's stored scan, without loading its tree.
pub fn summary(paths: &Paths, drive_id: &str) -> Result<Option<ScanSummary>> {
    let file = paths.scan_db_file();
    if !file.exists() {
        return Ok(None);
    }
    let t = Store::open(&file)?.totals(drive_id)?;
    Ok(t.map(|t| ScanSummary::of(&t.meta, t.meta.nodes, t.volume_used, &t.root)))
}

/// Every stored scan (no trees loaded).
pub fn list(paths: &Paths) -> Result<Vec<StoredScan>> {
    let file = paths.scan_db_file();
    if !file.exists() {
        return Ok(Vec::new());
    }
    Store::open(&file)?.list()
}

/// Stores what changed on the drive since the scan `meta`: `removed` just now, the figures as `meta` and `tree`
/// have them ([`Store::record`]).
pub fn record(paths: &Paths, meta: &ScanMeta, tree: &Tree, removed: Vec<(u32, u64)>) -> Result<bool> {
    let now = Changes { removed, volume_used: tree.volume_used, used_bytes: meta.used_bytes, binned: tree.binned() };
    Store::open(&paths.scan_db_file())?.record(&meta.drive, meta.finished_at, &now)
}

/// After things left the drive's folders (recycled, cleaned, moved away): the volume's used bytes are
/// `used_now`, so total and gap add up to what Windows says; unknown: `freed` less than before. The $Bitmap's
/// figure moves along (what NTFS holds back stays the same).
pub fn settle(meta: &mut ScanMeta, tree: &mut Tree, used_now: Option<u64>, freed: u64) {
    let old = tree.volume_used;
    let new = used_now.or(old.map(|v| v.saturating_sub(freed)));
    meta.used_bytes = meta.used_bytes.map(|u| match (old, new) {
        (Some(old), Some(new)) => u.saturating_add(new).saturating_sub(old),
        _ => u.saturating_sub(freed),
    });
    tree.volume_used = new;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drives;

    fn req(mode: Mode, drive: Drive, sandbox_root: Option<PathBuf>) -> ScanRequest {
        ScanRequest { drive, mode, sandbox_root, volume_used: None, owner_window: None }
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
    fn figures_settle_on_what_windows_says() {
        let entry = |id: u64, name: &str, dir: bool, alloc: u64| Entry {
            id,
            parent: 0,
            name: name.into(),
            is_dir: dir,
            len: alloc,
            alloc,
            modified: 0,
            attrs: 0,
            file_key: None,
        };
        let meta = |used_bytes| ScanMeta {
            drive: "C:".into(),
            source: Source::Mft,
            finished_at: 1,
            took_ms: 1,
            nodes: 0,
            used_bytes,
            fallback: None,
            denied_count: 0,
            denied: Vec::new(),
        };
        let build =
            |volume| Tree::build(Source::Mft, 0, vec![entry(0, "", true, 0), entry(1, "a", false, 600)], volume);
        // 1000 used, 50 of it reserved, 600 in the tree: gap 350
        let (mut m, mut t) = (meta(Some(950)), build(Some(1000)));
        let sum = |m: &ScanMeta, t: &Tree| {
            let s = ScanSummary::new(m, t);
            (s.alloc_bytes, s.gap_bytes, s.reserved_bytes)
        };
        assert_eq!(sum(&m, &t), (600, 350, Some(50)));
        settle(&mut m, &mut t, Some(1010), 0);
        assert_eq!(sum(&m, &t), (600, 360, Some(50)), "another program wrote 10");
        t.remove(1).unwrap();
        settle(&mut m, &mut t, Some(410), 600);
        assert_eq!((sum(&m, &t), t.volume_used), ((0, 360, Some(50)), Some(410)), "deleted for good");
        // unknown now: by what went; a walk has no $Bitmap figure; never below zero
        settle(&mut m, &mut t, None, 100);
        assert_eq!((t.volume_used, m.used_bytes), (Some(310), Some(260)));
        settle(&mut m, &mut t, None, u64::MAX);
        assert_eq!((t.volume_used, m.used_bytes), (Some(0), Some(0)));
        let (mut m, mut t) = (meta(None), build(Some(1000)));
        settle(&mut m, &mut t, Some(900), 0);
        assert_eq!(sum(&m, &t), (600, 300, None));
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
        assert_eq!(full_path('C', ""), "C:\\");
        assert_eq!(full_path('D', r"Users\me"), r"D:\Users\me");
        assert_eq!(rel_str(&Path::new("a").join("b")), r"a\b");
    }

    #[test]
    fn mft_failure_off_windows_is_an_ntfs_error() {
        // (on Windows the in-process read needs admin and a real volume: covered by scancheck on CI)
        #[cfg(not(windows))]
        {
            let no = AtomicBool::new(false);
            let e = read_mft_here('C', &no, &mut |_| {}, &mut |_| {}).unwrap_err();
            assert_eq!(e.code(), "ntfs");
            let mut helper = None;
            let e = mft_entries('C', false, &mut helper, None, &no, &mut |_, _| {}).unwrap_err();
            assert_eq!(e.code(), "helper");
            assert!(helper.is_none());
        }
    }

    fn sandbox_drive(t: &crate::testutil::TempDir, letter: &str) -> (Paths, ScanRequest, crate::sandbox::Manifest) {
        let paths = Paths::at(t.path(), Mode::Sandbox);
        paths.ensure().unwrap();
        let root = paths.sandbox_drive_root(letter).unwrap();
        let manifest = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let drive = drives::sandbox().into_iter().find(|d| d.letter.starts_with(letter)).unwrap();
        (paths, req(Mode::Sandbox, drive, Some(root)), manifest)
    }

    /// The whole sandbox path: fake drive → walk → tree (logical sizes) → summary → scan.db and back.
    #[test]
    fn sandbox_scan_end_to_end() {
        let t = crate::testutil::TempDir::new("engine-e2e");
        let (paths, req, manifest) = sandbox_drive(&t, "C");
        let mut helper = None;
        let mut ticks = Vec::new();
        let out = scan_drive(&req, &mut helper, &AtomicBool::new(false), &mut |k| ticks.push(k)).unwrap();
        assert!(helper.is_none(), "no helper in sandbox mode");
        assert_eq!((out.meta.source, out.meta.fallback.as_deref(), out.meta.denied_count), (Source::Walk, None, 0));
        let on_disk = |k: crate::sandbox::spec::Kind| manifest.entries.iter().filter(|e| e.kind == k).count() as u64;
        let (files, dirs) = (on_disk(crate::sandbox::spec::Kind::File), on_disk(crate::sandbox::spec::Kind::Dir));
        assert_eq!(out.entries, files + dirs + 1, "every file and folder plus the root");

        // progress: reads with folders as drive paths, then one build
        let builds: Vec<&Tick> = ticks.iter().filter(|k| k.phase == Phase::Build).collect();
        assert_eq!(builds.len(), 1);
        assert_eq!(ticks.last().unwrap().phase, Phase::Build);
        assert!(ticks.iter().filter(|k| k.phase == Phase::Read).all(|k| k.at.as_deref().unwrap().starts_with("C:\\")));
        assert_eq!(ticks[0].at.as_deref(), Some("C:\\"));

        // sizes are the design's: logical, within rounding of the scaled-down files
        let s = ScanSummary::new(&out.meta, &out.tree);
        assert_eq!((s.files, s.dirs, s.nodes), (files, dirs, out.entries));
        assert_eq!(s.volume_used, Some(manifest.used_bytes));
        let half = files * crate::sandbox::DEFAULT_SCALE / 2;
        assert!(s.alloc_bytes.abs_diff(manifest.used_bytes) <= half, "{} vs {}", s.alloc_bytes, manifest.used_bytes);
        assert!(s.gap_bytes <= half);
        let iso = out.tree.find(r"Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso").unwrap();
        let logical = manifest.entry(r"Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso").unwrap().logical_bytes;
        let n = out.tree.node(iso);
        assert_eq!(n.alloc, n.len);
        assert!(n.len.abs_diff(logical) <= crate::sandbox::DEFAULT_SCALE / 2);
        assert_eq!(
            out.tree.node(out.tree.find("Users").unwrap()).alloc,
            out.tree.node(out.tree.find("Users").unwrap()).len
        );

        let v = serde_json::to_value(&s).unwrap();
        for k in [
            "driveId",
            "source",
            "tookMs",
            "finishedAt",
            "nodes",
            "files",
            "dirs",
            "allocBytes",
            "volumeUsed",
            "reservedBytes",
            "gapBytes",
            "fallback",
            "deniedCount",
            "denied",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v["source"], "walk");
        assert_eq!(v.as_object().unwrap().len(), 14, "no extra fields");
        let tick = serde_json::to_value(Phase::Build).unwrap();
        assert_eq!(tick, "build");

        assert!(load(&paths, &req.drive.id).unwrap().is_none(), "nothing stored yet");
        assert!(list(&paths).unwrap().is_empty());
        save(&paths, &out.meta, &out.tree).unwrap();
        let (m, back) = load(&paths, &req.drive.id).unwrap().unwrap();
        assert_eq!((m.drive.as_str(), m.source, m.nodes), (req.drive.id.as_str(), Source::Walk, out.entries));
        assert_eq!(ScanSummary::new(&m, &back), s);
        let stored = list(&paths).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!((stored[0].nodes, stored[0].finished_at), (out.entries, out.meta.finished_at));

        // a removal is recorded and comes back after a reload
        let mut tree = back;
        let dl = tree.find(r"Users\me\Downloads").unwrap();
        let r = tree.remove(dl).unwrap();
        assert!(record(&paths, &m, &tree, vec![(dl, r.nodes)]).unwrap());
        let (m2, again) = load(&paths, &req.drive.id).unwrap().unwrap();
        assert_eq!(ScanSummary::new(&m2, &again), ScanSummary::new(&m, &tree));
        assert_eq!(list(&paths).unwrap()[0].nodes, tree.live_len() as u64);
    }

    #[test]
    fn every_sandbox_drive_scans() {
        let t = crate::testutil::TempDir::new("engine-de");
        for letter in ["D", "E"] {
            let (_, req, manifest) = sandbox_drive(&t, letter);
            let out = scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
            let s = ScanSummary::new(&out.meta, &out.tree);
            assert_eq!(s.volume_used, Some(req.drive.used_bytes), "{letter}");
            assert_eq!(manifest.used_bytes, req.drive.used_bytes);
            assert!(s.gap_bytes < s.volume_used.unwrap() / 1000, "{letter}: gap {}", s.gap_bytes);
            assert!(out.tree.children(0).len() >= 3);
        }
    }

    #[test]
    fn cancel_ends_the_scan() {
        let t = crate::testutil::TempDir::new("engine-cancel");
        let (_, req, _) = sandbox_drive(&t, "C");
        let stop = AtomicBool::new(true);
        let r = scan_drive(&req, &mut None, &stop, &mut |_| {});
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(Error::Cancelled.code(), "cancelled");
        // set while it runs
        let stop = AtomicBool::new(false);
        let mut builds = 0;
        let r = scan_drive(&req, &mut None, &stop, &mut |k| {
            stop.store(true, Ordering::Relaxed);
            builds += usize::from(k.phase == Phase::Build);
        });
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(builds, 0, "nothing built after a cancel");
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
        let meta = |used| ScanMeta {
            drive: "C:".into(),
            source: Source::Mft,
            finished_at: 1,
            took_ms: 1,
            nodes: 2,
            used_bytes: used,
            fallback: None,
            denied_count: 0,
            denied: Vec::new(),
        };
        // MFT scan: volume used 100000 = 20480 in use per $Bitmap + 79520 reserved; the tree has 16384
        let s = ScanSummary::new(&meta(Some(20480)), &tree);
        assert_eq!((s.alloc_bytes, s.reserved_bytes, s.gap_bytes), (16384, Some(79520), 4096));
        // no $Bitmap figure (a walk): the gap is against volume used
        let s = ScanSummary::new(&meta(None), &tree);
        assert_eq!((s.reserved_bytes, s.gap_bytes), (None, 100_000 - 16384));
    }
}
