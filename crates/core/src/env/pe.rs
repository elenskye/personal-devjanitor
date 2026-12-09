//! A program's version resource (RT_VERSION), read without running it: DOS / PE headers, the section
//! table, the resource directory down to RT_VERSION, then VS_FIXEDFILEINFO and the StringFileInfo strings.
//! Only those few small pieces are read (never the whole file); anything malformed gives `None`.
//!
//! [`build`] writes a minimal PE carrying such a resource (tests, and the sandbox's fake programs).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const RT_VERSION: u32 = 16;
/// Caps against garbage: header offset, resource tree depth entries, version block size.
const MAX_LFANEW: u32 = 1 << 20;
const MAX_ENTRIES: usize = 4096;
const MAX_VERSION_BLOCK: u32 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExeVersion {
    /// VS_FIXEDFILEINFO's product version (major, minor, build, revision).
    pub fixed_product: Option<[u16; 4]>,
    pub fixed_file: Option<[u16; 4]>,
    /// StringFileInfo `ProductVersion` / `FileVersion` (first string table that has them).
    pub product: Option<String>,
    pub file: Option<String>,
}

impl ExeVersion {
    /// The version people know: `ProductVersion` cut to its leading numbers (`2.52.0.windows.1` → `2.52.0`,
    /// `4.53.0 (211793)` → `4.53.0`), else the fixed product version; at most three parts.
    pub fn best(&self) -> Option<String> {
        let from_str = |s: &Option<String>| s.as_deref().and_then(leading_version);
        from_str(&self.product)
            .or_else(|| self.fixed_product.filter(|v| v.iter().any(|&x| x != 0)).map(|v| clip3(&dotted(&v))))
            .or_else(|| from_str(&self.file))
    }
}

fn dotted(v: &[u16; 4]) -> String {
    format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
}

fn clip3(s: &str) -> String {
    s.split('.').take(3).collect::<Vec<_>>().join(".")
}

/// The leading `1.2.3` of a version string (at most three parts); `None` if it doesn't start with a digit.
pub fn leading_version(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let head = s[..end].trim_matches('.');
    (!head.is_empty() && head.starts_with(|c: char| c.is_ascii_digit())).then(|| clip3(head))
}

/// The version resource of the program at `path`.
pub fn read(path: &Path) -> Option<ExeVersion> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    parse(&mut |off, n| {
        if off.checked_add(n as u64)? > len {
            return None;
        }
        f.seek(SeekFrom::Start(off)).ok()?;
        let mut buf = vec![0; n];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    })
}

/// [`read`] over bytes in memory.
pub fn parse_bytes(data: &[u8]) -> Option<ExeVersion> {
    parse(&mut |off, n| {
        let start = usize::try_from(off).ok()?;
        data.get(start..start.checked_add(n)?).map(<[u8]>::to_vec)
    })
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// `read(offset, len)` gives exactly `len` bytes at a file offset, or `None`.
fn parse(read: &mut dyn FnMut(u64, usize) -> Option<Vec<u8>>) -> Option<ExeVersion> {
    let dos = read(0, 64)?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let lfanew = u32_at(&dos, 0x3c)?;
    if lfanew > MAX_LFANEW {
        return None;
    }
    let coff = read(lfanew as u64, 24)?;
    if &coff[..4] != b"PE\0\0" {
        return None;
    }
    let sections = u16_at(&coff, 6)? as usize;
    let opt_size = u16_at(&coff, 20)? as usize;
    let opt = read(lfanew as u64 + 24, opt_size)?;
    let (count_at, dirs_at) = match u16_at(&opt, 0)? {
        0x10b => (92, 96),
        0x20b => (108, 112),
        _ => return None,
    };
    if u32_at(&opt, count_at)? <= 2 {
        return None;
    }
    let rsrc_rva = u32_at(&opt, dirs_at + 16)?;
    if rsrc_rva == 0 {
        return None;
    }
    let table = read(lfanew as u64 + 24 + opt_size as u64, sections.min(96) * 40)?;
    // (virtual address, virtual size, raw size, raw offset)
    let secs: Vec<(u32, u32, u32, u32)> = table
        .as_chunks::<40>()
        .0
        .iter()
        .map(|s| s.as_slice())
        .filter_map(|s| Some((u32_at(s, 12)?, u32_at(s, 8)?, u32_at(s, 16)?, u32_at(s, 20)?)))
        .collect();
    // file offset of an RVA (inside a section's raw data)
    let to_file = |rva: u32, n: u32| -> Option<u64> {
        secs.iter().find_map(|&(va, vs, rs, ro)| {
            let span = vs.max(rs);
            (rva >= va && rva.checked_add(n)? <= va.checked_add(span)? && rva - va + n <= rs)
                .then(|| ro as u64 + (rva - va) as u64)
        })
    };
    let mut at = |rva: u32, n: u32| -> Option<Vec<u8>> { read(to_file(rva, n)?, n as usize) };

    // Three levels: type → name → language; take RT_VERSION, then the first entry of each level.
    let mut dir = 0u32;
    for level in 0..3 {
        let head = at(rsrc_rva.checked_add(dir)?, 16)?;
        let n = u16_at(&head, 12)? as usize + u16_at(&head, 14)? as usize;
        if n == 0 || n > MAX_ENTRIES {
            return None;
        }
        let entries = at(rsrc_rva.checked_add(dir)? + 16, (n * 8) as u32)?;
        let pick = entries
            .as_chunks::<8>()
            .0
            .iter()
            .map(|e| e.as_slice())
            .find(|e| level != 0 || u32_at(e, 0) == Some(RT_VERSION))?;
        let off = u32_at(pick, 4)?;
        let is_dir = off & 0x8000_0000 != 0;
        dir = off & 0x7fff_ffff;
        if (level < 2) != is_dir {
            return None;
        }
    }
    let data_entry = at(rsrc_rva.checked_add(dir)?, 16)?;
    let (data_rva, size) = (u32_at(&data_entry, 0)?, u32_at(&data_entry, 4)?);
    if size == 0 || size > MAX_VERSION_BLOCK {
        return None;
    }
    version_info(&at(data_rva, size)?)
}

/// One node of the VS_VERSIONINFO tree.
struct Block {
    end: usize,
    typ: u16,
    vlen: usize,
    key: String,
    value: usize,
    children: usize,
}

fn align4(x: usize) -> usize {
    (x + 3) & !3
}

fn utf16_until_nul(d: &[u8], mut o: usize, limit: usize) -> Option<(String, usize)> {
    let mut units = Vec::new();
    loop {
        if o + 2 > limit {
            return None;
        }
        let u = u16_at(d, o)?;
        o += 2;
        if u == 0 {
            return Some((String::from_utf16_lossy(&units), o));
        }
        units.push(u);
    }
}

fn block(d: &[u8], off: usize, limit: usize) -> Option<Block> {
    let len = u16_at(d, off)? as usize;
    let end = off.checked_add(len)?;
    if len < 6 || end > limit {
        return None;
    }
    let vlen = u16_at(d, off + 2)? as usize;
    let typ = u16_at(d, off + 4)?;
    let (key, after) = utf16_until_nul(d, off + 6, end)?;
    let value = align4(after);
    let vbytes = if typ == 1 { vlen * 2 } else { vlen };
    let children = align4(value + vbytes).min(end);
    Some(Block { end, typ, vlen, key, value, children })
}

/// Children of a block, in order.
fn children(d: &[u8], b: &Block) -> Vec<Block> {
    let mut out = Vec::new();
    let mut c = b.children;
    while c + 6 <= b.end && out.len() < MAX_ENTRIES {
        let Some(k) = block(d, c, b.end) else { break };
        c = align4(k.end);
        out.push(k);
    }
    out
}

fn version_info(d: &[u8]) -> Option<ExeVersion> {
    let root = block(d, 0, d.len())?;
    if root.key != "VS_VERSION_INFO" {
        return None;
    }
    let mut out = ExeVersion::default();
    if root.vlen >= 52 && u32_at(d, root.value) == Some(0xfeef_04bd) {
        let v = |o: usize| -> Option<[u16; 4]> {
            let ms = u32_at(d, root.value + o)?;
            let ls = u32_at(d, root.value + o + 4)?;
            Some([(ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16])
        };
        out.fixed_file = v(8);
        out.fixed_product = v(16);
    }
    for sfi in children(d, &root).iter().filter(|b| b.key == "StringFileInfo") {
        for table in children(d, sfi) {
            for s in children(d, &table) {
                let slot = match s.key.as_str() {
                    "ProductVersion" => &mut out.product,
                    "FileVersion" => &mut out.file,
                    _ => continue,
                };
                if slot.is_some() || s.vlen == 0 {
                    continue;
                }
                let bytes = if s.typ == 1 { s.vlen * 2 } else { s.vlen };
                let end = (s.value + bytes).min(s.end);
                let units: Vec<u16> = d
                    .get(s.value..end)
                    .unwrap_or(&[])
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_le_bytes(c))
                    .collect();
                let text = String::from_utf16_lossy(&units).trim_end_matches('\0').trim().to_owned();
                if !text.is_empty() {
                    *slot = Some(text);
                }
            }
        }
    }
    Some(out)
}

// ---- builder ----------------------------------------------------------------------------------------

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// A VS_VERSIONINFO-style block: header, key, value, children (each 4-aligned).
fn ver_block(key: &str, typ: u16, value: &[u8], value_len: u16, kids: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&typ.to_le_bytes());
    b.extend(utf16z(key));
    pad4(&mut b);
    b.extend_from_slice(value);
    for k in kids {
        pad4(&mut b);
        b.extend_from_slice(k);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

/// A minimal PE32+ (one `.rsrc` section, no code) whose version resource says `product` (ProductVersion
/// and FileVersion strings) and `fixed` (VS_FIXEDFILEINFO, both versions). About 1 KiB.
pub fn build(product: &str, fixed: [u16; 4]) -> Vec<u8> {
    let ms = ((fixed[0] as u32) << 16) | fixed[1] as u32;
    let ls = ((fixed[2] as u32) << 16) | fixed[3] as u32;
    let mut ffi = Vec::new();
    for x in [0xfeef_04bd_u32, 0x0001_0000, ms, ls, ms, ls, 0x3f, 0, 0x0004_0004, 1, 0, 0, 0] {
        ffi.extend_from_slice(&x.to_le_bytes());
    }
    let text = |k: &str| {
        let v = utf16z(product);
        ver_block(k, 1, &v, (v.len() / 2) as u16, &[])
    };
    let table = ver_block("040904b0", 1, &[], 0, &[text("FileVersion"), text("ProductVersion")]);
    let sfi = ver_block("StringFileInfo", 1, &[], 0, &[table]);
    let info = ver_block("VS_VERSION_INFO", 0, &ffi, ffi.len() as u16, &[sfi]);

    const RVA: u32 = 0x1000;
    const RAW: usize = 0x200;
    let dir = |id: u32, off: u32| {
        let mut d = vec![0u8; 12];
        d.extend_from_slice(&0u16.to_le_bytes()); // named entries
        d.extend_from_slice(&1u16.to_le_bytes()); // id entries
        d.extend_from_slice(&id.to_le_bytes());
        d.extend_from_slice(&off.to_le_bytes());
        d
    };
    let mut rsrc = Vec::new();
    rsrc.extend(dir(RT_VERSION, 0x8000_0000 | 0x18));
    rsrc.extend(dir(1, 0x8000_0000 | 0x30));
    rsrc.extend(dir(0x409, 0x48));
    for x in [RVA + 0x58, info.len() as u32, 0, 0] {
        rsrc.extend_from_slice(&x.to_le_bytes());
    }
    rsrc.extend(info);
    let rsrc_len = rsrc.len() as u32;
    let raw_len = rsrc.len().div_ceil(RAW) * RAW;
    rsrc.resize(raw_len, 0);

    let mut f = vec![0u8; 64];
    f[..2].copy_from_slice(b"MZ");
    f[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
    f.extend_from_slice(b"PE\0\0");
    let mut coff = [0u8; 20];
    coff[..2].copy_from_slice(&0x8664u16.to_le_bytes());
    coff[2..4].copy_from_slice(&1u16.to_le_bytes());
    coff[16..18].copy_from_slice(&240u16.to_le_bytes());
    coff[18..20].copy_from_slice(&0x22u16.to_le_bytes());
    f.extend_from_slice(&coff);
    let mut opt = [0u8; 240];
    opt[..2].copy_from_slice(&0x20bu16.to_le_bytes());
    opt[24..32].copy_from_slice(&0x1_4000_0000u64.to_le_bytes()); // image base
    opt[32..36].copy_from_slice(&0x1000u32.to_le_bytes()); // section alignment
    opt[36..40].copy_from_slice(&(RAW as u32).to_le_bytes()); // file alignment
    opt[40..42].copy_from_slice(&6u16.to_le_bytes()); // OS version
    opt[48..50].copy_from_slice(&6u16.to_le_bytes()); // subsystem version
    opt[56..60].copy_from_slice(&(RVA + rsrc_len.div_ceil(0x1000) * 0x1000).to_le_bytes()); // image size
    opt[60..64].copy_from_slice(&(RAW as u32).to_le_bytes()); // headers size
    opt[68..70].copy_from_slice(&3u16.to_le_bytes()); // console subsystem
    opt[108..112].copy_from_slice(&16u32.to_le_bytes());
    opt[128..132].copy_from_slice(&RVA.to_le_bytes()); // resource directory
    opt[132..136].copy_from_slice(&rsrc_len.to_le_bytes());
    f.extend_from_slice(&opt);
    let mut sec = [0u8; 40];
    sec[..5].copy_from_slice(b".rsrc");
    sec[8..12].copy_from_slice(&rsrc_len.to_le_bytes());
    sec[12..16].copy_from_slice(&RVA.to_le_bytes());
    sec[16..20].copy_from_slice(&(raw_len as u32).to_le_bytes());
    sec[20..24].copy_from_slice(&(RAW as u32).to_le_bytes());
    sec[36..40].copy_from_slice(&0x4000_0040u32.to_le_bytes());
    f.extend_from_slice(&sec);
    f.resize(RAW, 0);
    f.extend(rsrc);
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_builds() {
        let exe = build("2.52.0.windows.1", [2, 52, 0, 1]);
        assert!(exe.len() <= 2048, "{} bytes", exe.len());
        let v = parse_bytes(&exe).unwrap();
        assert_eq!(v.product.as_deref(), Some("2.52.0.windows.1"));
        assert_eq!(v.file.as_deref(), Some("2.52.0.windows.1"));
        assert_eq!(v.fixed_product, Some([2, 52, 0, 1]));
        assert_eq!(v.best().as_deref(), Some("2.52.0"));

        let t = crate::testutil::TempDir::new("pe");
        let p = t.path().join("x.exe");
        std::fs::write(&p, build("3.13.9", [3, 13, 9150, 1013])).unwrap();
        assert_eq!(read(&p).unwrap().best().as_deref(), Some("3.13.9"));
    }

    #[test]
    fn fixed_version_when_no_string() {
        let mut v = ExeVersion { fixed_product: Some([24, 12, 0, 0]), ..ExeVersion::default() };
        assert_eq!(v.best().as_deref(), Some("24.12.0"));
        v.product = Some("Docker Desktop".into());
        assert_eq!(v.best().as_deref(), Some("24.12.0"));
        v.product = Some("4.53.0 (211793)".into());
        assert_eq!(v.best().as_deref(), Some("4.53.0"));
        assert_eq!(leading_version("v1.2.3.4"), Some("1.2.3".into()));
        assert_eq!(leading_version("abc"), None);
    }

    #[test]
    fn garbage_is_none() {
        assert_eq!(parse_bytes(b""), None);
        assert_eq!(parse_bytes(&[b'M', b'Z', 0, 0]), None);
        assert_eq!(parse_bytes(&vec![0u8; 4096]), None);
        let good = build("1.0.0", [1, 0, 0, 0]);
        // every truncation and every single-byte corruption: never a panic
        for n in 0..good.len() {
            let _ = parse_bytes(&good[..n]);
        }
        for i in (0..good.len()).step_by(3) {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            let _ = parse_bytes(&bad);
        }
        // no RT_VERSION in the resource tree
        let mut other = good.clone();
        other[0x200 + 16..0x200 + 20].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(parse_bytes(&other), None);
        // a missing file
        assert_eq!(read(Path::new("/definitely/not/here.exe")), None);
    }
}
