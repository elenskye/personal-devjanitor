// Squarified treemap (Bruls, Huizing, van Wijk) on whole pixels: the layout behind the canvas map.
// Port of design/src/lib/treemap.mjs: framed folders get a 16 px header strip "name … size" when big enough,
// 2 px padding, 1 px gaps; a folder holding one folder shares its frame (no padding, no header of its own).
// Pure functions over parallel arrays (MapData's shape) so jsdom tests can check them without a canvas.

/** Lay `values` into the rect; out[4i..4i+3] = x, y, w, h (float px) of item i, in input order. Largest first internally. */
export function squarify(values: ArrayLike<number>, x: number, y: number, w: number, h: number): Float64Array {
  const n = values.length;
  const out = new Float64Array(n * 4);
  let total = 0;
  for (let i = 0; i < n; i++) if (values[i] > 0) total += values[i];
  if (!(total > 0) || w <= 0 || h <= 0) return out;
  const scale = (w * h) / total;
  const order: number[] = [];
  for (let i = 0; i < n; i++) if (values[i] > 0) order.push(i);
  order.sort((a, b) => values[b] - values[a]);
  let rx = x, ry = y, rw = w, rh = h;
  let start = 0, sum = 0, mx = 0, mn = Infinity; // the current row: order[start..j)
  const worst = (s: number, hi: number, lo: number, side: number) => Math.max((side * side * hi) / (s * s), (s * s) / (side * side * lo));
  const flush = (end: number) => {
    if (rw >= rh) {
      const cw = sum / rh; let cy = ry;
      for (let k = start; k < end; k++) { const i = order[k], ch = (values[i] * scale) / cw; out[i * 4] = rx; out[i * 4 + 1] = cy; out[i * 4 + 2] = cw; out[i * 4 + 3] = ch; cy += ch; }
      rx += cw; rw -= cw;
    } else {
      const ch = sum / rw; let cx = rx;
      for (let k = start; k < end; k++) { const i = order[k], cw = (values[i] * scale) / ch; out[i * 4] = cx; out[i * 4 + 1] = ry; out[i * 4 + 2] = cw; out[i * 4 + 3] = ch; cx += cw; }
      ry += ch; rh -= ch;
    }
    start = end; sum = 0; mx = 0; mn = Infinity;
  };
  for (let j = 0; j < order.length; j++) {
    const a = values[order[j]] * scale;
    const side = Math.min(rw, rh);
    if (j > start && worst(sum + a, Math.max(mx, a), Math.min(mn, a), side) > worst(sum, mx, mn, side)) flush(j);
    sum += a; mx = Math.max(mx, a); mn = Math.min(mn, a);
  }
  if (start < order.length) flush(order.length);
  return out;
}

export interface LayoutOpts { gap?: number; head?: number; pad?: number; maxDepth?: number }

export interface MapLayout {
  n: number;
  /** Absolute whole-pixel boxes; w = 0 → not drawn. Index 0 (the root) covers the whole area. */
  x: Int32Array; y: Int32Array; w: Int32Array; h: Int32Array;
  /** 1 = drawn with its children inside (a framed folder). */
  framed: Uint8Array;
  /** 1 = a header strip (name … size) is reserved at the top of the frame. */
  head: Uint8Array;
  /** Children of index i: kids[kidStart[i] .. kidStart[i + 1]). */
  kidStart: Int32Array; kids: Int32Array;
}

/** Children lists from a parent array (parents before children; -1 for the root). */
export function childLists(parent: ArrayLike<number>): { kidStart: Int32Array; kids: Int32Array } {
  const n = parent.length;
  const kidStart = new Int32Array(n + 1);
  for (let i = 1; i < n; i++) kidStart[parent[i] + 1]++;
  for (let i = 0; i < n; i++) kidStart[i + 1] += kidStart[i];
  const fill = kidStart.slice(0, n), kids = new Int32Array(Math.max(0, n - 1));
  for (let i = 1; i < n; i++) kids[fill[parent[i]]++] = i;
  return { kidStart, kids };
}

export const HEAD = 16;

/** Lays out a pruned tree (index 0 = root) into w × h. */
export function layoutMap(parent: ArrayLike<number>, value: ArrayLike<number>, W: number, H: number, o: LayoutOpts = {}): MapLayout {
  const { gap = 1, head = HEAD, pad = 2, maxDepth = 64 } = o;
  const n = parent.length;
  const { kidStart, kids } = childLists(parent);
  const L: MapLayout = { n, x: new Int32Array(n), y: new Int32Array(n), w: new Int32Array(n), h: new Int32Array(n), framed: new Uint8Array(n), head: new Uint8Array(n), kidStart, kids };
  const kc = (i: number) => kidStart[i + 1] - kidStart[i];
  const hasHeader = (bw: number, bh: number, chain: boolean) => !!head && !chain && bw >= 56 && bh >= head + 22;
  const vals: number[] = [];
  const draw = (i: number, ax: number, ay: number, bw: number, bh: number, depth: number): boolean => {
    const c = kc(i);
    if (!c || depth >= maxDepth || bw < 14 || bh < 14) return false;
    const k0 = kidStart[i];
    const chain = c === 1 && kc(kids[k0]) > 0;
    const hd = hasHeader(bw, bh, chain) ? head : 0;
    const p = chain ? 0 : pad;
    const iw = bw - p * 2, ih = bh - p * 2 - hd;
    if (iw < 6 || ih < 6) return false;
    vals.length = c;
    for (let k = 0; k < c; k++) vals[k] = value[kids[k0 + k]];
    const r = squarify(vals, p, p + hd, iw, ih);
    let drawn = 0;
    for (let k = 0; k < c; k++) {
      const q = k * 4;
      if (!(r[q + 2] > 0 && r[q + 3] > 0)) continue;
      const x0 = Math.round(r[q]), y0 = Math.round(r[q + 1]);
      const bw2 = Math.round(r[q] + r[q + 2]) - x0 - gap, bh2 = Math.round(r[q + 1] + r[q + 3]) - y0 - gap;
      if (bw2 < 2 || bh2 < 2) continue;
      const j = kids[k0 + k];
      L.x[j] = ax + x0; L.y[j] = ay + y0; L.w[j] = bw2; L.h[j] = bh2;
      drawn++;
      if (draw(j, ax + x0, ay + y0, bw2, bh2, depth + 1)) L.framed[j] = 1;
    }
    if (drawn) L.head[i] = hd ? 1 : 0;
    return drawn > 0;
  };
  if (n) {
    L.w[0] = Math.max(0, Math.floor(W)); L.h[0] = Math.max(0, Math.floor(H));
    L.framed[0] = draw(0, 0, 0, L.w[0], L.h[0], 0) ? 1 : 0;
  }
  return L;
}

/** The deepest drawn block under (px, py): a leaf, or a framed folder when the point is on its header / padding; -1 = none. */
export function hitTest(L: MapLayout, px: number, py: number): number {
  if (!L.n) return -1;
  let cur = 0;
  for (;;) {
    let next = -1;
    for (let k = L.kidStart[cur]; k < L.kidStart[cur + 1]; k++) {
      const j = L.kids[k];
      if (L.w[j] && px >= L.x[j] && px < L.x[j] + L.w[j] && py >= L.y[j] && py < L.y[j] + L.h[j]) { next = j; break; }
    }
    if (next < 0) return cur === 0 ? -1 : cur;
    if (!L.framed[next]) return next;
    cur = next;
  }
}
