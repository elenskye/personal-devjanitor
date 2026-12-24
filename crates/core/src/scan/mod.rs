//! The scan engine (Phase 3). Two ways to read a drive, one tree:
//!
//! ```text
//! mft   NTFS: parse the volume's $MFT ourselves (needs admin → runs in the elevated helper)   ─┐
//! walk  anything else / no admin / the sandbox: directory listing, a batch of entries per call ─┤→ Entry stream
//!                                                                                                │
//! tree  Entry stream → arena tree, sizes rolled up bottom-up, children largest first  ←─────────┘
//! store tree ↔ scan.db (latest scan per drive; wrong version or corrupt = delete and rescan)
//! helper the elevated helper process and its named pipe (same exe, `--scan-helper <pipe>`)
//! ```
//!
//! Size rules (docs/requirements.md「磁盘」) live in one place each:
//! - allocated vs length: the reader fills both on [`Entry`]; compressed / sparse files report what is
//!   really allocated (MFT: compressed size or the non-sparse runs, named streams included; walk:
//!   `AllocationSize`, and a reparse-point file's own streams, e.g. WOF-compressed: see `walk`).
//! - hard links: every name is an entry, the bytes count once ([`Entry::file_key`], applied by `tree`).
//! - links to another name (symlinks, junctions, mount points): listed, never descended (the walk
//!   doesn't; the MFT has no edge to the target anyway). Other reparse folders (cloud-files
//!   placeholders) hold their own files: both readers see them.
//! - system files ($MFT, pagefile.sys …) are ordinary entries; what the tree can't account for against
//!   the volume's used bytes is a separate gap ([`tree::Tree::gap_bytes`]).

pub mod carry;
pub mod engine;
pub mod helper;
pub mod labels;
pub mod mft;
pub mod query;
pub mod store;
pub mod tree;
pub mod walk;

use serde::Serialize;

/// Bump when the meaning of a stored scan changes (fields, size rules): stored scans are then dropped.
pub const SCAN_VERSION: u32 = 3;

/// How a drive was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Parsed $MFT (fast, complete, needs admin).
    Mft,
    /// Directory listing (slow; folders we may not open are missing).
    Walk,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Mft => "mft",
            Source::Walk => "walk",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "mft" => Some(Source::Mft),
            "walk" => Some(Source::Walk),
            _ => None,
        }
    }
}

/// Windows file attribute bits we look at (`FILE_ATTRIBUTE_*`). Readers on other OS synthesise them.
pub mod attr {
    pub const READONLY: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const SPARSE: u32 = 0x200;
    pub const REPARSE: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
}

/// One name of one file or folder, as a reader produces it. A file with three hard links is three
/// entries with the same `file_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Unique within one scan. MFT: the record number for a record's first name; extra hard-link
    /// names get ids above `1 << 48` (never a record number). Walk: the reader's own counter.
    pub id: u64,
    /// `id` of the containing folder. The root's parent is itself.
    pub parent: u64,
    /// One path component (Win32 name, never the 8.3 short name). The root's name is `""`.
    pub name: String,
    pub is_dir: bool,
    /// Length in bytes (unnamed data stream; folders 0).
    pub len: u64,
    /// Bytes allocated on disk: every non-resident stream of the file (data, alternate streams,
    /// a folder's index), compressed / sparse counted as actually allocated. Resident data = 0.
    pub alloc: u64,
    /// Last write time, Windows FILETIME (100 ns since 1601-01-01 UTC); 0 = unknown.
    pub modified: u64,
    /// `attr::*` bits.
    pub attrs: u32,
    /// Same value for every name of one file (MFT: record number; walk: file id / inode). The tree
    /// counts `len` / `alloc` only for the first entry of a key it meets. `None` = never shared.
    pub file_key: Option<u64>,
}

/// Random access to a volume or an image of one (reads are absolute byte offsets).
pub trait ReadAt {
    /// Fills `buf` from `offset`; short reads are errors. Offsets / lengths the volume needs
    /// aligned (sector size) are the caller's job: the MFT reader only issues cluster-aligned reads.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()>;
}

impl ReadAt for std::fs::File {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        self.seek(SeekFrom::Start(offset))?;
        self.read_exact(buf)
    }
}

impl ReadAt for &[u8] {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let start = usize::try_from(offset).map_err(|_| std::io::ErrorKind::UnexpectedEof)?;
        let src = self.get(start..start + buf.len()).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

/// Progress of one scan, as readers report it (the UI turns it into the progress bar in Phase 4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Entries produced so far.
    pub entries: u64,
    /// Bytes (allocated) seen so far.
    pub bytes: u64,
    /// MFT: records read / total records; walk: 0 / 0 (unknown up front).
    pub done: u64,
    pub total: u64,
}
