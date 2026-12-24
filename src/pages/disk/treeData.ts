// The file tree's data: children fetched lazily per open folder in pages of 500, and the flat list the panel scrolls,
// kept as a few segments (runs of one folder's children) rather than one entry per row — a 100 k folder costs nothing
// until its rows scroll into view.
import type { Page, Row } from '../../api/types';

export const PAGE = 500;

export interface Folder { total: number | null; rows: (Row | undefined)[]; asked: Set<number> }
export interface Segment { folder: number; depth: number; from: number; to: number; /** flat index of `from` */ start: number }
export interface Flat { segs: Segment[]; count: number }
export interface Entry { folder: number; depth: number; index: number }

export class TreeCache {
  readonly folders = new Map<number, Folder>();
  /** id → where it sits (folder, index in that folder's sorted list). */
  readonly where = new Map<number, { folder: number; index: number }>();
  private dead = false;
  constructor(private fetch: (folder: number, offset: number, limit: number) => Promise<Page<Row>>, private changed: () => void) {}

  /** Pages that land while disposed are dropped; `open` again when the panel's effects run again (StrictMode). */
  open() { this.dead = false; }
  dispose() { this.dead = true; }
  get(folder: number): Folder {
    let f = this.folders.get(folder);
    if (!f) this.folders.set(folder, (f = { total: null, rows: [], asked: new Set() }));
    return f;
  }
  /** Asks for page `p` of `folder` once; resolves when it is in. */
  load(folder: number, p: number): Promise<void> {
    const f = this.get(folder);
    if (f.asked.has(p) || (f.total !== null && p * PAGE >= f.total && p > 0)) return Promise.resolve();
    f.asked.add(p);
    return this.fetch(folder, p * PAGE, PAGE).then((page) => {
      if (this.dead) return;
      f.total = page.total;
      page.rows.forEach((r, k) => { f.rows[p * PAGE + k] = r; this.where.set(r.id, { folder, index: p * PAGE + k }); });
      this.changed();
    }, () => { f.asked.delete(p); });
  }
  /** Loads pages of `folder` in order until `id` turns up; its index, or -1. */
  async find(folder: number, id: number, maxPages = 400): Promise<number> {
    for (let p = 0; p < maxPages; p++) {
      const w = this.where.get(id);
      if (w && w.folder === folder) return w.index;
      const f = this.get(folder);
      if (f.total !== null && p * PAGE >= f.total) break;
      await this.load(folder, p);
    }
    const w = this.where.get(id);
    return w && w.folder === folder ? w.index : -1;
  }
}

/** The visible rows below `root` with the open folders unfolded in place, as segments. */
export function flatten(cache: TreeCache, root: number, expanded: ReadonlySet<number>): Flat {
  const segs: Segment[] = [];
  let start = 0;
  const seen = new Set<number>();
  const walk = (folder: number, depth: number) => {
    if (seen.has(folder)) return; // a stale "where" can't make a loop
    seen.add(folder);
    const total = cache.folders.get(folder)?.total ?? 0;
    const open: [number, number][] = [];
    for (const e of expanded) {
      const w = cache.where.get(e);
      if (w && w.folder === folder && w.index < total) open.push([w.index, e]);
    }
    open.sort((a, b) => a[0] - b[0]);
    let pos = 0;
    for (const [j, e] of open) {
      segs.push({ folder, depth, from: pos, to: j + 1, start });
      start += j + 1 - pos;
      pos = j + 1;
      walk(e, depth + 1);
    }
    if (pos < total) { segs.push({ folder, depth, from: pos, to: total, start }); start += total - pos; }
  };
  walk(root, 0);
  return { segs, count: start };
}

/** Flat index → (folder, depth, index in folder). */
export function entryAt(flat: Flat, k: number): Entry | null {
  const s = flat.segs;
  let lo = 0, hi = s.length - 1;
  while (lo <= hi) {
    const m = (lo + hi) >> 1;
    if (k < s[m].start) hi = m - 1;
    else if (k >= s[m].start + (s[m].to - s[m].from)) lo = m + 1;
    else return { folder: s[m].folder, depth: s[m].depth, index: s[m].from + (k - s[m].start) };
  }
  return null;
}

/** (folder, index) → flat index; -1 when that folder isn't unfolded. */
export function flatIndexOf(flat: Flat, folder: number, index: number): number {
  for (const s of flat.segs) if (s.folder === folder && index >= s.from && index < s.to) return s.start + index - s.from;
  return -1;
}
