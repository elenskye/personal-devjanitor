//! Directory-listing reader: other file systems, no admin, and the sandbox's fake drive.
//! Windows: `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)` per folder (a batch of entries per
//! call, with allocation size and file id, no per-file open). Elsewhere (dev / CI on Linux): `std::fs`.
//! Several threads take folders from a shared queue. Reparse points are listed and not entered;
//! folders that can't be opened are listed (empty) and counted.

use super::{Entry, Progress};
use crate::error::Result;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub dirs: u64,
    pub files: u64,
    /// Folders that could not be listed (access denied, vanished).
    pub denied: u64,
}

/// Walks `root` (a drive root like `C:\` or any folder). Root entry: id 0, parent 0, name `""`.
pub fn read(root: &Path, threads: usize, sink: &mut dyn FnMut(Entry), progress: &mut dyn FnMut(Progress)) -> Result<Stats> {
    let _ = (root, threads, sink, progress);
    todo!("Phase 3: walk")
}
