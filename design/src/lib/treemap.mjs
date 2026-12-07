// Squarified treemap (Bruls, Huizing, van Wijk) → nested, absolutely positioned <div>s on whole pixels.
// The app will draw this on a <canvas>; on the design canvas it is plain markup so every block can be inspected.

/** Lay `items` ({ value }) into the rect; returns [{ item, x, y, w, h }] in float px. */
export function squarify(items, x, y, w, h) {
  const total = items.reduce((s, i) => s + i.value, 0);
  if (!total || w <= 0 || h <= 0) return [];
  const scale = (w * h) / total;
  const nodes = items.map((item) => ({ item, area: item.value * scale })).sort((a, b) => b.area - a.area);
  const out = [];
  let rx = x, ry = y, rw = w, rh = h, row = [];
  const worst = (r, side) => {
    const s = r.reduce((a, n) => a + n.area, 0);
    let mx = 0, mn = Infinity;
    for (const n of r) { mx = Math.max(mx, n.area); mn = Math.min(mn, n.area); }
    return Math.max((side * side * mx) / (s * s), (s * s) / (side * side * mn));
  };
  const flush = () => {
    const s = row.reduce((a, n) => a + n.area, 0);
    if (rw >= rh) {
      const cw = s / rh; let cy = ry;
      for (const n of row) { const ch = n.area / cw; out.push({ item: n.item, x: rx, y: cy, w: cw, h: ch }); cy += ch; }
      rx += cw; rw -= cw;
    } else {
      const ch = s / rw; let cx = rx;
      for (const n of row) { const cw = n.area / ch; out.push({ item: n.item, x: cx, y: ry, w: cw, h: ch }); cx += cw; }
      ry += ch; rh -= ch;
    }
    row = [];
  };
  for (const n of nodes) {
    const side = Math.min(rw, rh);
    if (row.length && worst([...row, n], side) > worst(row, side)) flush();
    row.push(n);
  }
  if (row.length) flush();
  return out;
}

const snap = (r, grid) => {
  const x0 = Math.round(r.x / grid) * grid, y0 = Math.round(r.y / grid) * grid;
  const x1 = Math.round((r.x + r.w) / grid) * grid, y1 = Math.round((r.y + r.h) / grid) * grid;
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
};

/**
 * Treemap of `node` as markup. The caller provides the box (position: relative; width/height = w/h).
 * @param {object} node            data node ({ size, children | grains })
 * @param {number} w
 * @param {number} h
 * @param {object} o
 * @param {number} [o.maxDepth=9]  how many folder levels get their own frame
 * @param {number} [o.gap=1]       px between sibling blocks
 * @param {number} [o.grid=1]      snap edges to this many px (2 gives a chunkier, more "pixel" map)
 * @param {number} [o.head=16]     header strip height of a framed folder (0 = no headers)
 * @param {number} [o.pad=2]       inner padding of a framed folder
 * @param {(n: object, box: {w:number,h:number}, depth: number) => string} [o.cls]   extra classes for a block
 * @param {(n: object, box: {w:number,h:number}, framed: boolean, hasHead: boolean) => string} [o.label] inner markup (label) of a block; '' for none. framed = drawn with its children inside; hasHead = a header strip is reserved
 * @param {(n: object) => string} [o.attrs] extra attributes
 */
export function treemap(node, w, h, o = {}) {
  const { maxDepth = 9, gap = 1, grid = 1, head = 16, pad = 2, cls = () => '', label = () => '', attrs = () => '' } = o;
  const kidsOf = (n) => n.children ?? n.grains ?? null;
  // a folder gets a header strip (name + size) when it is big enough; one we don't spell out (grains) only when it is
  // a large block, so the map names target / node_modules / .venv without putting a strip on every small texture
  const hasHeader = (n, bw, bh, chain) => !!head && !chain && (n.grains ? bw >= 120 && bh >= 84 : bw >= 56 && bh >= head + 22);
  const draw = (n, bw, bh, depth) => {
    const kids = kidsOf(n);
    if (!kids || depth >= maxDepth || bw < 14 || bh < 14) return '';
    // a folder holding one folder (Docker\\wsl\\data) gets no frame of its own: the chain shares the outer header
    const chain = kids.length === 1 && !!kidsOf(kids[0]);
    const hd = hasHeader(n, bw, bh, chain) ? head : 0;
    const p = chain ? 0 : pad;
    const ix = p, iy = p + hd, iw = bw - p * 2, ih = bh - p * 2 - hd;
    if (iw < 6 || ih < 6) return '';
    let html = '';
    for (const r of squarify(kids.map((k) => ({ value: k.size, k })), ix, iy, iw, ih)) {
      const s = snap(r, grid);
      const box = { x: s.x, y: s.y, w: s.w - gap, h: s.h - gap };
      if (box.w < 2 || box.h < 2) continue;
      const k = r.item.k;
      const inner = draw(k, box.w, box.h, depth + 1);
      const framed = inner !== '';
      const kk = kidsOf(k);
      const hasHead = framed && hasHeader(k, box.w, box.h, kk.length === 1 && !!kidsOf(kk[0]));
      html += `<div class="dj-tm-b${framed ? ' dj-tm-g' : ''} ${cls(k, box, depth + 1)}" style="left:${box.x}px;top:${box.y}px;width:${box.w}px;height:${box.h}px"${attrs(k)}>${label(k, box, framed, hasHead)}${inner}</div>`;
    }
    return html;
  };
  return draw(node, w, h, 0);
}
