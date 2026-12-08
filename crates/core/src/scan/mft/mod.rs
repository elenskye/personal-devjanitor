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

use super::{Entry, Progress, ReadAt};
use crate::error::Result;

pub mod image;
#[cfg(windows)]
pub mod volume;

/// NTFS root folder's record number.
pub const ROOT: u64 = 5;

/// Geometry from the boot sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub bytes_per_sector: u32,
    pub bytes_per_cluster: u32,
    pub total_sectors: u64,
    pub mft_lcn: u64,
    pub record_size: u32,
}

/// What a whole read found besides the entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub records: u64,
    pub in_use: u64,
    /// Records skipped for a bad fixup / header (corruption, torn write).
    pub bad: u64,
}

/// Reads every record of the volume behind `vol` and calls `sink` once per entry (any order; the
/// root among them). `progress` is called every few thousand records.
pub fn read(vol: &mut dyn ReadAt, sink: &mut dyn FnMut(Entry), progress: &mut dyn FnMut(Progress)) -> Result<Stats> {
    let _ = (vol, sink, progress);
    todo!("Phase 3: MFT reader")
}

/// Parses an NTFS boot sector (first 512 bytes of the volume).
pub fn parse_boot(sector: &[u8]) -> Result<Boot> {
    let _ = sector;
    todo!("Phase 3: boot sector")
}
