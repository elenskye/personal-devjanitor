//! The scanned tree: an arena of nodes built from an [`Entry`] stream, sizes rolled up, children
//! largest first. Built for millions of nodes: `u32` indices, names in one string buffer.

use super::{Entry, Source};

/// Index of a node in [`Tree`]; the root is `0`.
pub type NodeId = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub parent: NodeId,
    pub is_dir: bool,
    /// Own bytes for files; subtree sums for folders (own index allocation included).
    pub len: u64,
    pub alloc: u64,
    /// Files below (a file counts itself as 1); folders below (excluding itself).
    pub files: u64,
    pub dirs: u64,
    /// FILETIME; folders: their own, not the newest below.
    pub modified: u64,
    pub attrs: u32,
    /// A further name of a hard-linked file: listed, sizes 0 (counted at the first name).
    pub link_dup: bool,
}

pub struct Tree {
    pub source: Source,
    /// The volume's used bytes (total − free) when known; drives the gap.
    pub volume_used: Option<u64>,
}

impl Tree {
    /// Builds from entries in any order. `root` is the root entry's id. Entries whose parent never
    /// arrives are attached under a synthetic root child named `$Orphans`.
    pub fn build(source: Source, root: u64, entries: Vec<Entry>, volume_used: Option<u64>) -> Tree {
        let _ = (source, root, entries, volume_used);
        todo!("Phase 3: tree")
    }

    pub fn len(&self) -> usize {
        todo!()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn node(&self, id: NodeId) -> &Node {
        let _ = id;
        todo!()
    }

    pub fn name(&self, id: NodeId) -> &str {
        let _ = id;
        todo!()
    }

    /// Children, largest `alloc` first (ties: name).
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        let _ = id;
        todo!()
    }

    /// `\`-joined path below the root (`Users\me`); the root is `""`.
    pub fn path(&self, id: NodeId) -> String {
        let _ = id;
        todo!()
    }

    /// Node at a `\`- or `/`-separated relative path, matched case-insensitively (as Windows does).
    pub fn find(&self, rel: &str) -> Option<NodeId> {
        let _ = rel;
        todo!()
    }

    /// Volume used bytes the tree can't account for (`volume_used − root alloc`, never negative).
    pub fn gap_bytes(&self) -> u64 {
        todo!()
    }
}
