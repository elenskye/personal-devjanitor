// Window math for a virtualized list of fixed-height rows (the file tree: 100 k children must scroll smoothly).
// No library: render rows [start, end) only, absolutely placed at index × rowH inside a spacer of count × rowH.

/** Rows to render for a scroll position: the visible ones ± `overscan`, clamped to [0, count). */
export function visibleRange(scrollTop: number, viewH: number, rowH: number, count: number, overscan = 6): { start: number; end: number } {
  if (count <= 0 || rowH <= 0) return { start: 0, end: 0 };
  const first = Math.floor(Math.max(0, scrollTop) / rowH);
  const last = Math.ceil((Math.max(0, scrollTop) + Math.max(0, viewH)) / rowH);
  return { start: Math.max(0, Math.min(count, first - overscan)), end: Math.max(0, Math.min(count, last + overscan)) };
}

/** The scrollTop that brings row `index` fully into view with the least movement; null when it already is. */
export function scrollToShow(index: number, scrollTop: number, viewH: number, rowH: number): number | null {
  const top = index * rowH, bottom = top + rowH;
  if (top < scrollTop) return top;
  if (bottom > scrollTop + viewH) return Math.max(0, bottom - viewH);
  return null;
}

/** Pages (of `size` rows) that rows [start, end) touch. */
export function pagesFor(start: number, end: number, size: number): number[] {
  const out: number[] = [];
  if (end <= start || size <= 0) return out;
  for (let p = Math.floor(start / size); p <= Math.floor((end - 1) / size); p++) out.push(p);
  return out;
}
