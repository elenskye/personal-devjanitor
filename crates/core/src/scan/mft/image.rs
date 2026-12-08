//! A compact file format for small NTFS volume images (test fixtures made on Windows CI, see
//! `scripts/ci/ntfs-fixture.ps1`): the volume split into 4 KiB blocks, a block that is one repeated
//! byte (zeros, 0xFF) stored as that byte, others run-length encoded or stored whole. No
//! compression crate needed.
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! magic   8 bytes  "DJIMG2\0\0"  ("DJIMG1\0\0": the same without tag 2; still decoded)
//! length  u64      volume bytes, a multiple of BLOCK
//! blocks  length / BLOCK times:
//!           tag 0x00, then BLOCK bytes      (stored whole)
//!           tag 0x01, then 1 byte           (the block is that byte repeated)
//!           tag 0x02, u16 n, then n bytes   (PackBits, expanding to exactly BLOCK bytes)
//! ```
//!
//! PackBits: a header byte `h` ≤ 127 is followed by `h + 1` literal bytes; `h` ≥ 129 by one byte
//! repeated `257 − h` times (2..=128); 128 is not used. Nothing may follow the last block.
//!
//! [`encode_trimmed`] writes only the blocks the $MFT reader touches (everything else as zeros):
//! file contents, $LogFile … vanish, [`super::read`] gives identical entries and stats.

use super::super::ReadAt;
use crate::error::{Error, Result};

pub const BLOCK: usize = 4096;

pub const MAGIC: &[u8; 8] = b"DJIMG2\0\0";
pub const MAGIC_V1: &[u8; 8] = b"DJIMG1\0\0";

const TAG_RAW: u8 = 0;
const TAG_FILL: u8 = 1;
const TAG_PACKED: u8 = 2;

/// Decoded images are held in memory; refuse anything implausibly large for a fixture.
const MAX_LEN: u64 = 1 << 30;

/// Blocks read from the volume per call (1 MiB, block aligned so a live volume accepts it).
const READ_BLOCKS: usize = 256;

/// An image held in memory, readable like the volume it came from.
pub struct Image {
    pub bytes: Vec<u8>,
}

impl ReadAt for Image {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        (&self.bytes[..]).read_at(offset, buf)
    }
}

/// Encodes `len` bytes of `vol` (a multiple of [`BLOCK`]).
pub fn encode(vol: &mut dyn ReadAt, len: u64, out: &mut dyn std::io::Write) -> Result<()> {
    encode_blocks(vol, len, out, &|_| true)
}

/// Like [`encode`], but keeps only the blocks the $MFT reader needs: the boot sector, the $MFT,
/// its attribute list, $Bitmap, and the volume's last block (NTFS's backup boot sector). Every other
/// block is written as zeros. `vol` must be NTFS.
pub fn encode_trimmed(vol: &mut dyn ReadAt, len: u64, out: &mut dyn std::io::Write) -> Result<()> {
    let blocks = len / BLOCK as u64;
    let mut keep: Vec<(u64, u64)> = super::touched(vol)?
        .into_iter()
        .map(|(off, n)| (off / BLOCK as u64, (off + n).div_ceil(BLOCK as u64)))
        .collect();
    keep.push((blocks.saturating_sub(1), blocks));
    encode_blocks(vol, len, out, &|b| keep.iter().any(|&(lo, hi)| (lo..hi).contains(&b)))
}

fn encode_blocks(
    vol: &mut dyn ReadAt,
    len: u64,
    out: &mut dyn std::io::Write,
    keep: &dyn Fn(u64) -> bool,
) -> Result<()> {
    if !len.is_multiple_of(BLOCK as u64) {
        return Err(Error::Ntfs(format!("image length {len} is not a multiple of {BLOCK}")));
    }
    let w = |out: &mut dyn std::io::Write, b: &[u8]| out.write_all(b).map_err(|e| Error::io("image", e));
    w(out, MAGIC)?;
    w(out, &len.to_le_bytes())?;
    let mut buf = vec![0u8; READ_BLOCKS * BLOCK];
    let mut packed = Vec::with_capacity(BLOCK + BLOCK / 64 + 4);
    let mut first = 0u64; // block number of buf[0]
    let blocks = len / BLOCK as u64;
    while first < blocks {
        let count = (blocks - first).min(READ_BLOCKS as u64);
        let kept: Vec<bool> = (first..first + count).map(keep).collect();
        let n = count as usize * BLOCK;
        if kept.iter().any(|&k| k) {
            vol.read_at(first * BLOCK as u64, &mut buf[..n]).map_err(|e| Error::io("volume", e))?;
        }
        for (block, &k) in buf[..n].as_chunks::<BLOCK>().0.iter().zip(&kept) {
            if !k {
                w(out, &[TAG_FILL, 0])?;
            } else if block.iter().all(|&b| b == block[0]) {
                w(out, &[TAG_FILL, block[0]])?;
            } else {
                packed.clear();
                pack(block, &mut packed);
                if packed.len() + 2 < BLOCK {
                    w(out, &[TAG_PACKED])?;
                    w(out, &(packed.len() as u16).to_le_bytes())?;
                    w(out, &packed)?;
                } else {
                    w(out, &[TAG_RAW])?;
                    w(out, block)?;
                }
            }
        }
        first += count;
    }
    Ok(())
}

pub fn decode(data: &[u8]) -> Result<Image> {
    let bad = |why: &str| Error::Ntfs(format!("image: {why}"));
    let v2 = match data.get(..8) {
        Some(m) if m == MAGIC => true,
        Some(m) if m == MAGIC_V1 => false,
        _ => return Err(bad("bad magic")),
    };
    let len =
        data.get(8..16).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))).ok_or_else(|| bad("truncated"))?;
    if !len.is_multiple_of(BLOCK as u64) || len > MAX_LEN {
        return Err(bad("bad length"));
    }
    let mut bytes = Vec::with_capacity(len as usize);
    let mut p = 16;
    while (bytes.len() as u64) < len {
        match data.get(p) {
            Some(&TAG_RAW) => {
                let block = data.get(p + 1..p + 1 + BLOCK).ok_or_else(|| bad("truncated"))?;
                bytes.extend_from_slice(block);
                p += 1 + BLOCK;
            }
            Some(&TAG_FILL) => {
                let &fill = data.get(p + 1).ok_or_else(|| bad("truncated"))?;
                bytes.resize(bytes.len() + BLOCK, fill);
                p += 2;
            }
            Some(&TAG_PACKED) if v2 => {
                let n = data.get(p + 1..p + 3).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
                let n = n.ok_or_else(|| bad("truncated"))?;
                let src = data.get(p + 3..p + 3 + n).ok_or_else(|| bad("truncated"))?;
                let start = bytes.len();
                if !unpack(src, &mut bytes) || bytes.len() - start != BLOCK {
                    return Err(bad("bad packed block"));
                }
                p += 3 + n;
            }
            Some(_) => return Err(bad("bad block tag")),
            None => return Err(bad("truncated")),
        }
    }
    if p != data.len() {
        return Err(bad("trailing bytes"));
    }
    Ok(Image { bytes })
}

/// PackBits: runs of 3+ equal bytes as (257 − n, byte), the rest as literal groups of ≤ 128.
fn pack(src: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    let mut lit = 0; // start of the pending literal group
    let flush = |out: &mut Vec<u8>, lits: &[u8]| {
        for g in lits.chunks(128) {
            out.push((g.len() - 1) as u8);
            out.extend_from_slice(g);
        }
    };
    while i < src.len() {
        let run = src[i..].iter().take(128).take_while(|&&b| b == src[i]).count();
        if run >= 3 {
            flush(out, &src[lit..i]);
            out.push((257 - run) as u8);
            out.push(src[i]);
            i += run;
            lit = i;
        } else {
            i += run;
        }
    }
    flush(out, &src[lit..]);
}

/// Appends the expansion of `src`; `false` on a malformed stream or more than a block of output.
fn unpack(src: &[u8], out: &mut Vec<u8>) -> bool {
    let limit = out.len() + BLOCK;
    let mut i = 0;
    while let Some(&h) = src.get(i) {
        if h <= 127 {
            let Some(lits) = src.get(i + 1..i + 2 + usize::from(h)) else { return false };
            out.extend_from_slice(lits);
            i += 2 + usize::from(h);
        } else if h >= 129 {
            let Some(&b) = src.get(i + 1) else { return false };
            out.resize(out.len() + 257 - usize::from(h), b);
            i += 2;
        } else {
            return false;
        }
        if out.len() > limit {
            return false;
        }
    }
    true
}
