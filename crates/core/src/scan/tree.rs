//! The scanned tree: an arena of nodes built from an [`Entry`] stream, sizes rolled up, children
//! largest first. Built for millions of nodes: `u32` indices, names in one string buffer, children in
//! one flat vector (a per-node `Vec` would cost an allocation and 24 bytes each).

use super::{Entry, Source};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

/// Index of a node in [`Tree`]; the root is `0`.
pub type NodeId = u32;

/// Windows' Recycle Bin, a folder at the drive root (`$RECYCLE.BIN` on some drives).
pub const RECYCLE_BIN: &str = "$Recycle.Bin";

/// Marks "parent unknown" while linking.
const NONE: u32 = u32::MAX;

/// Name of the synthetic folder that adopts entries whose parent never arrived.
pub const ORPHANS: &str = "$Orphans";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub parent: NodeId,
    pub is_dir: bool,
    /// Own bytes for files; subtree sums for folders (own index allocation included).
    pub len: u64,
    pub alloc: u64,
    /// Files below (a file counts itself as 1, a hard-link duplicate as 0: it is counted at its first
    /// name); folders below (excluding itself).
    pub files: u64,
    pub dirs: u64,
    /// FILETIME; folders: their own, not the newest below.
    pub modified: u64,
    pub attrs: u32,
    /// A further name of a hard-linked file: listed, sizes 0 (counted at the first name).
    pub link_dup: bool,
}

#[derive(Clone)]
pub struct Tree {
    pub source: Source,
    /// The volume's used bytes (total − free) when known; drives the gap.
    pub volume_used: Option<u64>,
    nodes: Vec<Node>,
    /// All names back to back; `spans[i]` = (offset, len) of node `i`'s name.
    names: String,
    spans: Vec<(u32, u32)>,
    /// `ranges[i]` = (start, len) of node `i`'s children inside `children`.
    ranges: Vec<(u32, u32)>,
    children: Vec<NodeId>,
    /// Nodes detached by [`Tree::remove`] (their whole subtrees); empty until the first removal.
    removed: Vec<bool>,
    removed_count: usize,
    binned: Sums,
}

/// A subtree's sizes and counts, as a [`Node`] rolls them up; `dirs` includes the subtree's own folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sums {
    pub len: u64,
    pub alloc: u64,
    pub files: u64,
    pub dirs: u64,
}

/// What [`Tree::remove`] took away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removed {
    pub len: u64,
    pub alloc: u64,
    pub files: u64,
    pub dirs: u64,
    /// Nodes in the subtree, itself included.
    pub nodes: u64,
}

impl Tree {
    /// Builds from entries in any order. `root` is the root entry's id. Entries whose parent never
    /// arrives (or that sit in a parent cycle) are attached under a synthetic root child named `$Orphans`.
    pub fn build(source: Source, root: u64, mut entries: Vec<Entry>, volume_used: Option<u64>) -> Tree {
        // Root first, the rest sorted by id: ids then map to indices by binary search (ids are sparse:
        // MFT record numbers, hard-link names ≥ 1<<48) and "lowest id wins" for hard links is just
        // "first index wins". Duplicate ids: the first is kept.
        let root_entry = match entries.iter().position(|e| e.id == root) {
            Some(p) => entries.swap_remove(p),
            None => Entry {
                id: root,
                parent: root,
                name: String::new(),
                is_dir: true,
                len: 0,
                alloc: 0,
                modified: 0,
                attrs: super::attr::DIRECTORY,
                file_key: None,
            },
        };
        entries.retain(|e| e.id != root);
        entries.sort_by_key(|e| e.id);
        entries.dedup_by_key(|e| e.id);
        let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
        let index_of = |id: u64| -> Option<u32> {
            if id == root {
                Some(0)
            } else {
                ids.binary_search(&id).ok().map(|i| i as u32 + 1)
            }
        };

        let n = entries.len() + 1;
        assert!(n < NONE as usize - 1, "tree too large for u32 ids");
        let mut nodes: Vec<Node> = Vec::with_capacity(n + 1);
        let mut names = String::new();
        let mut spans: Vec<(u32, u32)> = Vec::with_capacity(n + 1);
        let mut par: Vec<u32> = Vec::with_capacity(n + 1);
        let mut keys: Vec<(u64, u32)> = Vec::new();
        for (i, e) in std::iter::once(root_entry).chain(entries).enumerate() {
            spans.push((names.len() as u32, e.name.len() as u32));
            names.push_str(&e.name);
            par.push(if i == 0 { 0 } else { index_of(e.parent).unwrap_or(NONE) });
            if let (false, Some(k)) = (e.is_dir, e.file_key) {
                keys.push((k, i as u32));
            }
            nodes.push(Node {
                parent: 0,
                is_dir: e.is_dir,
                len: e.len,
                alloc: e.alloc,
                files: u64::from(!e.is_dir),
                dirs: 0,
                modified: e.modified,
                attrs: e.attrs,
                link_dup: false,
            });
        }

        // A file can't be a parent.
        for p in par.iter_mut().skip(1) {
            if *p != NONE && !nodes[*p as usize].is_dir {
                *p = NONE;
            }
        }
        break_cycles(&mut par);
        if par.contains(&NONE) {
            let orphans = n as u32;
            for p in par.iter_mut() {
                if *p == NONE {
                    *p = orphans;
                }
            }
            spans.push((names.len() as u32, ORPHANS.len() as u32));
            names.push_str(ORPHANS);
            par.push(0);
            nodes.push(Node {
                parent: 0,
                is_dir: true,
                len: 0,
                alloc: 0,
                files: 0,
                dirs: 0,
                modified: 0,
                attrs: super::attr::DIRECTORY,
                link_dup: false,
            });
        }
        for (node, &p) in nodes.iter_mut().zip(&par) {
            node.parent = p;
        }

        // Hard links: per key, the name with the smallest path (case-insensitive) keeps the bytes. By
        // path, not by id, so the MFT and the walk (whose ids depend on thread timing) agree on which
        // folder a linked file's size lands in. The keeper gets the group's largest `len` / `alloc`: a
        // directory listing's index entries of the other names can be stale (often 0), and the
        // freshest is the largest seen.
        keys.sort_unstable();
        let path_key = |mut i: u32| {
            let mut parts = Vec::new();
            while i != 0 && parts.len() <= par.len() {
                let (o, l) = spans[i as usize];
                parts.push(names[o as usize..(o + l) as usize].to_lowercase());
                i = par[i as usize];
            }
            parts.reverse();
            parts.join("\\")
        };
        for group in keys.chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() > 1) {
            let Some(keep) = group.iter().map(|&(_, i)| (path_key(i), i)).min().map(|(_, i)| i) else { continue };
            let len = group.iter().map(|&(_, i)| nodes[i as usize].len).max().unwrap_or(0);
            let alloc = group.iter().map(|&(_, i)| nodes[i as usize].alloc).max().unwrap_or(0);
            for &(_, i) in group {
                let d = &mut nodes[i as usize];
                if i == keep {
                    (d.len, d.alloc) = (len, alloc);
                } else {
                    (d.link_dup, d.len, d.alloc, d.files) = (true, 0, 0, 0);
                }
            }
        }
        drop(keys);

        let (ranges, mut children) = link_children(&par);
        roll_up(&mut nodes, &ranges, &children);
        sort_children(&nodes, &names, &spans, &ranges, &mut children);
        Tree::whole(source, volume_used, nodes, names, spans, ranges, children)
    }

    fn whole(
        source: Source,
        volume_used: Option<u64>,
        nodes: Vec<Node>,
        names: String,
        spans: Vec<(u32, u32)>,
        ranges: Vec<(u32, u32)>,
        children: Vec<NodeId>,
    ) -> Tree {
        let (removed, removed_count, binned) = (Vec::new(), 0, Sums::default());
        Tree { source, volume_used, nodes, names, spans, ranges, children, removed, removed_count, binned }
    }

    /// Rebuilds a tree from nodes that are already rolled up (what [`Tree::build`] produced and the
    /// store saved): node `i` has name `names[spans[i].0..][..spans[i].1]`. Only the child lists are
    /// derived. `None` when the parts are inconsistent (corrupt store): bad lengths or parents, name
    /// spans outside the buffer or off a char boundary, or a root that isn't its own parent.
    pub fn from_parts(
        source: Source,
        volume_used: Option<u64>,
        nodes: Vec<Node>,
        names: String,
        spans: Vec<(u32, u32)>,
    ) -> Option<Tree> {
        let n = nodes.len();
        if n == 0 || n != spans.len() || n >= NONE as usize || nodes[0].parent != 0 {
            return None;
        }
        if nodes.iter().any(|x| x.parent as usize >= n) {
            return None;
        }
        for &(o, l) in &spans {
            names.get(o as usize..o as usize + l as usize)?;
        }
        let par: Vec<u32> = nodes.iter().map(|x| x.parent).collect();
        let (ranges, mut children) = link_children(&par);
        sort_children(&nodes, &names, &spans, &ranges, &mut children);
        Some(Tree::whole(source, volume_used, nodes, names, spans, ranges, children))
    }

    /// Every node ever built, removed ones included (ids are `0..len`).
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Nodes still in the tree (not removed).
    pub fn live_len(&self) -> usize {
        self.nodes.len() - self.removed_count
    }

    /// A node of this tree that was not removed.
    pub fn is_live(&self, id: NodeId) -> bool {
        (id as usize) < self.nodes.len() && !self.removed.get(id as usize).copied().unwrap_or(false)
    }

    /// Detaches `id`'s subtree: gone from its parent's children, its sizes and counts subtracted up to
    /// the root (whose children stay largest first). Every other id stays valid. `None` for the root,
    /// an unknown or already removed node.
    pub fn remove(&mut self, id: NodeId) -> Option<Removed> {
        if id == 0 || !self.is_live(id) {
            return None;
        }
        if self.removed.is_empty() {
            self.removed = vec![false; self.nodes.len()];
        }
        let sums = self.sums(id);
        let mut count = 0u64;
        let mut stack = vec![id];
        while let Some(x) = stack.pop() {
            self.removed[x as usize] = true;
            count += 1;
            stack.extend_from_slice(self.children(x));
        }
        self.removed_count += count as usize;

        let p = self.nodes[id as usize].parent;
        if self.bin() == Some(id) {
            self.binned = Sums::default(); // goes with its folder
        }
        let (s, l) = self.ranges[p as usize];
        let kids = &mut self.children[s as usize..(s + l) as usize];
        if let Some(at) = kids.iter().position(|&c| c == id) {
            kids[at..].rotate_left(1);
            self.ranges[p as usize].1 -= 1;
        }
        self.roll(p, |a| a.take(&sums));
        let Sums { len, alloc, files, dirs } = sums;
        Some(Removed { len, alloc, files, dirs, nodes: count })
    }

    /// Changes `from` and every folder above it, keeping each parent's children in order.
    fn roll(&mut self, from: NodeId, change: impl Fn(&mut Node)) {
        let mut cur = from;
        loop {
            change(&mut self.nodes[cur as usize]);
            if cur == 0 {
                break;
            }
            self.resort_in_parent(cur);
            cur = self.nodes[cur as usize].parent;
        }
    }

    fn sums(&self, id: NodeId) -> Sums {
        let n = &self.nodes[id as usize];
        Sums { len: n.len, alloc: n.alloc, files: n.files, dirs: n.dirs + u64::from(n.is_dir) }
    }

    /// The drive's `$Recycle.Bin`.
    fn bin(&self) -> Option<NodeId> {
        let named = |&&c: &&NodeId| self.name(c).eq_ignore_ascii_case(RECYCLE_BIN) && self.nodes[c as usize].is_dir;
        self.children(0).iter().find(named).copied()
    }

    /// What went to the Recycle Bin since the scan ([`Tree::add_binned`]).
    pub fn binned(&self) -> Sums {
        self.binned
    }

    /// Items moved to the Recycle Bin (and taken out with [`Tree::remove`]) are still on the drive: their sizes
    /// count as `$Recycle.Bin`'s own, without nodes, until the next scan sees them there. A drive whose bin
    /// the scan didn't have (none was ever used): as the drive root's own.
    pub fn add_binned(&mut self, s: &Sums) {
        self.binned.add(s);
        self.roll(self.bin().unwrap_or(0), |n| n.add(s));
    }

    /// The Recycle Bin was emptied: takes [`Tree::binned`] off again and returns it.
    pub fn empty_binned(&mut self) -> Sums {
        let s = std::mem::take(&mut self.binned);
        self.roll(self.bin().unwrap_or(0), |n| n.take(&s));
        s
    }

    /// Per folder whose sizes changed since the scan: what they were then, for a store that applies the
    /// changes ([`Tree::removed_roots`], [`Tree::binned`]) again on load.
    pub fn as_scanned(&self) -> HashMap<NodeId, Node> {
        let mut out: HashMap<NodeId, Node> = HashMap::new();
        let mut roll = |from: NodeId, change: &dyn Fn(&mut Node)| {
            let mut cur = from;
            loop {
                change(out.entry(cur).or_insert_with(|| self.nodes[cur as usize].clone()));
                if cur == 0 {
                    break;
                }
                cur = self.nodes[cur as usize].parent;
            }
        };
        roll(self.bin().unwrap_or(0), &|n| n.take(&self.binned));
        for (id, _) in self.removed_roots() {
            let s = self.sums(id);
            roll(self.nodes[id as usize].parent, &|n| n.add(&s));
        }
        out
    }

    /// Roots of the removed subtrees, each with its node count, what was removed from it before included
    /// (what `scan.db` records).
    pub fn removed_roots(&self) -> Vec<(NodeId, u64)> {
        let mut out: BTreeMap<NodeId, u64> = BTreeMap::new();
        for (i, _) in self.removed.iter().enumerate().filter(|(_, &gone)| gone) {
            let mut top = i;
            while self.removed[self.nodes[top].parent as usize] {
                top = self.nodes[top].parent as usize;
            }
            *out.entry(top as NodeId).or_default() += 1;
        }
        out.into_iter().collect()
    }

    /// `id` changed its size: moves it among its parent's children until the order holds again.
    fn resort_in_parent(&mut self, id: NodeId) {
        let p = self.nodes[id as usize].parent;
        let (s, l) = self.ranges[p as usize];
        let (s, l) = (s as usize, l as usize);
        let Some(mut at) = self.children[s..s + l].iter().position(|&c| c == id) else { return };
        while at + 1 < l {
            let next = self.children[s + at + 1];
            if self.child_order(id, next) != Ordering::Greater {
                break;
            }
            self.children.swap(s + at, s + at + 1);
            at += 1;
        }
        while at > 0 && self.child_order(self.children[s + at - 1], id) == Ordering::Greater {
            self.children.swap(s + at, s + at - 1);
            at -= 1;
        }
    }

    /// The children order: `alloc` desc, then name (case-insensitive, then exact), then id.
    fn child_order(&self, a: NodeId, b: NodeId) -> Ordering {
        let (na, nb) = (self.name(a), self.name(b));
        self.nodes[b as usize]
            .alloc
            .cmp(&self.nodes[a as usize].alloc)
            .then_with(|| cmp_ci(na, nb))
            .then_with(|| na.cmp(nb))
            .then(a.cmp(&b))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    /// All nodes, index = [`NodeId`] (the store saves them in this order).
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn ids(&self) -> std::ops::Range<NodeId> {
        0..self.nodes.len() as NodeId
    }

    pub fn name(&self, id: NodeId) -> &str {
        let (o, l) = self.spans[id as usize];
        &self.names[o as usize..(o + l) as usize]
    }

    /// Children, largest `alloc` first (ties: name).
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        let (s, l) = self.ranges[id as usize];
        &self.children[s as usize..(s + l) as usize]
    }

    /// `\`-joined path below the root (`Users\me`); the root is `""`.
    pub fn path(&self, id: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = id;
        // The step cap stops a (corrupt) parent cycle from looping forever.
        while cur != 0 && parts.len() <= self.nodes.len() {
            parts.push(self.name(cur));
            cur = self.nodes[cur as usize].parent;
        }
        parts.reverse();
        parts.join("\\")
    }

    /// Node at a `\`- or `/`-separated relative path, matched case-insensitively (as Windows does).
    pub fn find(&self, rel: &str) -> Option<NodeId> {
        let mut cur: NodeId = 0;
        for comp in rel.split(['\\', '/']).filter(|c| !c.is_empty()) {
            cur = *self.children(cur).iter().find(|&&c| cmp_ci(self.name(c), comp) == Ordering::Equal)?;
        }
        Some(cur)
    }

    /// Allocated bytes of the whole tree.
    pub fn root_alloc(&self) -> u64 {
        self.nodes[0].alloc
    }

    /// Volume used bytes the tree can't account for (`volume_used − root alloc`, never negative).
    pub fn gap_bytes(&self) -> u64 {
        self.volume_used.unwrap_or(0).saturating_sub(self.root_alloc())
    }
}

impl From<&Removed> for Sums {
    fn from(r: &Removed) -> Sums {
        Sums { len: r.len, alloc: r.alloc, files: r.files, dirs: r.dirs }
    }
}

impl Sums {
    pub fn add(&mut self, o: &Sums) {
        self.len += o.len;
        self.alloc += o.alloc;
        self.files += o.files;
        self.dirs += o.dirs;
    }

    pub fn take(&mut self, o: &Sums) {
        self.len = self.len.saturating_sub(o.len);
        self.alloc = self.alloc.saturating_sub(o.alloc);
        self.files = self.files.saturating_sub(o.files);
        self.dirs = self.dirs.saturating_sub(o.dirs);
    }
}

impl Node {
    fn add(&mut self, s: &Sums) {
        self.len += s.len;
        self.alloc += s.alloc;
        self.files += s.files;
        self.dirs += s.dirs;
    }

    fn take(&mut self, s: &Sums) {
        self.len = self.len.saturating_sub(s.len);
        self.alloc = self.alloc.saturating_sub(s.alloc);
        self.files = self.files.saturating_sub(s.files);
        self.dirs = self.dirs.saturating_sub(s.dirs);
    }
}

/// Case-insensitive name order without allocating.
pub fn cmp_ci(a: &str, b: &str) -> Ordering {
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
}

/// Re-parents one node of every parent cycle to `NONE` (→ `$Orphans`). `par[0]` is the root (its own
/// parent, a done node); `NONE` entries are orphans already.
fn break_cycles(par: &mut [u32]) {
    // 0 = unvisited, 1 = on the current walk, 2 = known to end at the root or at an orphan.
    let mut state = vec![0u8; par.len()];
    state[0] = 2;
    let mut walk = Vec::new();
    for start in 1..par.len() {
        let mut cur = start;
        loop {
            match state[cur] {
                2 => break,
                // Walked into itself: `cur` is on a cycle.
                1 => {
                    par[cur] = NONE;
                    break;
                }
                _ => {}
            }
            state[cur] = 1;
            walk.push(cur);
            if par[cur] == NONE {
                break;
            }
            cur = par[cur] as usize;
        }
        for w in walk.drain(..) {
            state[w] = 2;
        }
    }
}

/// Flat child lists from a parent array (counting pass, then fill); the root is nobody's child.
fn link_children(par: &[u32]) -> (Vec<(u32, u32)>, Vec<NodeId>) {
    let mut ranges = vec![(0u32, 0u32); par.len()];
    for &p in &par[1..] {
        ranges[p as usize].1 += 1;
    }
    let mut at = 0;
    for r in ranges.iter_mut() {
        r.0 = at;
        at += r.1;
    }
    let mut fill = vec![0u32; par.len()];
    let mut children = vec![0; par.len() - 1];
    for (i, &p) in par.iter().enumerate().skip(1) {
        let r = ranges[p as usize];
        children[(r.0 + fill[p as usize]) as usize] = i as NodeId;
        fill[p as usize] += 1;
    }
    (ranges, children)
}

/// Adds every node into its parent, children before parents, without recursion (trees can be
/// hundreds of thousands deep): breadth-first order, walked backwards.
fn roll_up(nodes: &mut [Node], ranges: &[(u32, u32)], children: &[NodeId]) {
    let mut order: Vec<NodeId> = Vec::with_capacity(nodes.len());
    order.push(0);
    let mut head = 0;
    while head < order.len() {
        let (s, l) = ranges[order[head] as usize];
        order.extend_from_slice(&children[s as usize..(s + l) as usize]);
        head += 1;
    }
    for &id in order[1..].iter().rev() {
        let c = nodes[id as usize].clone();
        let p = &mut nodes[c.parent as usize];
        p.len = p.len.saturating_add(c.len);
        p.alloc = p.alloc.saturating_add(c.alloc);
        p.files += c.files;
        p.dirs += c.dirs + u64::from(c.is_dir);
    }
}

fn sort_children(nodes: &[Node], names: &str, spans: &[(u32, u32)], ranges: &[(u32, u32)], children: &mut [NodeId]) {
    let name = |i: NodeId| {
        let (o, l) = spans[i as usize];
        &names[o as usize..(o + l) as usize]
    };
    for &(s, l) in ranges {
        if l > 1 {
            children[s as usize..(s + l) as usize].sort_unstable_by(|&a, &b| {
                nodes[b as usize]
                    .alloc
                    .cmp(&nodes[a as usize].alloc)
                    .then_with(|| cmp_ci(name(a), name(b)))
                    .then_with(|| name(a).cmp(name(b)))
                    .then(a.cmp(&b))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::attr;
    use std::time::Instant;

    fn dir(id: u64, parent: u64, name: &str) -> Entry {
        Entry {
            id,
            parent,
            name: name.into(),
            is_dir: true,
            len: 0,
            alloc: 0,
            modified: 7,
            attrs: attr::DIRECTORY,
            file_key: None,
        }
    }

    fn file(id: u64, parent: u64, name: &str, len: u64, alloc: u64) -> Entry {
        Entry { id, parent, name: name.into(), is_dir: false, len, alloc, modified: 9, attrs: 0, file_key: None }
    }

    #[test]
    fn hard_link_keeper_is_by_path_not_id() {
        let mut low = file(40, 2, "x.bin", 10, 4096); // lower id, but under "zeta"
        low.file_key = Some(40);
        let mut high = file(41, 3, "x.bin", 10, 4096);
        high.file_key = Some(40);
        let t =
            Tree::build(Source::Walk, 0, vec![dir(0, 0, ""), dir(2, 0, "zeta"), dir(3, 0, "Alpha"), low, high], None);
        assert!(t.node(t.find(r"zeta\x.bin").unwrap()).link_dup);
        assert!(!t.node(t.find(r"alpha\x.bin").unwrap()).link_dup);
        assert_eq!(t.node(t.find("Alpha").unwrap()).alloc, 4096);
    }

    #[test]
    fn hard_link_keeper_takes_the_freshest_sizes() {
        // A listing: the keeper's index entry is stale (0), another name carries the real sizes.
        let mut stale = file(5, 2, "x.bin", 0, 0);
        stale.file_key = Some(9);
        let mut fresh = file(6, 3, "x.bin", 20000, 20480);
        fresh.file_key = Some(9);
        let mut other = file(7, 3, "y.bin", 19000, 8192);
        other.file_key = Some(9);
        let entries = vec![dir(0, 0, ""), dir(2, 0, "a"), dir(3, 0, "b"), stale, fresh, other];
        let t = Tree::build(Source::Walk, 0, entries, None);
        let keep = t.node(t.find(r"a\x.bin").unwrap());
        assert_eq!((keep.link_dup, keep.len, keep.alloc), (false, 20000, 20480));
        for p in [r"b\x.bin", r"b\y.bin"] {
            let d = t.node(t.find(p).unwrap());
            assert_eq!((d.link_dup, d.len, d.alloc, d.files), (true, 0, 0, 0));
        }
        assert_eq!((t.node(0).alloc, t.node(0).files), (20480, 1));
        assert_eq!(t.node(t.find("b").unwrap()).alloc, 0);
    }

    fn sample() -> Tree {
        let mut link_a = file(30, 2, "a.bin", 100, 4096);
        link_a.file_key = Some(30);
        let mut link_b = file((1 << 48) + 1, 3, "b-link.bin", 100, 4096);
        link_b.file_key = Some(30);
        let mut reparse = dir(6, 0, "Junction");
        reparse.attrs |= attr::REPARSE;
        let mut d2 = dir(2, 0, "Alpha");
        d2.alloc = 4096; // folder's own index
        let entries = vec![
            link_b,
            file(10, 3, "Big.iso", 1000, 8192),
            dir(3, 0, "beta"),
            d2,
            link_a,
            file(11, 2, "small.txt", 5, 4096),
            reparse,
            dir(0, 0, ""),
            file(50, 999, "lost.txt", 1, 4096), // parent never arrives
        ];
        Tree::build(Source::Walk, 0, entries, Some(100_000))
    }

    #[test]
    fn rolls_up_and_orders() {
        let t = sample();
        let root = t.node(0);
        // 4096 (Alpha) + 4096 (a.bin) + 4096 (small) + 8192 (Big) + 0 (dup) + 4096 (lost)
        assert_eq!(root.alloc, 24576);
        assert_eq!(t.root_alloc(), 24576);
        assert_eq!((root.files, root.dirs), (4, 4)); // a.bin small Big lost; Alpha beta Junction $Orphans
        assert_eq!(t.gap_bytes(), 100_000 - 24576);

        let names: Vec<&str> = t.children(0).iter().map(|&c| t.name(c)).collect();
        // alloc desc: Alpha 12288, beta 8192, $Orphans 4096, Junction 0
        assert_eq!(names, ["Alpha", "beta", "$Orphans", "Junction"]);
        let alpha = t.find("alpha").unwrap();
        assert_eq!(t.node(alpha).alloc, 12288);
        assert_eq!(t.name(t.children(alpha)[0]), "a.bin");
        assert_eq!(t.path(alpha), "Alpha");
    }

    #[test]
    fn hard_links_count_once_smallest_path_wins() {
        let t = sample();
        let a = t.find(r"Alpha\a.bin").unwrap();
        let b = t.find("beta/b-link.bin").unwrap();
        assert!(!t.node(a).link_dup);
        assert!(t.node(b).link_dup);
        assert_eq!((t.node(b).len, t.node(b).alloc, t.node(b).files), (0, 0, 0));
        assert_eq!(t.node(t.find("beta").unwrap()).alloc, 8192);
    }

    #[test]
    fn orphans_and_reparse() {
        let t = sample();
        let o = t.find("$orphans").unwrap();
        assert_eq!(t.children(o).len(), 1);
        assert_eq!(t.path(t.children(o)[0]), r"$Orphans\lost.txt");
        let j = t.find("Junction").unwrap();
        assert!(t.children(j).is_empty());
        assert_ne!(t.node(j).attrs & attr::REPARSE, 0);
        assert_eq!(t.find(""), Some(0));
        assert_eq!(t.find("nope\\x"), None);
        assert_eq!(t.find("beta\\Big.iso\\x"), None);
    }

    #[test]
    fn no_orphans_dir_when_not_needed() {
        let t = Tree::build(Source::Mft, 5, vec![dir(5, 5, ""), file(6, 5, "x", 1, 1)], None);
        assert_eq!(t.len(), 2);
        assert_eq!(t.find("$Orphans"), None);
        assert_eq!(t.gap_bytes(), 0);
    }

    #[test]
    fn cycles_become_orphans() {
        let entries = vec![dir(0, 0, ""), dir(1, 2, "a"), dir(2, 1, "b"), file(3, 2, "f", 7, 8), dir(4, 4, "self")];
        let t = Tree::build(Source::Walk, 0, entries, None);
        let o = t.find("$Orphans").unwrap();
        assert_eq!(t.children(o).len(), 2); // one member of the a/b cycle, and "self"
        assert_eq!(t.root_alloc(), 8);
        assert_eq!(t.node(0).files, 1);
        for id in t.ids() {
            let _ = t.path(id); // terminates
        }
    }

    #[test]
    fn deep_chain_does_not_overflow() {
        let n = 100_000u64;
        let mut e = vec![dir(0, 0, "")];
        for i in 1..=n {
            e.push(dir(i, i - 1, "d"));
        }
        e.push(file(n + 1, n, "leaf", 3, 4096));
        let t = Tree::build(Source::Walk, 0, e, None);
        assert_eq!(t.root_alloc(), 4096);
        assert_eq!(t.node(0).dirs, n);
        assert_eq!(t.path(n as NodeId + 1).len(), (n as usize) * 2 + 4);
        drop(t); // no recursive Drop either
    }

    #[test]
    fn remove_detaches_and_rolls_up() {
        let mut t = sample();
        let before = t.len();
        let alpha = t.find("Alpha").unwrap();
        let small = t.find(r"Alpha\small.txt").unwrap();
        let r = t.remove(small).unwrap();
        assert_eq!((r.len, r.alloc, r.nodes), (5, 4096, 1));
        assert_eq!(t.node(alpha).alloc, 8192);
        assert_eq!((t.node(0).alloc, t.node(0).files), (24576 - 4096, 3));
        assert!(t.find(r"Alpha\small.txt").is_none());
        assert!(!t.is_live(small) && t.is_live(alpha));
        assert_eq!((t.len(), t.live_len()), (before, before - 1));
        assert!(t.remove(small).is_none(), "twice");
        assert!(t.remove(0).is_none(), "the root");
        assert!(t.remove(t.len() as NodeId).is_none());
        // Alpha (8192) now ties with beta (8192): ordered by name again
        let names: Vec<&str> = t.children(0).iter().map(|&c| t.name(c)).collect();
        assert_eq!(names, ["Alpha", "beta", "$Orphans", "Junction"]);

        // a folder: its whole subtree goes, the counts too
        let r = t.remove(alpha).unwrap();
        assert_eq!((r.alloc, r.nodes), (8192, 2));
        let a_bin = t.ids().find(|&i| t.name(i) == "a.bin").unwrap();
        assert!(!t.is_live(a_bin));
        assert_eq!((t.node(0).alloc, t.node(0).files, t.node(0).dirs), (12288, 2, 3));
        let names: Vec<&str> = t.children(0).iter().map(|&c| t.name(c)).collect();
        assert_eq!(names, ["beta", "$Orphans", "Junction"]);
        assert_eq!(t.live_len(), before - 3);
    }

    #[test]
    fn remove_keeps_ancestors_sorted() {
        let entries = vec![
            dir(0, 0, ""),
            dir(1, 0, "a"),
            dir(2, 0, "b"),
            dir(3, 0, "c"),
            file(4, 1, "big", 1, 30_000),
            file(5, 1, "x", 1, 1000),
            file(6, 2, "y", 1, 20_000),
            file(7, 3, "z", 1, 10_000),
        ];
        let mut t = Tree::build(Source::Walk, 0, entries, None);
        let order = |t: &Tree| t.children(0).iter().map(|&c| t.name(c).to_string()).collect::<Vec<_>>();
        assert_eq!(order(&t), ["a", "b", "c"]);
        t.remove(t.find(r"a\big").unwrap()).unwrap();
        assert_eq!(order(&t), ["b", "c", "a"]);
        assert_eq!(t.node(0).alloc, 31_000);
    }

    #[test]
    fn the_bin_takes_what_is_recycled() {
        let entries = |bin: bool| {
            let mut e = vec![dir(0, 0, ""), dir(2, 0, "b"), dir(3, 0, "c"), dir(4, 2, "sub")];
            e.extend([file(5, 4, "big", 1, 30_000), file(6, 4, "y", 1, 20_000), file(7, 3, "z", 1, 10_000)]);
            if bin {
                e.extend([dir(1, 0, "$RECYCLE.BIN"), file(8, 1, "$R", 1, 1000)]);
            }
            e
        };
        let order = |t: &Tree| t.children(0).iter().map(|&c| t.name(c).to_string()).collect::<Vec<_>>();
        let mut t = Tree::build(Source::Walk, 0, entries(true), Some(100_000));
        let (whole, gap) = (t.node(0).clone(), t.gap_bytes());
        assert_eq!(order(&t), ["b", "c", "$RECYCLE.BIN"]);
        let r = t.remove(t.find(r"b\sub").unwrap()).unwrap();
        assert_eq!((r.alloc, r.files, r.dirs), (50_000, 2, 1));
        t.add_binned(&(&r).into());
        assert_eq!(order(&t), ["$RECYCLE.BIN", "c", "b"], "it moves up too");
        assert_eq!((t.node(0), t.gap_bytes()), (&whole, gap));
        let bin = t.find("$Recycle.Bin").unwrap();
        assert_eq!((t.node(bin).alloc, t.node(bin).files, t.node(bin).dirs), (51_000, 3, 1));

        // what the scan read, to store beside the changes
        let was = t.as_scanned();
        let fresh = Tree::build(Source::Walk, 0, entries(true), Some(100_000));
        for (&id, n) in &was {
            assert_eq!(n, fresh.node(id), "{}", fresh.path(id));
        }
        for id in t.ids().filter(|id| t.is_live(*id) && !was.contains_key(id)) {
            assert_eq!(t.node(id), fresh.node(id));
        }

        assert_eq!(t.empty_binned(), Sums::from(&r));
        assert_eq!((t.node(bin).alloc, t.node(0).alloc, t.binned()), (1000, 11_000, Sums::default()));
        assert_eq!(order(&t), ["c", "$RECYCLE.BIN", "b"]);
        // the folder itself goes: what it held goes with it
        t.add_binned(&(&r).into());
        assert_eq!(t.remove(bin).unwrap().alloc, 51_000);
        assert_eq!((t.node(0).alloc, t.empty_binned()), (10_000, Sums::default()));

        // no bin on the drive yet: its root has the bytes
        let mut t = Tree::build(Source::Walk, 0, entries(false), None);
        let whole = t.node(0).clone();
        let r = t.remove(t.find("b").unwrap()).unwrap();
        t.add_binned(&(&r).into());
        assert_eq!((order(&t), t.node(0)), (vec!["c".to_string()], &whole));
        t.empty_binned();
        assert_eq!(t.node(0).alloc, 10_000);
    }

    /// `n` entries below the root: n/20 folders (a bushy tree), the rest files.
    fn synthetic(n: u64) -> Vec<Entry> {
        let mut e = vec![dir(0, 0, "")];
        let dirs = n / 20;
        for i in 1..=dirs {
            e.push(dir(i, i / 8, &format!("dir{i}")));
        }
        for i in 0..n - dirs {
            let a = (i % 5000 + 4095) & !4095;
            let mut f = file(dirs + 1 + i, 1 + (i * 7919) % dirs, &format!("file{i}.dat"), i % 5000, a);
            f.file_key = Some(f.id);
            e.push(f);
        }
        e
    }

    #[test]
    fn fifty_k_synthetic() {
        let t = Tree::build(Source::Mft, 0, synthetic(50_000), None);
        assert_eq!(t.len(), 50_001);
        assert_eq!(t.node(0).files + t.node(0).dirs, 50_000);
    }

    #[test]
    #[ignore = "perf: 1M entries"]
    fn million_entries() {
        let e = synthetic(1_000_000);
        let start = Instant::now();
        let t = Tree::build(Source::Mft, 0, e, None);
        eprintln!("build 1M: {:?}", start.elapsed());
        assert_eq!(t.len(), 1_000_001);
    }
}
