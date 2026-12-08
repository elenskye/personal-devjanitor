//! A compact file format for small NTFS volume images (test fixtures made on Windows CI, see
//! `scripts/ci/ntfs-fixture.ps1`): the volume split into 4 KiB blocks, a block that is one repeated
//! byte (zeros, 0xFF) stored as that byte, others stored whole. No compression crate needed.

use super::super::ReadAt;
use crate::error::Result;

pub const BLOCK: usize = 4096;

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
    let _ = (vol, len, out);
    todo!("Phase 3: image encode")
}

pub fn decode(data: &[u8]) -> Result<Image> {
    let _ = data;
    todo!("Phase 3: image decode")
}
