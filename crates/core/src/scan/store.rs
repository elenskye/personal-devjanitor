//! `scan.db`: the latest scan of each drive, so the app shows it again after a restart without
//! rescanning. Derived data: a wrong `SCAN_VERSION` or a corrupt file means delete and start empty.

use super::tree::Tree;
use crate::error::Result;
use std::path::Path;

pub struct Store {
    _conn: rusqlite::Connection,
}

/// What is stored about a scan besides its nodes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanMeta {
    pub drive: String,
    pub source: super::Source,
    /// Unix ms when it finished.
    pub finished_at: i64,
    pub took_ms: u64,
    pub nodes: u64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let _ = path;
        todo!("Phase 3: store")
    }

    /// Replaces the drive's stored scan with `tree` (one transaction).
    pub fn save(&mut self, meta: &ScanMeta, tree: &Tree) -> Result<()> {
        let _ = (meta, tree);
        todo!()
    }

    pub fn load(&self, drive: &str) -> Result<Option<(ScanMeta, Tree)>> {
        let _ = drive;
        todo!()
    }
}
