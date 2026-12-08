//! FILE record primitives: little-endian field access, the update sequence (fixup), the record
//! header, the attribute walk and runlists. Everything is bounds-checked: garbage yields `None` /
//! stops an iteration, never a panic.

/// The update sequence protects every 512-byte stride of a record, whatever the sector size.
pub const FIXUP_STRIDE: usize = 512;

/// Record header flags.
pub const IN_USE: u16 = 0x0001;
pub const IS_DIR: u16 = 0x0002;

/// Attribute types we look at.
pub const AT_STANDARD_INFORMATION: u32 = 0x10;
pub const AT_ATTRIBUTE_LIST: u32 = 0x20;
pub const AT_FILE_NAME: u32 = 0x30;
pub const AT_DATA: u32 = 0x80;
pub const AT_END: u32 = 0xFFFF_FFFF;

/// Attribute header flags: any compression method (low byte) or sparse → the header carries a
/// compressed size, which is what the stream really occupies.
pub const ATTR_COMPRESSION_MASK: u16 = 0x00FF;
pub const ATTR_SPARSE: u16 = 0x8000;

/// $FILE_NAME namespace that holds only the 8.3 short name.
pub const NS_DOS: u8 = 2;

/// Low 48 bits of an MFT reference = record number (high 16 = sequence number).
pub const REF_MASK: u64 = (1 << 48) - 1;

#[inline]
pub fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}

#[inline]
pub fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

#[inline]
pub fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?))
}

/// Applies the update sequence in place. `false` = torn / corrupt record (the caller skips it; the
/// record may be half patched then).
pub fn fixup(rec: &mut [u8]) -> bool {
    let (Some(off), Some(count)) = (u16_at(rec, 4), u16_at(rec, 6)) else { return false };
    let (off, count) = (usize::from(off), usize::from(count));
    if !rec.len().is_multiple_of(FIXUP_STRIDE) || count != rec.len() / FIXUP_STRIDE + 1 {
        return false;
    }
    // The array must sit before the first protected word, or patching would overwrite it.
    if off < 0x08 || off + 2 * count > FIXUP_STRIDE - 2 {
        return false;
    }
    let usn = [rec[off], rec[off + 1]];
    for i in 1..count {
        let pos = i * FIXUP_STRIDE - 2;
        if rec[pos..pos + 2] != usn {
            return false;
        }
        let saved = off + 2 * i;
        rec.copy_within(saved..saved + 2, pos);
    }
    true
}

/// The parts of a record header we use.
#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub flags: u16,
    pub seq: u16,
    /// Base record reference (with sequence); 0 for a base record.
    pub base: u64,
    pub first_attr: usize,
    /// End of the used part (attribute walk bound).
    pub used: usize,
}

pub fn header(rec: &[u8]) -> Option<Header> {
    let first_attr = usize::from(u16_at(rec, 0x14)?);
    let used = usize::try_from(u32_at(rec, 0x18)?).ok()?;
    // 0x30 is the smallest header (NT4); attributes must start inside the used part.
    if first_attr < 0x30 || used > rec.len() || first_attr >= used {
        return None;
    }
    Some(Header { flags: u16_at(rec, 0x16)?, seq: u16_at(rec, 0x10)?, base: u64_at(rec, 0x20)?, first_attr, used })
}

/// One attribute of a record.
#[derive(Clone, Copy)]
pub struct Attr<'a> {
    pub ty: u32,
    /// The whole attribute (header + value / runlist).
    pub raw: &'a [u8],
}

impl<'a> Attr<'a> {
    pub fn non_resident(&self) -> bool {
        self.raw[8] != 0
    }

    pub fn name_len(&self) -> u8 {
        self.raw[9]
    }

    pub fn flags(&self) -> u16 {
        u16::from_le_bytes([self.raw[0x0C], self.raw[0x0D]])
    }

    /// The value of a resident attribute.
    pub fn value(&self) -> Option<&'a [u8]> {
        if self.non_resident() {
            return None;
        }
        let len = usize::try_from(u32_at(self.raw, 0x10)?).ok()?;
        let off = usize::from(u16_at(self.raw, 0x14)?);
        self.raw.get(off..off.checked_add(len)?)
    }

    /// The header of a non-resident attribute.
    pub fn non_res(&self) -> Option<NonRes<'a>> {
        if !self.non_resident() {
            return None;
        }
        let r = self.raw;
        let runs_off = usize::from(u16_at(r, 0x20)?);
        // The compressed size field exists only in the longer header of compressed / sparse ones.
        let flagged = self.flags() & (ATTR_COMPRESSION_MASK | ATTR_SPARSE) != 0;
        let compressed = if flagged && runs_off >= 0x48 { u64_at(r, 0x40) } else { None };
        Some(NonRes {
            lowest_vcn: u64_at(r, 0x10)?,
            highest_vcn: u64_at(r, 0x18)?,
            alloc: u64_at(r, 0x28)?,
            size: u64_at(r, 0x30)?,
            init: u64_at(r, 0x38)?,
            flagged,
            compressed,
            runs: r.get(runs_off..)?,
        })
    }
}

#[derive(Clone, Copy)]
pub struct NonRes<'a> {
    pub lowest_vcn: u64,
    pub highest_vcn: u64,
    /// Allocated / data / initialized size: valid only in the fragment with `lowest_vcn == 0`.
    pub alloc: u64,
    pub size: u64,
    pub init: u64,
    /// Compressed or sparse.
    pub flagged: bool,
    pub compressed: Option<u64>,
    pub runs: &'a [u8],
}

/// Walks a record's attributes; stops at the end marker or at the first malformed header.
pub struct Attrs<'a> {
    rec: &'a [u8],
    off: usize,
    end: usize,
}

pub fn attrs<'a>(rec: &'a [u8], h: &Header) -> Attrs<'a> {
    Attrs { rec, off: h.first_attr, end: h.used.min(rec.len()) }
}

impl<'a> Iterator for Attrs<'a> {
    type Item = Attr<'a>;

    fn next(&mut self) -> Option<Attr<'a>> {
        let ty = u32_at(&self.rec[..self.end], self.off)?;
        if ty == AT_END {
            return None;
        }
        let len = usize::try_from(u32_at(self.rec, self.off + 4)?).ok()?;
        // 0x18 = smallest (resident) header; anything shorter or past the used part is garbage.
        let end = self.off.checked_add(len)?;
        if len < 0x18 || end > self.end {
            self.off = self.end;
            return None;
        }
        let raw = &self.rec[self.off..end];
        self.off = end;
        if raw[8] != 0 && len < 0x40 {
            self.off = self.end;
            return None;
        }
        Some(Attr { ty, raw })
    }
}

/// One run of a runlist: `len` clusters at `lcn` (`None` = sparse, nothing allocated).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub len: u64,
    pub lcn: Option<u64>,
}

/// Decodes a runlist (mapping pairs). `bad` is set when it ends in garbage rather than the 0 byte.
pub struct Runs<'a> {
    b: &'a [u8],
    pos: usize,
    lcn: i64,
    pub bad: bool,
}

pub fn runs(b: &[u8]) -> Runs<'_> {
    Runs { b, pos: 0, lcn: 0, bad: false }
}

impl Iterator for Runs<'_> {
    type Item = Run;

    fn next(&mut self) -> Option<Run> {
        if self.bad {
            return None;
        }
        let Some(&h) = self.b.get(self.pos) else {
            self.bad = true; // ran off the attribute without the terminator
            return None;
        };
        if h == 0 {
            return None;
        }
        let (len_size, off_size) = (usize::from(h & 0x0F), usize::from(h >> 4));
        let start = self.pos + 1;
        let Some(field) = self.b.get(start..start + len_size + off_size) else {
            self.bad = true;
            return None;
        };
        if len_size == 0 || len_size > 8 || off_size > 8 {
            self.bad = true;
            return None;
        }
        let len = le_unsigned(&field[..len_size]);
        if len == 0 || len > i64::MAX as u64 {
            self.bad = true;
            return None;
        }
        self.pos = start + len_size + off_size;
        if off_size == 0 {
            return Some(Run { len, lcn: None });
        }
        // LCNs are deltas from the previous run's, sign-extended.
        let delta = le_signed(&field[len_size..]);
        match self.lcn.checked_add(delta) {
            Some(lcn) if lcn >= 0 => {
                self.lcn = lcn;
                Some(Run { len, lcn: Some(lcn as u64) })
            }
            _ => {
                self.bad = true;
                None
            }
        }
    }
}

fn le_unsigned(b: &[u8]) -> u64 {
    b.iter().rev().fold(0u64, |acc, &x| (acc << 8) | u64::from(x))
}

fn le_signed(b: &[u8]) -> i64 {
    let v = le_unsigned(b);
    let bits = 8 * b.len() as u32;
    if bits >= 64 {
        v as i64
    } else {
        // shift up then arithmetic-shift down to sign-extend
        ((v << (64 - bits)) as i64) >> (64 - bits)
    }
}

/// UTF-16LE bytes → String (unpaired surrogates become U+FFFD; NTFS names may hold them).
pub fn utf16(b: &[u8]) -> String {
    char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])))
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
