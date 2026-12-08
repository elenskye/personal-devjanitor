//! NTFS $MFT reader: boot sector → $MFT's own runs (record 0) → every FILE record → [`Entry`]s.
//! Pure parsing over [`ReadAt`]; opening a live volume (`\\.\C:`) is `volume` (Windows only).
//!
//! What it must get right (each has a test):
//! - update sequence (fixup) of every record; records that fail it are skipped and counted.
//! - not-in-use records skipped; extension records (base reference ≠ 0) merged into their base
//!   (attribute list): names, streams and sizes may live in extension records.
//! - names: every $FILE_NAME except the DOS-only namespace (2); the first name keeps the record
//!   number as `id`, further (parent, name) pairs are hard links (ids above `1 << 48`).
//! - sizes: non-resident attributes count only from their first fragment (lowest VCN 0): allocated
//!   = compressed size when compressed or sparse, else allocated size; `alloc` sums every
//!   non-resident attribute of the record ($DATA incl. named streams, $INDEX_ALLOCATION, $BITMAP …);
//!   `len` = data size of the unnamed $DATA (resident: its value length).
//! - modified / attrs from $STANDARD_INFORMATION; directory flag from the record header.
//! - the root is record 5 (its own parent): emitted with name `""`.
//!
//! Two refinements of the size rule, both exact on real volumes:
//! - an attribute that is not flagged sparse but has sparse runs (`$BadClus:$Bad` spans the whole
//!   volume with one sparse run) counts allocated size minus its sparse runs (from every fragment).
//! - records with no Win32 / POSIX name but a DOS one (should not exist) fall back to the DOS name.
//!
//! Memory: a base record without an $ATTRIBUTE_LIST is complete on its own and is emitted the
//! moment it is read. Only files spread over several records (base has an attribute list, plus
//! every extension record) are buffered in a map keyed by the base's full reference (record number
//! and sequence, so stale extensions of a reused record don't merge), and emitted at the end. Those
//! are rare (heavily fragmented or many-linked files), so the map stays small.

use super::{attr, Entry, Progress, ReadAt};
use crate::error::{Error, Result};
use record::{
    attrs, fixup, header, runs, u16_at, u32_at, u64_at, utf16, Attr, Header, AT_ATTRIBUTE_LIST, AT_DATA, AT_FILE_NAME,
    AT_STANDARD_INFORMATION, IN_USE, IS_DIR, NS_DOS, REF_MASK,
};
use std::collections::HashMap;

pub mod image;
mod record;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(windows)]
pub mod volume;

/// NTFS root folder's record number.
pub const ROOT: u64 = 5;

/// Ids of extra hard-link names start here (record numbers are 48-bit, so never collide).
pub const LINK_ID_BASE: u64 = 1 << 48;

/// Bytes read from the $MFT per call: large sequential reads are what makes a live volume fast.
const CHUNK: u64 = 4 << 20;

/// Records between two progress reports.
const PROGRESS_EVERY: u64 = 4096;

/// Largest cluster Windows formats (2 MiB) and record size we accept.
const MAX_CLUSTER: u32 = 2 << 20;
const MAX_RECORD: u32 = 64 << 10;

/// What I/O errors are reported against (there is no path for a raw volume read).
const VOLUME: &str = "volume";

/// Geometry from the boot sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub bytes_per_sector: u32,
    pub bytes_per_cluster: u32,
    pub total_sectors: u64,
    pub mft_lcn: u64,
    pub record_size: u32,
}

impl Boot {
    pub fn total_clusters(&self) -> u64 {
        self.total_sectors / u64::from(self.bytes_per_cluster / self.bytes_per_sector)
    }
}

/// What a whole read found besides the entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub records: u64,
    pub in_use: u64,
    /// Records skipped for a bad fixup / header (corruption, torn write).
    pub bad: u64,
    /// Bytes in clusters $Bitmap marks in use (what NTFS calls used); `None` if it didn't read.
    pub used_bytes: Option<u64>,
}

/// Reads every record of the volume behind `vol` and calls `sink` once per entry (any order; the
/// root among them). `progress` is called every few thousand records.
pub fn read(vol: &mut dyn ReadAt, sink: &mut dyn FnMut(Entry), progress: &mut dyn FnMut(Progress)) -> Result<Stats> {
    // 4096 = a whole sector on 512- and 4K-sector disks alike (raw volume reads must be aligned).
    let mut head = vec![0u8; 4096];
    vol.read_at(0, &mut head).map_err(|e| Error::io(VOLUME, e))?;
    let boot = parse_boot(&head)?;
    let layout = layout(vol, &boot)?;

    let cluster = u64::from(boot.bytes_per_cluster);
    let rs = boot.record_size as usize;
    let total = layout.bytes / rs as u64;
    let chunk = (CHUNK / cluster).max(1) * cluster;
    let mut buf = vec![0u8; chunk as usize + rs];
    let mut ctx = Ctx::new(cluster, sink);
    let mut carry = 0usize; // bytes of a record cut by the previous chunk, kept at buf[..carry]
    let mut left = layout.bytes;
    let mut no = 0u64;
    let report = |ctx: &Ctx, no: u64, progress: &mut dyn FnMut(Progress)| {
        progress(Progress { entries: ctx.entries, bytes: ctx.bytes, done: no, total })
    };
    for ext in &layout.extents {
        let ext_bytes = ext.len * cluster;
        let mut off = 0u64;
        while off < ext_bytes && left > 0 {
            // whole clusters, so every read stays aligned even where only part of it is used
            let take = chunk.min(ext_bytes - off);
            let used = take.min(left);
            let dst = &mut buf[carry..carry + take as usize];
            vol.read_at(ext.lcn * cluster + off, dst).map_err(|e| Error::io(VOLUME, e))?;
            let avail = carry + used as usize;
            let mut p = 0;
            while p + rs <= avail {
                ctx.record(no, &mut buf[p..p + rs]);
                no += 1;
                p += rs;
                if no.is_multiple_of(PROGRESS_EVERY) {
                    report(&ctx, no, progress);
                }
            }
            buf.copy_within(p..avail, 0);
            carry = avail - p;
            off += take;
            left -= used;
        }
    }
    ctx.finish();
    report(&ctx, no, progress);
    ctx.stats.used_bytes = bitmap_used(vol, &boot, &layout.extents);
    Ok(ctx.stats)
}

/// Parses an NTFS boot sector (first 512 bytes of the volume).
pub fn parse_boot(sector: &[u8]) -> Result<Boot> {
    let s = sector.get(..512).ok_or_else(|| ntfs("boot sector shorter than 512 bytes"))?;
    if &s[3..11] != b"NTFS    " {
        return Err(ntfs("not an NTFS volume (OEM id)"));
    }
    if s[510..512] != [0x55, 0xAA] {
        return Err(ntfs("boot sector signature missing"));
    }
    let bps = u32::from(u16::from_le_bytes([s[0x0B], s[0x0C]]));
    if !bps.is_power_of_two() || !(256..=4096).contains(&bps) {
        return Err(ntfs(format!("bad bytes per sector {bps}")));
    }
    // ≤ 0x80: the count itself; above: 2^(256 − v) sectors (clusters > 64 KiB, Windows 10 1709+).
    let spc = match s[0x0D] {
        0 => return Err(ntfs("zero sectors per cluster")),
        v @ 1..=0x80 if v.is_power_of_two() => u32::from(v),
        v @ 0x81.. if 256 - u32::from(v) <= 12 => 1 << (256 - u32::from(v)),
        v => return Err(ntfs(format!("bad sectors per cluster {v:#x}"))),
    };
    let bpc = bps * spc;
    if bpc > MAX_CLUSTER {
        return Err(ntfs(format!("cluster too large ({bpc} bytes)")));
    }
    let total_sectors = u64_at(s, 0x28).unwrap_or(0);
    let mft_lcn = u64_at(s, 0x30).unwrap_or(0);
    if total_sectors == 0 || total_sectors.checked_mul(u64::from(bps)).is_none() {
        return Err(ntfs(format!("bad total sectors {total_sectors}")));
    }
    if mft_lcn.checked_mul(u64::from(spc)).is_none_or(|sec| sec >= total_sectors) {
        return Err(ntfs(format!("$MFT cluster {mft_lcn} outside the volume")));
    }
    // Positive: clusters per record; negative n: 2^|n| bytes (records smaller than a cluster).
    let record_size = match s[0x40] as i8 {
        n @ 1.. => bpc.checked_mul(n as u32),
        n @ ..=-1 => (-i32::from(n) <= 31).then(|| 1u32 << -i32::from(n)),
        0 => None,
    };
    let record_size = record_size
        .filter(|&r| r.is_power_of_two() && (512..=MAX_RECORD).contains(&r))
        .ok_or_else(|| ntfs(format!("bad MFT record size code {:#x}", s[0x40])))?;
    Ok(Boot { bytes_per_sector: bps, bytes_per_cluster: bpc, total_sectors, mft_lcn, record_size })
}

fn ntfs(why: impl Into<String>) -> Error {
    Error::Ntfs(why.into())
}

/// A run of the $MFT (or its attribute list) in VCN order. Never sparse: such a $MFT is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extent {
    lcn: u64,
    len: u64,
}

/// Where the $MFT lives and how many of its bytes hold records.
struct Layout {
    extents: Vec<Extent>,
    bytes: u64,
    /// Runs of record 0's non-resident $ATTRIBUTE_LIST (read once, for [`touched`]).
    list: Vec<Extent>,
}

/// Decodes a runlist onto `out`, checking every run lies inside the volume (which also bounds
/// everything read later: no huge buffers or endless loops from a corrupt runlist). Returns its
/// clusters.
fn push_runs(out: &mut Vec<Extent>, list: &[u8], total_clusters: u64) -> Result<u64> {
    let mut it = runs(list);
    let mut n = 0u64;
    for r in it.by_ref() {
        let Some(lcn) = r.lcn else { return Err(ntfs("$MFT has a sparse run")) };
        if lcn.checked_add(r.len).is_none_or(|end| end > total_clusters) {
            return Err(ntfs("$MFT run outside the volume"));
        }
        out.push(Extent { lcn, len: r.len });
        n = n.checked_add(r.len).ok_or_else(|| ntfs("$MFT runlist overflows"))?;
    }
    if it.bad {
        return Err(ntfs("$MFT runlist is corrupt"));
    }
    Ok(n)
}

/// Reads clusters `vcn..vcn + out.len() / cluster` of a stream mapped by `extents`.
fn read_vcns(vol: &mut dyn ReadAt, extents: &[Extent], cluster: u64, vcn: u64, out: &mut [u8]) -> Result<()> {
    let count = out.len() as u64 / cluster;
    let (mut at, mut done) = (0u64, 0u64);
    for e in extents {
        if done == count {
            break;
        }
        let want = vcn + done;
        if want < at + e.len {
            let skip = want - at;
            let n = (e.len - skip).min(count - done);
            let dst = &mut out[(done * cluster) as usize..((done + n) * cluster) as usize];
            vol.read_at((e.lcn + skip) * cluster, dst).map_err(|e| Error::io(VOLUME, e))?;
            done += n;
        }
        at += e.len;
    }
    if done < count {
        return Err(ntfs("read past the end of a mapped stream"));
    }
    Ok(())
}

/// Reads and fixes up record `no` of the $MFT through the runs known so far.
fn read_record(vol: &mut dyn ReadAt, extents: &[Extent], boot: &Boot, no: u64) -> Result<Vec<u8>> {
    let (cluster, rs) = (u64::from(boot.bytes_per_cluster), u64::from(boot.record_size));
    let start = no.checked_mul(rs).ok_or_else(|| ntfs("record number out of range"))?;
    let first = start / cluster;
    let last = (start + rs).div_ceil(cluster);
    let mut buf = vec![0u8; ((last - first) * cluster) as usize];
    read_vcns(vol, extents, cluster, first, &mut buf)?;
    let skip = (start - first * cluster) as usize;
    let mut rec = buf[skip..skip + rs as usize].to_vec();
    if &rec[..4] != b"FILE" || !fixup(&mut rec) {
        return Err(ntfs(format!("$MFT record {no} is corrupt")));
    }
    Ok(rec)
}

/// $Bitmap's record number: one bit per cluster, set = allocated.
const BITMAP_RECORD: u64 = 6;

/// $Bitmap's unnamed $DATA: its runs and their clusters. `None` if it isn't one plain fragment
/// covering every cluster of the volume.
fn bitmap_runs(vol: &mut dyn ReadAt, boot: &Boot, mft: &[Extent]) -> Option<(Vec<Extent>, u64)> {
    let cluster = u64::from(boot.bytes_per_cluster);
    let total_clusters = boot.total_clusters();
    let rec = read_record(vol, mft, boot, BITMAP_RECORD).ok()?;
    let h = header(&rec)?;
    let nr = attrs(&rec, &h)
        .filter(|a| a.ty == AT_DATA && a.name_len() == 0)
        .filter_map(|a| a.non_res())
        .find(|nr| nr.lowest_vcn == 0)?;
    let mut ext = Vec::new();
    let n = push_runs(&mut ext, nr.runs, total_clusters).ok()?;
    let complete = nr.highest_vcn.checked_add(1) == Some(n);
    (complete && nr.size.min(n * cluster) >= total_clusters.div_ceil(8)).then_some((ext, n))
}

/// Bytes in clusters marked in use by $Bitmap. Only the first `total_clusters` bits count: NTFS
/// sets the padding bits after the last cluster to 1 (the fixture: 7919 clusters, bit 7919 set),
/// so counting whole bytes would claim a cluster that doesn't exist. With that, the tree's root
/// (every file's allocation once) equals this exactly on a real volume. Read in chunks (64 MiB of
/// bitmap for a 2 TB volume). `None` on anything unexpected; the scan itself doesn't depend on it.
fn bitmap_used(vol: &mut dyn ReadAt, boot: &Boot, mft: &[Extent]) -> Option<u64> {
    let cluster = u64::from(boot.bytes_per_cluster);
    let (ext, n) = bitmap_runs(vol, boot, mft)?;
    let mut bits_left = boot.total_clusters();
    let mut used = 0u64;
    let chunk = (CHUNK / cluster).max(1);
    let mut buf = vec![0u8; (chunk * cluster) as usize];
    let mut vcn = 0u64;
    while bits_left > 0 {
        let count = chunk.min(n - vcn);
        if count == 0 {
            return None;
        }
        let part = &mut buf[..(count * cluster) as usize];
        read_vcns(vol, &ext, cluster, vcn, part).ok()?;
        let bytes = (bits_left / 8).min(part.len() as u64) as usize;
        used += part[..bytes].iter().map(|b| u64::from(b.count_ones())).sum::<u64>();
        bits_left -= bytes as u64 * 8;
        if bits_left > 0 && bits_left < 8 && bytes < part.len() {
            used += u64::from((part[bytes] & ((1u8 << bits_left) - 1)).count_ones());
            bits_left = 0;
        }
        vcn += count;
    }
    Some(used * cluster)
}

/// Byte ranges `(offset, len)` of the volume that [`read`] looks at: the first 4 KiB (boot sector),
/// the $MFT's runs, record 0's non-resident attribute list, $Bitmap's runs. An image keeping only
/// these reads exactly like the whole volume (see `image::encode_trimmed`).
fn touched(vol: &mut dyn ReadAt) -> Result<Vec<(u64, u64)>> {
    let mut head = vec![0u8; 4096];
    vol.read_at(0, &mut head).map_err(|e| Error::io(VOLUME, e))?;
    let boot = parse_boot(&head)?;
    let layout = layout(vol, &boot)?;
    let cluster = u64::from(boot.bytes_per_cluster);
    let bitmap = bitmap_runs(vol, &boot, &layout.extents).map(|b| b.0).unwrap_or_default();
    let runs = layout.extents.iter().chain(&layout.list).chain(&bitmap);
    Ok(std::iter::once((0, 4096)).chain(runs.map(|e| (e.lcn * cluster, e.len * cluster))).collect())
}

/// Finds the $MFT's runs: record 0's unnamed $DATA, plus fragments its attribute list puts into
/// extension records (those always lie inside runs already known).
fn layout(vol: &mut dyn ReadAt, boot: &Boot) -> Result<Layout> {
    let cluster = u64::from(boot.bytes_per_cluster);
    let total_clusters = boot.total_clusters();
    let first = [Extent { lcn: boot.mft_lcn, len: u64::from(boot.record_size).div_ceil(cluster) }];
    let rec0 = read_record(vol, &first, boot, 0)?;
    let h = header(&rec0).ok_or_else(|| ntfs("$MFT record 0 header is corrupt"))?;
    let mut extents = Vec::new();
    let mut size = None;
    let mut list = None;
    let mut list_runs = Vec::new();
    for a in attrs(&rec0, &h) {
        match a.ty {
            AT_DATA if a.name_len() == 0 => {
                let Some(nr) = a.non_res().filter(|nr| nr.lowest_vcn == 0) else { continue };
                size = Some(nr.size.min(nr.init));
                let n = push_runs(&mut extents, nr.runs, total_clusters)?;
                if nr.highest_vcn.checked_add(1) != Some(n) {
                    return Err(ntfs("$MFT runlist does not match its VCN range"));
                }
            }
            AT_ATTRIBUTE_LIST => list = Some(attribute_list(vol, a, cluster, total_clusters, &mut list_runs)?),
            _ => {}
        }
    }
    let size = size.ok_or_else(|| ntfs("$MFT record 0 has no data attribute"))?;
    if let Some(list) = list {
        follow_list(vol, boot, &list, &mut extents)?;
    }
    let mapped = extents.iter().map(|e| e.len).sum::<u64>() * cluster;
    let rs = u64::from(boot.record_size);
    Ok(Layout { extents, bytes: size.min(mapped) / rs * rs, list: list_runs })
}

/// The value of an $ATTRIBUTE_LIST, resident or not.
fn attribute_list(
    vol: &mut dyn ReadAt,
    a: Attr<'_>,
    cluster: u64,
    total_clusters: u64,
    ext: &mut Vec<Extent>,
) -> Result<Vec<u8>> {
    if let Some(v) = a.value() {
        return Ok(v.to_vec());
    }
    let nr = a.non_res().ok_or_else(|| ntfs("$MFT attribute list is corrupt"))?;
    let n = push_runs(ext, nr.runs, total_clusters)?;
    if nr.size > n * cluster || nr.size > 16 << 20 {
        return Err(ntfs("$MFT attribute list size is corrupt"));
    }
    let mut buf = vec![0u8; (nr.size.div_ceil(cluster) * cluster) as usize];
    read_vcns(vol, ext, cluster, 0, &mut buf)?;
    buf.truncate(nr.size as usize);
    Ok(buf)
}

/// Appends the $MFT's $DATA fragments held by extension records, in VCN order.
fn follow_list(vol: &mut dyn ReadAt, boot: &Boot, list: &[u8], extents: &mut Vec<Extent>) -> Result<()> {
    // entry: type u32, length u16, name length u8, name offset u8, starting VCN u64, reference u64, id u16
    let mut frags = Vec::new();
    let mut p = 0;
    while let (Some(ty), Some(len)) = (u32_at(list, p), u16_at(list, p + 4)) {
        let len = usize::from(len);
        if len < 0x1A || p + len > list.len() {
            break;
        }
        let (vcn, rec) = (u64_at(list, p + 8).unwrap_or(0), u64_at(list, p + 0x10).unwrap_or(0) & REF_MASK);
        if ty == AT_DATA && list[p + 6] == 0 && rec != 0 {
            frags.push((vcn, rec));
        }
        p += len;
    }
    frags.sort_unstable();
    let total_clusters = boot.total_clusters();
    for (vcn, no) in frags {
        let have: u64 = extents.iter().map(|e| e.len).sum();
        if vcn < have {
            continue; // already known (duplicate entry)
        }
        if vcn > have {
            return Err(ntfs("$MFT data fragments leave a gap"));
        }
        let rec = read_record(vol, extents, boot, no)?;
        let h = header(&rec).ok_or_else(|| ntfs(format!("$MFT record {no} header is corrupt")))?;
        let nr = attrs(&rec, &h)
            .filter(|a| a.ty == AT_DATA && a.name_len() == 0)
            .filter_map(|a| a.non_res())
            .find(|nr| nr.lowest_vcn == vcn)
            .ok_or_else(|| ntfs(format!("$MFT data fragment missing from record {no}")))?;
        let n = push_runs(extents, nr.runs, total_clusters)?;
        if nr.highest_vcn.checked_add(1) != vcn.checked_add(n) {
            return Err(ntfs("$MFT runlist does not match its VCN range"));
        }
    }
    Ok(())
}

/// What one record contributes, parsed into reused scratch space.
#[derive(Default)]
struct Parsed {
    has_list: bool,
    /// $STANDARD_INFORMATION: modified FILETIME, file attributes.
    std: Option<(u64, u32)>,
    /// Unnamed $DATA length.
    len: Option<u64>,
    /// Allocated bytes: sum of first fragments, minus sparse runs of attributes not flagged sparse.
    alloc_add: u64,
    alloc_sub: u64,
    /// $FILE_NAMEs: (parent record, namespace, byte range of the UTF-16 name in the record).
    names: Vec<(u64, u8, usize, usize)>,
}

impl Parsed {
    fn parse(&mut self, rec: &[u8], h: &Header, cluster: u64) {
        self.has_list = false;
        self.std = None;
        self.len = None;
        self.alloc_add = 0;
        self.alloc_sub = 0;
        self.names.clear();
        for a in attrs(rec, h) {
            if a.ty == AT_ATTRIBUTE_LIST {
                self.has_list = true;
            }
            if let Some(v) = a.value() {
                match a.ty {
                    AT_STANDARD_INFORMATION => {
                        if let (Some(m), Some(at)) = (u64_at(v, 0x08), u32_at(v, 0x20)) {
                            self.std = Some((m, at));
                        }
                    }
                    AT_FILE_NAME if v.len() >= 0x42 => {
                        let chars = usize::from(v[0x40]);
                        if 0x42 + 2 * chars <= v.len() {
                            // value lies inside `rec`; keep its offset, decode only names we keep
                            let start = v.as_ptr() as usize - rec.as_ptr() as usize + 0x42;
                            let parent = u64_at(v, 0).unwrap_or(0) & REF_MASK;
                            self.names.push((parent, v[0x41], start, start + 2 * chars));
                        }
                    }
                    AT_DATA if a.name_len() == 0 => self.len = Some(v.len() as u64),
                    _ => {}
                }
            } else if let Some(nr) = a.non_res() {
                if nr.lowest_vcn == 0 {
                    if a.ty == AT_DATA && a.name_len() == 0 {
                        self.len = Some(nr.size);
                    }
                    let alloc = if nr.flagged { nr.compressed.unwrap_or(nr.alloc) } else { nr.alloc };
                    self.alloc_add = self.alloc_add.saturating_add(alloc);
                }
                if !nr.flagged {
                    let sparse: u64 = runs(nr.runs).filter(|r| r.lcn.is_none()).map(|r| r.len).sum();
                    self.alloc_sub = self.alloc_sub.saturating_add(sparse.saturating_mul(cluster));
                }
            }
        }
    }
}

/// A file spread over several records, collected until the whole $MFT is read.
#[derive(Default)]
struct Partial {
    /// From the base record: (is_dir, modified, attrs). `None` until the base is read.
    base: Option<(bool, u64, u32)>,
    len: Option<u64>,
    alloc_add: u64,
    alloc_sub: u64,
    /// (source record, parent, namespace, name)
    names: Vec<(u64, u64, u8, String)>,
}

struct Ctx<'s> {
    cluster: u64,
    sink: &'s mut dyn FnMut(Entry),
    parsed: Parsed,
    /// (parent, namespace, name) of the record being emitted
    names: Vec<(u64, u8, String)>,
    partial: HashMap<u64, Partial>,
    next_link: u64,
    stats: Stats,
    entries: u64,
    bytes: u64,
}

impl<'s> Ctx<'s> {
    fn new(cluster: u64, sink: &'s mut dyn FnMut(Entry)) -> Self {
        Ctx {
            cluster,
            sink,
            parsed: Parsed::default(),
            names: Vec::new(),
            partial: HashMap::new(),
            next_link: 0,
            stats: Stats::default(),
            entries: 0,
            bytes: 0,
        }
    }

    fn record(&mut self, no: u64, rec: &mut [u8]) {
        self.stats.records += 1;
        match &rec[..4] {
            b"FILE" => {}
            [0, 0, 0, 0] => return, // never initialized
            _ => {
                self.stats.bad += 1; // "BAAD" (failed multi-sector transfer) or garbage
                return;
            }
        }
        // the flags word sits before the first protected word, so it is valid before fixup
        if u16_at(rec, 0x16).unwrap_or(0) & IN_USE == 0 {
            return;
        }
        if !fixup(rec) {
            self.stats.bad += 1;
            return;
        }
        let Some(h) = header(rec) else {
            self.stats.bad += 1;
            return;
        };
        self.stats.in_use += 1;
        let mut p = std::mem::take(&mut self.parsed);
        p.parse(rec, &h, self.cluster);
        self.add(no, rec, &h, &p);
        self.parsed = p;
    }

    fn add(&mut self, no: u64, rec: &[u8], h: &Header, p: &Parsed) {
        let (modified, attrs) = p.std.unwrap_or((0, 0));
        let is_dir = h.flags & IS_DIR != 0;
        if h.base == 0 && !p.has_list {
            // complete on its own: emit now
            let mut names = std::mem::take(&mut self.names);
            let dos_only = p.names.iter().all(|n| n.1 == NS_DOS);
            for &(parent, ns, a, b) in &p.names {
                if ns != NS_DOS || dos_only {
                    names.push((parent, ns, utf16(&rec[a..b])));
                }
            }
            let alloc = p.alloc_add.saturating_sub(p.alloc_sub);
            self.emit(no, is_dir, modified, attrs, p.len, alloc, &mut names);
            self.names = names;
            return;
        }
        // Spread over several records: collect under the base's full reference.
        let key = if h.base == 0 { no | (u64::from(h.seq) << 48) } else { h.base };
        let part = self.partial.entry(key).or_default();
        if h.base == 0 {
            part.base = Some((is_dir, modified, attrs));
        }
        if p.len.is_some() {
            part.len = p.len;
        }
        part.alloc_add = part.alloc_add.saturating_add(p.alloc_add);
        part.alloc_sub = part.alloc_sub.saturating_add(p.alloc_sub);
        for &(parent, ns, a, b) in &p.names {
            part.names.push((no, parent, ns, utf16(&rec[a..b])));
        }
    }

    /// Emits the files collected from several records (extensions whose base never showed up, or
    /// whose base was reused since, are dropped).
    fn finish(&mut self) {
        let mut parts: Vec<(u64, Partial)> = std::mem::take(&mut self.partial).into_iter().collect();
        parts.sort_unstable_by_key(|&(key, _)| (key & REF_MASK, key));
        let mut names = std::mem::take(&mut self.names);
        for (key, mut part) in parts {
            let Some((is_dir, modified, attrs)) = part.base else { continue };
            let no = key & REF_MASK;
            // base record's names first, then extensions in record order
            part.names.sort_by_key(|n| (n.0 != no, n.0));
            let dos_only = part.names.iter().all(|n| n.2 == NS_DOS);
            names.extend(part.names.into_iter().filter(|n| n.2 != NS_DOS || dos_only).map(|n| (n.1, n.2, n.3)));
            let alloc = part.alloc_add.saturating_sub(part.alloc_sub);
            self.emit(no, is_dir, modified, attrs, part.len, alloc, &mut names);
        }
        self.names = names;
    }

    /// One entry per distinct (parent, name); drains `names`.
    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        no: u64,
        is_dir: bool,
        modified: u64,
        attrs: u32,
        len: Option<u64>,
        alloc: u64,
        names: &mut Vec<(u64, u8, String)>,
    ) {
        let attrs = if is_dir { attrs | attr::DIRECTORY } else { attrs & !attr::DIRECTORY };
        let len = if is_dir { 0 } else { len.unwrap_or(0) };
        let entry =
            |id, parent, name, file_key| Entry { id, parent, name, is_dir, len, alloc, modified, attrs, file_key };
        if no == ROOT {
            // its $FILE_NAME is "." in itself; the tree wants ""
            names.clear();
            (self.sink)(entry(ROOT, ROOT, String::new(), None));
            self.entries += 1;
            self.bytes += alloc;
            return;
        }
        // hard links: drop repeats of the same (parent, name) (e.g. POSIX + Win32 of one link)
        let mut i = 1;
        while i < names.len() {
            if names[..i].iter().any(|n| n.0 == names[i].0 && n.2 == names[i].2) {
                names.remove(i);
            } else {
                i += 1;
            }
        }
        let key = (names.len() > 1).then_some(no);
        for (i, (parent, _, name)) in names.drain(..).enumerate() {
            let id = if i == 0 {
                self.bytes += alloc;
                no
            } else {
                self.next_link += 1;
                LINK_ID_BASE | (self.next_link - 1)
            };
            (self.sink)(entry(id, parent, name, key));
            self.entries += 1;
        }
    }
}
