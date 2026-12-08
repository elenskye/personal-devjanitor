//! CI check of the scan engine on a real Windows volume (the runner is admin):
//!
//! ```text
//! cargo run --release -p devjanitor-core --example scancheck -- <X:> [--compare] [--expect-exact]
//!     [--via-helper] [--summary <file>] [--dump-image <out.djimg>] [--allow-diff <folder>]… [--worst <n>]
//!     [--probe <file>]…
//! ```
//!
//! Reads the drive twice, $MFT in-process and with the directory walk, and prints counts and timings.
//! - `--compare`: folder by folder (path, case-insensitive), the number of files below and their
//!   allocated bytes, for every folder the walk could list completely (nothing denied below it); plus
//!   the MFT tree's root against the clusters $Bitmap marks in use (`mft::Stats::used_bytes`). The
//!   volume's used bytes as Windows reports them are higher by what NTFS reserves; that is reported,
//!   not checked.
//! - `--expect-exact`: exit 1 on any difference (the static fixture volume). Without it the
//!   tolerances below apply (a live C: changes while it is read twice).
//! - `--allow-diff <folder>`: a known difference by design; its delta is reported and taken out of
//!   the folder and its ancestors. A directory listing reports a file's unnamed data stream only, so
//!   it can't see non-resident alternate streams or a non-resident $ATTRIBUTE_LIST (a file with
//!   hundreds of hard links); the MFT counts both.
//! - `--via-helper`: the same MFT read through the helper process (this exe run as
//!   `--scan-helper <pipe>`, unelevated: the runner is admin already) must give the same entries.
//! - `--summary <file>`: append the report as markdown (`$GITHUB_STEP_SUMMARY`).
//! - `--dump-image <file>`: the volume as `mft::image::encode_trimmed` (only the blocks the MFT
//!   reader needs; the fixture volume).
//! - `--probe <file>`: report a file's length, allocation as the walk sees it, and what
//!   `GetCompressedFileSizeW` says (through wof.sys for a WOF-compressed file). Information only.
//!
//! The comparison counts every name of a hard-linked file as a file, and its bytes once, at the
//! name with the smallest path, the group's largest (a listing's index entries of the other names
//! can be stale): the same rule on both sides whatever order the readers met them in, as the tree.
//! A folder's own index allocation is left out (a directory listing can't see it); the root check
//! against the volume covers it. NTFS metafiles at the root ($MFT, $LogFile, $Extend …) are not
//! listed by a walk and are left out of the folder comparison (not of the root check).
//!
//! Exit: 0 pass, 1 check failed, 2 usage or read error.

// The readers are Windows-only; elsewhere this only builds (clippy) and says so.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use devjanitor_core::scan::{attr, helper, mft, tree::Tree, walk, Entry, Source};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Tolerant mode (a live system drive): share of compared folders that must match exactly.
const MIN_EQUAL_DIRS: f64 = 0.99;
/// Tolerant mode: differing bytes / compared bytes (over the top-most compared folders).
const MAX_BYTES_DIFF: f64 = 0.01;
/// Tolerant mode: |MFT root allocated − $Bitmap in use| / $Bitmap in use (files change while the
/// volume is read). Exact mode: equal.
const MAX_BITMAP_DIFF: f64 = 0.005;

/// NTFS metafiles in the root, lower case: in the MFT, never in a directory listing.
const METAFILES: [&str; 11] = [
    "$mft", "$mftmirr", "$logfile", "$volume", "$attrdef", "$bitmap", "$boot", "$badclus", "$secure", "$upcase",
    "$extend",
];

fn main() {
    // The helper for --via-helper is this exe, started as `scancheck --scan-helper <pipe>`.
    if let Some(pipe) = helper::pipe_arg(std::env::args_os()) {
        std::process::exit(helper::run_helper(&pipe));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match parse(&args) {
        Ok(a) => run(&a).unwrap_or_else(|e| {
            eprintln!("scancheck: {e}");
            2
        }),
        Err(e) => {
            eprintln!("scancheck: {e}\nusage: scancheck <X:> [--compare] [--expect-exact] [--via-helper] [--summary <file>] [--dump-image <file>] [--allow-diff <folder>]... [--worst <n>] [--probe <file>]...");
            2
        }
    };
    std::process::exit(code);
}

struct Args {
    letter: char,
    compare: bool,
    exact: bool,
    via_helper: bool,
    summary: Option<PathBuf>,
    dump: Option<PathBuf>,
    allow: Vec<String>,
    worst: usize,
    probe: Vec<PathBuf>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        letter: ' ',
        compare: false,
        exact: false,
        via_helper: false,
        summary: None,
        dump: None,
        allow: Vec::new(),
        worst: 20,
        probe: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--compare" => a.compare = true,
            "--expect-exact" => a.exact = true,
            "--via-helper" => a.via_helper = true,
            "--summary" => a.summary = Some(value()?.into()),
            "--dump-image" => a.dump = Some(value()?.into()),
            "--allow-diff" => a.allow.push(value()?.trim_matches(['\\', '/']).replace('/', "\\").to_lowercase()),
            "--worst" => a.worst = value()?.parse().map_err(|_| "--worst needs a number")?,
            "--probe" => a.probe.push(value()?.into()),
            d if a.letter == ' ' && !d.starts_with("--") => {
                a.letter = devjanitor_core::scan::engine::drive_letter(d).map_err(|e| e.to_string())?;
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if a.letter == ' ' {
        return Err("no drive given".into());
    }
    Ok(a)
}

// ---- reading ----

struct Read {
    entries: Vec<Entry>,
    ms: u128,
    detail: String,
    /// MFT: $Bitmap's in-use bytes.
    used_bytes: Option<u64>,
}

#[cfg(windows)]
fn read_mft(letter: char) -> devjanitor_core::Result<Read> {
    let t = Instant::now();
    let mut entries = Vec::new();
    let mut vol = mft::volume::open(letter)?;
    let s = mft::read(&mut vol, &mut |e| entries.push(e), &mut |_| {})?;
    let detail = format!("{} records, {} in use, {} bad", s.records, s.in_use, s.bad);
    Ok(Read { entries, ms: t.elapsed().as_millis(), detail, used_bytes: s.used_bytes })
}

#[cfg(windows)]
fn read_walk(letter: char) -> devjanitor_core::Result<(Read, u64)> {
    let t = Instant::now();
    let mut entries = Vec::new();
    let threads = walk::default_threads();
    let root = PathBuf::from(format!("{letter}:\\"));
    let s = walk::read(&root, threads, &mut |e| entries.push(e), &mut |_| {})?;
    let detail = format!("{} folders, {} files, {} not listed, {threads} threads", s.dirs, s.files, s.denied);
    Ok((Read { entries, ms: t.elapsed().as_millis(), detail, used_bytes: None }, s.denied))
}

/// `--probe`: one markdown line on how big `file` is to the walk and to `GetCompressedFileSizeW`.
#[cfg(windows)]
fn probe(file: &Path) -> String {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};
    let w: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut high = 0u32;
    // SAFETY: `w` is NUL-terminated and outlives the call; `high` is a live local.
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(w.as_ptr()), Some(&raw mut high)) };
    let failed = low == INVALID_FILE_SIZE && std::io::Error::last_os_error().raw_os_error() != Some(0);
    let compressed = if failed { "failed".to_string() } else { (u64::from(high) << 32 | u64::from(low)).to_string() };
    // The walk's view: list the parent folder and pick the file out.
    let (parent, name) = match (file.parent(), file.file_name()) {
        (Some(p), Some(n)) => (p, n.to_string_lossy().to_lowercase()),
        _ => return format!("`{}`: not a file path", file.display()),
    };
    let mut found = None;
    let _ = walk::read(
        parent,
        1,
        &mut |e| {
            if e.parent == 0 && e.id != 0 && e.name.to_lowercase() == name {
                found = Some(e);
            }
        },
        &mut |_| {},
    );
    match found {
        Some(e) => format!(
            "`{}`: length {} B · walk allocated {} B · attributes 0x{:x} · GetCompressedFileSizeW {compressed} B",
            file.display(),
            e.len,
            e.alloc,
            e.attrs
        ),
        None => format!("`{}`: not found by the walk · GetCompressedFileSizeW {compressed} B", file.display()),
    }
}

/// Entry count, total allocated, stats: through the helper process vs in-process.
#[cfg(windows)]
fn read_via_helper(letter: char) -> devjanitor_core::Result<(u64, u64, mft::Stats, u128)> {
    let t = Instant::now();
    let exe = std::env::current_exe().map_err(|e| devjanitor_core::Error::io("current exe", e))?;
    let mut client = helper::HelperClient::start_unelevated_with(&exe)?;
    let (mut n, mut alloc) = (0u64, 0u64);
    let stats = client.scan(
        letter,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |e| {
            n += 1;
            alloc += e.alloc;
        },
        &mut |_| {},
    )?;
    Ok((n, alloc, stats, t.elapsed().as_millis()))
}

#[cfg(windows)]
fn dump_image(letter: char, out: &Path) -> devjanitor_core::Result<u64> {
    let mut vol = mft::volume::open(letter)?;
    let len = vol.len() / mft::image::BLOCK as u64 * mft::image::BLOCK as u64;
    let f = std::fs::File::create(out).map_err(|e| devjanitor_core::Error::io(out, e))?;
    let mut w = std::io::BufWriter::new(f);
    mft::image::encode_trimmed(&mut vol, len, &mut w)?;
    std::io::Write::flush(&mut w).map_err(|e| devjanitor_core::Error::io(out, e))?;
    Ok(len)
}

#[cfg(windows)]
fn volume_used(letter: char) -> Option<u64> {
    let id = format!("{letter}:");
    devjanitor_core::drives::list(devjanitor_core::Mode::Real).into_iter().find(|d| d.id == id).map(|d| d.used_bytes)
}

#[cfg(not(windows))]
fn run(_: &Args) -> devjanitor_core::Result<i32> {
    Err(devjanitor_core::Error::Ntfs("scancheck reads live volumes: Windows only".into()))
}

#[cfg(windows)]
fn run(a: &Args) -> devjanitor_core::Result<i32> {
    let letter = a.letter;
    let mut md = String::new();
    let mut failures: Vec<String> = Vec::new();
    let _ = writeln!(md, "### scancheck {letter}:\n");

    if let Some(out) = &a.dump {
        let len = dump_image(letter, out)?;
        let size = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        let _ = writeln!(md, "Image: `{}` ({} volume → {} file)\n", out.display(), bytes(len), bytes(size));
    }

    for f in &a.probe {
        let _ = writeln!(md, "Probe: {}\n", probe(f));
    }

    let mft_read = read_mft(letter)?;
    let helper_check = if a.via_helper { Some(read_via_helper(letter)?) } else { None };
    let (walk_read, denied_count) = read_walk(letter)?;
    let used = volume_used(letter);
    let bitmap = mft_read.used_bytes;

    // Rollups before the entries move into the trees.
    let (mft_roll, walk_roll) = if a.compare {
        (Some(rollup(&mft_read.entries, mft::ROOT, &METAFILES)), Some(rollup(&walk_read.entries, 0, &[])))
    } else {
        (None, None)
    };
    let file_diffs = if a.compare { worst_files(&mft_read.entries, &walk_read.entries, 15) } else { Vec::new() };
    let mft_n = mft_read.entries.len();
    let walk_n = walk_read.entries.len();
    let mft_alloc_sum: u64 = mft_read.entries.iter().map(|e| e.alloc).sum();
    let mft_tree = Tree::build(Source::Mft, mft::ROOT, mft_read.entries, used);
    let walk_tree = Tree::build(Source::Walk, 0, walk_read.entries, used);
    let (mr, wr) = (mft_tree.node(0), walk_tree.node(0));

    let _ = writeln!(md, "| | MFT | walk |\n|---|---|---|");
    let _ = writeln!(md, "| entries | {mft_n} | {walk_n} |");
    let _ = writeln!(md, "| tree nodes | {} | {} |", mft_tree.len(), walk_tree.len());
    let _ = writeln!(md, "| files / folders | {} / {} | {} / {} |", mr.files, mr.dirs, wr.files, wr.dirs);
    let _ = writeln!(md, "| allocated | {} | {} |", bytes(mr.alloc), bytes(wr.alloc));
    let _ = writeln!(md, "| time | {} ms | {} ms |", mft_read.ms, walk_read.ms);
    let _ = writeln!(md, "| reader | {} | {} |\n", mft_read.detail, walk_read.detail);

    if let Some((n, alloc, stats, ms)) = helper_check {
        let same = n == mft_n as u64 && alloc == mft_alloc_sum && stats.used_bytes == bitmap;
        let _ = writeln!(
            md,
            "Helper process: {n} entries, {} allocated, {} records in {ms} ms: {}\n",
            bytes(alloc),
            stats.records,
            if same { "same as in-process" } else { "**differs from in-process**" }
        );
        if !same && a.exact {
            failures.push(format!(
                "helper read {n} entries / {alloc} B / in use {:?}, in-process {mft_n} / {mft_alloc_sum} B / {bitmap:?}",
                stats.used_bytes
            ));
        }
    }

    if let (Some(m), Some(w)) = (&mft_roll, &walk_roll) {
        // The MFT tree's root vs the clusters in use; the volume's reported used bytes for information.
        match bitmap {
            Some(in_use) => {
                let diff = mr.alloc as i128 - in_use as i128;
                let share = diff.unsigned_abs() as f64 / in_use.max(1) as f64;
                let _ = writeln!(
                    md,
                    "$Bitmap in use {} · MFT root allocated {} · difference {}{} ({:.4}%)",
                    bytes(in_use),
                    bytes(mr.alloc),
                    if diff < 0 { "−" } else { "+" },
                    bytes(diff.unsigned_abs() as u64),
                    share * 100.0
                );
                let bad = if a.exact { diff != 0 } else { share > MAX_BITMAP_DIFF };
                if bad {
                    failures.push(format!("MFT root allocated vs $Bitmap in use differs by {diff} B"));
                }
            }
            None => failures.push("the MFT read gave no $Bitmap figure".into()),
        }
        match (used, bitmap) {
            (Some(used), Some(in_use)) => {
                let _ = writeln!(
                    md,
                    "Volume used (Windows) {} · reserved by the file system {}\n",
                    bytes(used),
                    bytes(used.saturating_sub(in_use))
                );
            }
            (used, _) => {
                let _ = writeln!(md, "Volume used (Windows) {}\n", used.map_or("unknown".into(), bytes));
            }
        }

        let denied = denied_dirs(letter, w);
        let c = compare(m, w, &denied, &a.allow);
        let pct = |x: u64, of: u64| if of == 0 { 100.0 } else { x as f64 * 100.0 / of as f64 };
        let _ = writeln!(
            md,
            "Folders compared: **{}**, equal {} ({:.3}%), only in MFT {}, only in walk {}, skipped (not listed below: {} folders) {}; orphans MFT {} / walk {}",
            c.compared,
            c.equal,
            pct(c.equal, c.compared),
            c.only_mft,
            c.only_walk,
            denied.len(),
            c.skipped,
            m.orphans,
            w.orphans
        );
        let _ = writeln!(
            md,
            "Bytes in compared folders {} ({:.1}% of the MFT root), differing {} ({:.4}%); walk reported {denied_count} folders it could not list\n",
            bytes(c.base),
            pct(c.base, mr.alloc),
            bytes(c.diff),
            pct(c.diff, c.base)
        );
        if !c.allowed.is_empty() {
            let _ = writeln!(md, "Allowed differences:\n\n| folder | Δ files | Δ allocated |\n|---|---|---|");
            for d in &c.allowed {
                let _ = writeln!(md, "| `{}` | {} | {} |", d.path, d.files, d.alloc);
            }
            md.push('\n');
        }
        if !c.diffs.is_empty() {
            let mut worst = c.diffs.clone();
            worst.sort_by_key(|d| std::cmp::Reverse((d.alloc.unsigned_abs(), d.files.unsigned_abs())));
            let _ =
                writeln!(md, "Worst {} of {} differing folders (MFT − walk):\n", a.worst.min(worst.len()), worst.len());
            let _ = writeln!(md, "| folder | Δ files | Δ allocated | note |\n|---|---|---|---|");
            for d in worst.iter().take(a.worst) {
                let _ = writeln!(md, "| `{}` | {} | {} | {} |", d.path, d.files, d.alloc, d.note);
            }
            md.push('\n');
        }
        if !file_diffs.is_empty() {
            let _ = writeln!(md, "Worst files (same file id, MFT − walk allocated):\n");
            let _ = writeln!(md, "| file | length | MFT | walk | attrs MFT / walk |\n|---|---|---|---|---|");
            for f in &file_diffs {
                let _ = writeln!(md, "| `{}` | {} | {} | {} | {:#x} / {:#x} |", f.0, f.1, f.2, f.3, f.4, f.5);
            }
            md.push('\n');
        }
        if a.exact {
            if !c.diffs.is_empty() {
                failures.push(format!("{} folders differ (expected exact)", c.diffs.len()));
            }
        } else {
            if pct(c.equal, c.compared) < MIN_EQUAL_DIRS * 100.0 {
                failures.push(format!(
                    "only {:.3}% of folders equal (need {}%)",
                    pct(c.equal, c.compared),
                    MIN_EQUAL_DIRS * 100.0
                ));
            }
            if pct(c.diff, c.base) > MAX_BYTES_DIFF * 100.0 {
                failures.push(format!("{:.4}% of bytes differ (max {}%)", pct(c.diff, c.base), MAX_BYTES_DIFF * 100.0));
            }
        }
        if c.compared == 0 {
            failures.push("nothing compared".into());
        }
    }

    let mode = if a.exact { "exact" } else { "tolerant" };
    if failures.is_empty() {
        let _ = writeln!(md, "Result ({mode}): **pass**\n");
    } else {
        let _ = writeln!(md, "Result ({mode}): **FAIL**\n");
        for f in &failures {
            let _ = writeln!(md, "- {f}");
        }
        md.push('\n');
    }
    print!("{md}");
    if let Some(p) = &a.summary {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .map_err(|e| devjanitor_core::Error::io(p, e))?;
        f.write_all(md.as_bytes()).map_err(|e| devjanitor_core::Error::io(p, e))?;
    }
    Ok(if failures.is_empty() { 0 } else { 1 })
}

// ---- comparison (platform-neutral) ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Roll {
    files: u64,
    alloc: u64,
}

struct Dir {
    /// Original case, relative, `\`-separated (for opening it again).
    path: String,
    roll: Roll,
    children: u32,
    reparse: bool,
}

struct Rolled {
    /// Lower-case relative path → folder.
    dirs: HashMap<String, Dir>,
    /// Entries whose parent never showed up.
    orphans: u64,
}

const NONE: u32 = u32::MAX;

/// Per-folder totals from a reader's raw entries (see the module doc for the rules).
fn rollup(entries: &[Entry], root: u64, hidden_in_root: &[&str]) -> Rolled {
    let mut out = Rolled { dirs: HashMap::new(), orphans: 0 };
    let idx: HashMap<u64, u32> = entries.iter().enumerate().map(|(i, e)| (e.id, i as u32)).collect();
    let Some(&root_i) = idx.get(&root) else {
        out.orphans = entries.len() as u64;
        return out;
    };
    // children as linked lists
    let n = entries.len();
    let (mut first, mut next) = (vec![NONE; n], vec![NONE; n]);
    for (i, e) in entries.iter().enumerate() {
        if i as u32 == root_i {
            continue;
        }
        match idx.get(&e.parent) {
            Some(&p) if entries[p as usize].is_dir => {
                next[i] = first[p as usize];
                first[p as usize] = i as u32;
            }
            _ => out.orphans += 1,
        }
    }
    // breadth first from the root; folder paths only
    let mut order = vec![root_i];
    let mut path = vec![String::new(); n];
    let mut k = 0;
    while k < order.len() {
        let p = order[k] as usize;
        k += 1;
        let mut c = first[p];
        while c != NONE {
            let e = &entries[c as usize];
            let hidden = p == root_i as usize && hidden_in_root.contains(&e.name.to_lowercase().as_str());
            if !hidden {
                order.push(c);
                if e.is_dir {
                    path[c as usize] =
                        if path[p].is_empty() { e.name.clone() } else { format!("{}\\{}", path[p], e.name) };
                }
            }
            c = next[c as usize];
        }
    }
    // hard links: bytes once per key, at the name with the smallest lower-case path; the group's
    // largest `alloc` (a reader may leave further names at 0)
    let mut names: HashMap<u64, u32> = HashMap::new();
    for &i in &order {
        let e = &entries[i as usize];
        if let (false, Some(k)) = (e.is_dir, e.file_key) {
            *names.entry(k).or_default() += 1;
        }
    }
    let mut groups: HashMap<u64, (String, u32, u64)> = HashMap::new(); // key → (path, index, max alloc)
    for &i in &order {
        let e = &entries[i as usize];
        let Some(k) = e.file_key.filter(|k| !e.is_dir && names[k] > 1) else { continue };
        let pi = idx[&e.parent] as usize;
        let full = format!("{}\\{}", path[pi], e.name).to_lowercase();
        let g = groups.entry(k).or_insert_with(|| (full.clone(), i, 0));
        g.2 = g.2.max(e.alloc);
        if full < g.0 {
            (g.0, g.1) = (full, i);
        }
    }
    let charged: HashMap<u32, u64> = groups.into_values().map(|(_, i, alloc)| (i, alloc)).collect();
    // bottom up
    let mut roll = vec![Roll::default(); n];
    let mut kids = vec![0u32; n];
    for &i in order.iter().rev() {
        let i = i as usize;
        if i == root_i as usize {
            continue;
        }
        let e = &entries[i];
        let p = idx[&e.parent] as usize;
        kids[p] += 1;
        let add = if e.is_dir {
            roll[i]
        } else {
            let alloc = match e.file_key {
                Some(k) if names[&k] > 1 => charged.get(&(i as u32)).copied().unwrap_or(0),
                _ => e.alloc,
            };
            Roll { files: 1, alloc }
        };
        roll[p].files += add.files;
        roll[p].alloc += add.alloc;
    }
    for &i in &order {
        let i = i as usize;
        let e = &entries[i];
        if e.is_dir || i == root_i as usize {
            let p = std::mem::take(&mut path[i]);
            out.dirs.insert(
                p.to_lowercase(),
                Dir { path: p, roll: roll[i], children: kids[i], reparse: e.attrs & attr::REPARSE != 0 },
            );
        }
    }
    out
}

/// Walk folders that came back empty because they could not be listed (lower-case paths).
/// Links to another name (symlinks, junctions, mount points: std's `is_symlink` on Windows is the
/// tag's name-surrogate bit) are empty by design (never entered) and not counted; other reparse
/// folders are walked into like any folder.
fn denied_dirs(letter: char, walk: &Rolled) -> HashSet<String> {
    let root = PathBuf::from(format!("{letter}:\\"));
    let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    walk.dirs
        .iter()
        .filter(|(_, d)| {
            let p = root.join(&d.path);
            d.children == 0 && !(d.reparse && is_link(&p)) && std::fs::read_dir(&p).is_err()
        })
        .map(|(k, _)| k.clone())
        .collect()
}

#[derive(Clone)]
struct Diff {
    path: String,
    files: i128,
    alloc: i128,
    note: &'static str,
}

struct Comparison {
    compared: u64,
    equal: u64,
    only_mft: u64,
    only_walk: u64,
    skipped: u64,
    diffs: Vec<Diff>,
    allowed: Vec<Diff>,
    /// Bytes (MFT) in the top-most compared folders, and |difference| summed over them.
    base: u64,
    diff: u64,
}

fn parent_of(p: &str) -> Option<&str> {
    if p.is_empty() {
        None
    } else {
        Some(p.rfind('\\').map_or("", |i| &p[..i]))
    }
}

fn compare(mft: &Rolled, walk: &Rolled, denied: &HashSet<String>, allow: &[String]) -> Comparison {
    // A folder is out when it or anything below it was not listed, or it lies below such a folder.
    let mut tainted: HashSet<&str> = HashSet::new();
    for d in denied {
        let mut p = Some(d.as_str());
        while let Some(q) = p {
            tainted.insert(q);
            p = parent_of(q);
        }
    }
    let under_denied = |p: &str| {
        let mut q = parent_of(p);
        while let Some(x) = q {
            if denied.contains(x) {
                return true;
            }
            q = parent_of(x);
        }
        false
    };
    let out_of_scope = |p: &str| tainted.contains(p) || under_denied(p);
    let delta =
        |m: &Dir, w: &Dir| (m.roll.files as i128 - w.roll.files as i128, m.roll.alloc as i128 - w.roll.alloc as i128);

    let mut c = Comparison {
        compared: 0,
        equal: 0,
        only_mft: 0,
        only_walk: 0,
        skipped: 0,
        diffs: Vec::new(),
        allowed: Vec::new(),
        base: 0,
        diff: 0,
    };
    let allowed: Vec<(&str, (i128, i128))> =
        allow.iter().filter_map(|a| Some((a.as_str(), delta(mft.dirs.get(a)?, walk.dirs.get(a)?)))).collect();
    for (a, (f, b)) in &allowed {
        c.allowed.push(Diff { path: a.to_string(), files: *f, alloc: *b, note: "allowed" });
    }
    let in_both_and_scope = |p: &str| mft.dirs.contains_key(p) && walk.dirs.contains_key(p) && !out_of_scope(p);

    for (k, m) in &mft.dirs {
        if out_of_scope(k) {
            c.skipped += 1;
            continue;
        }
        c.compared += 1;
        let Some(w) = walk.dirs.get(k) else {
            c.only_mft += 1;
            c.diffs.push(Diff {
                path: m.path.clone(),
                files: m.roll.files as i128,
                alloc: m.roll.alloc as i128,
                note: "only in MFT",
            });
            continue;
        };
        let (mut df, mut da) = delta(m, w);
        for (a, (f, b)) in &allowed {
            if k.is_empty() || *a == k || a.starts_with(&format!("{k}\\")) {
                df -= f;
                da -= b;
            }
        }
        if parent_of(k).is_none_or(|p| !in_both_and_scope(p)) {
            c.base += m.roll.alloc;
            c.diff += da.unsigned_abs() as u64;
        }
        if (df, da) == (0, 0) {
            c.equal += 1;
        } else {
            c.diffs.push(Diff { path: m.path.clone(), files: df, alloc: da, note: "" });
        }
    }
    for (k, w) in &walk.dirs {
        if mft.dirs.contains_key(k) {
            continue;
        }
        if out_of_scope(k) {
            c.skipped += 1;
            continue;
        }
        c.compared += 1;
        c.only_walk += 1;
        c.diffs.push(Diff {
            path: w.path.clone(),
            files: -(w.roll.files as i128),
            alloc: -(w.roll.alloc as i128),
            note: "only in walk",
        });
    }
    c
}

/// Files the two reads disagree on most (by file id = MFT record number): name, length, MFT alloc, walk
/// alloc, MFT attrs, walk attrs. Diagnostics only.
fn worst_files(mft: &[Entry], walk: &[Entry], n: usize) -> Vec<(String, u64, u64, u64, u32, u32)> {
    let w: HashMap<u64, &Entry> = walk.iter().filter(|e| !e.is_dir).filter_map(|e| Some((e.file_key?, e))).collect();
    let mut v: Vec<_> = mft
        .iter()
        .filter(|e| !e.is_dir && e.id < mft::LINK_ID_BASE)
        .filter_map(|m| {
            let x = w.get(&m.id)?;
            (m.alloc != x.alloc).then(|| (m.name.clone(), m.len, m.alloc, x.alloc, m.attrs, x.attrs))
        })
        .collect();
    v.sort_by_key(|f| std::cmp::Reverse(f.2.abs_diff(f.3)));
    v.truncate(n);
    v
}

fn bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} B")
    } else {
        format!("{v:.2} {} ({b})", UNITS[u])
    }
}

// `cargo test -p devjanitor-core --example scancheck`
#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64, parent: u64, name: &str, dir: bool, alloc: u64, key: Option<u64>) -> Entry {
        Entry { id, parent, name: name.into(), is_dir: dir, len: alloc, alloc, modified: 0, attrs: 0, file_key: key }
    }

    /// One volume as an MFT reader (root 5, metafiles) and a walk would see it, link names met in
    /// another order.
    fn sides() -> (Vec<Entry>, Vec<Entry>) {
        let mft = vec![
            e(5, 5, "", true, 4096, None),
            e(0, 5, "$MFT", false, 1 << 20, Some(0)),
            e(11, 5, "$Extend", true, 0, None),
            e(25, 11, "$UsnJrnl", false, 1 << 20, Some(25)),
            e(40, 5, "A", true, 8192, None),
            e(41, 5, "b", true, 0, None),
            e(42, 40, "x.bin", false, 4096, Some(42)),
            // one file with names in A and b; the MFT gives its bytes on every name
            e(43, 41, "same.bin", false, 65536, Some(43)),
            e((1 << 48) | 1, 40, "same.bin", false, 65536, Some(43)),
            e(44, 41, "deep", true, 0, None),
            e(45, 44, "y", false, 100, Some(45)),
        ];
        let walk = vec![
            e(0, 0, "", true, 0, None),
            e(1, 0, "a", true, 0, None),
            e(2, 0, "B", true, 0, None),
            e(3, 1, "x.bin", false, 4096, Some(900)),
            // the walk met the b\ name first and left the other at 0
            e(4, 2, "same.bin", false, 65536, Some(943)),
            e(5, 1, "same.bin", false, 0, Some(943)),
            e(6, 2, "deep", true, 0, None),
            e(7, 6, "y", false, 100, Some(945)),
        ];
        (mft, walk)
    }

    #[test]
    fn equal_volumes_compare_equal() {
        let (m, w) = sides();
        let (m, w) = (rollup(&m, 5, &METAFILES), rollup(&w, 0, &[]));
        assert_eq!(m.dirs[""].roll, Roll { files: 4, alloc: 4096 + 65536 + 100 }, "metafiles left out");
        // the linked file's bytes at the smallest path (`a\same.bin`)
        assert_eq!(m.dirs["a"].roll, Roll { files: 2, alloc: 4096 + 65536 });
        assert!(m.dirs["a"].roll == w.dirs["a"].roll);
        assert_eq!(w.dirs["b"].roll, Roll { files: 2, alloc: 100 });
        let c = compare(&m, &w, &HashSet::new(), &[]);
        assert_eq!((c.compared, c.equal, c.skipped, c.diffs.len()), (4, 4, 0, 0));
        assert_eq!((c.base, c.diff), (4096 + 65536 + 100, 0));
    }

    #[test]
    fn denied_folders_are_skipped_and_differences_found() {
        let (m, mut w) = sides();
        w.retain(|x| x.id != 7); // `b\deep` could not be listed
        w[3].alloc += 4096; // x.bin grew between the reads
        let (m, w) = (rollup(&m, 5, &METAFILES), rollup(&w, 0, &[]));
        let denied: HashSet<String> = ["b\\deep".to_string()].into();
        let c = compare(&m, &w, &denied, &[]);
        // root, b, b\deep out; a compared and different
        assert_eq!((c.compared, c.equal, c.skipped), (1, 0, 3));
        assert_eq!((c.diffs[0].path.as_str(), c.diffs[0].alloc), ("A", -4096));
        assert_eq!((c.base, c.diff), (4096 + 65536, 4096));
        // the same difference, allowed
        let c = compare(&m, &w, &denied, &["a".into()]);
        assert_eq!((c.compared, c.equal, c.allowed.len()), (1, 1, 1));
        // without the denial, b\deep's file is missing from the walk
        let c = compare(&m, &w, &HashSet::new(), &["a".into()]);
        assert!(c.diffs.iter().any(|d| d.path == "b\\deep" && d.files == 1));
        assert!(c.diffs.iter().any(|d| d.path.is_empty() && (d.files, d.alloc) == (1, 100)), "root, net of allowed");
    }

    #[test]
    fn arguments() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let a = parse(&s(&["x:", "--compare", "--allow-diff", "streams/", "--summary", "s.md"])).unwrap();
        assert_eq!((a.letter, a.compare, a.exact, a.allow[0].as_str()), ('X', true, false, "streams"));
        assert!(parse(&s(&["--compare"])).is_err());
        assert!(parse(&s(&["C:", "--summary"])).is_err());
        assert!(parse(&s(&["C:", "D:"])).is_err());
    }
}
