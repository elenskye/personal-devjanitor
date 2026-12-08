//! Directory-listing reader: other file systems, no admin, and the sandbox's fake drive.
//! Windows: `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)` per folder (a batch of entries per
//! call, with allocation size and file id, no per-file open). Elsewhere (dev / CI on Linux): `std::fs`.
//! Several threads take folders from a shared queue (listing is latency-bound: more threads than
//! cores, see [`default_threads`]). Folders that can't be opened are listed (empty) and counted.
//!
//! Reparse points keep `attr::REPARSE`. Folders that are links to another name (the tag's
//! name-surrogate bit: symlinks, junctions, mount points) are listed and not entered: their files
//! are elsewhere, as in the MFT. Every other reparse folder (cloud-files placeholders, …) holds its
//! own files on this volume and is entered, opened with `FILE_FLAG_OPEN_REPARSE_POINT` (no filter
//! driver runs, nothing is fetched).
//!
//! Resident data: NTFS keeps a small file's data inside its MFT record, so it occupies no cluster
//! of its own (the MFT reader says `alloc` 0). A directory listing still reports an AllocationSize
//! for it: the data size rounded up to 8. Real allocations are whole clusters, so on Windows an
//! AllocationSize that is not a multiple of the volume's cluster size is taken as resident → 0.
//!
//! Reparse-point files: a listing reports the unnamed stream only. A WOF-compressed file
//! (CompactOS, `compact /exe`; tag `IO_REPARSE_TAG_WOF`) has a sparse, empty unnamed stream and its
//! data in the named stream `WofCompressedData`. Files that list the reparse attribute (few outside
//! cloud placeholders) are opened with `FILE_FLAG_OPEN_REPARSE_POINT`, which shows NTFS's own
//! streams: allocation = the named streams' (`FileStreamInfo`) + the unnamed one's
//! (`FileCompressionInfo`: clusters actually allocated when sparse or compressed), as the MFT counts.
//! But wof.sys usually hides the reparse attribute, the sparse flag and the named stream from
//! listings and handles alike, and lists the allocation as 0 or as the full length. So every plain
//! file over 2 KiB is also asked `GetCompressedFileSizeW` (by path, through wof.sys): an answer
//! below the length is the compressed size, rounded up to clusters (`wof_alloc`);
//! `scancheck --probe` prints it next to the walk's figure. Dedup files
//! (`IO_REPARSE_TAG_DEDUP`) get the same raw view: their sparse stub, as the MFT; the shared chunks
//! are counted once, under `System Volume Information`.

use super::{attr, Entry, Progress};
use crate::error::{Error, Result};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub dirs: u64,
    pub files: u64,
    /// Folders that could not be listed (access denied, vanished).
    pub denied: u64,
    /// The first [`DENIED_KEPT`] of them, relative to the root.
    pub denied_paths: Vec<PathBuf>,
}

/// How many denied folders [`Stats::denied_paths`] keeps.
pub const DENIED_KEPT: usize = 20;

/// A folder waiting to be listed.
struct Job {
    id: u64,
    path: PathBuf,
}

/// What listing one folder produced.
struct Listing {
    /// Entries below the folder (ids and parent already set).
    entries: Vec<Entry>,
    /// Folders to descend into later.
    subdirs: Vec<Job>,
    /// The folder itself couldn't be opened / listed to the end.
    denied: bool,
}

struct Queue {
    jobs: VecDeque<Job>,
    /// Workers currently listing a folder (they may still add jobs).
    busy: usize,
}

/// Walks `root` (a drive root like `C:\` or any folder). Root entry: id 0, parent 0, name `""`.
pub fn read(
    root: &Path,
    threads: usize,
    sink: &mut dyn FnMut(Entry),
    progress: &mut dyn FnMut(Progress),
) -> Result<Stats> {
    read_with(root, threads, &AtomicBool::new(false), sink, &mut |p, _| progress(p))
}

/// [`read`] that stops when `cancel` is set (checked before each folder; then [`Error::Cancelled`]),
/// and passes `progress` the folder listed last, relative to `root` (the root: empty).
pub fn read_with(
    root: &Path,
    threads: usize,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Entry),
    progress: &mut dyn FnMut(Progress, &Path),
) -> Result<Stats> {
    let md = std::fs::metadata(root).map_err(|e| Error::io(root, e))?;
    if !md.is_dir() {
        return Err(Error::io(root, std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a directory")));
    }
    let mut root_entry = Entry {
        id: 0,
        parent: 0,
        name: String::new(),
        is_dir: true,
        len: 0,
        alloc: 0,
        modified: sys::modified(&md),
        attrs: attr::DIRECTORY,
        file_key: None,
    };
    root_entry.attrs |= sys::root_attrs(&md);

    // Once per walk: one folder tree is one volume (mount points are reparse points, not entered).
    let cluster = sys::cluster_size(root);
    let threads = threads.max(1);
    let next_id = AtomicU64::new(1);
    let denied = AtomicU64::new(0);
    let denied_paths = Mutex::new(Vec::new());
    let long_root = sys::long_path(root);
    let queue = Mutex::new(Queue { jobs: VecDeque::from([Job { id: 0, path: long_root.clone() }]), busy: 0 });
    let wake = Condvar::new();
    let (tx, rx) = mpsc::channel::<(PathBuf, Vec<Entry>)>();

    let mut stats = Stats::default();
    let mut totals = Progress { entries: 1, ..Progress::default() };
    sink(root_entry);
    progress(totals, Path::new(""));
    let mut last_report = Instant::now();
    let rel = |p: &Path| p.strip_prefix(&long_root).map(Path::to_path_buf).unwrap_or_default();

    std::thread::scope(|s| {
        for _ in 0..threads {
            let tx = tx.clone();
            let shared = Shared {
                queue: &queue,
                wake: &wake,
                next_id: &next_id,
                denied: &denied,
                denied_paths: &denied_paths,
                cancel,
            };
            s.spawn(move || worker(shared, cluster, tx));
        }
        drop(tx); // the channel closes when the last worker is done
        for (dir, batch) in rx {
            for e in batch {
                if e.is_dir {
                    stats.dirs += 1;
                } else {
                    stats.files += 1;
                }
                totals.entries += 1;
                totals.bytes += e.alloc;
                sink(e);
            }
            if last_report.elapsed() >= Duration::from_millis(100) {
                progress(totals, &rel(&dir));
                last_report = Instant::now();
            }
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    progress(totals, Path::new(""));
    stats.denied = denied.load(Ordering::Relaxed);
    let mut kept = denied_paths.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.sort();
    stats.denied_paths = kept.iter().map(|p| rel(p)).collect();
    Ok(stats)
}

/// What the walk threads share.
#[derive(Clone, Copy)]
struct Shared<'a> {
    queue: &'a Mutex<Queue>,
    wake: &'a Condvar,
    next_id: &'a AtomicU64,
    denied: &'a AtomicU64,
    denied_paths: &'a Mutex<Vec<PathBuf>>,
    cancel: &'a AtomicBool,
}

/// Walk threads for a drive: listing a folder mostly waits on the file system, so several per core;
/// capped so a spinning disk's queue stays reasonable.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_mul(4).clamp(8, 32)
}

/// Reparse tags (in a listing: `EaSize`, when the entry has the reparse attribute).
pub mod tag {
    /// Windows Overlay Filter: CompactOS / `compact /exe` compressed file.
    pub const WOF: u32 = 0x8000_0017;
    /// Data Deduplication: the data is in the volume's chunk store.
    pub const DEDUP: u32 = 0x8000_0013;
    /// Bit set on links to another name: symlinks (0xA000000C), junctions / mount points (0xA0000003).
    pub const NAME_SURROGATE: u32 = 0x2000_0000;
}

/// Whether a listed entry is a folder to walk into: not a link to another name (module doc).
pub fn enters(attrs: u32, reparse_tag: u32) -> bool {
    attrs & attr::DIRECTORY != 0 && (attrs & attr::REPARSE == 0 || reparse_tag & tag::NAME_SURROGATE == 0)
}

/// `alloc` as a listing reports it → bytes in clusters of their own: not a whole number of clusters
/// means resident data (see the module doc). `cluster` 0 = unknown, left as is.
pub fn cluster_alloc(alloc: u64, cluster: u64) -> u64 {
    if cluster > 0 && !alloc.is_multiple_of(cluster) {
        0
    } else {
        alloc
    }
}

/// A byte count rounded up to whole clusters (`cluster` 0 = unknown, left as is).
pub fn round_up(bytes: u64, cluster: u64) -> u64 {
    if cluster > 0 {
        bytes.div_ceil(cluster) * cluster
    } else {
        bytes
    }
}

fn worker(sh: Shared, cluster: u64, tx: mpsc::Sender<(PathBuf, Vec<Entry>)>) {
    let Shared { queue, wake, next_id, denied, denied_paths, cancel } = sh;
    let mut scratch = sys::Scratch::new();
    loop {
        let job = {
            let mut q = queue.lock().unwrap();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    // Drop what is queued; the others stop at their next folder.
                    q.jobs.clear();
                    wake.notify_all();
                    return;
                }
                if let Some(j) = q.jobs.pop_front() {
                    q.busy += 1;
                    break j;
                }
                if q.busy == 0 {
                    // Nothing queued and nobody can add more: everyone is done.
                    wake.notify_all();
                    return;
                }
                q = wake.wait(q).unwrap();
            }
        };
        let mut listing = sys::list_dir(&job, next_id, cluster, &mut scratch);
        for e in &mut listing.entries {
            e.alloc = cluster_alloc(e.alloc, cluster);
        }
        if listing.denied {
            denied.fetch_add(1, Ordering::Relaxed);
            let mut kept = denied_paths.lock().unwrap();
            if kept.len() < DENIED_KEPT {
                kept.push(job.path.clone());
            }
        }
        let _ = tx.send((job.path, listing.entries)); // the receiver only goes away if the sink panicked
        let mut q = queue.lock().unwrap();
        q.busy -= 1;
        let added = !listing.subdirs.is_empty();
        q.jobs.extend(listing.subdirs);
        if added || q.busy == 0 {
            wake.notify_all();
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HANDLE, NO_ERROR};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FileCompressionInfo, FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FileStreamInfo,
        GetCompressedFileSizeW, GetDiskFreeSpaceW, GetFileInformationByHandleEx, GetVolumePathNameW,
        FILE_ACCESS_RIGHTS, FILE_COMPRESSION_INFO, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STREAM_INFO, OPEN_EXISTING,
    };

    /// Cluster size of the volume `p` is on; 0 if it can't be found out.
    pub fn cluster_size(p: &Path) -> u64 {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut vol = [0u16; 1024];
        // SAFETY: `wide` is NUL-terminated; the crate passes `vol`'s length.
        if unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut vol) }.is_err() {
            return 0;
        }
        let (mut spc, mut bps) = (0u32, 0u32);
        // SAFETY: `vol` was NUL-terminated by the call above; out-pointers to live locals.
        let ok = unsafe { GetDiskFreeSpaceW(PCWSTR(vol.as_ptr()), Some(&raw mut spc), Some(&raw mut bps), None, None) };
        if ok.is_err() {
            return 0;
        }
        u64::from(spc) * u64::from(bps)
    }

    /// FILETIME of a std timestamp (the root's own).
    pub fn modified(md: &std::fs::Metadata) -> u64 {
        use std::os::windows::fs::MetadataExt;
        md.last_write_time()
    }

    pub fn root_attrs(md: &std::fs::Metadata) -> u32 {
        use std::os::windows::fs::MetadataExt;
        md.file_attributes() & !attr::DIRECTORY
    }

    /// `\\?\` form so paths past MAX_PATH work; every child path is a join below it.
    pub fn long_path(p: &Path) -> PathBuf {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let s = p.as_os_str().to_string_lossy().replace('/', "\\");
        if s.starts_with(r"\\?\") {
            PathBuf::from(s)
        } else if let Some(unc) = s.strip_prefix(r"\\") {
            PathBuf::from(format!(r"\\?\UNC\{unc}"))
        } else {
            PathBuf::from(format!(r"\\?\{s}"))
        }
    }

    /// Closes the handle on every exit path.
    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful CreateFileW and is closed exactly once, here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    const BUF_LEN: usize = 64 * 1024;
    const STREAM_BUF_LEN: usize = 16 * 1024;
    // Field offsets inside FILE_ID_BOTH_DIR_INFO (taken from the bindings, not typed in).
    const O_LAST_WRITE: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, LastWriteTime);
    const O_EOF: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, EndOfFile);
    const O_ALLOC: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, AllocationSize);
    const O_ATTRS: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes);
    const O_NAME_LEN: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength);
    /// Holds the reparse tag when the entry has the reparse attribute.
    const O_EA: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, EaSize);
    const O_FILE_ID: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileId);
    const O_NAME: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    // FILE_STREAM_INFO.
    const S_NAME_LEN: usize = std::mem::offset_of!(FILE_STREAM_INFO, StreamNameLength);
    const S_ALLOC: usize = std::mem::offset_of!(FILE_STREAM_INFO, StreamAllocationSize);
    const S_NAME: usize = std::mem::offset_of!(FILE_STREAM_INFO, StreamName);

    /// Per-thread buffers, reused for every folder. u64 elements: records start 8-byte aligned, as
    /// the API requires.
    pub struct Scratch {
        dir: Vec<u64>,
        streams: Vec<u64>,
    }

    impl Scratch {
        pub fn new() -> Self {
            Scratch { dir: vec![0; BUF_LEN / 8], streams: vec![0; STREAM_BUF_LEN / 8] }
        }
    }

    fn rd<const N: usize>(buf: &[u8], at: usize) -> Option<[u8; N]> {
        buf.get(at..at + N)?.try_into().ok()
    }

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    fn open(path: &Path, access: FILE_ACCESS_RIGHTS, flags: FILE_FLAGS_AND_ATTRIBUTES) -> Option<Handle> {
        let w = wide(path);
        // SAFETY: `w` is NUL-terminated and outlives the call; the other arguments are plain values.
        let h = unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                access.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )
        };
        h.ok().map(Handle)
    }

    pub fn list_dir(job: &Job, next_id: &AtomicU64, cluster: u64, scratch: &mut Scratch) -> Listing {
        let mut out = Listing { entries: Vec::new(), subdirs: Vec::new(), denied: false };
        // Below the root, the folder itself even if it is a reparse point (enters() let it in).
        let flags = if job.id == 0 {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        };
        let Some(handle) = open(&job.path, FILE_LIST_DIRECTORY, flags) else {
            out.denied = true;
            return out;
        };
        let Scratch { dir: buf, streams } = scratch;
        let mut class = FileIdBothDirectoryRestartInfo;
        loop {
            // SAFETY: `buf` is BUF_LEN writable bytes, 8-aligned; the handle is open for listing.
            let r = unsafe { GetFileInformationByHandleEx(handle.0, class, buf.as_mut_ptr().cast(), BUF_LEN as u32) };
            class = FileIdBothDirectoryInfo;
            if let Err(e) = r {
                // ERROR_NO_MORE_FILES is the normal end; anything else cuts the listing short.
                out.denied = e.code() != HRESULT::from_win32(ERROR_NO_MORE_FILES.0);
                break;
            }
            // SAFETY: viewing the u64 buffer as bytes (same allocation, same length in bytes).
            let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), BUF_LEN) };
            let mut at = 0usize;
            loop {
                let next = rd::<4>(bytes, at).map(u32::from_le_bytes).unwrap_or(0) as usize;
                if let Some((mut e, tag)) = parse(bytes, at) {
                    if !e.is_dir && e.attrs & attr::REPARSE != 0 {
                        let listed = cluster_alloc(e.alloc, cluster);
                        let path = job.path.join(&e.name);
                        e.alloc = stream_alloc(&path, listed, e.attrs, tag, cluster, streams).unwrap_or(listed);
                    } else if wof_suspect(&e) {
                        e.alloc = wof_alloc(&job.path.join(&e.name), &e, cluster, streams);
                    }
                    push(job, next_id, e, tag, &mut out);
                }
                if next == 0 {
                    break;
                }
                at += next;
            }
        }
        out
    }

    /// A plain-looking file that may be WOF-compressed: wof.sys hides a WOF file's reparse point
    /// and sparse flag from directory listings, and lists its allocation either as 0 (the empty
    /// unnamed stream) or as the full uncompressed size; neither is what the disk holds (CI's C:
    /// was 13.5 % off). Resident files (a few hundred bytes) can't be WOF.
    fn wof_suspect(e: &Entry) -> bool {
        e.len > 2048 && e.attrs & (attr::SPARSE | attr::COMPRESSED) == 0
    }

    /// `GetCompressedFileSizeW` is answered by wof.sys with the compressed bytes it keeps; below
    /// the length means compressed. An allocation of (almost) nothing with no answer below the
    /// length: look at the streams, as for a reparse point.
    fn wof_alloc(path: &Path, e: &Entry, cluster: u64, streams: &mut [u64]) -> u64 {
        let listed = cluster_alloc(e.alloc, cluster);
        match path_compressed_size(path) {
            Some(c) if c < e.len => round_up(c, cluster),
            c if listed < e.len.saturating_sub(cluster) => {
                let s = stream_alloc(path, listed, e.attrs, 0, cluster, streams).unwrap_or(listed);
                s.max(c.map_or(0, |c| round_up(c, cluster)))
            }
            _ => listed,
        }
    }

    /// One record at `at` → (entry, reparse tag or 0); `.`/`..` and anything malformed give `None`.
    fn parse(b: &[u8], at: usize) -> Option<(Entry, u32)> {
        let i64_at = |o: usize| rd::<8>(b, at + o).map(i64::from_le_bytes);
        let attrs = u32::from_le_bytes(rd::<4>(b, at + O_ATTRS)?);
        let name_len = u32::from_le_bytes(rd::<4>(b, at + O_NAME_LEN)?) as usize;
        let raw = b.get(at + O_NAME..at + O_NAME + name_len)?;
        let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
        let name = OsString::from_wide(&units).to_string_lossy().into_owned();
        if name == "." || name == ".." {
            return None;
        }
        let is_dir = attrs & attr::DIRECTORY != 0;
        let file_id = i64_at(O_FILE_ID)? as u64;
        let tag = if attrs & attr::REPARSE != 0 { u32::from_le_bytes(rd::<4>(b, at + O_EA)?) } else { 0 };
        let e = Entry {
            id: 0,
            parent: 0,
            name,
            is_dir,
            len: i64_at(O_EOF)?.max(0) as u64,
            alloc: i64_at(O_ALLOC)?.max(0) as u64,
            modified: i64_at(O_LAST_WRITE)?.max(0) as u64,
            attrs,
            // Low 48 bits = MFT record number, as the MFT reader's keys.
            file_key: (!is_dir).then_some(file_id & 0x0000_FFFF_FFFF_FFFF),
        };
        Some((e, tag))
    }

    /// A reparse-point file's allocation from NTFS's own view of its streams (module doc); `None`:
    /// it couldn't be opened, keep the listing's figure.
    fn stream_alloc(path: &Path, listed: u64, attrs: u32, tag: u32, cluster: u64, buf: &mut [u64]) -> Option<u64> {
        let h = open(path, FILE_READ_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)?;
        let (named, wof_stream) = named_streams(&h, cluster, buf);
        let unnamed = if attrs & (attr::SPARSE | attr::COMPRESSED) != 0 || tag == super::tag::WOF {
            match compressed_size(&h) {
                // NTFS's view: clusters allocated to the sparse / compressed stream.
                Some(c) if wof_stream => cluster_alloc(c, cluster),
                // wof.sys answered (or no WOF): a byte size, in clusters.
                Some(c) => round_up(c, cluster),
                None => listed,
            }
        } else {
            listed
        };
        Some(unnamed + named)
    }

    /// `GetCompressedFileSizeW`: what Explorer shows as size on disk; wof.sys fills it in for WOF files
    /// whose streams a handle never shows.
    fn path_compressed_size(path: &Path) -> Option<u64> {
        let w = wide(path);
        let mut high = 0u32;
        // SAFETY: `w` is NUL-terminated and outlives the call; `high` is a live local.
        let low = unsafe { GetCompressedFileSizeW(PCWSTR(w.as_ptr()), Some(&raw mut high)) };
        // SAFETY: plain thread-local read, right after the call.
        if low == u32::MAX && unsafe { GetLastError() } != NO_ERROR {
            return None;
        }
        Some(u64::from(high) << 32 | u64::from(low))
    }

    /// `FileCompressionInfo.CompressedFileSize`: allocated bytes of a sparse / compressed stream.
    fn compressed_size(h: &Handle) -> Option<u64> {
        let mut info = FILE_COMPRESSION_INFO::default();
        let size = std::mem::size_of::<FILE_COMPRESSION_INFO>() as u32;
        // SAFETY: `info` is a live FILE_COMPRESSION_INFO of `size` bytes; the handle is open.
        unsafe { GetFileInformationByHandleEx(h.0, FileCompressionInfo, (&raw mut info).cast(), size) }.ok()?;
        Some(info.CompressedFileSize.max(0) as u64)
    }

    /// Named data streams: (allocated bytes in clusters of their own, `WofCompressedData` among them).
    fn named_streams(h: &Handle, cluster: u64, buf: &mut [u64]) -> (u64, bool) {
        let len = std::mem::size_of_val(buf);
        // SAFETY: `buf` is `len` writable bytes, 8-aligned; the handle is open.
        let r = unsafe { GetFileInformationByHandleEx(h.0, FileStreamInfo, buf.as_mut_ptr().cast(), len as u32) };
        if r.is_err() {
            return (0, false); // no streams at all, or more than fit: the unnamed figure stands
        }
        // SAFETY: viewing the u64 buffer as bytes (same allocation, same length in bytes).
        let b = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len) };
        let (mut alloc, mut wof) = (0u64, false);
        let mut at = 0usize;
        loop {
            let next = rd::<4>(b, at).map(u32::from_le_bytes).unwrap_or(0) as usize;
            let name_len = rd::<4>(b, at + S_NAME_LEN).map_or(0, u32::from_le_bytes) as usize;
            let name: Vec<u16> = b
                .get(at + S_NAME..at + S_NAME + name_len)
                .map(|r| r.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect())
                .unwrap_or_default();
            let name = String::from_utf16_lossy(&name);
            if name != "::$DATA" && name.ends_with(":$DATA") {
                let a = rd::<8>(b, at + S_ALLOC).map_or(0, i64::from_le_bytes).max(0) as u64;
                alloc += cluster_alloc(a, cluster);
                wof |= name.eq_ignore_ascii_case(":WofCompressedData:$DATA");
            }
            if next == 0 {
                break;
            }
            at += next;
        }
        (alloc, wof)
    }

    fn push(job: &Job, next_id: &AtomicU64, mut e: Entry, tag: u32, out: &mut Listing) {
        e.id = next_id.fetch_add(1, Ordering::Relaxed);
        e.parent = job.id;
        if enters(e.attrs, tag) {
            out.subdirs.push(Job { id: e.id, path: job.path.join(&e.name) });
        }
        out.entries.push(e);
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    use std::time::UNIX_EPOCH;

    /// Seconds from 1601-01-01 to 1970-01-01.
    const EPOCH_DIFF: u64 = 11_644_473_600;

    pub fn modified(md: &std::fs::Metadata) -> u64 {
        let Ok(d) = md.modified().and_then(|t| t.duration_since(UNIX_EPOCH).map_err(std::io::Error::other)) else {
            return 0; // unknown, or before 1970
        };
        (d.as_secs() + EPOCH_DIFF) * 10_000_000 + u64::from(d.subsec_nanos()) / 100
    }

    pub fn root_attrs(_md: &std::fs::Metadata) -> u32 {
        0
    }

    /// Unknown: block counts elsewhere are whole blocks already.
    pub fn cluster_size(_p: &Path) -> u64 {
        0
    }

    pub fn long_path(p: &Path) -> PathBuf {
        p.to_path_buf()
    }

    pub struct Scratch;

    impl Scratch {
        pub fn new() -> Self {
            Scratch
        }
    }

    #[cfg(unix)]
    fn alloc_and_key(md: &std::fs::Metadata) -> (u64, Option<u64>) {
        use std::os::unix::fs::MetadataExt;
        (md.blocks() * 512, (md.nlink() > 1 && !md.is_dir()).then(|| md.ino()))
    }

    #[cfg(not(unix))]
    fn alloc_and_key(md: &std::fs::Metadata) -> (u64, Option<u64>) {
        (md.len().div_ceil(4096) * 4096, None)
    }

    pub fn list_dir(job: &Job, next_id: &AtomicU64, _cluster: u64, _scratch: &mut Scratch) -> Listing {
        let mut out = Listing { entries: Vec::new(), subdirs: Vec::new(), denied: false };
        let Ok(rd) = std::fs::read_dir(&job.path) else {
            out.denied = true;
            return out;
        };
        for item in rd {
            let Ok(item) = item else {
                out.denied = true; // the listing broke off half way
                break;
            };
            let path = item.path();
            // Never follow links: symlink_metadata describes the link itself.
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue }; // vanished meanwhile
            let link = md.file_type().is_symlink();
            // A link to a folder is shown as a folder (like a junction) but is not entered.
            let is_dir = if link { std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) } else { md.is_dir() };
            let mut attrs = 0;
            if is_dir {
                attrs |= attr::DIRECTORY;
            }
            if link {
                attrs |= attr::REPARSE;
            }
            let (alloc, file_key) = alloc_and_key(&md);
            let e = Entry {
                id: next_id.fetch_add(1, Ordering::Relaxed),
                parent: job.id,
                name: item.file_name().to_string_lossy().into_owned(),
                is_dir,
                len: if is_dir { 0 } else { md.len() },
                alloc,
                modified: modified(&md),
                attrs,
                file_key: if is_dir { None } else { file_key },
            };
            // A symlink stands for a name surrogate (it points elsewhere).
            if enters(attrs, if link { tag::NAME_SURROGATE } else { 0 }) {
                out.subdirs.push(Job { id: e.id, path });
            }
            out.entries.push(e);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::Mode;
    use crate::paths::Paths;
    use crate::scan::tree::Tree;
    use crate::scan::Source;
    use crate::testutil::TempDir;
    use std::fs;

    fn run(root: &Path, threads: usize) -> (Vec<Entry>, Stats) {
        let mut v = Vec::new();
        let stats = read(root, threads, &mut |e| v.push(e), &mut |_| {}).unwrap();
        (v, stats)
    }

    fn tree_of(root: &Path, threads: usize) -> (Tree, Stats) {
        let (v, s) = run(root, threads);
        (Tree::build(Source::Walk, 0, v, None), s)
    }

    fn write(p: &Path, n: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![b'x'; n]).unwrap();
    }

    #[test]
    fn nested_dirs() {
        let t = TempDir::new("walk");
        write(&t.path().join("a/b/c.txt"), 10);
        write(&t.path().join("a/d.bin"), 5000);
        fs::create_dir_all(t.path().join("empty")).unwrap();
        let (v, stats) = run(t.path(), 3);
        assert_eq!(v[0].id, 0);
        assert_eq!((v[0].parent, v[0].name.as_str()), (0, ""));
        assert_eq!((stats.dirs, stats.files, stats.denied), (3, 2, 0));
        let (tree, _) = tree_of(t.path(), 2);
        let c = tree.find("a/b/c.txt").unwrap();
        assert_eq!(tree.node(c).len, 10);
        // 10 bytes: in a block on Linux, resident in the MFT record (alloc 0) on NTFS.
        assert!(tree.node(c).alloc >= 10 || cfg!(windows));
        assert!(tree.node(tree.find("a/d.bin").unwrap()).alloc >= 5000);
        assert_eq!(tree.node(tree.find("a").unwrap()).len, 5010);
        assert_eq!(tree.node(0).files, 2);
        assert_ne!(tree.node(c).modified, 0);
        assert!(tree.node(tree.find("empty").unwrap()).is_dir);
    }

    #[cfg(unix)]
    #[test]
    fn hard_link_counts_once() {
        let t = TempDir::new("walk-hl");
        write(&t.path().join("x/orig.bin"), 8192);
        fs::create_dir_all(t.path().join("y")).unwrap();
        fs::hard_link(t.path().join("x/orig.bin"), t.path().join("y/link.bin")).unwrap();
        write(&t.path().join("solo.bin"), 100);
        let (entries, stats) = run(t.path(), 4);
        assert_eq!(stats.files, 3);
        let all: u64 = entries.iter().map(|e| e.alloc).sum(); // folders' own blocks included
        let one = entries.iter().find(|e| e.name == "orig.bin").unwrap().alloc;
        assert!(one >= 8192);
        let tree = Tree::build(Source::Walk, 0, entries, None);
        let a = tree.find("x/orig.bin").unwrap();
        let b = tree.find("y/link.bin").unwrap();
        assert_eq!(tree.node(a).link_dup as u8 + tree.node(b).link_dup as u8, 1);
        assert_eq!(tree.root_alloc(), all - one); // the second name's bytes are not counted
        assert_eq!(tree.node(0).files, 2);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_dir_is_not_entered() {
        let t = TempDir::new("walk-sl");
        write(&t.path().join("real/f.txt"), 10);
        std::os::unix::fs::symlink(t.path().join("real"), t.path().join("link")).unwrap();
        std::os::unix::fs::symlink(t.path().join("real/f.txt"), t.path().join("flink")).unwrap();
        let (tree, stats) = tree_of(t.path(), 2);
        assert_eq!(stats.files, 2); // real/f.txt and flink (itself, not the target)
        let l = tree.find("link").unwrap();
        assert!(tree.node(l).is_dir);
        assert_ne!(tree.node(l).attrs & attr::REPARSE, 0);
        assert!(tree.children(l).is_empty());
        assert!(tree.find("link/f.txt").is_none());
        assert_eq!(tree.node(tree.find("real").unwrap()).len, 10);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_dir_is_listed_and_counted() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new("walk-deny");
        write(&t.path().join("ok/f.txt"), 1);
        write(&t.path().join("locked/secret.txt"), 1);
        let locked = t.path().join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&locked).is_ok() {
            // root (or similar) can read anyway: nothing to assert
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let (tree, stats) = tree_of(t.path(), 2);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(stats.denied, 1);
        assert_eq!(stats.denied_paths, [PathBuf::from("locked")]);
        let l = tree.find("locked").unwrap();
        assert!(tree.node(l).is_dir);
        assert!(tree.children(l).is_empty());
        assert!(tree.find("ok/f.txt").is_some());
    }

    /// (path, is_dir, len, alloc) of every node, sorted: independent of ids and thread timing.
    fn shape(t: &Tree) -> Vec<(String, bool, u64, u64)> {
        let mut v: Vec<_> = t.ids().map(|i| (t.path(i), t.node(i).is_dir, t.node(i).len, t.node(i).alloc)).collect();
        v.sort();
        v
    }

    #[test]
    fn thread_counts_agree() {
        let t = TempDir::new("walk-thr");
        for i in 0..30 {
            for j in 0..5 {
                write(&t.path().join(format!("d{i}/s{j}/f{i}_{j}.dat")), i * j + 1);
            }
        }
        let (t1, s1) = tree_of(t.path(), 1);
        let (t8, s8) = tree_of(t.path(), 8);
        assert_eq!(s1, s8);
        assert_eq!((s1.dirs, s1.files), (30 + 150, 150));
        assert_eq!(shape(&t1), shape(&t8));
        assert_eq!(t1.root_alloc(), t8.root_alloc());
    }

    #[test]
    fn resident_sizes_are_not_clusters() {
        assert_eq!(cluster_alloc(0, 4096), 0);
        assert_eq!(cluster_alloc(56, 4096), 0, "a resident file, listed 8-rounded");
        assert_eq!(cluster_alloc(4096, 4096), 4096);
        assert_eq!(cluster_alloc(3 * 65536, 65536), 3 * 65536);
        assert_eq!(cluster_alloc(4096, 65536), 0);
        assert_eq!(cluster_alloc(56, 0), 56, "unknown cluster size: unchanged");
        assert_eq!(round_up(0, 4096), 0);
        assert_eq!(round_up(1, 4096), 4096);
        assert_eq!(round_up(8192, 4096), 8192);
        assert_eq!(round_up(77, 0), 77);
    }

    #[test]
    fn only_links_to_other_names_are_not_entered() {
        let dir = attr::DIRECTORY;
        let rp = attr::DIRECTORY | attr::REPARSE;
        assert!(enters(dir, 0));
        assert!(!enters(0, 0), "a file");
        assert!(!enters(attr::REPARSE, tag::WOF), "a file");
        assert!(!enters(rp, 0xA000_0003), "junction / mount point");
        assert!(!enters(rp, 0xA000_000C), "symlink");
        assert!(enters(rp, 0x9000_601A), "cloud-files placeholder folder");
        assert!(enters(rp, 0x9000_001A), "cloud-files placeholder folder");
        assert!(enters(dir, 0xA000_0003), "tag without the reparse attribute: ignored");
        assert!((8..=32).contains(&default_threads()));
    }

    #[test]
    fn cancel_stops_the_walk() {
        let t = TempDir::new("walk-cancel");
        for i in 0..40 {
            write(&t.path().join(format!("d{i}/s/f.dat")), 10);
        }
        let stop = AtomicBool::new(true);
        let mut n = 0;
        let r = read_with(t.path(), 4, &stop, &mut |_| n += 1, &mut |_, _| {});
        assert!(matches!(r, Err(Error::Cancelled)));
        assert!(n <= 1 + 40, "stopped before going deep: {n} entries");

        // set from the progress callback (as the app's cancel would, from another thread)
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let r = read_with(t.path(), 1, &stop, &mut |_| {}, &mut |_, at| {
            seen.push(at.to_path_buf());
            stop.store(true, Ordering::Relaxed);
        });
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(seen[0], PathBuf::new(), "the root first");

        // not cancelled: the folder reported is relative to the root
        let stop = AtomicBool::new(false);
        let mut ats = Vec::new();
        read_with(t.path(), 2, &stop, &mut |_| {}, &mut |_, at| ats.push(at.to_path_buf())).unwrap();
        assert!(ats.iter().all(|a| a.is_relative()));
    }

    #[test]
    fn missing_root_is_an_error() {
        let t = TempDir::new("walk-miss");
        assert!(read(&t.path().join("nope"), 2, &mut |_| {}, &mut |_| {}).is_err());
        write(&t.path().join("f"), 1);
        assert!(read(&t.path().join("f"), 2, &mut |_| {}, &mut |_| {}).is_err());
    }

    #[test]
    fn walks_the_sandbox_drive() {
        let t = TempDir::new("walk-sbx");
        let paths = Paths::at(t.path(), Mode::Sandbox);
        let root = paths.sandbox_drive_root("C").unwrap();
        let manifest = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let (tree, stats) = tree_of(&root, 4);
        let files = manifest.entries.iter().filter(|e| e.kind == crate::sandbox::spec::Kind::File).count() as u64;
        let dirs = manifest.entries.len() as u64 - files;
        assert_eq!((stats.files, stats.dirs, stats.denied), (files, dirs, 0));
        assert_eq!(tree.node(0).files, files);
        assert_eq!(tree.node(0).dirs, dirs);
    }
}
