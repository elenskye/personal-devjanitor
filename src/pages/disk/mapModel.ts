// MapData + the drive's 差额 → what the canvas lays out and draws, and the lookups between map indexes and node ids.
import { CATS, MAP_ASK, MAP_AUTO, MAP_CUT, MAP_DIR, MAP_LOCK, MAP_PRIVATE, MAP_REST, type MapData } from '../../api/types';

/** Local flag (above the MAP_* bits): the 「差额」 block (used bytes the tree can't account for), drawn hatched at the drive root only. */
export const MAP_GAP = 1 << 12;
export const GAP_ID = -1;

export interface MapModel {
  data: MapData;
  n: number;
  ids: number[]; parent: number[]; value: number[]; flags: number[]; cat: number[]; names: string[];
  /** id → index of its block (not REST blocks). */
  byId: Map<number, number>;
  /** folder id → index of its REST block. */
  rest: Map<number, number>;
  gap: number;
}

export function mapModel(data: MapData, gapBytes: number): MapModel {
  const withGap = data.root === 0 && gapBytes > 0;
  const m: MapModel = {
    data, n: data.ids.length + (withGap ? 1 : 0),
    ids: withGap ? [...data.ids, GAP_ID] : data.ids, parent: withGap ? [...data.parent, 0] : data.parent,
    value: withGap ? [...data.alloc, gapBytes] : data.alloc, flags: withGap ? [...data.flags, MAP_GAP] : data.flags,
    cat: withGap ? [...data.cat, CATS.length - 1] : data.cat, names: withGap ? [...data.names, '差额'] : data.names,
    byId: new Map(), rest: new Map(), gap: withGap ? data.ids.length : -1,
  };
  for (let i = 0; i < m.n; i++) {
    if (m.flags[i] & MAP_REST) m.rest.set(m.ids[i], i);
    else if (!(m.flags[i] & MAP_GAP)) m.byId.set(m.ids[i], i);
  }
  return m;
}

/** A block that can hold others (drill target): a folder block, not a rest / gap / privacy folder. */
export const isFolder = (m: MapModel, i: number) => (m.flags[i] & (MAP_DIR | MAP_CUT)) !== 0 && !(m.flags[i] & (MAP_REST | MAP_GAP | MAP_PRIVATE));

/** How the CLEAN look paints a block (R1-Disk-Clean): one-click green, ask amber, protected / private / 差额 hatched, else plain. */
export type CleanKey = 'auto' | 'ask' | 'lock' | 'none';
export function cleanKey(flags: number): CleanKey {
  if (flags & (MAP_PRIVATE | MAP_GAP)) return 'lock';
  if (flags & MAP_AUTO) return 'auto';
  if (flags & MAP_ASK) return 'ask';
  return flags & MAP_LOCK ? 'lock' : 'none';
}

/**
 * The block that shows a node, given its chain from the drive root: the node's own block, else the REST block of the
 * deepest drawn folder above it (the node is in there), else that folder. `drawn(i)` says whether a block made it onto
 * the canvas. -1 = nothing (the node is the map root, or above it).
 */
export function blockOf(m: MapModel, chain: readonly number[], drawn: (i: number) => boolean): number {
  for (let k = chain.length - 1; k >= 0; k--) {
    const i = m.byId.get(chain[k]);
    if (i === undefined || !drawn(i)) continue;
    if (k === chain.length - 1) return i === 0 ? -1 : i;
    const r = m.rest.get(chain[k]);
    if (r !== undefined && drawn(r)) return r;
    return i === 0 ? -1 : i;
  }
  return -1;
}
