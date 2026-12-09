//! What the disk page asks of a finished scan (`scan_children`, `scan_node`, `scan_map`, `scan_types`,
//! `scan_search`): pure functions of a [`Tree`] and its [`Labels`]. Shapes and field names are the
//! contract in `src/api/types.ts` (JSON camelCase).

use super::labels::{ext_of, Cat, CleanMark, Labels};
use super::tree::{cmp_ci, NodeId, Tree};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

/// `scan_children` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    Alloc,
    Len,
    Name,
    Files,
    Modified,
}

/// One file or folder of a scan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: NodeId,
    pub name: String,
    pub is_dir: bool,
    pub len: u64,
    pub alloc: u64,
    pub files: u64,
    pub dirs: u64,
    /// Children count.
    pub kids: u64,
    /// Unix ms; 0 = unknown.
    pub modified: i64,
    pub cat: Cat,
    pub lock: bool,
    pub link_dup: bool,
    /// `auto` = in one-click cleaning, `ask` = listed for the owner; none for protected / private.
    pub clean: Option<CleanMark>,
    /// A privacy folder or inside one: shown closed (`kids` 0).
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    pub total: u64,
    pub rows: Vec<T>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    pub row: Row,
    /// `C:\Users\me`; the root is `C:\`.
    pub path: String,
    /// Ids from the root down to the node, both included.
    pub chain: Vec<NodeId>,
}

pub const MAP_DIR: u8 = 1;
pub const MAP_CUT: u8 = 2;
pub const MAP_LOCK: u8 = 4;
pub const MAP_REST: u8 = 8;
/// One-click cleanable / for the owner to decide (cut and rest blocks: the larger share of their bytes).
pub const MAP_AUTO: u8 = 16;
pub const MAP_ASK: u8 = 32;
/// A privacy folder, drawn closed.
pub const MAP_PRIVATE: u8 = 64;

/// `MapData.cleans` slots.
const CL_AUTO: usize = 0;
const CL_ASK: usize = 1;
const CL_NONE: usize = 2;
const CL_LOCK: usize = 3;

/// Which `cleans` slot a node's own bytes go to: lock and privacy folders first, then auto / ask, else none.
fn clean_slot(labels: &Labels, id: NodeId) -> usize {
    if labels.lock(id) || labels.private(id) {
        CL_LOCK
    } else {
        match labels.clean(id) {
            Some(CleanMark::Auto) => CL_AUTO,
            Some(CleanMark::Ask) => CL_ASK,
            None => CL_NONE,
        }
    }
}

/// The treemap of one folder, pruned to what can be drawn (parallel arrays; index 0 = the folder).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapData {
    pub root: NodeId,
    pub ids: Vec<NodeId>,
    /// Index into these arrays; -1 for index 0.
    pub parent: Vec<i32>,
    pub alloc: Vec<u64>,
    pub flags: Vec<u8>,
    /// Index into `CATS`.
    pub cat: Vec<u8>,
    pub names: Vec<String>,
    /// Bytes per category below the root.
    pub cats: Vec<u64>,
    /// Bytes below the root by cleanability: [auto, ask, none, lock].
    pub cleans: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeRow {
    /// `.iso`; `''` = no extension.
    pub ext: String,
    pub cat: Cat,
    pub bytes: u64,
    pub files: u64,
}

/// Everything optional; all given parts must match. Files only unless `dirs`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchQuery {
    /// Name contains (case-insensitive); `*` and `?` are wildcards.
    pub text: Option<String>,
    /// `.iso` (or `iso`): any of them; `''` = no extension.
    pub exts: Option<Vec<String>>,
    pub cat: Option<Cat>,
    pub min_bytes: Option<u64>,
    pub max_bytes: Option<u64>,
    /// Not modified for more than / within this many days.
    pub older_days: Option<f64>,
    pub newer_days: Option<f64>,
    pub dirs: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRow {
    #[serde(flatten)]
    pub row: Row,
    /// `C:\Users\me\Downloads`.
    pub parent_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub total: u64,
    /// Allocated bytes of all hits (a hit inside a hit folder counted once).
    pub total_bytes: u64,
    pub rows: Vec<SearchRow>,
    /// Every hit and every folder above one, up to the scope; at most [`LIT_CAP`].
    pub lit: Vec<NodeId>,
}

pub const LIT_CAP: usize = 200_000;

/// Unix ms of a FILETIME; 0 (unknown) and anything before 1970 stay 0.
pub fn filetime_ms(ft: u64) -> i64 {
    ((ft / 10_000) as i64 - 11_644_473_600_000).max(0)
}

/// `C` + `Users\me` → `C:\Users\me`; the root → `C:\`.
fn full_path(letter: char, tree: &Tree, id: NodeId) -> String {
    super::engine::full_path(letter, &tree.path(id))
}

/// A node the page may ask about: in the tree and not removed.
pub fn check(tree: &Tree, id: NodeId) -> Result<()> {
    if id as usize >= tree.len() {
        return Err(Error::Refused(format!("no node {id}")));
    }
    if !tree.is_live(id) {
        return Err(Error::Gone(format!("node {id} was removed")));
    }
    Ok(())
}

/// [`check`], and not inside a privacy folder (the folder itself is visible, closed).
pub fn visible(tree: &Tree, labels: &Labels, id: NodeId) -> Result<()> {
    check(tree, id)?;
    if labels.inside_private(tree, id) {
        return Err(Error::Refused(format!("node {id} is inside a privacy folder")));
    }
    Ok(())
}

/// The children a query may look at: none below a privacy folder.
pub fn open_children<'t>(tree: &'t Tree, labels: &Labels, id: NodeId) -> &'t [NodeId] {
    if labels.private(id) {
        &[]
    } else {
        tree.children(id)
    }
}

pub fn row(tree: &Tree, labels: &Labels, id: NodeId) -> Row {
    let n = tree.node(id);
    Row {
        id,
        name: tree.name(id).to_owned(),
        is_dir: n.is_dir,
        len: n.len,
        alloc: n.alloc,
        files: n.files,
        dirs: n.dirs,
        kids: open_children(tree, labels, id).len() as u64,
        modified: filetime_ms(n.modified),
        cat: labels.cat(id),
        lock: labels.lock(id),
        link_dup: n.link_dup,
        clean: labels.clean(id),
        private: labels.private(id),
    }
}

/// A page of `node`'s children. `alloc` desc is the tree's own order; other orders sort per request
/// (ties keep the tree's order).
pub fn children(
    tree: &Tree,
    labels: &Labels,
    node: NodeId,
    sort: SortKey,
    desc: bool,
    offset: usize,
    limit: usize,
) -> Result<Page<Row>> {
    visible(tree, labels, node)?;
    let kids = open_children(tree, labels, node);
    let total = kids.len() as u64;
    let take =
        |ids: &mut dyn Iterator<Item = NodeId>| ids.skip(offset).take(limit).map(|id| row(tree, labels, id)).collect();
    let rows = match (sort, desc) {
        (SortKey::Alloc, true) => take(&mut kids.iter().copied()),
        (SortKey::Alloc, false) => take(&mut kids.iter().rev().copied()),
        _ => {
            let mut ids = kids.to_vec();
            let key = |a: NodeId, b: NodeId| -> Ordering {
                let (x, y) = (tree.node(a), tree.node(b));
                match sort {
                    SortKey::Alloc => x.alloc.cmp(&y.alloc),
                    SortKey::Len => x.len.cmp(&y.len),
                    SortKey::Files => x.files.cmp(&y.files),
                    SortKey::Modified => x.modified.cmp(&y.modified),
                    SortKey::Name => cmp_ci(tree.name(a), tree.name(b)).then_with(|| tree.name(a).cmp(tree.name(b))),
                }
            };
            if desc {
                ids.sort_by(|&a, &b| key(b, a));
            } else {
                ids.sort_by(|&a, &b| key(a, b));
            }
            take(&mut ids.into_iter())
        }
    };
    Ok(Page { total, rows })
}

/// `node` with its full path and the chain of ids from the root.
pub fn node(tree: &Tree, labels: &Labels, letter: char, id: NodeId) -> Result<NodeInfo> {
    visible(tree, labels, id)?;
    let mut chain = vec![id];
    let mut cur = id;
    while cur != 0 && chain.len() <= tree.len() {
        cur = tree.node(cur).parent;
        chain.push(cur);
    }
    chain.reverse();
    Ok(NodeInfo { row: row(tree, labels, id), path: full_path(letter, tree, id), chain })
}

/// The treemap of `node`: blocks largest first until `max_blocks` are taken or the next is below
/// 1/400 000 of the drive's bytes. A folder none of whose children were taken is one block
/// ([`MAP_CUT`]); a taken folder whose taken children don't add up to it gets one [`MAP_REST`] block
/// for the difference (its untaken children and its own bytes). Zero-byte items are never taken.
/// Parents come before children, a folder's children largest first. `ids.len()` ≤ 1 + `max_blocks` +
/// the rest blocks.
pub fn map(tree: &Tree, labels: &Labels, node: NodeId, max_blocks: usize) -> Result<MapData> {
    visible(tree, labels, node)?;
    const NONE: u32 = u32::MAX;
    let min = (tree.root_alloc() / 400_000).max(1);

    // Pick. Each folder's children enter the heap one at a time in their (alloc desc) order, so the
    // taken children of a folder are always a prefix of its child list.
    let mut ids: Vec<NodeId> = vec![node];
    let mut parent: Vec<u32> = vec![NONE];
    let mut taken: Vec<u32> = vec![0];
    let mut taken_sum: Vec<u64> = vec![0];
    // (alloc, Reverse(seq), parent index, position in the parent's children)
    type Cand = (u64, Reverse<u64>, u32, u32);
    let mut heap: BinaryHeap<Cand> = BinaryHeap::new();
    let mut seq = 0u64;
    let offer = |heap: &mut BinaryHeap<Cand>, seq: &mut u64, dir: NodeId, at: u32, pos: u32| {
        if let Some(&c) = open_children(tree, labels, dir).get(pos as usize) {
            let a = tree.node(c).alloc;
            if a > 0 {
                heap.push((a, Reverse(*seq), at, pos));
                *seq += 1;
            }
        }
    };
    if tree.node(node).is_dir {
        offer(&mut heap, &mut seq, node, 0, 0);
    }
    while ids.len() - 1 < max_blocks {
        let Some((a, _, p, pos)) = heap.pop() else { break };
        if a < min {
            break; // the largest left is too small: so is everything else
        }
        let dir = ids[p as usize];
        let c = tree.children(dir)[pos as usize];
        let i = ids.len() as u32;
        ids.push(c);
        parent.push(p);
        taken.push(0);
        taken_sum.push(0);
        taken[p as usize] += 1;
        taken_sum[p as usize] += a;
        offer(&mut heap, &mut seq, dir, p, pos + 1);
        if tree.node(c).is_dir {
            offer(&mut heap, &mut seq, c, i, 0);
        }
    }
    drop(heap);

    let m = ids.len();
    let mut cut = vec![false; m];
    let mut rest = vec![0u64; m];
    for j in 0..m {
        let n = tree.node(ids[j]);
        if !n.is_dir {
            continue;
        }
        if taken[j] == 0 {
            cut[j] = labels.private(ids[j]) || tree.children(ids[j]).first().is_some_and(|&c| tree.node(c).alloc > 0);
        } else {
            rest[j] = n.alloc.saturating_sub(taken_sum[j]);
        }
    }

    // Bytes per category: below `node` (the legend), and per cut folder / rest block (its colour).
    // A rest block is locked only if everything it stands for is.
    let index: HashMap<NodeId, u32> = ids.iter().enumerate().map(|(j, &id)| (id, j as u32)).collect();
    let mut counters = vec![[0u64; 8]; m];
    let mut clean_counters = vec![[0u64; 4]; m];
    let mut rest_lock: Vec<bool> = ids.iter().map(|&id| labels.lock(id)).collect();
    let mut cats = [0u64; 8];
    let mut cleans = [0u64; 4];
    // (node, block its bytes go to, picked index)
    let mut stack: Vec<(NodeId, u32, u32)> = vec![(node, NONE, 0)];
    while let Some((id, owner, pk)) = stack.pop() {
        let n = tree.node(id);
        let cat = labels.cat(id) as usize;
        let slot = clean_slot(labels, id);
        let to = if pk != NONE { pk } else { owner };
        // a privacy folder is one block of its own category: never looked into
        if !n.is_dir || labels.private(id) {
            cats[cat] += n.alloc;
            cleans[slot] += n.alloc;
            if to != NONE {
                counters[to as usize][cat] += n.alloc;
                clean_counters[to as usize][slot] += n.alloc;
            }
            continue;
        }
        let open = pk != NONE && !cut[pk as usize];
        let mut sum = 0u64;
        for (i, &c) in tree.children(id).iter().enumerate() {
            let a = tree.node(c).alloc;
            if a == 0 {
                break; // children are largest first: the rest are empty too
            }
            sum += a;
            if open && (i as u32) < taken[pk as usize] {
                stack.push((c, NONE, index[&c]));
            } else {
                if open {
                    rest_lock[pk as usize] &= labels.lock(c);
                }
                stack.push((c, to, NONE));
            }
        }
        let own = n.alloc.saturating_sub(sum);
        cats[cat] += own;
        cleans[slot] += own;
        if to != NONE {
            counters[to as usize][cat] += own;
            clean_counters[to as usize][slot] += own;
        }
    }
    let top = |j: usize, fallback: Cat| -> u8 {
        let c = &counters[j];
        let best = (0..8).max_by_key(|&k| (c[k], Reverse(k))).unwrap_or(0);
        if c[best] == 0 {
            fallback as u8
        } else {
            best as u8
        }
    };
    // A cut / rest block: auto or ask when that is the larger share of its bytes.
    let clean_flag = |j: usize| -> u8 {
        let c = &clean_counters[j];
        let best = (0..4).max_by_key(|&k| (c[k], Reverse(k))).unwrap_or(CL_NONE);
        match best {
            CL_AUTO if c[best] > 0 => MAP_AUTO,
            CL_ASK if c[best] > 0 => MAP_ASK,
            _ => 0,
        }
    };
    let own_flag = |id: NodeId| -> u8 {
        match labels.clean(id) {
            Some(CleanMark::Auto) => MAP_AUTO,
            Some(CleanMark::Ask) => MAP_ASK,
            None => 0,
        }
    };

    // Lay out: per picked folder its children (picked ones in pick order = alloc desc, the rest block
    // slotted in by size), then breadth first from the root.
    #[derive(Clone, Copy)]
    enum Item {
        Picked(u32),
        Rest(u32),
    }
    let value = |it: Item| match it {
        Item::Picked(j) => tree.node(ids[j as usize]).alloc,
        Item::Rest(j) => rest[j as usize],
    };
    let mut kids: Vec<Vec<Item>> = vec![Vec::new(); m];
    for j in 1..m {
        kids[parent[j] as usize].push(Item::Picked(j as u32));
    }
    for j in 0..m {
        if rest[j] > 0 {
            let at = kids[j].partition_point(|&it| value(it) >= rest[j]);
            kids[j].insert(at, Item::Rest(j as u32));
        }
    }
    let mut out = MapData { root: node, cats: cats.to_vec(), cleans: cleans.to_vec(), ..MapData::default() };
    let mut queue: std::collections::VecDeque<(Item, i32)> = std::collections::VecDeque::from([(Item::Picked(0), -1)]);
    while let Some((it, up)) = queue.pop_front() {
        let at = out.ids.len() as i32;
        out.parent.push(up);
        out.alloc.push(value(it));
        match it {
            Item::Picked(j) => {
                let (j, id) = (j as usize, ids[j as usize]);
                let n = tree.node(id);
                let mut flags = 0;
                if n.is_dir {
                    flags |= MAP_DIR;
                }
                if cut[j] {
                    flags |= MAP_CUT;
                }
                if labels.lock(id) {
                    flags |= MAP_LOCK;
                }
                if labels.private(id) {
                    flags |= MAP_PRIVATE;
                } else if cut[j] {
                    flags |= clean_flag(j);
                } else {
                    flags |= own_flag(id);
                }
                out.ids.push(id);
                out.flags.push(flags);
                out.cat.push(if cut[j] { top(j, labels.cat(id)) } else { labels.cat(id) as u8 });
                out.names.push(tree.name(id).to_owned());
                queue.extend(kids[j].iter().map(|&k| (k, at)));
            }
            Item::Rest(j) => {
                let j = j as usize;
                out.ids.push(ids[j]);
                out.flags.push(MAP_REST | if rest_lock[j] { MAP_LOCK } else { 0 } | clean_flag(j));
                out.cat.push(top(j, labels.cat(ids[j])));
                out.names.push(String::new());
            }
        }
    }
    Ok(out)
}

/// Files below `node` grouped by extension (lower-cased), largest first; `cat`: only files of that
/// category. A row's category is the one with the most bytes among its files.
pub fn types(tree: &Tree, labels: &Labels, node: NodeId, cat: Option<Cat>, limit: usize) -> Result<Vec<TypeRow>> {
    visible(tree, labels, node)?;
    struct Acc {
        bytes: u64,
        files: u64,
        cats: [u64; 8],
    }
    let mut by_ext: HashMap<String, Acc> = HashMap::new();
    let mut key = String::new();
    let mut stack = vec![node];
    while let Some(id) = stack.pop() {
        let n = tree.node(id);
        if n.is_dir {
            stack.extend_from_slice(open_children(tree, labels, id));
            continue;
        }
        if n.link_dup {
            continue; // counted at its other name
        }
        let c = labels.cat(id);
        if cat.is_some_and(|want| want != c) {
            continue;
        }
        key.clear();
        if let Some(e) = ext_of(tree.name(id)) {
            key.push('.');
            key.extend(e.chars().flat_map(char::to_lowercase));
        }
        let acc = match by_ext.get_mut(key.as_str()) {
            Some(a) => a,
            None => by_ext.entry(key.clone()).or_insert(Acc { bytes: 0, files: 0, cats: [0; 8] }),
        };
        acc.bytes += n.alloc;
        acc.files += n.files;
        acc.cats[c as usize] += n.alloc.max(1); // empty files still vote
    }
    let mut rows: Vec<TypeRow> = by_ext
        .into_iter()
        .map(|(ext, a)| {
            let best = (0..8).max_by_key(|&k| (a.cats[k], Reverse(k))).unwrap_or(7);
            TypeRow { ext, cat: Cat::from_index(best as u8), bytes: a.bytes, files: a.files }
        })
        .collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| b.files.cmp(&a.files)).then_with(|| a.ext.cmp(&b.ext)));
    rows.truncate(limit);
    Ok(rows)
}

/// A `*` / `?` pattern over lower-cased chars; matches anywhere in the name (implicit `*` at both ends).
struct Glob(Vec<char>);

impl Glob {
    fn new(text: &str) -> Glob {
        let mut p = vec!['*'];
        p.extend(text.trim().chars().flat_map(char::to_lowercase));
        p.push('*');
        p.dedup_by(|a, b| *a == '*' && *b == '*');
        Glob(p)
    }

    /// Classic greedy match with one backtrack point per `*`.
    fn matches(&self, s: &[char]) -> bool {
        let p = &self.0;
        let (mut i, mut j) = (0, 0);
        let mut star: Option<(usize, usize)> = None;
        while i < s.len() {
            if j < p.len() && (p[j] == '?' || (p[j] != '*' && p[j] == s[i])) {
                i += 1;
                j += 1;
            } else if j < p.len() && p[j] == '*' {
                star = Some((j, i));
                j += 1;
            } else if let Some((sj, si)) = star {
                j = sj + 1;
                i = si + 1;
                star = Some((sj, si + 1));
            } else {
                return false;
            }
        }
        p[j..].iter().all(|&c| c == '*')
    }
}

/// Files (and folders, with `dirs`) below `node` matching `q`. `rows`: the `limit` largest hits;
/// `lit`: every hit and every folder between it and `node`. `now_ms`: the age filters' "now".
pub fn search(
    tree: &Tree,
    labels: &Labels,
    letter: char,
    node: NodeId,
    q: &SearchQuery,
    limit: usize,
    now_ms: i64,
) -> Result<SearchResult> {
    visible(tree, labels, node)?;
    let glob = q.text.as_deref().filter(|t| !t.trim().is_empty()).map(Glob::new);
    let exts: Option<Vec<String>> = q.exts.as_ref().filter(|v| !v.is_empty()).map(|v| {
        v.iter().map(|e| e.trim().trim_start_matches('.').chars().flat_map(char::to_lowercase).collect()).collect()
    });
    let day = 86_400_000f64;
    let older = q.older_days.map(|d| now_ms - (d * day) as i64);
    let newer = q.newer_days.map(|d| now_ms - (d * day) as i64);
    let dirs = q.dirs.unwrap_or(false);

    let mut name_buf: Vec<char> = Vec::new();
    let mut ext_buf = String::new();
    let mut hit = |id: NodeId| -> bool {
        let n = tree.node(id);
        if n.is_dir && !dirs {
            return false;
        }
        if q.min_bytes.is_some_and(|b| n.alloc < b) || q.max_bytes.is_some_and(|b| n.alloc > b) {
            return false;
        }
        if q.cat.is_some_and(|c| c != labels.cat(id)) {
            return false;
        }
        if older.is_some() || newer.is_some() {
            let t = filetime_ms(n.modified);
            if t == 0 || older.is_some_and(|o| t >= o) || newer.is_some_and(|w| t < w) {
                return false;
            }
        }
        let name = tree.name(id);
        if let Some(exts) = &exts {
            ext_buf.clear();
            ext_buf.extend(ext_of(name).unwrap_or("").chars().flat_map(char::to_lowercase));
            if !exts.contains(&ext_buf) {
                return false;
            }
        }
        if let Some(g) = &glob {
            name_buf.clear();
            name_buf.extend(name.chars().flat_map(char::to_lowercase));
            if !g.matches(&name_buf) {
                return false;
            }
        }
        true
    };

    let mut total = 0u64;
    let mut total_bytes = 0u64;
    let mut best: BinaryHeap<Reverse<(u64, Reverse<NodeId>)>> = BinaryHeap::new();
    let mut lit: Vec<NodeId> = Vec::new();
    // The chain from `node` to the current node's parent: (id, already lit, a hit at or above it).
    let mut path: Vec<(NodeId, bool, bool)> = Vec::new();
    let mut stack: Vec<(NodeId, u32)> = vec![(node, 0)];
    while let Some((id, depth)) = stack.pop() {
        path.truncate(depth as usize);
        let under_hit = path.last().is_some_and(|p| p.2);
        let is_hit = id != node && hit(id);
        if is_hit {
            total += 1;
            let alloc = tree.node(id).alloc;
            if !under_hit {
                total_bytes += alloc;
            }
            best.push(Reverse((alloc, Reverse(id))));
            if best.len() > limit {
                best.pop();
            }
            if lit.len() < LIT_CAP {
                lit.push(id);
            }
            for p in path.iter_mut().rev() {
                if p.1 {
                    break;
                }
                p.1 = true;
                if lit.len() < LIT_CAP {
                    lit.push(p.0);
                }
            }
        }
        let kids = open_children(tree, labels, id);
        if !kids.is_empty() {
            path.push((id, false, under_hit || is_hit));
            stack.extend(kids.iter().rev().map(|&c| (c, depth + 1)));
        }
    }
    let mut top: Vec<(u64, NodeId)> = best.into_iter().map(|Reverse((a, Reverse(id)))| (a, id)).collect();
    top.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let rows = top
        .into_iter()
        .map(|(_, id)| SearchRow {
            row: row(tree, labels, id),
            parent_path: full_path(letter, tree, tree.node(id).parent),
        })
        .collect();
    Ok(SearchResult { total, total_bytes, rows, lit })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protect::Protect;
    use crate::scan::{attr, Entry, Source};
    use std::time::Instant;

    const T2026: u64 = 134_100_000_000_000_000; // a FILETIME in 2025
    fn e(id: u64, parent: u64, name: &str, dir: bool, alloc: u64) -> Entry {
        Entry {
            id,
            parent,
            name: name.into(),
            is_dir: dir,
            len: alloc / 2,
            alloc,
            modified: if dir { 0 } else { T2026 + id * 10_000_000 * 86_400 },
            attrs: if dir { attr::DIRECTORY } else { 0 },
            file_key: None,
        }
    }

    /// ```text
    /// (root)
    /// ├── Users\me\Downloads: big.iso 50 000, a.zip 9 000, notes.TXT 1 000, x 0
    /// ├── Users\me\Pictures:  p1.jpg 20 000, p2.JPG 10 000
    /// ├── Windows:            k.dll 30 000
    /// └── tiny.bin 1
    /// ```
    fn sample() -> (Tree, Labels) {
        let entries = vec![
            e(0, 0, "", true, 0),
            e(1, 0, "Users", true, 0),
            e(2, 1, "me", true, 0),
            e(3, 2, "Downloads", true, 0),
            e(4, 3, "big.iso", false, 50_000),
            e(5, 3, "a.zip", false, 9_000),
            e(6, 3, "notes.TXT", false, 1_000),
            e(7, 3, "x", false, 0),
            e(8, 2, "Pictures", true, 0),
            e(9, 8, "p1.jpg", false, 20_000),
            e(10, 8, "p2.JPG", false, 10_000),
            e(11, 0, "Windows", true, 0),
            e(12, 11, "k.dll", false, 30_000),
            e(13, 0, "tiny.bin", false, 1),
        ];
        let t = Tree::build(Source::Walk, 0, entries, None);
        let l = Labels::compute(&t, &Protect::base());
        (t, l)
    }

    fn id(t: &Tree, p: &str) -> NodeId {
        t.find(p).unwrap_or_else(|| panic!("no {p}"))
    }

    #[test]
    fn children_pages_and_sorts() {
        let (t, l) = sample();
        let dl = id(&t, r"Users\me\Downloads");
        let names = |p: Page<Row>| p.rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
        let page = children(&t, &l, dl, SortKey::Alloc, true, 0, 10).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(names(page), ["big.iso", "a.zip", "notes.TXT", "x"]);
        assert_eq!(names(children(&t, &l, dl, SortKey::Alloc, false, 0, 2).unwrap()), ["x", "notes.TXT"]);
        assert_eq!(names(children(&t, &l, dl, SortKey::Alloc, true, 1, 2).unwrap()), ["a.zip", "notes.TXT"]);
        assert_eq!(
            names(children(&t, &l, dl, SortKey::Name, false, 0, 10).unwrap()),
            ["a.zip", "big.iso", "notes.TXT", "x"]
        );
        assert_eq!(names(children(&t, &l, dl, SortKey::Name, true, 0, 1).unwrap()), ["x"]);
        assert_eq!(
            names(children(&t, &l, dl, SortKey::Modified, true, 0, 10).unwrap()),
            ["x", "notes.TXT", "a.zip", "big.iso"]
        );
        assert_eq!(names(children(&t, &l, 0, SortKey::Files, true, 0, 10).unwrap())[0], "Users");
        assert_eq!(children(&t, &l, dl, SortKey::Len, true, 9, 10).unwrap().rows.len(), 0);

        let r = &children(&t, &l, 0, SortKey::Alloc, true, 0, 1).unwrap().rows[0];
        assert_eq!((r.name.as_str(), r.kids, r.files, r.dirs, r.cat, r.lock), ("Users", 1, 6, 3, Cat::Other, true));
        let v = serde_json::to_value(r).unwrap();
        for k in [
            "id", "name", "isDir", "len", "alloc", "files", "dirs", "kids", "modified", "cat", "lock", "linkDup",
            "clean", "private",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v.as_object().unwrap().len(), 14);
        assert_eq!((v["clean"].clone(), v["private"].clone()), (serde_json::Value::Null, serde_json::json!(false)));
        assert_eq!(v["cat"], "other");
        let iso = children(&t, &l, dl, SortKey::Alloc, true, 0, 1).unwrap().rows.remove(0);
        assert_eq!(iso.modified, filetime_ms(t.node(id(&t, r"Users\me\Downloads\big.iso")).modified));
        assert_eq!(iso.cat, Cat::Pack);
        assert!(children(&t, &l, t.len() as NodeId, SortKey::Alloc, true, 0, 1).is_err());
        assert_eq!(serde_json::from_str::<SortKey>("\"modified\"").unwrap(), SortKey::Modified);
    }

    #[test]
    fn filetimes() {
        assert_eq!(filetime_ms(0), 0);
        assert_eq!(filetime_ms(116_444_736_000_000_000), 0); // 1970-01-01
        assert_eq!(filetime_ms(116_444_736_000_000_000 + 10_000), 1);
        assert_eq!(filetime_ms(1), 0, "before 1970: unknown");
    }

    #[test]
    fn node_info() {
        let (t, l) = sample();
        let iso = id(&t, r"Users\me\Downloads\big.iso");
        let n = node(&t, &l, 'C', iso).unwrap();
        assert_eq!(n.path, r"C:\Users\me\Downloads\big.iso");
        assert_eq!(n.chain.len(), 5);
        assert_eq!((n.chain[0], *n.chain.last().unwrap()), (0, iso));
        let root = node(&t, &l, 'D', 0).unwrap();
        assert_eq!((root.path.as_str(), root.chain.as_slice()), (r"D:\", &[0][..]));
        let v = serde_json::to_value(&n).unwrap();
        assert!(v.get("row").is_some() && v.get("path").is_some() && v.get("chain").is_some());
    }

    #[test]
    fn removed_nodes_are_gone() {
        let (mut t, l) = sample();
        let dl = id(&t, r"Users\me\Downloads");
        let iso = id(&t, r"Users\me\Downloads\big.iso");
        t.remove(dl).unwrap();
        for e in [node(&t, &l, 'C', iso).unwrap_err(), map(&t, &l, dl, 10).unwrap_err()] {
            assert_eq!(e.code(), "gone");
        }
        assert!(!map(&t, &l, 0, 100).unwrap().ids.contains(&iso));
        let s = search(&t, &l, 'C', 0, &SearchQuery::default(), 100, 0).unwrap();
        assert!(!s.lit.contains(&iso) && s.total == 4, "{}", s.total);
        assert!(types(&t, &l, 0, None, 10).unwrap().iter().all(|r| r.ext != ".iso"));
    }

    fn check_map(t: &Tree, md: &MapData) {
        let n = md.ids.len();
        for k in [md.parent.len(), md.alloc.len(), md.flags.len(), md.cat.len(), md.names.len()] {
            assert_eq!(k, n);
        }
        assert_eq!((md.ids[0], md.parent[0]), (md.root, -1));
        for i in 1..n {
            assert!((md.parent[i] as usize) < i, "parents first");
            assert!(md.alloc[i] > 0, "no empty blocks");
        }
        // children of one parent: largest first; and they add up to the parent unless it is cut
        for p in 0..n {
            let kids: Vec<usize> = (1..n).filter(|&i| md.parent[i] as usize == p).collect();
            assert!(kids.windows(2).all(|w| md.alloc[w[0]] >= md.alloc[w[1]]), "order under {p}");
            if !kids.is_empty() {
                assert_eq!(kids.iter().map(|&i| md.alloc[i]).sum::<u64>(), md.alloc[p], "sum under {p}");
                assert_eq!(md.flags[p] & MAP_CUT, 0);
            }
        }
        assert_eq!(md.cats.iter().sum::<u64>(), t.node(md.root).alloc);
        assert_eq!(md.cleans.iter().sum::<u64>(), t.node(md.root).alloc);
    }

    #[test]
    fn map_blocks_cut_and_rest() {
        let (t, l) = sample();
        // everything fits
        let md = map(&t, &l, 0, 100).unwrap();
        check_map(&t, &md);
        let names: Vec<&str> = md.names.iter().map(String::as_str).collect();
        assert_eq!(names[..4], ["", "Users", "Windows", "tiny.bin"]);
        assert!(!md.ids.contains(&id(&t, r"Users\me\Downloads\x")), "zero bytes");
        assert_eq!(md.flags.iter().filter(|&&f| f & MAP_REST != 0).count(), 0);
        let k = md.ids.iter().position(|&i| i == id(&t, r"Windows\k.dll")).unwrap();
        assert_eq!(md.flags[k], MAP_LOCK);
        assert_eq!(md.cat[k], Cat::Sys as u8);
        let mut want = [0u64; 8];
        want[Cat::Sys as usize] = 30_000;
        want[Cat::Pack as usize] = 59_000;
        want[Cat::Doc as usize] = 1_000;
        want[Cat::Media as usize] = 30_000;
        want[Cat::Other as usize] = 1;
        assert_eq!(md.cats, want);
        let v = serde_json::to_value(&md).unwrap();
        for k in ["root", "ids", "parent", "alloc", "flags", "cat", "names", "cats", "cleans"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }

        // two blocks: Users (90 000), then me (90 000), cut: its colour is pack (59 000 > media 30 000)
        let md = map(&t, &l, 0, 2).unwrap();
        check_map(&t, &md);
        assert_eq!(md.ids.len(), 4);
        let me = md.ids.iter().position(|&i| i == id(&t, r"Users\me")).unwrap();
        assert_eq!(md.flags[me], MAP_DIR | MAP_CUT | MAP_LOCK);
        assert_eq!(md.cat[me], Cat::Pack as u8);
        // the root's untaken Windows + tiny.bin: one rest block, sys by bytes, not all protected
        let rest: Vec<usize> = (0..md.ids.len()).filter(|&i| md.flags[i] & MAP_REST != 0).collect();
        assert_eq!(rest.len(), 1);
        assert_eq!((md.ids[rest[0]], md.alloc[rest[0]], md.names[rest[0]].as_str()), (0, 30_001, ""));
        assert_eq!(md.cat[rest[0]], Cat::Sys as u8);
        assert_eq!(md.flags[rest[0]], MAP_REST, "tiny.bin is not protected");

        // drilling into Downloads, 1 block: big.iso + a rest of a.zip / notes.TXT (pack: 9000 > 1000)
        let dl = id(&t, r"Users\me\Downloads");
        let md = map(&t, &l, dl, 1).unwrap();
        check_map(&t, &md);
        assert_eq!(md.ids.len(), 3);
        assert_eq!(md.alloc, [60_000, 50_000, 10_000]);
        assert_eq!(md.flags[2], MAP_REST);
        assert_eq!(md.cat[2], Cat::Pack as u8);
        // a rest larger than a taken sibling is slotted in by size
        let md = map(&t, &l, id(&t, r"Users\me"), 2).unwrap();
        check_map(&t, &md);

        // no blocks at all: the folder itself, cut
        let md = map(&t, &l, dl, 0).unwrap();
        assert_eq!((md.ids.len(), md.flags[0]), (1, MAP_DIR | MAP_CUT));
        // a file
        let md = map(&t, &l, id(&t, r"Windows\k.dll"), 10).unwrap();
        assert_eq!((md.ids.len(), md.flags[0], md.cats[Cat::Sys as usize]), (1, MAP_LOCK, 30_000));
    }

    #[test]
    fn types_by_extension() {
        let (t, l) = sample();
        let rows = types(&t, &l, 0, None, 10).unwrap();
        let got: Vec<(&str, Cat, u64, u64)> = rows.iter().map(|r| (r.ext.as_str(), r.cat, r.bytes, r.files)).collect();
        assert_eq!(
            got,
            [
                (".iso", Cat::Pack, 50_000, 1),
                (".jpg", Cat::Media, 30_000, 2), // ties on bytes: more files first
                (".dll", Cat::Sys, 30_000, 1),
                (".zip", Cat::Pack, 9_000, 1),
                (".txt", Cat::Doc, 1_000, 1),
                (".bin", Cat::Other, 1, 1),
                ("", Cat::Other, 0, 1),
            ]
        );
        let media = types(&t, &l, 0, Some(Cat::Media), 10).unwrap();
        assert_eq!(media.len(), 1);
        assert_eq!(types(&t, &l, 0, None, 2).unwrap().len(), 2);
        let v = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(v, serde_json::json!({ "ext": ".iso", "cat": "pack", "bytes": 50000, "files": 1 }));
    }

    #[test]
    fn globs() {
        let m = |p: &str, s: &str| Glob::new(p).matches(&s.chars().flat_map(char::to_lowercase).collect::<Vec<_>>());
        assert!(m("iso", "big.ISO"));
        assert!(m("b*g", "big.iso"));
        assert!(m("b?g", "big.iso"));
        assert!(!m("b?g", "bg.iso"));
        assert!(m("*.iso", "big.iso"));
        assert!(m("", "anything"));
        assert!(!m("zip", "big.iso"));
        assert!(m("名", "文件名.txt"));
        assert!(m("a*b*c", "xxaxxbxxcxx"));
        assert!(!m("a*b*c", "xxaxxcxxbxx"));
    }

    #[test]
    fn search_filters_rows_and_lit() {
        let (t, l) = sample();
        let q = |f: fn(&mut SearchQuery)| {
            let mut q = SearchQuery::default();
            f(&mut q);
            q
        };
        let now = filetime_ms(T2026) + 20 * 86_400_000;
        let names = |r: &SearchResult| r.rows.iter().map(|x| x.row.name.clone()).collect::<Vec<_>>();

        let all = search(&t, &l, 'C', 0, &SearchQuery::default(), 3, now).unwrap();
        assert_eq!((all.total, all.total_bytes), (8, 120_001));
        assert_eq!(names(&all), ["big.iso", "k.dll", "p1.jpg"]);
        assert_eq!(all.rows[0].parent_path, r"C:\Users\me\Downloads");

        let r = search(&t, &l, 'C', 0, &q(|q| q.text = Some("P?.jpg".into())), 10, now).unwrap();
        assert_eq!(names(&r), ["p1.jpg", "p2.JPG"]);
        let pics = id(&t, r"Users\me\Pictures");
        let mut lit = r.lit.clone();
        lit.sort();
        let mut want = vec![
            id(&t, "Users"),
            id(&t, r"Users\me"),
            pics,
            id(&t, r"Users\me\Pictures\p1.jpg"),
            id(&t, r"Users\me\Pictures\p2.JPG"),
        ];
        want.push(0);
        want.sort();
        assert_eq!(lit, want);

        let r = search(&t, &l, 'C', 0, &q(|q| q.exts = Some(vec![".ISO".into(), "zip".into()])), 10, now).unwrap();
        assert_eq!(names(&r), ["big.iso", "a.zip"]);
        let r = search(&t, &l, 'C', 0, &q(|q| q.exts = Some(vec!["".into()])), 10, now).unwrap();
        assert_eq!(names(&r), ["x"]);
        let r = search(&t, &l, 'C', 0, &q(|q| q.cat = Some(Cat::Media)), 10, now).unwrap();
        assert_eq!(r.total, 2);
        let r =
            search(&t, &l, 'C', 0, &q(|q| (q.min_bytes, q.max_bytes) = (Some(9_000), Some(20_000))), 10, now).unwrap();
        assert_eq!(names(&r), ["p1.jpg", "p2.JPG", "a.zip"]);
        // ages: files are dated T2026 + id days; "now" is day 20
        let r = search(&t, &l, 'C', 0, &q(|q| q.newer_days = Some(10.5)), 10, now).unwrap();
        assert_eq!(names(&r), ["k.dll", "p2.JPG", "tiny.bin"]); // ids 10, 12, 13
        let r = search(&t, &l, 'C', 0, &q(|q| q.older_days = Some(13.5)), 10, now).unwrap();
        assert_eq!(names(&r), ["big.iso", "a.zip", "notes.TXT"]); // ids 4, 5, 6 (x: id 7, 13 days)
                                                                  // folders only with `dirs`; a hit inside a hit folder counts its bytes once
        let r = search(&t, &l, 'C', 0, &q(|q| (q.text, q.dirs) = (Some("e".into()), Some(true))), 10, now).unwrap();
        assert_eq!(names(&r), ["Users", "me", "Pictures", "notes.TXT"]);
        assert_eq!((r.total, r.total_bytes), (4, 90_000), "all inside Users: counted once");
        // a scope: only below it
        let r = search(&t, &l, 'C', pics, &SearchQuery::default(), 10, now).unwrap();
        assert_eq!((r.total, r.lit.len()), (2, 3));
        let v = serde_json::to_value(&all).unwrap();
        for k in ["total", "totalBytes", "rows", "lit"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert!(v["rows"][0].get("parentPath").is_some() && v["rows"][0].get("isDir").is_some());
        let parsed: SearchQuery = serde_json::from_str(
            r#"{"text":"a","exts":[".iso"],"cat":"pack","minBytes":1,"olderDays":30,"dirs":true}"#,
        )
        .unwrap();
        assert_eq!(
            (parsed.cat, parsed.min_bytes, parsed.older_days, parsed.dirs),
            (Some(Cat::Pack), Some(1), Some(30.0), Some(true))
        );
        let _ = serde_json::from_str::<SearchQuery>("{}").unwrap();
    }

    /// 1.5 M nodes, release: the root map well under 150 ms.
    #[test]
    #[ignore = "perf: 1.5M nodes (run with --release)"]
    fn map_one_and_a_half_million() {
        let n = 1_500_000u64;
        let dirs = n / 12;
        let mut es = vec![e(0, 0, "", true, 0)];
        for i in 1..dirs {
            es.push(e(i, i / 6, &format!("d{i}"), true, 4096));
        }
        for i in dirs..n {
            let a = ((i * 2_654_435_761) % 9_000_000 + 4095) & !4095;
            es.push(e(
                i,
                1 + (i * 7919) % (dirs - 1),
                &format!("f{i}.{}", ["dll", "jpg", "pdf", "zip", "rs"][(i % 5) as usize]),
                false,
                a,
            ));
        }
        let t = Tree::build(Source::Mft, 0, es, None);
        let l = Labels::compute(&t, &Protect::base());
        let start = Instant::now();
        let md = map(&t, &l, 0, 3000).unwrap();
        let took = start.elapsed();
        eprintln!("map {} nodes → {} blocks: {took:?}", t.len(), md.ids.len());
        check_map(&t, &md);
        let start = Instant::now();
        let ty = types(&t, &l, 0, None, 50).unwrap();
        eprintln!("types: {:?} ({} rows)", start.elapsed(), ty.len());
        let start = Instant::now();
        let s =
            search(&t, &l, 'C', 0, &SearchQuery { text: Some("f12*9".into()), ..Default::default() }, 100, 0).unwrap();
        eprintln!("search: {:?} ({} hits, {} lit)", start.elapsed(), s.total, s.lit.len());
    }
}
