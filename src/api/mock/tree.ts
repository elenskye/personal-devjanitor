// The mock's in-memory scan tree: typed arrays (1 M nodes stay cheap) in DFS pre-order, so a subtree is the id range
// [id, end[id]) and a parent always comes before its children. Answers the same questions as the Rust tree:
// children (sorted, paged), node, map (pruned), types, search, recycle; what is cleanable (auto / ask, set by
// classify()) and privacy folders (closed: no children, never searched or listed).
import { DAY } from '../../lib/size';
import { CATS, MAP_ASK, MAP_AUTO, MAP_CUT, MAP_DIR, MAP_LOCK, MAP_PRIVATE, MAP_REST, type Cat, type MapData, type NodeInfo, type Page, type Row, type SearchQuery, type SearchResult, type SearchRow, type SortKey, type TypeRow } from '../types';

const F_DIR = 1, F_LOCK = 2, F_DUP = 4, F_GONE = 8;
const NC = CATS.length;
/** Clean buckets, MapData.cleans order. */
const K_AUTO = 0, K_ASK = 1, K_NONE = 2, K_LOCK = 3, NK = 4;

/** Appends nodes in DFS order: open() a folder, add its children, close() it. */
export class TreeBuilder {
  parent: number[] = []; names: string[] = []; flags: number[] = []; alloc: number[] = []; len: number[] = [];
  modified: number[] = []; cat: number[] = []; end: number[] = [];
  private stack: number[] = [];

  get size() { return this.parent.length; }
  private push(name: string, flags: number, alloc: number, len: number, modified: number, cat: number) {
    const id = this.parent.length;
    this.parent.push(this.stack.length ? this.stack[this.stack.length - 1] : -1);
    this.names.push(name); this.flags.push(flags); this.alloc.push(alloc); this.len.push(len); this.modified.push(modified); this.cat.push(cat);
    this.end.push(id + 1);
    return id;
  }
  open(name: string, lock = false): number {
    const id = this.push(name, F_DIR | (lock ? F_LOCK : 0), 0, 0, 0, NC - 1);
    this.stack.push(id);
    return id;
  }
  close() { const id = this.stack.pop()!; this.end[id] = this.parent.length; }
  file(name: string, alloc: number, len: number, modified: number, cat: number, lock = false, dup = false) {
    return this.push(name, (lock ? F_LOCK : 0) | (dup ? F_DUP : 0), dup ? 0 : alloc, dup ? 0 : len, modified, cat);
  }
  build(): FakeTree {
    while (this.stack.length) this.close();
    return new FakeTree(this);
  }
}

/** What went to the Recycle Bin (FakeTree.recycle): one node's sizes and counts, without the node. */
interface Binned { bytes: number; len: number; files: number; dirs: number }

interface Heap { ids: number[]; key: (i: number) => number }
const hpush = (h: Heap, id: number) => {
  const a = h.ids; a.push(id);
  let i = a.length - 1;
  while (i > 0) { const p = (i - 1) >> 1; if (h.key(a[p]) >= h.key(a[i])) break; [a[p], a[i]] = [a[i], a[p]]; i = p; }
};
const hpop = (h: Heap): number => {
  const a = h.ids, top = a[0], last = a.pop()!;
  if (a.length) {
    a[0] = last;
    let i = 0;
    for (;;) {
      const l = 2 * i + 1, r = l + 1;
      let m = i;
      if (l < a.length && h.key(a[l]) > h.key(a[m])) m = l;
      if (r < a.length && h.key(a[r]) > h.key(a[m])) m = r;
      if (m === i) break;
      [a[m], a[i]] = [a[i], a[m]]; i = m;
    }
  }
  return top;
};

const argmax = (v: Float64Array, o: number) => { let b = 0; for (let c = 1; c < NC; c++) if (v[o + c] > v[o + b]) b = c; return b; };

export class FakeTree {
  readonly n: number;
  readonly parent: Int32Array; readonly end: Int32Array; readonly flags: Uint8Array; readonly cat: Uint8Array;
  readonly alloc: Float64Array; readonly len: Float64Array; readonly modified: Float64Array;
  readonly files: Int32Array; readonly dirs: Int32Array;
  readonly names: string[];
  /** Extension id per node (0 = none) and the extension table. */
  readonly ext: Uint16Array; readonly exts: string[] = [''];
  /** Bytes per category of each folder (dirIdx[id] * NC). */
  readonly dirIdx: Int32Array; readonly catBytes: Float64Array;
  readonly kidStart: Int32Array; readonly kidCount: Int32Array; readonly kids: Int32Array;
  private sorted = new Map<string, Int32Array>();
  live: number;
  /** In the Recycle Bin since the scan: part of its folder's sizes, without nodes (Rust: Tree::binned). */
  binned: Binned = { bytes: 0, len: 0, files: 0, dirs: 0 };
  /** Per node: 1 auto / 2 ask (own mark or one above it), else 0; 1 = a privacy folder or inside one. */
  readonly eff: Uint8Array; readonly priv: Uint8Array;
  /** Bytes below each node by clean bucket [auto, ask, none, lock] (private counts as lock). */
  readonly cleanB: Float64Array;
  private marks: { auto: number[]; ask: number[]; priv: number[] } = { auto: [], ask: [], priv: [] };
  private cleanDirty = true;

  constructor(b: TreeBuilder) {
    const n = (this.n = b.size);
    this.parent = Int32Array.from(b.parent); this.end = Int32Array.from(b.end); this.flags = Uint8Array.from(b.flags);
    this.cat = Uint8Array.from(b.cat); this.alloc = Float64Array.from(b.alloc); this.len = Float64Array.from(b.len);
    this.modified = Float64Array.from(b.modified); this.names = b.names;
    this.files = new Int32Array(n); this.dirs = new Int32Array(n); this.ext = new Uint16Array(n); this.dirIdx = new Int32Array(n).fill(-1);
    this.live = n;
    const extId = new Map<string, number>();
    let nd = 0;
    for (let i = 0; i < n; i++) {
      if (this.flags[i] & F_DIR) { this.dirIdx[i] = nd++; continue; }
      if (!(this.flags[i] & F_DUP)) this.files[i] = 1;
      const nm = this.names[i], dot = nm.lastIndexOf('.');
      if (dot > 0 && dot < nm.length - 1 && nm.length - dot <= 12) {
        const e = nm.slice(dot).toLowerCase();
        let id = extId.get(e);
        if (id === undefined) { id = this.exts.length; this.exts.push(e); extId.set(e, id); }
        this.ext[i] = id;
      }
    }
    this.catBytes = new Float64Array(nd * NC);
    // roll up: children come after parents, so walking backwards finishes every child before its parent
    for (let i = n - 1; i > 0; i--) {
      const p = this.parent[i], po = this.dirIdx[p] * NC;
      this.alloc[p] += this.alloc[i]; this.len[p] += this.len[i]; this.files[p] += this.files[i];
      this.dirs[p] += this.dirs[i] + (this.flags[i] & F_DIR ? 1 : 0);
      if (this.modified[i] > this.modified[p]) this.modified[p] = this.modified[i];
      if (this.flags[i] & F_DIR) { const o = this.dirIdx[i] * NC; for (let c = 0; c < NC; c++) this.catBytes[po + c] += this.catBytes[o + c]; }
      else this.catBytes[po + this.cat[i]] += this.alloc[i];
    }
    for (let i = 0; i < n; i++) if (this.flags[i] & F_DIR) this.cat[i] = argmax(this.catBytes, this.dirIdx[i] * NC);
    // children lists, largest first
    this.kidCount = new Int32Array(n); this.kidStart = new Int32Array(n);
    for (let i = 1; i < n; i++) this.kidCount[this.parent[i]]++;
    for (let i = 0, s = 0; i < n; i++) { this.kidStart[i] = s; s += this.kidCount[i]; }
    const fill = Int32Array.from(this.kidStart);
    this.kids = new Int32Array(Math.max(0, n - 1));
    for (let i = 1; i < n; i++) this.kids[fill[this.parent[i]]++] = i;
    const a = this.alloc;
    for (let i = 0; i < n; i++) if (this.kidCount[i] > 1) this.kidsOf(i).sort((x, y) => a[y] - a[x] || x - y);
    this.eff = new Uint8Array(n); this.priv = new Uint8Array(n); this.cleanB = new Float64Array(n * NK);
  }

  /** Marks what one-click cleaning takes (auto), what is listed for you (ask) and the privacy folders; marks below inherit. */
  classify(auto: readonly number[], ask: readonly number[], priv: readonly number[]) {
    this.marks = { auto: [...auto], ask: [...ask], priv: [...priv] };
    const own = new Uint8Array(this.n), p = new Uint8Array(this.n);
    for (const i of ask) own[i] = 2;
    for (const i of auto) own[i] = 1;
    for (const i of priv) p[i] = 1;
    for (let i = 0; i < this.n; i++) {
      const up = this.parent[i];
      this.priv[i] = p[i] || (up >= 0 ? this.priv[up] : 0);
      this.eff[i] = this.priv[i] ? 0 : own[i] || (up >= 0 ? this.eff[up] : 0);
    }
    this.cleanDirty = true;
  }
  get marked() { return this.marks; }
  /** Rolls the clean buckets up over the live nodes (after classify / remove). */
  private rollClean() {
    if (!this.cleanDirty) return;
    this.cleanDirty = false;
    const B = this.cleanB, n = this.n;
    B.fill(0);
    const dead = new Uint8Array(n);
    for (let i = 0; i < n; i++) dead[i] = this.flags[i] & F_GONE || (i > 0 && dead[this.parent[i]]) ? 1 : 0;
    const bin = this.bin();
    if (this.binned.bytes) B[bin * NK + (this.priv[bin] ? K_LOCK : this.eff[bin] === 1 ? K_AUTO : K_NONE)] += this.binned.bytes;
    for (let i = n - 1; i >= 0; i--) {
      if (dead[i]) continue;
      if (!(this.flags[i] & F_DIR)) {
        const k = this.priv[i] ? K_LOCK : this.eff[i] === 1 ? K_AUTO : this.eff[i] === 2 ? K_ASK : this.flags[i] & F_LOCK ? K_LOCK : K_NONE;
        B[i * NK + k] += this.alloc[i];
      }
      const up = this.parent[i];
      if (up >= 0) for (let k = 0; k < NK; k++) B[up * NK + k] += B[i * NK + k];
    }
  }
  /** MAP_* clean bits for bucket bytes: the largest share wins. */
  private static cleanBits(b: ArrayLike<number>, o: number): number {
    let m = 0;
    for (let k = 1; k < NK; k++) if (b[o + k] > b[o + m]) m = k;
    return b[o + m] <= 0 ? 0 : m === K_AUTO ? MAP_AUTO : m === K_ASK ? MAP_ASK : m === K_LOCK ? MAP_LOCK : 0;
  }

  kidsOf(id: number): Int32Array { return this.kids.subarray(this.kidStart[id], this.kidStart[id] + this.kidCount[id]); }
  isDir(id: number) { return (this.flags[id] & F_DIR) !== 0; }
  isLock(id: number) { return (this.flags[id] & F_LOCK) !== 0; }
  isPrivate(id: number) { return this.priv[id] === 1; }
  exists(id: number) {
    if (!Number.isInteger(id) || id < 0 || id >= this.n) return false;
    for (let i = id; i >= 0; i = this.parent[i]) if (this.flags[i] & F_GONE) return false;
    return true;
  }

  row(id: number): Row {
    return {
      id, name: this.names[id], isDir: this.isDir(id), len: this.len[id], alloc: this.alloc[id], files: this.files[id], dirs: this.dirs[id],
      kids: this.priv[id] ? 0 : this.kidCount[id], modified: this.modified[id], cat: CATS[this.cat[id]], lock: this.isLock(id), linkDup: (this.flags[id] & F_DUP) !== 0,
      clean: this.eff[id] === 1 ? 'auto' : this.eff[id] === 2 ? 'ask' : null, private: this.priv[id] === 1,
    };
  }
  chain(id: number): number[] { const c: number[] = []; for (let i = id; i >= 0; i = this.parent[i]) c.push(i); return c.reverse(); }
  path(id: number): string {
    const c = this.chain(id);
    if (c.length === 1) return `${this.names[0]}\\`;
    return [this.names[0], ...c.slice(1).map((i) => this.names[i])].join('\\');
  }
  /** Full path (`C:\Users\me`, case-insensitive, a trailing \ is fine) → live node id, or -1. */
  lookup(path: string): number {
    const segs = path.replace(/\\+$/, '').split('\\');
    if (segs[0].toLowerCase() !== this.names[0].toLowerCase()) return -1;
    let id = 0;
    for (const s of segs.slice(1)) {
      const low = s.toLowerCase();
      const k = Array.from(this.kidsOf(id)).find((c) => this.names[c].toLowerCase() === low);
      if (k === undefined) return -1;
      id = k;
    }
    return id;
  }
  node(id: number): NodeInfo { return { row: this.row(id), path: this.path(id), chain: this.chain(id) }; }

  children(id: number, sort: SortKey, desc: boolean, offset: number, limit: number): Page<Row> {
    if (this.priv[id]) return { total: 0, rows: [] };
    const ks = this.sortedKids(id, sort, desc);
    const rows: Row[] = [];
    for (let k = Math.max(0, offset); k < Math.min(ks.length, offset + limit); k++) rows.push(this.row(ks[k]));
    return { total: ks.length, rows };
  }
  private sortedKids(id: number, sort: SortKey, desc: boolean): Int32Array {
    const base = this.kidsOf(id);
    if (sort === 'alloc' && desc) return base;
    const key = `${id}:${sort}:${desc}`;
    let s = this.sorted.get(key);
    if (!s) {
      s = Int32Array.from(base);
      const d = desc ? -1 : 1, N = this.names, A = sort === 'len' ? this.len : sort === 'files' ? this.files : sort === 'modified' ? this.modified : this.alloc;
      if (sort === 'name') {
        const low = new Map<number, string>();
        for (const i of s) low.set(i, N[i].toLowerCase());
        s.sort((x, y) => { const a = low.get(x)!, b = low.get(y)!; return (a < b ? -1 : a > b ? 1 : x - y) * d; });
      } else s.sort((x, y) => (A[x] - A[y] || this.alloc[y] - this.alloc[x] || x - y) * d);
      if (this.sorted.size > 64) this.sorted.clear();
      this.sorted.set(key, s);
    }
    return s;
  }

  /** The pruned map of `root`: blocks largest-first until maxBlocks or < 1/400 000 of the root. */
  map(root: number, maxBlocks: number): MapData {
    this.rollClean();
    const A = this.alloc, min = A[root] / 400_000, P = this.priv;
    const ids = [root], parentIdx = [-1], index = new Map<number, number>([[root, 0]]);
    // a k-way merge over the sorted child lists: the heap holds one candidate per open list (its next-largest child)
    const pos = new Map<number, number>(); // folder id → how many of its kids were taken
    const heap: Heap = { ids: [], key: (i) => A[i] };
    if (this.kidCount[root] && !P[root]) { hpush(heap, this.kids[this.kidStart[root]]); pos.set(root, 0); }
    while (heap.ids.length && ids.length < maxBlocks) {
      const id = hpop(heap);
      if (A[id] < min) break;
      const p = this.parent[id];
      index.set(id, ids.length); ids.push(id); parentIdx.push(index.get(p)!);
      const taken = pos.get(p)! + 1;
      pos.set(p, taken);
      if (taken < this.kidCount[p]) hpush(heap, this.kids[this.kidStart[p] + taken]);
      if (this.kidCount[id] && !P[id]) { pos.set(id, 0); hpush(heap, this.kids[this.kidStart[id]]); }
    }
    const n0 = ids.length;
    const m: MapData = { root, ids, parent: parentIdx, alloc: [], flags: [], cat: [], names: [], cats: [], cleans: [] };
    const takenBytes = new Float64Array(n0 * NC), takenClean = new Float64Array(n0 * NK), B = this.cleanB;
    for (let k = 0; k < n0; k++) {
      const id = ids[k];
      m.alloc.push(A[id]); m.names.push(this.names[id]); m.cat.push(this.cat[id]);
      const cut = this.isDir(id) && this.kidCount[id] > 0 && !pos.get(id) && !P[id];
      const own = this.eff[id] === 1 ? MAP_AUTO : this.eff[id] === 2 ? MAP_ASK : 0;
      m.flags.push((this.isDir(id) ? MAP_DIR : 0) | (this.isLock(id) ? MAP_LOCK : 0) | (cut ? MAP_CUT : 0) | (P[id] ? MAP_PRIVATE : 0)
        | (P[id] ? 0 : own || (cut ? FakeTree.cleanBits(B, id * NK) : 0)));
      if (k > 0) {
        for (let c = 0; c < NK; c++) takenClean[parentIdx[k] * NK + c] += B[id * NK + c];
        const po = parentIdx[k] * NC;
        if (this.isDir(id)) { const o = this.dirIdx[id] * NC; for (let c = 0; c < NC; c++) takenBytes[po + c] += this.catBytes[o + c]; }
        else takenBytes[po + this.cat[id]] += A[id];
      }
    }
    // folders with some children left out (or bytes of their own: the bin) get one REST block: what is left, in its largest category
    const bin = this.binned.bytes ? this.bin() : -1;
    for (let k = 0; k < n0; k++) {
      const id = ids[k], t = pos.get(id);
      if (!t || (t >= this.kidCount[id] && id !== bin)) continue;
      const o = this.dirIdx[id] * NC, left = new Float64Array(NC);
      let sum = 0;
      for (let c = 0; c < NC; c++) { left[c] = Math.max(0, this.catBytes[o + c] - takenBytes[k * NC + c]); sum += left[c]; }
      if (sum <= 0) continue;
      const lc = new Float64Array(NK);
      for (let c = 0; c < NK; c++) lc[c] = Math.max(0, B[id * NK + c] - takenClean[k * NK + c]);
      ids.push(id); m.parent.push(k); m.alloc.push(sum); m.flags.push(MAP_REST | FakeTree.cleanBits(lc, 0)); m.cat.push(argmax(left, 0)); m.names.push('');
    }
    const ro = this.dirIdx[root];
    m.cleans = Array.from(B.subarray(root * NK, root * NK + NK));
    m.cats = ro < 0 ? CATS.map((_, c) => (c === this.cat[root] ? A[root] : 0)) : Array.from(this.catBytes.subarray(ro * NC, ro * NC + NC));
    return m;
  }

  /** Visits the live nodes below `root` (root included); nothing inside a privacy folder unless `all`. */
  each(root: number, fn: (i: number) => void, all = false) {
    const e = this.end[root];
    for (let i = root; i < e;) {
      if (this.flags[i] & F_GONE) { i = this.end[i]; continue; }
      fn(i);
      i = this.priv[i] && !all ? this.end[i] : i + 1;
    }
  }

  types(root: number, cat: Cat | null, limit: number): TypeRow[] {
    const ci = cat ? CATS.indexOf(cat) : -1;
    const by = new Map<number, { bytes: number; files: number; cats: Float64Array }>();
    this.each(root, (i) => {
      if (this.flags[i] & (F_DIR | F_DUP)) return;
      if (ci >= 0 && this.cat[i] !== ci) return;
      let t = by.get(this.ext[i]);
      if (!t) by.set(this.ext[i], (t = { bytes: 0, files: 0, cats: new Float64Array(NC) }));
      t.bytes += this.alloc[i]; t.files++; t.cats[this.cat[i]] += this.alloc[i];
    });
    return [...by].map(([e, t]) => ({ ext: this.exts[e], cat: CATS[ci >= 0 ? ci : argmax(t.cats, 0)], bytes: t.bytes, files: t.files }))
      .sort((a, b) => b.bytes - a.bytes).slice(0, limit);
  }

  search(root: number, q: SearchQuery, limit: number, now = Date.now()): SearchResult {
    const extSet = q.exts?.length ? new Set(q.exts.map((e) => this.exts.indexOf(e.toLowerCase())).filter((x) => x >= 0)) : null; // '' = no extension (id 0)
    const ci = q.cat ? CATS.indexOf(q.cat) : -1;
    const text = q.text?.trim().toLowerCase();
    const re = text && /[*?]/.test(text) ? new RegExp(text.split('').map((ch) => (ch === '*' ? '.*' : ch === '?' ? '.' : ch.replace(/[.+^${}()|[\]\\]/g, '\\$&'))).join('')) : null;
    const older = q.olderDays != null ? now - q.olderDays * DAY : null, newer = q.newerDays != null ? now - q.newerDays * DAY : null;
    const hits: number[] = [];
    let totalBytes = 0;
    if (extSet && !extSet.size) return { total: 0, totalBytes: 0, rows: [], lit: [] };
    this.each(root, (i) => {
      const f = this.flags[i];
      if (f & F_DIR ? !q.dirs || i === root : f & F_DUP) return;
      if (extSet && !extSet.has(this.ext[i])) return;
      if (ci >= 0 && this.cat[i] !== ci) return;
      const a = this.alloc[i];
      if (q.minBytes != null && a < q.minBytes) return;
      if (q.maxBytes != null && a > q.maxBytes) return;
      const m = this.modified[i];
      if (older !== null && !(m > 0 && m < older)) return;
      if (newer !== null && !(m >= newer)) return;
      if (text) { const nm = this.names[i].toLowerCase(); if (re ? !re.test(nm) : !nm.includes(text)) return; }
      hits.push(i); totalBytes += a;
    });
    const A = this.alloc;
    const top = hits.length > limit ? hits.slice().sort((x, y) => A[y] - A[x]).slice(0, limit) : hits.slice().sort((x, y) => A[y] - A[x]);
    const rows: SearchRow[] = top.map((i) => ({ ...this.row(i), parentPath: this.path(this.parent[i]) }));
    const seen = new Uint8Array(this.n), lit: number[] = [];
    for (const h of hits) {
      for (let i = h; i >= 0 && !seen[i]; i = this.parent[i]) { seen[i] = 1; lit.push(i); }
      if (lit.length >= 200_000) break;
    }
    return { total: hits.length, totalBytes, rows, lit: lit.slice(0, 200_000) };
  }

  /** The live nodes as a tree of their own, folders laid out smallest first: other ids for the same things. */
  renumbered(): FakeTree {
    const b = new TreeBuilder();
    const add = (id: number) => {
      const lock = this.isLock(id);
      if (!this.isDir(id)) { b.file(this.names[id], this.alloc[id], this.len[id], this.modified[id], this.cat[id], lock, (this.flags[id] & F_DUP) !== 0); return; }
      b.open(this.names[id], lock);
      const ks = this.kidsOf(id);
      for (let k = ks.length - 1; k >= 0; k--) add(ks[k]);
      b.close();
    };
    add(0);
    const t = b.build();
    t.addBinned(this.binned);
    return t;
  }

  /** The drive's Recycle Bin folder; the root when there is none. */
  private bin(): number {
    for (const k of this.kidsOf(0)) if (this.names[k].toLowerCase() === '$recycle.bin') return k;
    return 0;
  }
  /** Changes the sizes of `from` and every folder above it; each stays in place among its siblings, largest first. */
  private roll(from: number, sign: 1 | -1, v: Binned, cats: ArrayLike<number>) {
    for (let i = from; i >= 0; i = this.parent[i]) {
      this.alloc[i] += sign * v.bytes; this.len[i] += sign * v.len; this.files[i] += sign * v.files; this.dirs[i] += sign * v.dirs;
      const o = this.dirIdx[i] * NC;
      for (let k = 0; k < NC; k++) this.catBytes[o + k] = Math.max(0, this.catBytes[o + k] + sign * cats[k]);
      this.cat[i] = argmax(this.catBytes, o);
      const pp = this.parent[i];
      if (pp >= 0) this.kidsOf(pp).sort((x, y) => this.alloc[y] - this.alloc[x] || x - y);
    }
    this.sorted.clear();
    this.cleanDirty = true;
  }
  addBinned(v: Binned, sign: 1 | -1 = 1) {
    const cats = new Float64Array(NC);
    cats[NC - 1] = v.bytes;
    this.roll(this.bin(), sign, v, cats);
    const b = this.binned;
    this.binned = { bytes: b.bytes + sign * v.bytes, len: b.len + sign * v.len, files: b.files + sign * v.files, dirs: b.dirs + sign * v.dirs };
  }
  /** To the Recycle Bin: the node goes, its bytes stay on the drive. */
  recycle(id: number): { bytes: number; nodes: number } {
    const v: Binned = { bytes: this.alloc[id], len: this.len[id], files: this.files[id], dirs: this.dirs[id] + (this.isDir(id) ? 1 : 0) };
    const r = this.remove(id);
    this.addBinned(v);
    return r;
  }
  /** Empties the Recycle Bin (its folder stays). Returns the bytes freed. */
  emptyBin(): number {
    const bin = this.bin(), bytes = this.binned.bytes;
    this.addBinned(this.binned, -1);
    return bytes + (bin ? Array.from(this.kidsOf(bin)).reduce((a, k) => a + this.remove(k).bytes, 0) : 0);
  }

  /** Drops a node: out of its parent's list, sizes rolled up. Returns the bytes it held. */
  remove(id: number): { bytes: number; nodes: number } {
    const p = this.parent[id];
    let nodes = 0;
    this.each(id, () => nodes++, true);
    const da = this.alloc[id], dl = this.len[id], df = this.files[id], dd = this.dirs[id] + (this.isDir(id) ? 1 : 0);
    const dv = new Float64Array(NC);
    if (this.isDir(id)) dv.set(this.catBytes.subarray(this.dirIdx[id] * NC, this.dirIdx[id] * NC + NC)); else dv[this.cat[id]] = da;
    this.flags[id] |= F_GONE;
    const s = this.kidStart[p], c = this.kidCount[p];
    const at = this.kids.subarray(s, s + c).indexOf(id);
    this.kids.copyWithin(s + at, s + at + 1, s + c);
    this.kidCount[p]--;
    this.roll(p, -1, { bytes: da, len: dl, files: df, dirs: dd }, dv);
    this.live -= nodes;
    return { bytes: da, nodes };
  }
}
