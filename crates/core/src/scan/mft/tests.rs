//! Tests over synthetic NTFS volumes built in memory: a boot sector, an $MFT laid out over chosen
//! runs, and FILE records written with real fixups. `entries_of` is the entry point for fixture
//! images too (decode one with `image::decode`, pass the `Image`).

use super::record::{self, Run, AT_ATTRIBUTE_LIST, AT_DATA, AT_FILE_NAME, AT_STANDARD_INFORMATION, IN_USE, IS_DIR};
use super::*;
use crate::scan::attr::{COMPRESSED, DIRECTORY, HIDDEN, REPARSE, SPARSE, SYSTEM};

const ARCHIVE: u32 = 0x20;

const AT_INDEX_ROOT: u32 = 0x90;
const AT_INDEX_ALLOCATION: u32 = 0xA0;
const AT_BITMAP: u32 = 0xB0;

/// Reads a whole volume / image, every entry in emission order.
pub(crate) fn entries_of(image: &mut dyn ReadAt) -> Vec<Entry> {
    read_all(image).0
}

pub(crate) fn read_all(image: &mut dyn ReadAt) -> (Vec<Entry>, Stats, Vec<Progress>) {
    let mut out = Vec::new();
    let mut prog = Vec::new();
    let stats = read(image, &mut |e| out.push(e), &mut |p| prog.push(p)).expect("mft read");
    (out, stats, prog)
}

// ---------------------------------------------------------------------------------------------
// builder

fn le16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn le32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn le64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn align8(n: usize) -> usize {
    n.div_ceil(8) * 8
}
fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Encodes a runlist; `lcn` absolute (the encoder makes the deltas).
fn runlist(runs: &[(u64, Option<u64>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev = 0i64;
    for &(len, lcn) in runs {
        let lb = len.to_le_bytes();
        let ls = 8 - lb.iter().rev().take_while(|&&b| b == 0).count().min(7);
        let mut field = lb[..ls].to_vec();
        let mut os = 0;
        if let Some(lcn) = lcn {
            let delta = lcn as i64 - prev;
            prev = lcn as i64;
            os = (1..=8).find(|&n| n == 8 || (-(1i64 << (8 * n - 1))..(1i64 << (8 * n - 1))).contains(&delta)).unwrap();
            field.extend_from_slice(&delta.to_le_bytes()[..os]);
        }
        out.push(((os as u8) << 4) | ls as u8);
        out.extend(field);
    }
    out.push(0);
    out
}

fn resident(ty: u32, name: &str, value: &[u8]) -> Vec<u8> {
    let n = utf16le(name);
    let voff = align8(0x18 + n.len());
    let len = align8(voff + value.len());
    let mut a = vec![0u8; len];
    le32(&mut a, 0, ty);
    le32(&mut a, 4, len as u32);
    a[9] = (n.len() / 2) as u8;
    le16(&mut a, 0x0A, 0x18);
    le32(&mut a, 0x10, value.len() as u32);
    le16(&mut a, 0x14, voff as u16);
    a[0x18..0x18 + n.len()].copy_from_slice(&n);
    a[voff..voff + value.len()].copy_from_slice(value);
    a
}

/// A non-resident attribute fragment. `compressed: Some` writes the long (0x48) header.
#[allow(clippy::too_many_arguments)]
fn non_resident(
    ty: u32,
    name: &str,
    flags: u16,
    vcns: (u64, u64),
    alloc: u64,
    size: u64,
    compressed: Option<u64>,
    runs: &[(u64, Option<u64>)],
) -> Vec<u8> {
    let n = utf16le(name);
    let hdr = if compressed.is_some() { 0x48 } else { 0x40 };
    let rl = runlist(runs);
    let roff = align8(hdr + n.len());
    let len = align8(roff + rl.len());
    let mut a = vec![0u8; len];
    le32(&mut a, 0, ty);
    le32(&mut a, 4, len as u32);
    a[8] = 1;
    a[9] = (n.len() / 2) as u8;
    le16(&mut a, 0x0A, hdr as u16);
    le16(&mut a, 0x0C, flags);
    le64(&mut a, 0x10, vcns.0);
    le64(&mut a, 0x18, vcns.1);
    le16(&mut a, 0x20, roff as u16);
    a[0x22] = if flags & 0xFF != 0 { 4 } else { 0 };
    le64(&mut a, 0x28, alloc);
    le64(&mut a, 0x30, size);
    le64(&mut a, 0x38, size);
    if let Some(c) = compressed {
        le64(&mut a, 0x40, c);
    }
    a[hdr..hdr + n.len()].copy_from_slice(&n);
    a[roff..roff + rl.len()].copy_from_slice(&rl);
    a
}

fn std_info(modified: u64, attrs: u32) -> Vec<u8> {
    let mut v = vec![0u8; 0x48];
    le64(&mut v, 0x00, modified - 7);
    le64(&mut v, 0x08, modified);
    le64(&mut v, 0x10, modified + 1);
    le64(&mut v, 0x18, modified + 2);
    le32(&mut v, 0x20, attrs);
    resident(AT_STANDARD_INFORMATION, "", &v)
}

fn file_name(parent: u64, ns: u8, name: &str) -> Vec<u8> {
    let n = utf16le(name);
    let mut v = vec![0u8; 0x42 + n.len()];
    le64(&mut v, 0, parent | (1 << 48)); // sequence in the high bits must be masked off
    v[0x40] = (n.len() / 2) as u8;
    v[0x41] = ns;
    v[0x42..].copy_from_slice(&n);
    resident(AT_FILE_NAME, "", &v)
}

/// $ATTRIBUTE_LIST value: (type, starting vcn, record).
fn attr_list_value(entries: &[(u32, u64, u64)]) -> Vec<u8> {
    let mut v = Vec::new();
    for &(ty, vcn, rec) in entries {
        let mut e = vec![0u8; 0x20];
        le32(&mut e, 0, ty);
        le16(&mut e, 4, 0x20);
        e[7] = 0x1A;
        le64(&mut e, 8, vcn);
        le64(&mut e, 0x10, rec | (1 << 48));
        v.extend(e);
    }
    v
}

#[derive(Clone)]
struct Rec {
    no: u64,
    flags: u16,
    seq: u16,
    base: u64,
    attrs: Vec<Vec<u8>>,
}

impl Rec {
    fn file(no: u64) -> Rec {
        Rec { no, flags: IN_USE, seq: 1, base: 0, attrs: Vec::new() }
    }
    fn dir(no: u64) -> Rec {
        Rec { flags: IN_USE | IS_DIR, ..Rec::file(no) }
    }
    /// An extension record of `base` (record number, base's sequence).
    fn ext(no: u64, base: u64, seq: u16) -> Rec {
        Rec { base: base | (u64::from(seq) << 48), ..Rec::file(no) }
    }
    fn a(mut self, attr: Vec<u8>) -> Rec {
        self.attrs.push(attr);
        self
    }
    fn std(self, modified: u64, attrs: u32) -> Rec {
        self.a(std_info(modified, attrs))
    }
    fn name(self, parent: u64, ns: u8, name: &str) -> Rec {
        self.a(file_name(parent, ns, name))
    }
    fn data(self, len: usize) -> Rec {
        self.a(resident(AT_DATA, "", &vec![0xAB; len]))
    }

    /// Record bytes with the update sequence applied.
    fn bytes(&self, rs: usize) -> Vec<u8> {
        let mut r = vec![0u8; rs];
        let cnt = rs / 512 + 1;
        r[..4].copy_from_slice(b"FILE");
        le16(&mut r, 4, 0x30);
        le16(&mut r, 6, cnt as u16);
        le16(&mut r, 0x10, self.seq);
        le16(&mut r, 0x12, 1);
        let first = align8(0x30 + 2 * cnt);
        le16(&mut r, 0x14, first as u16);
        le16(&mut r, 0x16, self.flags);
        le32(&mut r, 0x1C, rs as u32);
        le64(&mut r, 0x20, self.base);
        le32(&mut r, 0x2C, self.no as u32);
        let mut p = first;
        for a in &self.attrs {
            r[p..p + a.len()].copy_from_slice(a);
            p += a.len();
        }
        le32(&mut r, p, 0xFFFF_FFFF);
        le32(&mut r, 0x18, (p + 8) as u32);
        let usn = 0x0007u16.to_le_bytes();
        r[0x30..0x32].copy_from_slice(&usn);
        for i in 1..cnt {
            let pos = i * 512 - 2;
            r.copy_within(pos..pos + 2, 0x30 + 2 * i);
            r[pos..pos + 2].copy_from_slice(&usn);
        }
        r
    }
}

/// A volume: boot sector + an $MFT spread over `mft` runs.
#[derive(Clone)]
struct Vol {
    bytes: Vec<u8>,
    cluster: usize,
    rs: usize,
    mft: Vec<(u64, u64)>, // (lcn, clusters)
}

impl Vol {
    /// `spc` sectors (512 B) per cluster, record size `rs`, `clusters` in all.
    fn new(spc: u8, rs: usize, clusters: u64, mft: &[(u64, u64)]) -> Vol {
        let cluster = 512 * spc as usize;
        let mut bytes = vec![0u8; clusters as usize * cluster];
        let b = &mut bytes[..512];
        b[0..3].copy_from_slice(&[0xEB, 0x52, 0x90]);
        b[3..11].copy_from_slice(b"NTFS    ");
        le16(b, 0x0B, 512);
        b[0x0D] = spc;
        le64(b, 0x28, clusters * u64::from(spc) - 1); // last sector holds the backup boot sector
        le64(b, 0x30, mft[0].0);
        le64(b, 0x38, clusters / 2);
        b[0x40] = if rs >= cluster { (rs / cluster) as u8 } else { (-(rs.trailing_zeros() as i8)) as u8 };
        b[0x44] = 1;
        b[510] = 0x55;
        b[511] = 0xAA;
        Vol { bytes, cluster, rs, mft: mft.to_vec() }
    }

    /// Byte offset on the volume of $MFT byte `off`.
    fn phys(&self, off: usize) -> usize {
        let (mut vcn, c) = (off / self.cluster, off % self.cluster);
        for &(lcn, len) in &self.mft {
            if (vcn as u64) < len {
                return (lcn as usize + vcn) * self.cluster + c;
            }
            vcn -= len as usize;
        }
        panic!("$MFT byte {off} not mapped");
    }

    fn put_bytes(&mut self, no: u64, rec: &[u8]) {
        // byte by byte through the mapping: records may straddle runs when clusters are small
        for (i, &b) in rec.iter().enumerate() {
            let p = self.phys(no as usize * self.rs + i);
            self.bytes[p] = b;
        }
    }

    fn put(&mut self, rec: &Rec) {
        let b = rec.bytes(self.rs);
        self.put_bytes(rec.no, &b);
    }

    fn mft_runs(&self) -> Vec<(u64, Option<u64>)> {
        self.mft.iter().map(|&(lcn, len)| (len, Some(lcn))).collect()
    }

    fn mft_bytes(&self) -> u64 {
        self.mft.iter().map(|m| m.1).sum::<u64>() * self.cluster as u64
    }
}

// FILETIMEs
const T0: u64 = 130_000_000_000_000_000;
const T1: u64 = 133_000_000_000_000_000;
const T2: u64 = 133_100_000_000_000_000;
const T3: u64 = 133_200_000_000_000_000;
const T4: u64 = 133_300_000_000_000_000;
const T5: u64 = 133_400_000_000_000_000;

const K4: u64 = 4096;

/// The main fixture: 4 KiB clusters, 1 KiB records, a 64-record $MFT in three runs (the third
/// before the second on disk: a negative LCN delta).
fn sample() -> Vol {
    let mut v = Vol::new(8, 1024, 512, &[(16, 4), (40, 8), (30, 4)]);
    let mft_runs = v.mft_runs();
    let mb = v.mft_bytes();
    v.put(
        &Rec::file(0)
            .std(T0, HIDDEN | SYSTEM)
            .name(5, 3, "$MFT")
            .a(non_resident(AT_DATA, "", 0, (0, 15), mb, mb, None, &mft_runs))
            .a(non_resident(AT_BITMAP, "", 0, (0, 0), K4, 8, None, &[(1, Some(60))])),
    );
    v.put(
        &Rec::dir(5)
            .std(T1, HIDDEN | SYSTEM)
            .name(5, 3, ".")
            .a(resident(AT_INDEX_ROOT, "$I30", &[0; 32]))
            .a(non_resident(AT_INDEX_ALLOCATION, "$I30", 0, (0, 0), K4, K4, None, &[(1, Some(61))]))
            .a(resident(AT_BITMAP, "$I30", &[1, 0, 0, 0, 0, 0, 0, 0])),
    );
    // $BadClus:$Bad: not flagged sparse, one sparse run over the whole volume → nothing allocated
    v.put(&Rec::file(8).std(T0, HIDDEN | SYSTEM).name(5, 3, "$BadClus").data(0).a(non_resident(
        AT_DATA,
        "$Bad",
        0,
        (0, 511),
        512 * K4,
        512 * K4,
        None,
        &[(512, None)],
    )));
    v.put(&Rec::dir(16).std(T2, HIDDEN).name(5, 3, "Users").a(resident(AT_INDEX_ROOT, "$I30", &[0; 32])));
    v.put(&Rec::file(17).std(T3, ARCHIVE).name(16, 1, "readme.txt").name(16, 2, "README.TXT").data(123));
    v.put(
        &Rec::file(18)
            .std(T3, ARCHIVE)
            .name(5, 3, "big.bin")
            .a(non_resident(AT_DATA, "", 0, (0, 2), 3 * K4, 10_000, None, &[(3, Some(100))]))
            .a(non_resident(AT_DATA, "Zone.Identifier", 0, (0, 0), K4, 26, None, &[(1, Some(103))])),
    );
    v.put(&Rec::file(19).std(T3, ARCHIVE | COMPRESSED).name(16, 1, "c.log").a(non_resident(
        AT_DATA,
        "",
        0x0001,
        (0, 15),
        16 * K4,
        60_000,
        Some(4 * K4),
        &[(4, Some(110)), (12, None)],
    )));
    v.put(&Rec::file(20).std(T3, ARCHIVE | SPARSE).name(5, 1, "s.img").a(non_resident(
        AT_DATA,
        "",
        0x8000,
        (0, 255),
        256 * K4,
        256 * K4,
        Some(2 * K4),
        &[(1, Some(120)), (254, None), (1, Some(121))],
    )));
    // hard link: two names in different folders (+ DOS name, + a repeat of one pair in POSIX)
    v.put(
        &Rec::file(21)
            .std(T4, ARCHIVE)
            .name(16, 1, "a long name.txt")
            .name(16, 2, "ALONGN~1.TXT")
            .name(5, 0, "b.txt")
            .name(5, 1, "b.txt")
            .data(10),
    );
    v.put(&Rec { flags: 0, ..Rec::file(22).std(T4, 0).name(5, 1, "deleted.txt").data(1) });
    let mut torn = Rec::file(23).std(T4, 0).name(5, 1, "torn.txt").bytes(1024);
    torn[1022] ^= 0xFF; // second stride's check word no longer matches the USN
    v.put_bytes(23, &torn);
    // file 27 (sequence 3) spread over records 24 and 26; record 28 is a stale extension (seq 2)
    v.put(&Rec::ext(24, 27, 3).name(16, 1, "frag link.dat").a(non_resident(
        AT_DATA,
        "",
        0,
        (0, 0),
        2 * K4,
        5000,
        None,
        &[(1, Some(130))],
    )));
    v.put(&Rec::ext(26, 27, 3).a(non_resident(AT_DATA, "", 0, (1, 1), 0, 0, None, &[(1, Some(140))])));
    v.put(
        &Rec { seq: 3, ..Rec::file(27) }
            .std(T4, ARCHIVE)
            .a(resident(
                AT_ATTRIBUTE_LIST,
                "",
                &attr_list_value(&[(0x10, 0, 27), (0x30, 0, 27), (0x30, 0, 24), (0x80, 0, 24), (0x80, 1, 26)]),
            ))
            .name(5, 1, "frag.dat"),
    );
    v.put(&Rec::ext(28, 27, 2).name(5, 1, "stale.dat").data(99));
    v.put(
        &Rec::dir(29)
            .std(T5, 0)
            .name(16, 1, "cache")
            .a(resident(AT_INDEX_ROOT, "$I30", &[0; 32]))
            .a(non_resident(AT_INDEX_ALLOCATION, "$I30", 0, (0, 1), 2 * K4, 2 * K4, None, &[(2, Some(150))]))
            .a(resident(AT_BITMAP, "$I30", &[3, 0, 0, 0, 0, 0, 0, 0])),
    );
    // an attribute claiming 64 KiB inside a 1 KiB record: the walk stops there, the rest is kept
    let mut broken = resident(AT_DATA, "", &[0; 8]);
    le32(&mut broken, 4, 0x10000);
    v.put(&Rec::file(30).std(T5, ARCHIVE).name(5, 1, "trunc.txt").a(broken));
    v.put(&Rec::file(31).std(T5, ARCHIVE).name(16, 0, "Makefile").data(0));
    let mut baad = Rec::file(33).name(5, 1, "baad").bytes(1024);
    baad[..4].copy_from_slice(b"BAAD");
    v.put_bytes(33, &baad);
    v.put(&Rec::file(40).std(T5, ARCHIVE).name(5, 1, "far.txt").data(1));
    v.put(&Rec::file(50).std(T5, ARCHIVE).name(29, 1, "last.txt").data(2));
    // a junction: a folder with the reparse attribute, std-info carries the bit, not the folder bit
    v.put(&Rec::dir(51).std(T5, REPARSE).name(5, 1, "link").a(resident(0xC0, "", &[0; 16])));
    // a file whose std-info wrongly claims the folder bit: the record header wins
    v.put(&Rec::file(52).std(T5, ARCHIVE | DIRECTORY).name(5, 1, "notdir").data(3));
    v
}

#[allow(clippy::too_many_arguments)]
fn e(id: u64, parent: u64, name: &str, is_dir: bool, len: u64, alloc: u64, modified: u64, attrs: u32) -> Entry {
    Entry { id, parent, name: name.into(), is_dir, len, alloc, modified, attrs, file_key: None }
}

fn keyed(mut e: Entry, key: u64) -> Entry {
    e.file_key = Some(key);
    e
}

const L: u64 = LINK_ID_BASE;

fn sample_expected() -> Vec<Entry> {
    let hs = HIDDEN | SYSTEM;
    vec![
        e(0, 5, "$MFT", false, 64 * 1024, 64 * 1024 + K4, T0, hs),
        e(5, 5, "", true, 0, K4, T1, hs | DIRECTORY),
        e(8, 5, "$BadClus", false, 0, 0, T0, hs),
        e(16, 5, "Users", true, 0, 0, T2, HIDDEN | DIRECTORY),
        e(17, 16, "readme.txt", false, 123, 0, T3, ARCHIVE),
        e(18, 5, "big.bin", false, 10_000, 4 * K4, T3, ARCHIVE),
        e(19, 16, "c.log", false, 60_000, 4 * K4, T3, ARCHIVE | COMPRESSED),
        e(20, 5, "s.img", false, 256 * K4, 2 * K4, T3, ARCHIVE | SPARSE),
        keyed(e(21, 16, "a long name.txt", false, 10, 0, T4, ARCHIVE), 21),
        keyed(e(L, 5, "b.txt", false, 10, 0, T4, ARCHIVE), 21),
        e(29, 16, "cache", true, 0, 2 * K4, T5, DIRECTORY),
        e(30, 5, "trunc.txt", false, 0, 0, T5, ARCHIVE),
        e(31, 16, "Makefile", false, 0, 0, T5, ARCHIVE),
        e(40, 5, "far.txt", false, 1, 0, T5, ARCHIVE),
        e(50, 29, "last.txt", false, 2, 0, T5, ARCHIVE),
        e(51, 5, "link", true, 0, 0, T5, REPARSE | DIRECTORY),
        e(52, 5, "notdir", false, 3, 0, T5, ARCHIVE),
        // spread over records: emitted at the end, base's name first
        keyed(e(27, 5, "frag.dat", false, 5000, 2 * K4, T4, ARCHIVE), 27),
        keyed(e(L + 1, 16, "frag link.dat", false, 5000, 2 * K4, T4, ARCHIVE), 27),
    ]
}

// ---------------------------------------------------------------------------------------------
// tests

#[test]
fn sample_volume_entries_exact() {
    let v = sample();
    let (entries, stats, prog) = read_all(&mut &v.bytes[..]);
    assert_eq!(entries, sample_expected());
    // in use: 0 5 8 16-21 24 26-31 40 50-52; bad: 23 (torn), 33 (BAAD)
    assert_eq!(stats, Stats { records: 64, in_use: 20, bad: 2 });
    let bytes = sample_expected().iter().filter(|e| e.id < L).map(|e| e.alloc).sum();
    assert_eq!(prog.last(), Some(&Progress { entries: 19, bytes, done: 64, total: 64 }));
}

#[test]
fn boot_sector_fields() {
    let v = sample();
    let b = parse_boot(&v.bytes[..512]).unwrap();
    assert_eq!(
        b,
        Boot { bytes_per_sector: 512, bytes_per_cluster: 4096, total_sectors: 4095, mft_lcn: 16, record_size: 1024 }
    );
    assert_eq!(b.total_clusters(), 511);
}

#[test]
fn boot_sector_encodings() {
    let mut s = sample().bytes[..512].to_vec();
    // 0xF8 = 2^8 sectors per cluster = 128 KiB clusters (beyond the 0x80 = 64 KiB plain limit)
    s[0x0D] = 0xF8;
    le64(&mut s, 0x28, 1 << 30);
    let b = parse_boot(&s).unwrap();
    assert_eq!(b.bytes_per_cluster, 128 << 10);
    // positive clusters-per-record: 1 cluster of 4 KiB with 4 KiB sectors
    let mut s4 = sample().bytes[..512].to_vec();
    le16(&mut s4, 0x0B, 4096);
    s4[0x0D] = 1;
    s4[0x40] = 1;
    let b = parse_boot(&s4).unwrap();
    assert_eq!((b.bytes_per_cluster, b.record_size), (4096, 4096));

    let bad = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut s = sample().bytes[..512].to_vec();
        f(&mut s);
        assert!(matches!(parse_boot(&s), Err(Error::Ntfs(_))), "accepted {s:?}");
    };
    bad(&|s| s[3..11].copy_from_slice(b"EXFAT   "));
    bad(&|s| s[511] = 0);
    bad(&|s| le16(s, 0x0B, 0));
    bad(&|s| le16(s, 0x0B, 1000));
    bad(&|s| s[0x0D] = 0);
    bad(&|s| s[0x0D] = 3);
    bad(&|s| s[0x0D] = 0xE0); // 2^32 sectors
    bad(&|s| le64(s, 0x28, 0));
    bad(&|s| le64(s, 0x30, 1 << 40)); // $MFT beyond the end
    bad(&|s| s[0x40] = 0);
    bad(&|s| s[0x40] = 0xE0); // 2^32 bytes
    bad(&|s| le64(s, 0x28, u64::MAX / 256)); // more bytes than u64 holds
    assert!(parse_boot(&[0u8; 100]).is_err());
}

#[test]
fn record_size_code_bounds() {
    let mut s = sample().bytes[..512].to_vec();
    s[0x40] = 0xF0; // 2^16 = 64 KiB: the largest accepted
    assert_eq!(parse_boot(&s).unwrap().record_size, 64 << 10);
    s[0x40] = 0xEF; // 2^17
    assert!(parse_boot(&s).is_err());
    s[0x40] = 0x80; // -128
    assert!(parse_boot(&s).is_err());
}

#[test]
fn fixup_and_header() {
    let mut r = Rec::file(7).std(T0, 0).name(5, 1, "x").bytes(1024);
    assert_eq!(&r[510..512], &[7, 0]);
    assert!(record::fixup(&mut r));
    assert_eq!(&r[510..512], &[0, 0]); // original bytes restored
    let h = record::header(&r).unwrap();
    assert_eq!((h.flags, h.seq, h.base, h.first_attr), (IN_USE, 1, 0, 0x38));

    let mut r = Rec::file(7).bytes(1024);
    le16(&mut r, 6, 2); // wrong count for 1 KiB
    assert!(!record::fixup(&mut r));
    let mut r = Rec::file(7).bytes(1024);
    le16(&mut r, 4, 0x1FE); // array overlapping the protected word
    assert!(!record::fixup(&mut r));
}

#[test]
fn runlist_decoding() {
    let rl = runlist(&[(4, Some(16)), (8, Some(40)), (3, None), (4, Some(30)), (0x1_0000, Some(0x12_3456))]);
    let got: Vec<Run> = record::runs(&rl).collect();
    assert_eq!(
        got,
        vec![
            Run { len: 4, lcn: Some(16) },
            Run { len: 8, lcn: Some(40) },
            Run { len: 3, lcn: None },
            Run { len: 4, lcn: Some(30) },
            Run { len: 0x1_0000, lcn: Some(0x12_3456) },
        ]
    );
    // negative result, missing terminator, oversized fields
    for bad in
        [&[0x11, 1, 0x80, 0][..], &[0x11, 4, 16][..], &[0x19, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1][..], &[0x10, 5, 0][..]]
    {
        let mut it = record::runs(bad);
        while it.next().is_some() {}
        assert!(it.bad, "{bad:?}");
    }
}

/// $MFT's $DATA is fragmented beyond record 0: an attribute list points to a fragment held by
/// extension record 12 (inside the first run). Records in the later runs must still be read.
fn mft_with_list(list_resident: bool) -> Vol {
    let mut v = Vol::new(8, 1024, 512, &[(16, 4), (40, 8), (30, 4)]);
    let mb = v.mft_bytes();
    let list = attr_list_value(&[(0x10, 0, 0), (0x30, 0, 0), (0x80, 0, 0), (0x80, 4, 12), (0xB0, 0, 0)]);
    let list_attr = if list_resident {
        resident(AT_ATTRIBUTE_LIST, "", &list)
    } else {
        // the list itself lives in cluster 70
        v.bytes[70 * 4096..70 * 4096 + list.len()].copy_from_slice(&list);
        non_resident(AT_ATTRIBUTE_LIST, "", 0, (0, 0), K4, list.len() as u64, None, &[(1, Some(70))])
    };
    v.put(
        &Rec::file(0)
            .std(T0, HIDDEN | SYSTEM)
            .a(list_attr)
            .name(5, 3, "$MFT")
            .a(non_resident(AT_DATA, "", 0, (0, 3), mb, mb, None, &[(4, Some(16))]))
            .a(non_resident(AT_BITMAP, "", 0, (0, 0), K4, 8, None, &[(1, Some(60))])),
    );
    v.put(&Rec::ext(12, 0, 1).a(non_resident(AT_DATA, "", 0, (4, 15), 0, 0, None, &[(8, Some(40)), (4, Some(30))])));
    v.put(&Rec::dir(5).std(T1, 0).name(5, 3, "."));
    v.put(&Rec::file(40).std(T2, 0).name(5, 1, "in run two").data(1));
    v.put(&Rec::file(60).std(T2, 0).name(5, 1, "in run three").data(2));
    v
}

#[test]
fn mft_data_continued_in_extension_record() {
    for resident in [true, false] {
        let v = mft_with_list(resident);
        let list_alloc = if resident { 0 } else { K4 };
        let (entries, stats, _) = read_all(&mut &v.bytes[..]);
        assert_eq!(
            entries,
            vec![
                e(5, 5, "", true, 0, 0, T1, DIRECTORY),
                e(40, 5, "in run two", false, 1, 0, T2, 0),
                e(60, 5, "in run three", false, 2, 0, T2, 0),
                e(0, 5, "$MFT", false, 64 * 1024, 64 * 1024 + K4 + list_alloc, T0, HIDDEN | SYSTEM),
            ],
            "resident list: {resident}"
        );
        assert_eq!(stats, Stats { records: 64, in_use: 5, bad: 0 });
    }
}

#[test]
fn records_straddling_runs_with_small_clusters() {
    // 512 B clusters, 1 KiB records, runs of odd cluster counts: records cross run boundaries
    let mft = [(40, 3), (100, 5), (60, 7), (200, 1)]; // 16 clusters = 8 records
    let mut v = Vol::new(1, 1024, 400, &mft);
    let runs = v.mft_runs();
    let mb = v.mft_bytes();
    v.put(&Rec::file(0).std(T0, 0).name(5, 3, "$MFT").a(non_resident(AT_DATA, "", 0, (0, 15), mb, mb, None, &runs)));
    v.put(&Rec::dir(5).std(T1, 0).name(5, 3, "."));
    for no in [1, 2, 3, 4, 6, 7] {
        v.put(&Rec::file(no).std(T2, 0).name(5, 1, &format!("f{no}")).data(no as usize));
    }
    let (entries, stats, _) = read_all(&mut &v.bytes[..]);
    let mut want = vec![e(0, 5, "$MFT", false, mb, mb, T0, 0)];
    for no in [1, 2, 3, 4, 5, 6, 7] {
        want.push(if no == 5 {
            e(5, 5, "", true, 0, 0, T1, DIRECTORY)
        } else {
            e(no, 5, &format!("f{no}"), false, no, 0, T2, 0)
        });
    }
    assert_eq!(entries, want);
    assert_eq!(stats, Stats { records: 8, in_use: 8, bad: 0 });
}

#[test]
fn progress_every_4096_records() {
    // 4 KiB records = 4 KiB clusters: 5000 records, mostly never initialized
    let mut v = Vol::new(8, 4096, 5100, &[(10, 5000)]);
    let runs = v.mft_runs();
    let mb = v.mft_bytes();
    v.put(&Rec::file(0).std(T0, 0).name(5, 3, "$MFT").a(non_resident(AT_DATA, "", 0, (0, 4999), mb, mb, None, &runs)));
    v.put(&Rec::dir(5).std(T1, 0).name(5, 3, "."));
    v.put(&Rec::file(4999).std(T2, 0).name(5, 1, "last").data(1));
    let (entries, stats, prog) = read_all(&mut &v.bytes[..]);
    assert_eq!(entries.len(), 3);
    assert_eq!(stats, Stats { records: 5000, in_use: 3, bad: 0 });
    assert_eq!(
        prog,
        vec![
            Progress { entries: 2, bytes: mb, done: 4096, total: 5000 },
            Progress { entries: 3, bytes: mb, done: 5000, total: 5000 },
        ]
    );
}

#[test]
fn not_ntfs_and_corrupt_record_zero() {
    let mut v = sample();
    v.bytes[3] = b'X';
    assert!(matches!(read(&mut &v.bytes[..], &mut |_| {}, &mut |_| {}), Err(Error::Ntfs(_))));
    let mut v = sample();
    let p = v.phys(510);
    v.bytes[p] ^= 1; // record 0's fixup breaks
    assert!(matches!(read(&mut &v.bytes[..], &mut |_| {}, &mut |_| {}), Err(Error::Ntfs(_))));
    // a volume shorter than its $MFT: an I/O error, not a panic
    let v = sample();
    assert!(matches!(read(&mut &v.bytes[..40 * 4096], &mut |_| {}, &mut |_| {}), Err(Error::Io { .. })));
}

/// Tiny deterministic PRNG (no crate).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn garbage_never_panics() {
    let base = sample();
    let mut rng = Lcg(42);
    // 1. random bit flips anywhere in the $MFT (record 0 included)
    for _ in 0..300 {
        let mut v = base.clone();
        for _ in 0..1 + rng.next() % 40 {
            let off = (rng.next() % (64 * 1024)) as usize;
            let p = v.phys(off);
            v.bytes[p] ^= 1 << (rng.next() % 8);
        }
        let _ = read(&mut &v.bytes[..], &mut |_| {}, &mut |_| {});
    }
    // 2. random records that pass the magic / in-use / fixup gates, so attributes get parsed
    for _ in 0..200 {
        let mut v = base.clone();
        for no in 1..64u64 {
            let mut r: Vec<u8> = (0..1024).map(|_| rng.next() as u8).collect();
            r[..4].copy_from_slice(b"FILE");
            le16(&mut r, 4, 0x30);
            le16(&mut r, 6, 3);
            le16(&mut r, 0x14, 0x38 + (rng.next() % 64) as u16);
            r[0x16] |= 1;
            if rng.next().is_multiple_of(2) {
                le32(&mut r, 0x18, 0x38 + (rng.next() % 1000) as u32);
            }
            for i in 1..3 {
                r.copy_within(0x30..0x32, i * 512 - 2);
            }
            v.put_bytes(no, &r);
        }
        let _ = read(&mut &v.bytes[..], &mut |_| {}, &mut |_| {});
    }
}

#[test]
fn image_round_trip() {
    let v = sample();
    let mut enc = Vec::new();
    image::encode(&mut &v.bytes[..], v.bytes.len() as u64, &mut enc).unwrap();
    assert!(enc.len() < v.bytes.len() / 10, "mostly zero blocks should shrink: {}", enc.len());
    let mut img = image::decode(&enc).unwrap();
    assert_eq!(img.bytes, v.bytes);
    assert_eq!(entries_of(&mut img), sample_expected());

    // a 0xFF block is a fill block too; a mixed one is stored whole
    let mut odd = vec![0xFFu8; 3 * image::BLOCK];
    odd[2 * image::BLOCK + 5] = 1;
    let mut enc2 = Vec::new();
    image::encode(&mut &odd[..], odd.len() as u64, &mut enc2).unwrap();
    assert_eq!(enc2.len(), 16 + 2 + 2 + 1 + image::BLOCK);
    assert_eq!(image::decode(&enc2).unwrap().bytes, odd);

    assert!(image::encode(&mut &odd[..], 100, &mut Vec::new()).is_err());
    assert!(image::decode(b"NOTANIMG").is_err());
    assert!(image::decode(&enc2[..enc2.len() - 1]).is_err());
    let mut trailing = enc2.clone();
    trailing.push(0);
    assert!(image::decode(&trailing).is_err());
    let mut bad_tag = enc2.clone();
    bad_tag[16] = 9;
    assert!(image::decode(&bad_tag).is_err());
}
