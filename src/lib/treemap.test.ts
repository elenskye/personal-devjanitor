import { describe, expect, it } from 'vitest';
import { childLists, hitTest, layoutMap, squarify, type MapLayout } from './treemap';

const rnd = (seed: number) => () => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed / 0x7fffffff; };

describe('squarify', () => {
  it('fills the rect exactly, areas proportional to values, in input order', () => {
    const v = [6, 6, 4, 3, 2, 2, 1];
    const r = squarify(v, 0, 0, 600, 400);
    const total = v.reduce((a, b) => a + b, 0);
    let area = 0;
    v.forEach((x, i) => {
      const a = r[i * 4 + 2] * r[i * 4 + 3];
      area += a;
      expect(a).toBeCloseTo((x / total) * 600 * 400, 6);
    });
    expect(area).toBeCloseTo(240_000, 6);
  });
  it('keeps aspect ratios reasonable (squarified)', () => {
    const r = squarify([10, 9, 8, 7, 6, 5, 4, 3, 2, 1], 0, 0, 500, 300);
    for (let i = 0; i < 10; i++) {
      const w = r[i * 4 + 2], h = r[i * 4 + 3];
      expect(Math.max(w / h, h / w)).toBeLessThan(4);
    }
  });
  it('zero / empty input lays out nothing', () => {
    expect(Array.from(squarify([0, 0], 0, 0, 10, 10))).toEqual(new Array(8).fill(0));
    expect(squarify([], 0, 0, 10, 10).length).toBe(0);
  });
});

/** A random tree: parents before children, like MapData. */
function tree(n: number, seed: number) {
  const r = rnd(seed);
  const parent = [-1], value = [0];
  for (let i = 1; i < n; i++) { parent.push(Math.floor(r() * Math.min(i, 40))); value.push(Math.pow(r(), 3) * 1000 + 1); }
  for (let i = n - 1; i > 0; i--) value[parent[i]] += value[i]; // roll up so folders hold their kids
  return { parent, value };
}

const inside = (L: MapLayout, i: number, p: number) => L.x[i] >= L.x[p] && L.y[i] >= L.y[p] && L.x[i] + L.w[i] <= L.x[p] + L.w[p] && L.y[i] + L.h[i] <= L.y[p] + L.h[p];

describe('layoutMap', () => {
  const { parent, value } = tree(3000, 7);
  const L = layoutMap(parent, value, 1440, 774);

  it('every drawn block is whole pixels and inside its parent', () => {
    for (let i = 1; i < L.n; i++) {
      if (!L.w[i]) continue;
      for (const v of [L.x[i], L.y[i], L.w[i], L.h[i]]) expect(Number.isInteger(v)).toBe(true);
      expect(L.w[i]).toBeGreaterThanOrEqual(2);
      expect(inside(L, i, parent[i])).toBe(true);
      expect(L.w[parent[i]]).toBeGreaterThan(0); // a drawn block's parent is drawn and framed
      expect(L.framed[parent[i]]).toBe(1);
    }
  });

  it('siblings never overlap (1 px gaps)', () => {
    const { kidStart, kids } = childLists(parent);
    for (let p = 0; p < L.n; p++) {
      const ks = Array.from(kids.subarray(kidStart[p], kidStart[p + 1])).filter((k) => L.w[k]);
      for (let a = 0; a < ks.length; a++) for (let b = a + 1; b < ks.length; b++) {
        const i = ks[a], j = ks[b];
        const apart = L.x[i] + L.w[i] <= L.x[j] || L.x[j] + L.w[j] <= L.x[i] || L.y[i] + L.h[i] <= L.y[j] || L.y[j] + L.h[j] <= L.y[i];
        expect(apart).toBe(true);
      }
    }
  });

  it('areas follow values (no frames: leaves of the root)', () => {
    const v = [500, 300, 120, 50, 30];
    const M = layoutMap([-1, 0, 0, 0, 0, 0], [1000, ...v], 1000, 600, { gap: 0, head: 0, pad: 0 });
    let sum = 0;
    v.forEach((x, k) => {
      const a = M.w[k + 1] * M.h[k + 1];
      sum += a;
      expect(Math.abs(a - (x / 1000) * 600_000) / ((x / 1000) * 600_000)).toBeLessThan(0.03);
    });
    expect(sum).toBe(600_000);
  });

  it('frames get a 16 px header and 2 px padding; a single-folder chain shares the frame', () => {
    // root → A (folder) → B (only child, folder) → two files
    const M = layoutMap([-1, 0, 1, 2, 2, 0], [100, 80, 80, 50, 30, 20], 800, 400);
    const A = 1, B = 2;
    expect(M.framed[A]).toBe(1);
    expect(M.head[A]).toBe(0); // A holds only B: a chain, no header of its own
    expect([M.x[B], M.y[B], M.w[B], M.h[B]]).toEqual([M.x[A], M.y[A], M.w[A] - 1, M.h[A] - 1]); // fills A, less the 1 px gap
    expect(M.head[B]).toBe(1);
    expect(M.y[3]).toBeGreaterThanOrEqual(M.y[B] + 16 + 2);
    expect(M.x[3]).toBeGreaterThanOrEqual(M.x[B] + 2);
  });

  it('hit testing finds the deepest block, the frame on its header, nothing outside', () => {
    for (let i = 1; i < L.n; i++) {
      if (!L.w[i] || L.framed[i]) continue;
      expect(hitTest(L, L.x[i] + (L.w[i] >> 1), L.y[i] + (L.h[i] >> 1))).toBe(i);
    }
    const f = Array.from({ length: L.n }, (_, i) => i).find((i) => i > 0 && L.framed[i] && L.head[i])!;
    expect(hitTest(L, L.x[f] + 3, L.y[f] + 3)).toBe(f);
    expect(hitTest(L, -5, -5)).toBe(-1);
  });

  it('20 000 blocks lay out fast', () => {
    const big = tree(20_000, 3);
    const t = performance.now();
    layoutMap(big.parent, big.value, 1440, 774);
    expect(performance.now() - t).toBeLessThan(200);
  });
});
