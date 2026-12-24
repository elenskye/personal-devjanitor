//! The treemap (`scan_map`).

use super::{open_children, visible};
use crate::error::Result;
use crate::scan::labels::{Cat, CleanMark, Labels};
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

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
