//! Moving one folder to another drive, on paths already checked (`super::run`):
//!
//! ```text
//! try     src → <src>.dj-old and back   fails while a program holds a file in it
//! copy    src → <dst>.dj-part            files, attributes, times, permissions, links as links
//! check   src → <src>.dj-old             the same once more, for good: nothing happened yet.
//!         nobody can open anything by its old path now; still held (a mapped file)? back it goes
//!         what changed since the copy is copied again, then every file is read back and compared, all of
//!         it: times don't tell (mapped writes, hard links)                  STOP works up to here
//! swap    <dst>.dj-part → <dst>          (a link at dst, when coming back, goes first), flushed to the disk
//!         commit: a junction at src, or Windows' own folder location
//! delete  <src>.dj-old → .dj-del → gone
//! ```
//! Any failure before `delete` puts everything back: src is there as it was, dst is not. A run cut short (the
//! app or Windows went away) is picked up by the next one ([`resume`]).

use super::sys;
use std::collections::HashMap;
use std::fs::Metadata;
use std::io::{Error as IoError, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Beside the source while the new copy takes its place.
pub const OLD: &str = ".dj-old";
/// The old folder once the move is complete: only ever waiting to be deleted.
pub const DEL: &str = ".dj-del";
/// The copy until it is checked.
pub const PART: &str = ".dj-part";
/// Kept free on the target drive.
const SPARE: u64 = 1 << 30;
const TICK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Copy,
    Check,
    Swap,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub files: u64,
    pub bytes: u64,
    /// The old copy, when it couldn't be deleted (all of it is in the new place).
    pub left: Option<String>,
}

/// `Stopped`: STOP, nothing changed. `Failed`: why, in words for the card; nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    Stopped,
    Failed(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Failed(s)
    }
}

type Res<T> = Result<T, Fail>;

/// What makes programs find the folder in its new place; `undo` reverts it.
pub struct Commit<'a> {
    pub make: &'a dyn Fn() -> Result<(), String>,
    pub undo: &'a dyn Fn(),
}

pub struct Job<'a> {
    /// Canonical paths (their parents exist and are not links).
    pub src: &'a Path,
    pub dst: &'a Path,
    /// dst is a link to src: it goes when the folder comes back.
    pub replace_link: bool,
    pub commit: Commit<'a>,
    /// Free on dst's drive now; None = unknown.
    pub free: &'a dyn Fn() -> Option<u64>,
    /// Owners are kept too (elevated only).
    pub owners: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Dir,
    File,
    Link,
}

#[derive(Clone, Debug)]
struct Item {
    rel: PathBuf,
    what: What,
    len: u64,
    modified: Option<SystemTime>,
}

pub fn suffixed(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Something is at `p` (a link counts, whatever it points to).
pub fn there(p: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == ErrorKind::NotFound)
}

pub fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

fn shown(p: &Path) -> String {
    crate::actions::shell_path(p)
}

fn words(p: &Path, e: &IoError) -> String {
    match e.raw_os_error() {
        Some(32 | 33) if cfg!(windows) => format!("{} 正被别的程序用着", shown(p)),
        Some(5) if cfg!(windows) => format!("没有权限动 {}", shown(p)),
        Some(112 | 39) if cfg!(windows) => "目标盘满了".into(),
        _ => format!("{}：{e}", shown(p)),
    }
}

/// Everything in `root`, folders before what is in them; links are listed, not entered.
fn list(root: &Path) -> Result<Vec<Item>, String> {
    let mut out = Vec::new();
    let mut dirs = vec![PathBuf::new()];
    while let Some(dir) = dirs.pop() {
        let here = root.join(&dir);
        for e in std::fs::read_dir(&here).map_err(|e| words(&here, &e))? {
            let e = e.map_err(|e| words(&here, &e))?;
            let rel = dir.join(e.file_name());
            let md = e.metadata().map_err(|x| words(&e.path(), &x))?;
            if !md.file_type().is_symlink() && sys::not_plain(&md) {
                return Err(format!("{} 是云端文件或特殊的链接，搬不了", shown(&e.path())));
            }
            let what = if md.file_type().is_symlink() {
                What::Link
            } else if md.is_dir() {
                dirs.push(rel.clone());
                What::Dir
            } else {
                What::File
            };
            let len = if what == What::File { md.len() } else { 0 };
            out.push(Item { rel, what, len, modified: md.modified().ok() });
        }
    }
    Ok(out)
}

struct Meter<'a> {
    on: &'a mut dyn FnMut(Progress),
    phase: Phase,
    done: u64,
    total: u64,
    last: Instant,
}

impl Meter<'_> {
    fn start(&mut self, phase: Phase, total: u64) {
        (self.phase, self.done, self.total) = (phase, 0, total);
        self.say();
    }

    fn say(&mut self) {
        self.last = Instant::now();
        (self.on)(Progress { phase: self.phase, done: self.done.min(self.total), total: self.total });
    }

    fn add(&mut self, n: u64) {
        self.done += n;
        self.tick();
    }

    fn tick(&mut self) {
        if self.last.elapsed() >= TICK {
            self.say();
        }
    }
}

fn halted(stop: &AtomicBool) -> Res<()> {
    if stop.load(Ordering::SeqCst) {
        return Err(Fail::Stopped);
    }
    Ok(())
}

fn copy_item(job: &Job, part: &Path, from: &Path, i: &Item, stop: &AtomicBool, m: &mut Meter) -> Res<()> {
    let (a, b) = (from.join(&i.rel), part.join(&i.rel));
    match i.what {
        What::Dir => std::fs::create_dir(&b).map_err(|e| words(&b, &e))?,
        What::Link => match retarget(job, &a) {
            Some(t) => sys::make_link(&b, &t),
            None => sys::copy_link(&a, &b),
        }
        .map_err(|e| format!("链接 {}", words(&a, &e)))?,
        What::File => {
            let before = m.done;
            let r = sys::copy_file(&a, &b, &mut |n| {
                m.done = before + n;
                m.tick();
                !stop.load(Ordering::SeqCst)
            });
            if let Err(e) = r {
                halted(stop)?;
                return Err(words(&a, &e).into());
            }
            m.done = before + i.len;
            m.tick();
        }
    }
    if i.what != What::Link {
        // a file may be gone again by now: `catch_up` settles that
        sys::copy_security(&a, &b, false, job.owners).map_err(|e| format!("权限没抄过去：{}", words(&b, &e)))?;
    }
    Ok(())
}

/// Same bytes in both files.
fn same_file(a: &Path, b: &Path, stop: &AtomicBool, m: &mut Meter) -> Res<()> {
    let differs = || Fail::Failed(format!("核对没通过：{} 复制出来的不一样", shown(a)));
    let mut fa = std::fs::File::open(a).map_err(|e| words(a, &e))?;
    let mut fb = std::fs::File::open(b).map_err(|e| words(b, &e))?;
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        halted(stop)?;
        let n = fill(&mut fa, &mut x).map_err(|e| words(a, &e))?;
        let k = fill(&mut fb, &mut y).map_err(|e| words(b, &e))?;
        if n != k || x[..n] != y[..n] {
            return Err(differs());
        }
        if n == 0 {
            return Ok(());
        }
        m.add(n as u64);
    }
}

fn fill(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < buf.len() {
        match f.read(&mut buf[at..]) {
            Ok(0) => break,
            Ok(n) => at += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(at)
}

/// A junction to somewhere in the folder itself (pnpm's `node_modules`): where it leads once the folder is at dst.
fn retarget(job: &Job, link: &Path) -> Option<PathBuf> {
    if !sys::is_junction(link) {
        return None;
    }
    let target = shown(&std::fs::read_link(link).ok()?);
    let src = shown(job.src);
    let rest = target.get(src.len()..).filter(|_| crate::env::sys::within(&target, &src))?;
    let mut to = job.dst.to_path_buf();
    to.extend(rest.split(['\\', '/']).filter(|s| !s.is_empty()));
    Some(to)
}

/// `b` holds what `a` does (`items`: a's). `mend`: what differs is copied once more, then has to match.
fn same_tree(job: &Job, a: &Path, b: &Path, items: &[Item], mend: bool, stop: &AtomicBool, m: &mut Meter) -> Res<()> {
    for i in items {
        let (p, q) = (a.join(&i.rel), b.join(&i.rel));
        let before = m.done;
        match i.what {
            What::File => match same_file(&p, &q, stop, m) {
                Err(Fail::Failed(_)) if mend => {
                    if there(&q) && !wipe(&q) {
                        return Err(format!("{} 换不掉", shown(&q)).into());
                    }
                    m.done = before;
                    copy_item(job, b, a, i, stop, m)?;
                    m.done = before;
                    same_file(&p, &q, stop, m)?;
                }
                r => r?,
            },
            What::Dir if q.is_dir() && !is_link(&q) => {}
            What::Link if is_link(&q) && same_link(job, &p, &q) => {}
            _ => return Err(format!("核对没通过：{} 对不上", shown(&p)).into()),
        }
    }
    Ok(())
}

fn same_link(job: &Job, a: &Path, b: &Path) -> bool {
    match retarget(job, a) {
        Some(t) => sys::points_to(b, &t),
        None => std::fs::read_link(a).is_ok_and(|t| std::fs::read_link(b).is_ok_and(|u| t == u)),
    }
}

/// Streams, times and attributes of the folders, deepest first (creating things in them touched them).
fn finish_dirs(from: &Path, to: &Path, items: &[Item]) -> Result<(), String> {
    let one = |a: &Path, b: &Path| {
        sys::copy_dir_streams(a, b).and_then(|()| sys::copy_dir_look(a, b)).map_err(|e| words(a, &e))
    };
    for i in items.iter().rev().filter(|i| i.what == What::Dir) {
        one(&from.join(&i.rel), &to.join(&i.rel))?;
    }
    one(from, to)
}

/// Deletes `p` and everything in it, links not followed. Best effort: what is left is the caller's to report.
fn wipe(p: &Path) -> bool {
    for _ in 0..5 {
        if !there(p) {
            return true;
        }
        let _ = crate::clean::run::delete_pinned(p);
        if !there(p) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// A rename that waits out a virus scanner or the indexer.
fn rename(a: &Path, b: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(a, b) {
            Ok(()) => return Ok(()),
            Err(e) if tries >= 10 || e.kind() == ErrorKind::NotFound => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
}

/// Who has a file of it open; `most`: look at this many, the newest (the ones a program is likely to hold).
/// About 2 s for every 3000.
fn held(root: &Path, items: &[Item], most: usize, stop: &AtomicBool) -> Res<()> {
    let mut files: Vec<&Item> = items.iter().filter(|i| i.what == What::File).collect();
    files.sort_by_key(|i| std::cmp::Reverse(i.modified));
    files.truncate(most);
    for c in files.chunks(3000) {
        halted(stop)?;
        let who = sys::holders(&c.iter().map(|i| root.join(&i.rel)).collect::<Vec<_>>());
        if !who.is_empty() {
            return Err(format!("{} 正开着里面的文件：先退出它，再点 RETRY", who.join("、")).into());
        }
    }
    Ok(())
}

/// src → `old`. Windows refuses while any file or folder in it is open.
fn step_aside(job: &Job, old: &Path, items: &[Item], stop: &AtomicBool) -> Res<()> {
    let Err(e) = rename(job.src, old) else { return Ok(()) };
    held(job.src, items, usize::MAX, stop)?;
    Err(match e.raw_os_error() {
        Some(5 | 32) if cfg!(windows) => {
            "有程序正用着里面的文件或文件夹（也可能是停在里面的资源管理器、终端窗口），或者没有权限：关掉再点 RETRY"
                .into()
        }
        _ => words(job.src, &e),
    }
    .into())
}

fn step_back(job: &Job, old: &Path) -> Res<()> {
    drop_empty(job.src);
    rename(old, job.src).map_err(|x| Fail::Failed(format!("没搬成，原件在 {}（改回原来的名字没成：{x}）", shown(old))))
}

/// A real folder (a link there is none).
fn real(p: &Path) -> bool {
    there(p) && !is_link(p)
}

/// Some program (Explorer, for its own folders) made the old folder again: an empty one is in nobody's way.
pub fn drop_empty(p: &Path) {
    if real(p) {
        let _ = std::fs::remove_dir(p); // fails when anything is in it
    }
}

/// What an interrupted run left. `Some`: the move was all but done and is finished now. Nothing is deleted
/// unless the folder is whole somewhere else.
fn resume(job: &Job, stop: &AtomicBool, m: &mut Meter) -> Res<Option<Moved>> {
    let (old, part, del) = (suffixed(job.src, OLD), suffixed(job.dst, PART), suffixed(job.src, DEL));
    let gone = |p: &Path| {
        if wipe(p) {
            return Ok(());
        }
        Err(Fail::Failed(format!("上次没搬完留下的 {} 删不掉", shown(p))))
    };
    if there(&old) || there(&del) && real(job.dst) {
        drop_empty(job.src);
    }
    if there(&del) {
        if real(job.dst) && !real(job.src) {
            (job.commit.make)()?; // Windows may have lost it with the power
            gone(&del)?;
            return Ok(Some(total(&list(job.dst)?, None)));
        }
        if !real(job.src) && !there(&old) {
            return Err(format!("{} 不在了，剩下的一部分在 {}，看清楚再动", shown(job.dst), shown(&del)).into());
        }
        gone(&del)?;
    }
    if there(&part) {
        if !real(job.src) && !there(&old) {
            return Err(format!("原件不在了，没搬完的那份在 {}，看清楚再动", shown(&part)).into());
        }
        gone(&part)?;
    }
    if !there(&old) {
        return Ok(None);
    }
    if real(job.src) {
        return Err(format!("{} 又有了东西，原件在 {}：看清楚再动", shown(job.src), shown(&old)).into());
    }
    if !real(job.dst) {
        if is_link(job.src) {
            return Err(format!("{} 是个联接，原件在 {}，看清楚再动", shown(job.src), shown(&old)).into());
        }
        rename(&old, job.src).map_err(|e| words(&old, &e))?;
        return Ok(None);
    }
    let items = list(&old)?;
    m.start(Phase::Check, items.iter().map(|i| i.len).sum());
    same_tree(job, &old, job.dst, &items, false, stop, m).map_err(|e| match e {
        Fail::Failed(w) => Fail::Failed(format!("{w}。原件在 {}，新的在 {}，看清楚再动", shown(&old), shown(job.dst))),
        e => e,
    })?;
    flush(job.dst)?;
    (job.commit.make)()?;
    Ok(Some(total(&items, discard(&old, m, job.src))))
}

/// What was written to `dst`'s drive so far survives a power cut: files are copied past the cache, and NTFS
/// writes its log in order, so flushing one small file there brings the rest with it.
fn flush(dst: &Path) -> Result<(), String> {
    let p = suffixed(dst, ".dj-sync");
    let r = std::fs::File::create(&p).and_then(|mut f| f.write_all(b"x").and_then(|()| f.sync_all()));
    let _ = std::fs::remove_file(&p);
    r.map_err(|e| words(&p, &e))
}

/// (files, bytes) in `root`; what can't move is an error.
pub fn measure(root: &Path) -> Result<(u64, u64), String> {
    let t = total(&list(root)?, None);
    Ok((t.files, t.bytes))
}

fn total(items: &[Item], left: Option<String>) -> Moved {
    let files = items.iter().filter(|i| i.what == What::File);
    Moved { files: files.clone().count() as u64, bytes: files.map(|i| i.len).sum(), left }
}

/// The move is complete: the old folder goes. Returns what is left of it.
fn discard(old: &Path, m: &mut Meter, src: &Path) -> Option<String> {
    m.start(Phase::Delete, 0);
    let del = suffixed(src, DEL);
    // half-deleted under the name of a whole one it could pass for the original
    if rename(old, &del).is_err() {
        return Some(shown(old));
    }
    (!wipe(&del)).then(|| shown(&del))
}

/// A run was cut short with the folder in between: only another run may touch it.
pub fn half_way(src: &Path, dst: &Path) -> bool {
    there(&suffixed(src, OLD)) || !real(src) && (there(&suffixed(src, DEL)) || there(&suffixed(dst, PART)))
}

pub fn relocate(job: &Job, stop: &AtomicBool, on: &mut dyn FnMut(Progress)) -> Res<Moved> {
    let mut m = Meter { on, phase: Phase::Copy, done: 0, total: 0, last: Instant::now() };
    if let Some(done) = resume(job, stop, &mut m)? {
        return Ok(done);
    }
    let md: Metadata = std::fs::symlink_metadata(job.src).map_err(|e| words(job.src, &e))?;
    if md.file_type().is_symlink() || !md.is_dir() || sys::not_plain(&md) {
        return Err(format!("{} 不是普通文件夹", shown(job.src)).into());
    }
    match (there(job.dst), job.replace_link) {
        (true, false) => return Err(format!("{} 已经有了", shown(job.dst)).into()),
        (true, true) if !is_link(job.dst) => {
            return Err(format!("{} 现在是个真的文件夹，不能盖掉", shown(job.dst)).into());
        }
        (true, true) if !sys::points_to(job.dst, job.src) => {
            return Err(format!("{} 的联接不指向 {}", shown(job.dst), shown(job.src)).into());
        }
        _ => {}
    }
    let items = list(job.src)?;
    let bytes: u64 = items.iter().map(|i| i.len).sum();
    // whole clusters, and the folders themselves
    let need: u64 = items.iter().map(|i| i.len.div_ceil(4096) * 4096 + 1024).sum();
    if (job.free)().is_some_and(|f| f < need + SPARE) {
        return Err(format!("目标盘放不下：要 {}，再留 1 GB", crate::agent::size(need)).into());
    }
    held(job.src, &items, 3000, stop)?;
    // a try now, not after copying it all
    let old = suffixed(job.src, OLD);
    step_aside(job, &old, &items, stop)?;
    step_back(job, &old)?;

    let part = suffixed(job.dst, PART);
    if let Err(e) = copy_all(job, &part, &items, bytes, stop, &mut m) {
        wipe(&part);
        return Err(e);
    }
    if let Err(e) = step_aside(job, &old, &items, stop) {
        wipe(&part);
        return Err(e);
    }
    let r = settle(job, &old, &part, &items, stop, &mut m).and_then(|now| take_over(job, &part, &mut m).map(|()| now));
    let now = match r {
        Ok(now) => now,
        Err(e) => {
            wipe(&part);
            step_back(job, &old)?;
            return Err(e);
        }
    };
    Ok(total(&now, discard(&old, &mut m, job.src)))
}

fn copy_all(job: &Job, part: &Path, items: &[Item], bytes: u64, stop: &AtomicBool, m: &mut Meter) -> Res<()> {
    m.start(Phase::Copy, bytes);
    std::fs::create_dir(part).map_err(|e| words(part, &e))?;
    // its own permissions from the start: the new place's would let others in
    sys::copy_security(job.src, part, true, job.owners).map_err(|e| format!("权限没抄过去：{}", words(part, &e)))?;
    for i in items {
        halted(stop)?;
        match copy_item(job, part, job.src, i, stop, m) {
            Err(Fail::Failed(_)) if !there(&job.src.join(&i.rel)) => {} // deleted meanwhile
            r => r?,
        }
    }
    halted(stop)
}

/// The old folder stepped aside: what changed since it was listed (`was`) goes over again, then all of it is
/// compared. Returns what is in it.
fn settle(job: &Job, old: &Path, part: &Path, was: &[Item], stop: &AtomicBool, m: &mut Meter) -> Res<Vec<Item>> {
    let now = list(old)?;
    m.start(Phase::Check, now.iter().map(|i| i.len).sum());
    // a file mapped into memory doesn't stop the rename, and its writes would still land in the old one
    held(old, &now, usize::MAX, stop)?;
    let before: HashMap<&Path, &Item> = was.iter().map(|i| (i.rel.as_path(), i)).collect();
    let is: HashMap<&Path, &Item> = now.iter().map(|i| (i.rel.as_path(), i)).collect();
    for i in was {
        let gone = is.get(i.rel.as_path()).is_none_or(|n| n.what != i.what);
        let b = part.join(&i.rel);
        if gone && there(&b) && !wipe(&b) {
            return Err(format!("{} 删不掉", shown(&b)).into());
        }
    }
    for n in &now {
        let b = part.join(&n.rel);
        let same = before
            .get(n.rel.as_path())
            .is_some_and(|w| w.what == n.what && (n.what == What::Dir || (w.len == n.len && w.modified == n.modified)));
        if same && there(&b) {
            continue;
        }
        if there(&b) && !wipe(&b) {
            return Err(format!("{} 换不掉", shown(&b)).into());
        }
        copy_item(job, part, old, n, stop, m)?;
    }
    m.start(Phase::Check, m.total);
    same_tree(job, old, part, &now, true, stop, m)?;
    let got = list(part)?;
    if got.len() != now.len() {
        return Err(format!("核对没通过：该有 {} 项，新的那份有 {} 项", now.len(), got.len()).into());
    }
    finish_dirs(old, part, &now)?;
    halted(stop)?;
    Ok(now)
}

/// The checked copy takes its place; on failure the caller puts the old one back.
fn take_over(job: &Job, part: &Path, m: &mut Meter) -> Res<()> {
    m.start(Phase::Swap, 0);
    let link = if job.replace_link && is_link(job.dst) {
        let t = std::fs::read_link(job.dst).map_err(|e| words(job.dst, &e))?;
        sys::remove_link(job.dst).map_err(|e| words(job.dst, &e))?;
        Some(t)
    } else {
        None
    };
    let relink = || {
        if let Some(t) = &link {
            let _ = sys::make_link(job.dst, t);
        }
    };
    if let Err(e) = rename(part, job.dst) {
        relink();
        return Err(words(job.dst, &e).into());
    }
    drop_empty(job.src);
    if let Err(e) = flush(job.dst).and_then(|()| (job.commit.make)()) {
        (job.commit.undo)();
        wipe(job.dst);
        relink();
        return Err(e.into());
    }
    Ok(())
}
