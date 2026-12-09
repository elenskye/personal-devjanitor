// The map: two stacked canvases (the blocks; hover + selection on top so moving the selection doesn't repaint
// 20 000 blocks). Sizes with the stage (ResizeObserver), sharp on any devicePixelRatio, colours re-read on theme change.
// Click = pick a block, double-click = drill, arrows move between sibling blocks, Enter drills.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type RefObject } from 'react';
import { hitTest, layoutMap, type LayoutOpts, type MapLayout } from '../../lib/treemap';
import { drawMap, drawOverlay, readPalette, type Look, type Palette } from './mapDraw';
import type { MapModel } from './mapModel';

export interface TreemapProps {
  model: MapModel;
  /** Index of the selected block once laid out (it may sit in a REST block or an undrawn folder); -1 none. */
  sel: (L: MapLayout) => number;
  lit: ReadonlySet<number> | null;
  theme: string;
  /** Colour by category (TYPE) or by what can be cleaned (CLEAN). */
  look?: Look;
  /** Blocks to outline amber (AGENT: what its cards touch), once laid out. */
  marks?: (L: MapLayout) => number[];
  /** Layout options (AGENT's small map: `{ head: 0 }`, no header strips). Keep the object stable. */
  layoutOpts?: LayoutOpts;
  onPick: (i: number) => void;
  onDrill: (i: number) => void;
  label: string;
}

function useSize(ref: RefObject<HTMLElement | null>) {
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const set = () => setSize((s) => (s.w === el.clientWidth && s.h === el.clientHeight ? s : { w: el.clientWidth, h: el.clientHeight }));
    set();
    const ro = new ResizeObserver(set);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return size;
}

/** The font the labels use, loaded before the first paint so the canvas doesn't draw with a fallback. */
function useFontsReady() {
  const [ready, setReady] = useState(() => typeof document === 'undefined' || !document.fonts || document.fonts.status === 'loaded');
  useEffect(() => {
    if (ready || !document.fonts) return;
    let live = true;
    document.fonts.ready.then(() => { if (live) setReady(true); });
    return () => { live = false; };
  }, [ready]);
  return ready;
}

export function Treemap({ model, sel, lit, theme, look = 'cat', marks, layoutOpts, onPick, onDrill, label }: TreemapProps) {
  const box = useRef<HTMLDivElement>(null);
  const base = useRef<HTMLCanvasElement>(null);
  const over = useRef<HTMLCanvasElement>(null);
  const { w, h } = useSize(box);
  const fonts = useFontsReady();
  const [hover, setHover] = useState(-1);
  const dpr = typeof window === 'undefined' ? 1 : window.devicePixelRatio || 1;

  const layout: MapLayout | null = useMemo(() => {
    if (!w || !h) return null;
    performance.mark('dj-layout-start');
    const L = layoutMap(model.parent, model.value, w, h, layoutOpts);
    performance.measure('dj-map-layout', 'dj-layout-start');
    return L;
  }, [model, w, h, layoutOpts]);
  // colours are the theme's tokens, read from the DOM after the theme attribute is committed (hence a layout effect)
  const [palette, setPalette] = useState<Palette | null>(null);
  useLayoutEffect(() => { if (box.current && fonts) setPalette(readPalette(box.current)); }, [theme, fonts]);
  const selIndex = layout ? sel(layout) : -1;
  const markIdx = layout && marks ? marks(layout) : undefined;
  const markKey = markIdx?.join(',') ?? '';

  useLayoutEffect(() => {
    const c = base.current, ctx = c?.getContext('2d');
    if (!c || !ctx || !layout || !palette) return;
    performance.mark('dj-draw-start');
    c.width = Math.round(w * dpr); c.height = Math.round(h * dpr);
    drawMap(ctx, layout, model, palette, { lit, dpr, w, h, look });
    performance.measure('dj-map-draw', 'dj-draw-start');
  }, [layout, palette, lit, model, w, h, dpr, look]);

  useLayoutEffect(() => {
    const c = over.current, ctx = c?.getContext('2d');
    if (!c || !ctx || !layout || !palette) return;
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) { c.width = Math.round(w * dpr); c.height = Math.round(h * dpr); }
    drawOverlay(ctx, layout, palette, { dpr, w, h, sel: selIndex, hover, marks: markIdx });
  }, [layout, palette, selIndex, hover, w, h, dpr, markKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const at = (e: MouseEvent) => {
    if (!layout) return -1;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return hitTest(layout, e.clientX - r.left, e.clientY - r.top);
  };

  const onKey = (e: KeyboardEvent) => {
    if (!layout) return;
    const sel = selIndex;
    if (e.key === 'Enter' && sel > 0) { e.preventDefault(); onDrill(sel); return; }
    const dir = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!dir) return;
    e.preventDefault();
    // siblings in the order they were laid out (largest first)
    const p = sel > 0 ? model.parent[sel] : 0;
    const ks = Array.from(layout.kids.subarray(layout.kidStart[p], layout.kidStart[p + 1])).filter((k) => layout.w[k]);
    if (!ks.length) return;
    const k = ks.indexOf(sel);
    onPick(ks[k < 0 ? 0 : (k + dir + ks.length) % ks.length]);
  };

  return (
    <div ref={box} className="dj-tm dj-tm-c" tabIndex={0} role="img" aria-label={label} onKeyDown={onKey}
      onMouseMove={(e) => { const i = at(e); if (i !== hover) setHover(i); }} onMouseLeave={() => setHover(-1)}
      onClick={(e) => { const i = at(e); if (i > 0) onPick(i); }}
      onDoubleClick={(e) => { const i = at(e); if (i > 0) onDrill(i); }}>
      <canvas ref={base} style={{ width: w, height: h }} />
      <canvas ref={over} style={{ width: w, height: h }} />
    </div>
  );
}
