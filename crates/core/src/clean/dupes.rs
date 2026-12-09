//! Duplicate files (DUPES): files ≥ 1 MiB of the owner's folder (minus `AppData`, dependency / build /
//! cache folders) and of every other drive asked for. Three passes, each only over what is still a
//! candidate: same length (from the trees, no I/O) → same first + last 64 KiB (SipHash) → same bytes
//! (whole files compared in lockstep, 1 MiB at a time). Contents are read locally, never sent anywhere.

use super::rules::NO_DESCEND;
use super::{find_below, Found, Scope};
use crate::actions::Place;
use crate::error::{Error, Result};
use crate::scan::labels::{Cat, Labels};
use crate::scan::query::filetime_ms;
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Smallest file looked at.
pub const MIN_BYTES: u64 = 1 << 20;
/// Head and tail compared in the second pass.
const EDGE: u64 = 64 << 10;
/// Read per file per round in the third pass (smaller for big groups).
const CHUNK: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub drive_id: String,
    pub node: NodeId,
    pub name: String,
    /// Full path as the page shows it (`C:\Users\me\x.zip`).
    pub path: String,
    /// Where the bytes are (the sandbox's fake drive folder, or the same path).
    pub disk: PathBuf,
    pub len: u64,
    pub alloc: u64,
    /// Unix ms.
    pub modified: i64,
    pub lock: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupeCopy {
    pub drive_id: String,
    pub node_id: NodeId,
    pub path: String,
    pub modified: i64,
    pub lock: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupeGroup {
    pub name: String,
    /// One copy's allocated bytes.
    pub bytes: u64,
    /// Oldest first.
    pub copies: Vec<DupeCopy>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupeResult {
    pub groups: Vec<DupeGroup>,
    /// Bytes of every copy but one.
    pub waste_bytes: u64,
    pub files: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DupePhase {
    Size,
    Head,
    Full,
}

/// `dupes://progress`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DupeProgress {
    pub phase: DupePhase,
    pub done: u64,
    pub total: u64,
    pub bytes: u64,
}

/// The files of one drive to look at. `user_only`: the profile's folder only (the profile's drive);
/// else the whole drive. Folders left out: privacy folders, `<profile>\AppData`, every clean item's target
/// (`found`, all rules), app / system / cache / dev places, dependency folders.
pub fn candidates(
    tree: &Tree,
    labels: &Labels,
    scope: &Scope,
    place: &Place,
    drive_id: &str,
    found: &[Found],
    user_only: bool,
) -> Vec<Candidate> {
    let start = if user_only { scope.profile().and_then(|p| find_below(tree, 0, p)) } else { Some(0) };
    let Some(start) = start else { return Vec::new() };
    if labels.private(start) {
        return Vec::new();
    }
    let skip: HashSet<NodeId> = found.iter().flat_map(|f| f.targets.iter().copied()).collect();
    let mut out = Vec::new();
    let mut stack = vec![start];
    while let Some(d) = stack.pop() {
        for &c in tree.children(d) {
            let n = tree.node(c);
            let name = tree.name(c);
            if skip.contains(&c) || labels.private(c) {
                continue;
            }
            if n.is_dir {
                let tool = NO_DESCEND.iter().any(|x| x.eq_ignore_ascii_case(name));
                let appdata = user_only && d == start && name.eq_ignore_ascii_case("AppData");
                if !tool && !appdata && !matches!(labels.cat(c), Cat::App | Cat::Sys | Cat::Cache | Cat::Dev) {
                    stack.push(c);
                }
                continue;
            }
            if n.link_dup || n.len < MIN_BYTES {
                continue;
            }
            let rel = tree.path(c);
            let Ok(disk) = place.path_of(&rel) else { continue };
            out.push(Candidate {
                drive_id: drive_id.to_owned(),
                node: c,
                name: name.to_owned(),
                path: crate::scan::engine::full_path(scope.letter, &rel),
                disk,
                len: n.len,
                alloc: n.alloc,
                modified: filetime_ms(n.modified),
                lock: labels.lock(c),
            });
        }
    }
    out
}

/// First and last [`EDGE`] bytes and the length, hashed.
fn edges(path: &std::path::Path) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let n = len.min(EDGE) as usize;
    let mut buf = vec![0u8; n];
    let mut h = std::hash::DefaultHasher::new();
    h.write_u64(len);
    f.read_exact(&mut buf)?;
    h.write(&buf);
    if len > EDGE {
        f.seek(SeekFrom::End(-(n as i64)))?;
        f.read_exact(&mut buf)?;
        h.write(&buf);
    }
    Ok(h.finish())
}

/// Fills `buf` as far as the file goes; returns how much was read.
fn fill(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < buf.len() {
        match f.read(&mut buf[at..]) {
            Ok(0) => break,
            Ok(k) => at += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(at)
}

/// Splits `members` (indices into `cands`) into sets of byte-for-byte equal files, reading all of them in
/// lockstep. Files that fail to open or read drop out.
fn equal_sets(cands: &[Candidate], members: &[usize], cancel: &AtomicBool, bytes: &mut u64) -> Result<Vec<Vec<usize>>> {
    let mut files: HashMap<usize, std::fs::File> = HashMap::new();
    for &m in members {
        if let Ok(f) = std::fs::File::open(&cands[m].disk) {
            files.insert(m, f);
        }
    }
    let chunk = (CHUNK * 16 / members.len().max(16)).max(64 << 10);
    let mut open: Vec<Vec<usize>> = vec![members.iter().copied().filter(|m| files.contains_key(m)).collect()];
    let mut done = Vec::new();
    while let Some(set) = open.pop() {
        if set.len() < 2 {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        // one round: a chunk of every member, grouped by content
        let mut groups: Vec<(Vec<u8>, Vec<usize>)> = Vec::new();
        for m in set {
            let mut buf = vec![0u8; chunk];
            let Some(f) = files.get_mut(&m) else { continue };
            let Ok(k) = fill(f, &mut buf) else { continue };
            buf.truncate(k);
            *bytes += k as u64;
            match groups.iter_mut().find(|(b, _)| *b == buf) {
                Some((_, g)) => g.push(m),
                None => groups.push((buf, vec![m])),
            }
        }
        for (b, g) in groups {
            if g.len() < 2 {
                continue;
            }
            if b.is_empty() {
                done.push(g); // all at the end, equal all the way
            } else {
                open.push(g);
            }
        }
    }
    Ok(done)
}

/// The duplicate groups among `cands`, largest waste first.
pub fn search(
    cands: Vec<Candidate>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(DupeProgress),
) -> Result<DupeResult> {
    let total = cands.len() as u64;
    // 1. by length
    let mut by_len: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        by_len.entry(c.len).or_default().push(i);
    }
    let mut groups: Vec<Vec<usize>> = by_len.into_values().filter(|g| g.len() > 1).collect();
    groups.sort_by_key(|g| std::cmp::Reverse(cands[g[0]].len));
    progress(DupeProgress { phase: DupePhase::Size, done: total, total, bytes: 0 });

    // 2. by head + tail
    let head_total: u64 = groups.iter().map(|g| g.len() as u64).sum();
    let (mut done, mut bytes) = (0u64, 0u64);
    let mut by_edges: Vec<Vec<usize>> = Vec::new();
    for g in groups {
        let mut sub: HashMap<u64, Vec<usize>> = HashMap::new();
        for m in g {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if let Ok(h) = edges(&cands[m].disk) {
                sub.entry(h).or_default().push(m);
                bytes += cands[m].len.min(2 * EDGE);
            }
            done += 1;
            progress(DupeProgress { phase: DupePhase::Head, done, total: head_total, bytes });
        }
        by_edges.extend(sub.into_values().filter(|s| s.len() > 1));
    }

    // 3. whole files
    let full_total: u64 = by_edges.iter().map(|g| g.len() as u64).sum();
    let (mut done, mut bytes) = (0u64, 0u64);
    let mut sets = Vec::new();
    for g in by_edges {
        sets.extend(equal_sets(&cands, &g, cancel, &mut bytes)?);
        done += g.len() as u64;
        progress(DupeProgress { phase: DupePhase::Full, done, total: full_total, bytes });
    }

    let mut out = DupeResult::default();
    for mut set in sets {
        set.sort_by(|&a, &b| cands[a].modified.cmp(&cands[b].modified).then_with(|| cands[a].path.cmp(&cands[b].path)));
        let first = &cands[set[0]];
        out.files += set.len() as u64;
        out.waste_bytes += first.alloc * (set.len() as u64 - 1);
        out.groups.push(DupeGroup {
            name: first.name.clone(),
            bytes: first.alloc,
            copies: set
                .iter()
                .map(|&i| {
                    let c = &cands[i];
                    DupeCopy {
                        drive_id: c.drive_id.clone(),
                        node_id: c.node,
                        path: c.path.clone(),
                        modified: c.modified,
                        lock: c.lock,
                    }
                })
                .collect(),
        });
    }
    let waste = |g: &DupeGroup| g.bytes * (g.copies.len() as u64 - 1);
    out.groups.sort_by(|a, b| waste(b).cmp(&waste(a)).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}
