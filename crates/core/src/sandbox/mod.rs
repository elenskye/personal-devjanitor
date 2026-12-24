//! The sandbox: fake drives made of real folders and files under `<data>\sandbox\drives\C` (and `D`,
//! `E`), so scanning, deleting and the Agent can be developed and tested without touching the real disk.
//! Recycled items go to `<data>\sandbox\recycle\C`, never the real Recycle Bin (`crate::actions`).
//!
//! The trees are `spec::drive(..)` (C: is the design's invented drive). Sizes are scaled down
//! (`DEFAULT_SCALE`: 1 GiB logical → 1 KiB on disk, ~400 KiB of content for the ~398 GiB drive);
//! `C.manifest.json`, written beside the root (outside the drive, so a scan never sees it), maps every
//! on-disk path back to its logical size, file count, category and cleanability.

pub mod spec;

use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use crate::scan::tree::Sums;
use serde::{Deserialize, Serialize};
use spec::{Cat, Clean, Kind, Node};
use std::fs::{self, File, FileTimes};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Bump whenever `spec` or the on-disk layout changes: existing sandboxes are then rebuilt.
pub const SPEC_VERSION: u32 = 5;

/// Logical bytes per on-disk byte.
pub const DEFAULT_SCALE: u64 = 1 << 20;

const MANIFEST_SUFFIX: &str = ".manifest.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub spec_version: u32,
    pub scale: u64,
    /// `C:`
    pub letter: String,
    pub label: String,
    pub fs: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// Every folder and file below the root, parents before children.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Relative to the drive root, `\`-separated (`Users\me\Projects`); see [`key`].
    pub path: String,
    pub kind: Kind,
    pub logical_bytes: u64,
    /// Bytes actually on disk (files: their length; dirs: sum below).
    pub disk_bytes: u64,
    /// Logical file count shown by the UI.
    pub files: u64,
    pub cat: Cat,
    pub clean: Option<Clean>,
    /// `YYYY-MM-DD` (files on disk carry it as their modified time).
    pub modified: String,
    /// The folder's children are pseudo files standing for many files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grain: bool,
    /// A Rust-only file with real content for ENV detection (`spec::literals`): logical 0, and a sandbox
    /// scan counts it 0 (its few bytes would otherwise be scaled up to MiBs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub literal: bool,
}

impl Manifest {
    pub fn entry(&self, rel_key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.path == rel_key)
    }

    /// Logical size of an on-disk path below `root` (what a sandbox scan should report).
    pub fn logical_bytes(&self, root: &Path, on_disk: &Path) -> Option<u64> {
        let rel = on_disk.strip_prefix(root).ok()?;
        if rel.as_os_str().is_empty() {
            return Some(self.used_bytes);
        }
        self.entry(&key(rel)).map(|e| e.logical_bytes)
    }
}

/// Manifest key of a relative path: components joined by `\` (same on every OS).
pub fn key(rel: &Path) -> String {
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("\\")
}

/// `<drives>\C` → `<drives>\C.manifest.json`.
pub fn manifest_path(root: &Path) -> PathBuf {
    let mut name = root.file_name().unwrap_or_default().to_os_string();
    name.push(MANIFEST_SUFFIX);
    root.with_file_name(name)
}

pub fn load_manifest(root: &Path) -> Result<Option<Manifest>> {
    let p = manifest_path(root);
    match fs::read(&p) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()), // unreadable = absent: rebuild
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(&p, e)),
    }
}

/// Builds every fake drive (C:, D:, E:); see [`materialise`].
pub fn materialise_all(paths: &Paths, scale: u64) -> Result<Vec<Manifest>> {
    spec::DRIVES
        .iter()
        .map(|d| {
            let root = paths
                .sandbox_drive_root(d.letter)
                .ok_or_else(|| Error::Refused("sandbox drive outside sandbox mode".into()))?;
            materialise(paths, &root, scale)
        })
        .collect()
}

/// Where the fake drive at `root` recycles to: `<data>\sandbox\recycle\C`.
fn bin_of(root: &Path) -> Option<PathBuf> {
    Some(root.parent()?.parent()?.join(crate::paths::RECYCLE_DIR).join(root.file_name()?))
}

/// What the fake drive's Recycle Bin holds, as a scan would size it, and its logical bytes. Items lie at
/// `<bin>\<ms>\<path on the drive>` (`actions::Place`).
pub fn binned(root: &Path, m: &Manifest) -> (Sums, u64) {
    let (mut sums, mut logical) = (Sums::default(), 0);
    let mut stack: Vec<(PathBuf, String)> = Vec::new();
    let list = |p: &Path| fs::read_dir(p).into_iter().flatten().flatten();
    for stamp in bin_of(root).iter().flat_map(|b| list(b)) {
        stack.push((stamp.path(), String::new()));
    }
    let known: std::collections::HashMap<&str, &Entry> = match stack.is_empty() {
        true => Default::default(),
        false => m.entries.iter().map(|e| (e.path.as_str(), e)).collect(),
    };
    while let Some((dir, rel)) = stack.pop() {
        for e in list(&dir) {
            let Ok(md) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() { name } else { format!("{rel}\\{name}") };
            if md.is_dir() {
                stack.push((e.path(), rel));
                continue;
            }
            sums.files += 1;
            let entry = known.get(rel.as_str());
            if entry.is_some_and(|e| e.literal) {
                continue;
            }
            let size = md.len().saturating_mul(m.scale);
            sums.len += size;
            sums.alloc += size;
            logical += entry.map_or(size, |e| e.logical_bytes);
        }
    }
    (sums, logical)
}

/// The fake drive's used bytes now: the manifest's, less the logical bytes of its files no longer on disk,
/// but for those in its Recycle Bin: as in Windows, recycling frees nothing. `None` if the drive isn't built.
pub fn used_now(root: &Path) -> Result<Option<u64>> {
    let Some(m) = load_manifest(root)? else { return Ok(None) };
    let gone: u64 = m
        .entries
        .iter()
        .filter(|e| e.kind == Kind::File)
        .filter(|e| {
            let mut p = root.to_path_buf();
            p.extend(e.path.split('\\'));
            matches!(fs::symlink_metadata(&p), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
        })
        .map(|e| e.logical_bytes)
        .sum();
    Ok(Some((m.used_bytes + binned(root, &m).1).saturating_sub(gone)))
}

/// Builds the fake drive at `root` (must be `paths.sandbox_drive_root(<letter>)`), or does nothing if an
/// up-to-date one is already there (same `SPEC_VERSION` and `scale`). Returns its manifest.
pub fn materialise(paths: &Paths, root: &Path, scale: u64) -> Result<Manifest> {
    check_root(paths, root)?;
    if scale == 0 {
        return Err(Error::Refused("scale must be > 0".into()));
    }
    let letter = root.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let (drive, tree) = spec::drive(letter).ok_or_else(|| Error::Refused(format!("no invented drive {letter:?}")))?;
    if let Some(m) = load_manifest(root)? {
        if m.spec_version == SPEC_VERSION && m.scale == scale && root.is_dir() {
            return Ok(m);
        }
    }

    // Manifest goes first and comes back last: an interrupted build has none and is rebuilt.
    let mpath = manifest_path(root);
    remove_if_exists(&mpath, false)?;
    remove_if_exists(root, true)?;
    if let Some(bin) = bin_of(root) {
        remove_if_exists(&bin, true)?;
    }
    fs::create_dir_all(root).map_err(|e| Error::io(root, e))?;

    let mut entries = Vec::new();
    for child in &tree.children {
        build(root, Path::new(""), child, scale, &mut entries)?;
    }
    add_literals(root, letter, &mut entries)?;
    let manifest = Manifest {
        spec_version: SPEC_VERSION,
        scale,
        letter: drive.letter.into(),
        label: drive.label.into(),
        fs: drive.fs.into(),
        total_bytes: (drive.total_gb * spec::GIB) as u64,
        used_bytes: tree.bytes,
        entries,
    };
    let tmp = mpath.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(&manifest)?).map_err(|e| Error::io(&tmp, e))?;
    fs::rename(&tmp, &mpath).map_err(|e| Error::io(&mpath, e))?;
    Ok(manifest)
}

/// Writes `node` below `root\rel` and pushes its entry (and its subtree's); returns its disk bytes.
fn build(root: &Path, rel: &Path, node: &Node, scale: u64, out: &mut Vec<Entry>) -> Result<u64> {
    let rel = rel.join(&node.name);
    let abs = root.join(&rel);
    let idx = out.len();
    out.push(Entry {
        path: key(&rel),
        kind: node.kind,
        logical_bytes: node.bytes,
        disk_bytes: 0,
        files: node.files,
        cat: node.cat,
        clean: node.clean,
        modified: node.modified.clone(),
        grain: node.grain,
        literal: false,
    });
    let disk = match node.kind {
        Kind::Dir => {
            fs::create_dir(&abs).map_err(|e| Error::io(&abs, e))?;
            let mut sum = 0;
            for c in &node.children {
                sum += build(root, &rel, c, scale, out)?;
            }
            sum
        }
        Kind::File => {
            // Rounded, at least 1 byte so every file has content (and a cluster) on disk; markers
            // (`package.json` …, logical 0) stay empty.
            let len = if node.bytes == 0 { 0 } else { ((node.bytes + scale / 2) / scale).max(1) };
            write_file(&abs, len, &node.modified, node.content.as_deref().unwrap_or(&node.path))?;
            len
        }
    };
    out[idx].disk_bytes = disk;
    Ok(disk)
}

/// Writes `spec::literals(letter)` and pushes their entries (and those of folders they need that the tree
/// lacks, which take their parent's category, cleanability and date). Their disk bytes are added up the
/// chain; logical bytes stay 0.
fn add_literals(root: &Path, letter: &str, out: &mut Vec<Entry>) -> Result<()> {
    let mut at: std::collections::HashMap<String, usize> =
        out.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
    for (rel, lit) in spec::literals(letter) {
        let bytes = match lit {
            spec::Literal::Text(t) => t.as_bytes().to_vec(),
            spec::Literal::Exe(product, fixed) => crate::env::pe::build(product, fixed),
        };
        let parts: Vec<&str> = rel.split('\\').collect();
        let mut chain = Vec::new(); // entry indexes of the ancestors
        for i in 1..parts.len() {
            let k = parts[..i].join("\\");
            let idx = match at.get(&k) {
                Some(&idx) if out[idx].kind == Kind::Dir => idx,
                Some(_) => return Err(Error::Refused(format!("sandbox literal below a file: {rel}"))),
                None => {
                    let abs = root.join(k.replace('\\', std::path::MAIN_SEPARATOR_STR));
                    fs::create_dir(&abs).map_err(|e| Error::io(&abs, e))?;
                    let like = chain.last().map(|&p: &usize| out[p].clone());
                    out.push(Entry {
                        path: k.clone(),
                        kind: Kind::Dir,
                        logical_bytes: 0,
                        disk_bytes: 0,
                        files: 0,
                        cat: like.as_ref().map_or(Cat::Sys, |e| e.cat),
                        clean: like.as_ref().and_then(|e| e.clean),
                        modified: like.map_or_else(|| "2026-01-01".into(), |e| e.modified),
                        grain: false,
                        literal: false,
                    });
                    at.insert(k, out.len() - 1);
                    out.len() - 1
                }
            };
            chain.push(idx);
        }
        if at.contains_key(rel) {
            return Err(Error::Refused(format!("sandbox literal already in the tree: {rel}")));
        }
        let parent = chain.last().map(|&p| out[p].clone());
        let abs = root.join(rel.replace('\\', std::path::MAIN_SEPARATOR_STR));
        let modified = parent.as_ref().map_or_else(|| "2026-01-01".into(), |e| e.modified.clone());
        fs::write(&abs, &bytes).map_err(|e| Error::io(&abs, e))?;
        set_modified(&abs, &modified)?;
        for &p in &chain {
            out[p].disk_bytes += bytes.len() as u64;
        }
        out.push(Entry {
            path: rel.into(),
            kind: Kind::File,
            logical_bytes: 0,
            disk_bytes: bytes.len() as u64,
            files: 1,
            cat: parent.as_ref().map_or(Cat::Sys, |e| e.cat),
            clean: parent.and_then(|e| e.clean),
            modified,
            grain: false,
            literal: true,
        });
        at.insert(rel.into(), out.len() - 1);
    }
    Ok(())
}

fn set_modified(path: &Path, modified: &str) -> Result<()> {
    if let Some(days) = spec::parse_date(modified) {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(days.max(0) as u64 * 86_400 + 12 * 3600);
        let f = File::options().write(true).open(path).map_err(|e| Error::io(path, e))?;
        f.set_times(FileTimes::new().set_modified(t).set_accessed(t)).map_err(|e| Error::io(path, e))?;
    }
    Ok(())
}

/// Manifest keys (lowercase) of the literal files: a sandbox scan counts them 0.
pub fn literal_keys(m: &Manifest) -> std::collections::HashSet<String> {
    m.entries.iter().filter(|e| e.literal).map(|e| e.path.to_lowercase()).collect()
}

fn write_file(path: &Path, len: u64, modified: &str, content_key: &str) -> Result<()> {
    let io = |e| Error::io(path, e);
    let mut f = File::create(path).map_err(io)?;
    // Real bytes rather than set_len: a sparse/zero-length file would allocate nothing, and later
    // phases compare allocated sizes.
    f.write_all(&content(content_key, len as usize)).map_err(io)?;
    if let Some(days) = spec::parse_date(modified) {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(days.max(0) as u64 * 86_400 + 12 * 3600);
        f.set_times(FileTimes::new().set_modified(t).set_accessed(t)).map_err(io)?;
    }
    Ok(())
}

/// `len` bytes made from `key` (a splitmix64 stream seeded by its FNV-1a hash): files with the same key
/// are byte-for-byte equal, any other two differ (the duplicate finder must find only the planted ones).
pub fn content(key: &str, len: usize) -> Vec<u8> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        h = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = h;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(len);
    out
}

/// The sandbox's process list (`clean::inuse`): what "runs" while you develop, so the design's IN USE rows
/// appear. (exe name, image path, command line, current directory); paths are the fake drives' (`C:\…`).
pub const PROCESSES: &[(&str, &str, &str, &str)] = &[
    (
        "node.exe",
        r"C:\Program Files\nodejs\node.exe",
        r#""C:\Program Files\nodejs\node.exe" C:\Users\me\Projects\weather-cli\node_modules\vite\bin\vite.js --port 5173"#,
        r"C:\Users\me\Projects\weather-cli",
    ),
    (
        "chrome.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --restore-last-session"#,
        r"C:\Program Files\Google\Chrome\Application",
    ),
    ("explorer.exe", r"C:\Windows\explorer.exe", r"C:\Windows\Explorer.EXE", r"C:\Windows\System32"),
];

/// The sandbox's "today" (the spec's dates count back from it) as Unix ms, noon UTC: clean and list
/// ages in sandbox mode are taken against it, so the app shows the design's numbers whatever the clock says.
pub fn today_ms() -> i64 {
    let (y, m, d) = spec::TODAY;
    (spec::days_from_civil(y, m, d) * 86_400 + 12 * 3600) * 1000
}

fn remove_if_exists(p: &Path, dir: bool) -> Result<()> {
    let r = if dir { fs::remove_dir_all(p) } else { fs::remove_file(p) };
    match r {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(p, e)),
    }
}

/// Safety: this module deletes directories. Only a direct child of `<data>\sandbox\drives`, in sandbox
/// mode, reached without `..` or links, is accepted.
fn check_root(paths: &Paths, root: &Path) -> Result<()> {
    let refuse = |why: &str| Err(Error::Refused(format!("{why}: {}", root.display())));
    if paths.mode() != Mode::Sandbox {
        return refuse("sandbox drive outside sandbox mode");
    }
    let Some(drives) = paths.sandbox_drives_dir() else {
        return refuse("no sandbox dir");
    };
    if !root.is_absolute() || !drives.is_absolute() {
        return refuse("not an absolute path");
    }
    if root.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return refuse("path has . or ..");
    }
    if root.parent() != Some(drives.as_path()) || root.file_name().is_none() {
        return refuse("not a drive folder inside the sandbox");
    }
    // A link anywhere from the data dir down could point the delete at real data.
    for p in [paths.data_dir(), drives.as_path(), root] {
        if let Ok(md) = fs::symlink_metadata(p) {
            if md.file_type().is_symlink() || !md.is_dir() || is_reparse_point(&md) {
                return refuse("sandbox path is a link or not a folder");
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_reparse_point(md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400; // junctions are reparse points but not symlinks
    md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::time::Instant;

    fn sandbox(t: &TempDir) -> (Paths, PathBuf) {
        let p = Paths::at(t.path(), Mode::Sandbox);
        let root = p.sandbox_drive_root("C").unwrap();
        (p, root)
    }

    /// (files, dirs, bytes) on disk below `dir`.
    fn du(dir: &Path) -> (u64, u64, u64) {
        let mut acc = (0, 0, 0);
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let md = e.metadata().unwrap();
            if md.is_dir() {
                let (f, d, b) = du(&e.path());
                acc = (acc.0 + f, acc.1 + d + 1, acc.2 + b);
            } else {
                acc = (acc.0 + 1, acc.1, acc.2 + md.len());
            }
        }
        acc
    }

    #[test]
    fn builds_small_fast_and_mapped() {
        let t = TempDir::new("sb-build");
        let (p, root) = sandbox(&t);
        let start = Instant::now();
        let m = materialise(&p, &root, DEFAULT_SCALE).unwrap();
        let took = start.elapsed();
        // ~0.1 s on Linux; the Windows runner (Defender, tests in parallel) takes ~5.5 s for ~1,800 files
        assert!(took < Duration::from_secs(12), "took {took:?}");

        let (files, dirs, bytes) = du(&root);
        assert_eq!(files, 1841);
        assert_eq!(files + dirs, m.entries.len() as u64);
        assert!(bytes < 1 << 20, "{bytes} bytes on disk"); // ~400 KiB
        let top_disk: u64 = m.entries.iter().filter(|e| !e.path.contains('\\')).map(|e| e.disk_bytes).sum();
        assert_eq!(top_disk, bytes);
        let top_logical: u64 = m.entries.iter().filter(|e| !e.path.contains('\\')).map(|e| e.logical_bytes).sum();
        assert_eq!(top_logical, m.used_bytes);
        assert!(((m.used_bytes as f64 / spec::GIB) - 397.9).abs() < 1e-6);

        // every on-disk file maps back to a logical size, and its length is that size scaled
        let iso = root.join("Users").join("me").join("Downloads").join("ubuntu-26.04-desktop-amd64.iso");
        let logical = m.logical_bytes(&root, &iso).unwrap();
        assert_eq!(logical, (6.1 * spec::GIB).round() as u64);
        let len = fs::metadata(&iso).unwrap().len();
        assert_eq!(len, (logical + DEFAULT_SCALE / 2) / DEFAULT_SCALE);
        assert_eq!(m.logical_bytes(&root, &root), Some(m.used_bytes));
        let e = m.entry(r"Users\me\AppData\Local\pnpm\store").unwrap();
        assert!(e.grain);
        assert_eq!((e.kind, e.files, e.cat, e.clean), (Kind::Dir, 70070, Cat::Cache, Some(Clean::Auto)));
        assert!(m.entry(r"Users\me\AppData\Local\pnpm\store\#59.idx").is_some());

        // modified times come from the spec
        let mt = fs::metadata(&iso).unwrap().modified().unwrap();
        let days = mt.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() / 86_400;
        assert_eq!(days as i64, spec::parse_date("2026-05-08").unwrap());

        // manifest sits beside the drive, not in it
        assert_eq!(manifest_path(&root), root.with_file_name("C.manifest.json"));
        assert!(manifest_path(&root).is_file());
        assert_eq!(load_manifest(&root).unwrap().unwrap(), m);
    }

    #[test]
    fn every_drive_is_built() {
        let t = TempDir::new("sb-all");
        let p = Paths::at(t.path(), Mode::Sandbox);
        let ms = materialise_all(&p, DEFAULT_SCALE).unwrap();
        let letters: Vec<&str> = ms.iter().map(|m| m.letter.as_str()).collect();
        assert_eq!(letters, ["C:", "D:", "E:"]);
        for m in &ms {
            let root = p.sandbox_drive_root(&m.letter).unwrap();
            assert!(root.is_dir() && manifest_path(&root).is_file());
            let top: u64 = m.entries.iter().filter(|e| !e.path.contains('\\')).map(|e| e.logical_bytes).sum();
            assert_eq!(top, m.used_bytes);
        }
        assert_eq!(ms[1].fs, "NTFS");
        assert_eq!(ms[2].fs, "exFAT");
        // an unknown letter is refused
        let x = p.sandbox_drive_root("X").unwrap();
        assert_eq!(materialise(&p, &x, DEFAULT_SCALE).unwrap_err().code(), "refused");
    }

    #[test]
    fn idempotent_unless_version_or_scale_changes() {
        let t = TempDir::new("sb-idem");
        let (p, root) = sandbox(&t);
        materialise(&p, &root, DEFAULT_SCALE).unwrap();
        let marker = root.join("Users").join("leftover.txt");
        fs::write(&marker, "x").unwrap();

        materialise(&p, &root, DEFAULT_SCALE).unwrap();
        assert!(marker.exists(), "up-to-date sandbox was rebuilt");

        // older spec → rebuilt
        let mut m = load_manifest(&root).unwrap().unwrap();
        m.spec_version = 0;
        fs::write(manifest_path(&root), serde_json::to_vec(&m).unwrap()).unwrap();
        materialise(&p, &root, DEFAULT_SCALE).unwrap();
        assert!(!marker.exists());

        // other scale → rebuilt; corrupt / missing manifest → rebuilt
        fs::write(&marker, "x").unwrap();
        let m = materialise(&p, &root, DEFAULT_SCALE / 2).unwrap();
        assert_eq!(m.scale, DEFAULT_SCALE / 2);
        assert!(!marker.exists());
        fs::write(manifest_path(&root), "garbage").unwrap();
        fs::write(&marker, "x").unwrap();
        materialise(&p, &root, DEFAULT_SCALE).unwrap();
        assert!(!marker.exists());
    }

    #[test]
    fn refuses_anything_outside_the_sandbox() {
        let t = TempDir::new("sb-guard");
        let (p, root) = sandbox(&t);
        let precious = t.path().join("precious");
        fs::create_dir_all(&precious).unwrap();
        fs::write(precious.join("keep.txt"), "x").unwrap();

        let real = Paths::at(t.path(), Mode::Real);
        let drives = p.sandbox_drives_dir().unwrap();
        let bad: Vec<(&Paths, PathBuf)> = vec![
            (&real, root.clone()),                               // real mode
            (&p, precious.clone()),                              // outside the sandbox
            (&p, t.path().to_path_buf()),                        // the base itself
            (&p, p.data_dir().to_path_buf()),                    // the sandbox dir (holds app.db)
            (&p, drives.clone()),                                // the drives dir itself
            (&p, drives.join("C").join("deeper")),               // not a direct child
            (&p, drives.join("..").join("..").join("precious")), // escapes with ..
            (&p, PathBuf::from("drives").join("C")),             // relative
        ];
        for (paths, r) in bad {
            let e = materialise(paths, &r, DEFAULT_SCALE).unwrap_err();
            assert_eq!(e.code(), "refused", "{}", r.display());
        }
        assert!(precious.join("keep.txt").exists());
        assert!(materialise(&p, &root, 0).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_linked_drive_root() {
        let t = TempDir::new("sb-link");
        let (p, root) = sandbox(&t);
        let precious = t.path().join("precious");
        fs::create_dir_all(&precious).unwrap();
        fs::write(precious.join("keep.txt"), "x").unwrap();
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&precious, &root).unwrap();
        assert_eq!(materialise(&p, &root, DEFAULT_SCALE).unwrap_err().code(), "refused");
        assert!(precious.join("keep.txt").exists());
    }
}
