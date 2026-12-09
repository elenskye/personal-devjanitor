// Paints a laid-out map on a 2D canvas the way the design's markup looks (design/src/lib/dj.mjs tm(), .dj-tm-* CSS):
// framed folders in panel colour with a "name … size" header, leaves in their category colour with a label when
// ≥ 58 × 20 (size on a second line when ≥ 36 high), REST blocks without labels, the 差额 hatched like .dj-lock.
// The CLEAN look (R1-Disk-Clean) paints leaves by cleanKey() instead; privacy folders are closed hatched blocks with a lock in both.
import { CATS, MAP_PRIVATE, MAP_REST } from '../../api/types';
import { formatSize } from '../../lib/size';
import type { MapLayout } from '../../lib/treemap';
import { cleanKey, MAP_GAP, type CleanKey, type MapModel } from './mapModel';

export type Look = 'cat' | 'clean';

export interface Palette {
  bg: string; frame: string; text: string; text2: string; text3: string; onCat: string; cyan: string; warn: string; glow: boolean;
  hatch: string; lock: string; cats: string[]; clean: Record<Exclude<CleanKey, 'lock'>, string>; font: string;
}

export function readPalette(el: Element): Palette {
  const cs = getComputedStyle(el);
  const v = (n: string) => cs.getPropertyValue(n).trim();
  return {
    bg: v('--color-panel-2'), frame: v('--color-panel'), text: v('--color-text'), text2: v('--color-text-2'), text3: v('--color-text-3'),
    onCat: v('--dj-on-cat'), cyan: v('--color-cyan-block'), warn: v('--color-warn'), glow: v('--shadow-glow-block') !== 'none' && v('--shadow-glow-block') !== '',
    hatch: v('--dj-hatch'), lock: v('--dj-clean-lock'), cats: CATS.map((c) => v(`--dj-cat-${c}`)),
    clean: { auto: v('--dj-clean-auto'), ask: v('--dj-clean-ask'), none: v('--dj-clean-none') },
    font: `11px ${v('--font-code') || 'monospace'}`,
  };
}

/** The .dj-lock pattern: 1 px diagonal lines every 4 px on the lock colour. */
function hatch(ctx: CanvasRenderingContext2D, P: Palette, dpr: number): CanvasPattern | string {
  const s = Math.max(1, Math.round(4 * dpr));
  const c = document.createElement('canvas');
  c.width = c.height = s;
  const g = c.getContext('2d');
  if (!g) return P.lock;
  g.fillStyle = P.lock; g.fillRect(0, 0, s, s);
  g.fillStyle = P.hatch;
  for (let i = 0; i < s; i++) g.fillRect(i, s - 1 - i, Math.max(1, Math.round(dpr)), 1); // 135deg like the CSS gradient
  const p = ctx.createPattern(c, 'repeat');
  p?.setTransform(new DOMMatrix().scale(1 / dpr));
  return p ?? P.lock;
}

/** Cuts text to `max` px with an ellipsis (canvas has no text-overflow). */
function fit(ctx: CanvasRenderingContext2D, s: string, max: number, cache: Map<string, number>): string {
  const w = (t: string) => { let x = cache.get(t); if (x === undefined) { x = ctx.measureText(t).width; cache.set(t, x); } return x; };
  if (max <= 0) return '';
  if (w(s) <= max) return s;
  let lo = 0, hi = s.length;
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (w(s.slice(0, mid) + '…') <= max) lo = mid; else hi = mid - 1; }
  return lo ? s.slice(0, lo) + '…' : '';
}

/** A 7 × 8 pixel padlock (the label of a privacy folder), top-left at x, y. */
function padlock(ctx: CanvasRenderingContext2D, x: number, y: number) {
  ctx.fillRect(x + 2, y, 3, 1);
  ctx.fillRect(x + 1, y + 1, 1, 3); ctx.fillRect(x + 5, y + 1, 1, 3);
  ctx.fillRect(x, y + 4, 7, 4);
}

export interface DrawOpts { lit: ReadonlySet<number> | null; dpr: number; w: number; h: number; look?: Look }

export function drawMap(ctx: CanvasRenderingContext2D, L: MapLayout, M: MapModel, P: Palette, o: DrawOpts) {
  ctx.setTransform(o.dpr, 0, 0, o.dpr, 0, 0);
  ctx.globalAlpha = 1;
  ctx.fillStyle = P.bg;
  ctx.fillRect(0, 0, o.w, o.h);
  ctx.font = P.font;
  ctx.textBaseline = 'alphabetic';
  const widths = new Map<string, number>();
  const clean = o.look === 'clean';
  let hatched: CanvasPattern | string | null = null;
  const lockFill = () => (hatched ??= hatch(ctx, P, o.dpr));
  const lit = o.lit;
  const rings: number[] = [];
  for (let i = 1; i < L.n; i++) {
    const w = L.w[i];
    if (!w) continue;
    const x = L.x[i], y = L.y[i], h = L.h[i], f = M.flags[i];
    if (L.framed[i]) {
      ctx.globalAlpha = 1;
      ctx.fillStyle = P.frame;
      ctx.fillRect(x, y, w, h);
      if (L.head[i]) {
        // header strip: name left (text), size right (text-3); 11px/16px, 5 px padding, 8 px between
        ctx.globalAlpha = lit ? 0.55 : 1;
        const size = formatSize(M.value[i]);
        const sw = ctx.measureText(size).width;
        ctx.fillStyle = P.text3;
        ctx.fillText(size, x + w - 5 - sw, y + 12);
        ctx.fillStyle = P.text;
        ctx.fillText(fit(ctx, M.names[i], w - 18 - sw, widths), x + 5, y + 12);
      }
      continue;
    }
    const isLit = !lit || lit.has(M.ids[i]);
    ctx.globalAlpha = isLit ? 1 : 0.22;
    const key = clean ? cleanKey(f) : f & (MAP_GAP | MAP_PRIVATE) ? 'lock' : null;
    ctx.fillStyle = key === 'lock' ? lockFill() : key ? P.clean[key] : P.cats[M.cat[i]] ?? P.cats[CATS.length - 1];
    ctx.fillRect(x, y, w, h);
    if (lit && isLit && !(f & MAP_GAP)) rings.push(i);
    if (f & MAP_REST || w < 58 || h < 20) continue;
    ctx.fillStyle = f & MAP_GAP ? P.text2 : clean || f & MAP_PRIVATE ? P.text : P.onCat;
    const priv = (f & MAP_PRIVATE) !== 0;
    if (priv) padlock(ctx, x + 5, y + 5);
    ctx.fillText(fit(ctx, M.names[i], w - 9 - (priv ? 11 : 0), widths), x + 5 + (priv ? 11 : 0), y + 14);
    if (h >= 36) {
      ctx.globalAlpha *= 0.78;
      ctx.fillText(formatSize(M.value[i]), x + 5, y + 28);
    }
  }
  // search / type hits: a 2 px ring in text colour (cyan stays for the selection)
  ctx.globalAlpha = 1;
  ctx.strokeStyle = P.text;
  ctx.lineWidth = 2;
  for (const i of rings) if (L.w[i] >= 4 && L.h[i] >= 4) ctx.strokeRect(L.x[i] + 1, L.y[i] + 1, L.w[i] - 2, L.h[i] - 2);
}

/** The overlay: hover outline (1 px) and the selection (2 px cyan + glow in dark, like .dj-tm .is-sel). */
export function drawOverlay(ctx: CanvasRenderingContext2D, L: MapLayout, P: Palette, o: { dpr: number; w: number; h: number; sel: number; hover: number; marks?: readonly number[] }) {
  ctx.setTransform(o.dpr, 0, 0, o.dpr, 0, 0);
  ctx.clearRect(0, 0, o.w, o.h);
  // AGENT: what its cards touch, outlined amber (2 px)
  if (o.marks?.length) {
    ctx.strokeStyle = P.warn;
    ctx.lineWidth = 2;
    for (const i of o.marks) if (i > 0 && L.w[i] >= 3 && L.h[i] >= 3) ctx.strokeRect(L.x[i] + 1, L.y[i] + 1, L.w[i] - 2, L.h[i] - 2);
  }
  if (o.hover > 0 && o.hover !== o.sel && L.w[o.hover]) {
    ctx.strokeStyle = P.text3;
    ctx.lineWidth = 1;
    ctx.strokeRect(L.x[o.hover] + 0.5, L.y[o.hover] + 0.5, L.w[o.hover] - 1, L.h[o.hover] - 1);
  }
  if (o.sel > 0 && L.w[o.sel]) {
    const x = L.x[o.sel], y = L.y[o.sel], w = L.w[o.sel], h = L.h[o.sel];
    ctx.save();
    if (P.glow) { ctx.shadowColor = P.cyan; ctx.shadowBlur = 12; }
    ctx.strokeStyle = P.cyan;
    ctx.lineWidth = 2;
    ctx.strokeRect(x + 1, y + 1, Math.max(0, w - 2), Math.max(0, h - 2));
    ctx.restore();
  }
}
