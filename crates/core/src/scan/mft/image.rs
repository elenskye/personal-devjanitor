//! A compact file format for small NTFS volume images (test fixtures made on Windows CI, see
//! `scripts/ci/ntfs-fixture.ps1`): the volume split into 4 KiB blocks, a block that is one repeated
//! byte (zeros, 0xFF) stored as that byte, others stored whole. No compression crate needed.
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! magic   8 bytes  "DJIMG1\0\0"
//! length  u64      volume bytes, a multiple of BLOCK
//! blocks  length / BLOCK times:
//!           tag 0x00, then BLOCK bytes   (stored whole)
//!           tag 0x01, then 1 byte        (the block is that byte repeated)
//! ```
//!
//! Nothing may follow the last block.

use super::super::ReadAt;
use crate::error::{Error, Result};

pub const BLOCK: usize = 4096;

pub const MAGIC: &[u8; 8] = b"DJIMG1\0\0";

const TAG_RAW: u8 = 0;
const TAG_FILL: u8 = 1;

/// Decoded images are held in memory; refuse anything implausibly large for a fixture.
const MAX_LEN: u64 = 1 << 30;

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
    if !len.is_multiple_of(BLOCK as u64) {
        return Err(Error::Ntfs(format!("image length {len} is not a multiple of {BLOCK}")));
    }
    let w = |out: &mut dyn std::io::Write, b: &[u8]| out.write_all(b).map_err(|e| Error::io("image", e));
    w(out, MAGIC)?;
    w(out, &len.to_le_bytes())?;
    // read 1 MiB at a time (block aligned, so a live volume accepts it), classify per block
    let mut buf = vec![0u8; 256 * BLOCK];
    let mut off = 0u64;
    while off < len {
        let n = (len - off).min(buf.len() as u64) as usize;
        vol.read_at(off, &mut buf[..n]).map_err(|e| Error::io("volume", e))?;
        for block in buf[..n].as_chunks::<BLOCK>().0 {
            if block.iter().all(|&b| b == block[0]) {
                w(out, &[TAG_FILL, block[0]])?;
            } else {
                w(out, &[TAG_RAW])?;
                w(out, block)?;
            }
        }
        off += n as u64;
    }
    Ok(())
}

pub fn decode(data: &[u8]) -> Result<Image> {
    let bad = |why: &str| Error::Ntfs(format!("image: {why}"));
    if data.get(..8) != Some(&MAGIC[..]) {
        return Err(bad("bad magic"));
    }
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
            Some(_) => return Err(bad("bad block tag")),
            None => return Err(bad("truncated")),
        }
    }
    if p != data.len() {
        return Err(bad("trailing bytes"));
    }
    Ok(Image { bytes })
}
