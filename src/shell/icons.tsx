// Pixel drawings the shell needs that Peck doesn't have. Ported from design/src/lib/shell.mjs (mark(), winControls())
// and design/src/lib/icon.mjs (MARK = the 14-cell C20 grid in one colour).

// The app icon's 14 × 14 drawing, 1 px a cell ('#' = on). Must match MARK in design/src/lib/icon.mjs.
export const MARK = [
  '########.#####',
  '########.#####',
  '########.#####',
  '########.#####',
  '########.#####',
  '########......',
  '########.#####',
  '########.#####',
  '########.###..',
  '..............',
  '#####.##.##..#',
  '#####.##.#....',
  '#####.##...#..',
  '#####.#.......',
];
const MARK_D = MARK.flatMap((row, y) => [...row].map((c, x) => (c === '.' ? '' : `M${x} ${y}h1v1h-1z`))).join('');

export const Mark = () => (
  <svg viewBox={`0 0 ${MARK.length} ${MARK.length}`} shapeRendering="crispEdges" aria-hidden="true">
    <path fill="currentColor" d={MARK_D} />
  </svg>
);

// 8 × 8 window-button drawings. 'restore' is app-only (the design draws the window un-maximised).
const WIN = {
  min: 'M1 6h6v1H1z',
  max: 'M1 1h6v1H1zM1 2h1v5H1zM6 2h1v5H6zM2 6h4v1H2z',
  restore: 'M3 1h4v1H3zM6 2h1v3H6zM3 2h1v1H3zM1 3h4v1H1zM1 4h1v3H1zM4 4h1v3H4zM2 6h2v1H2z',
  close: 'M1 1h1v1H1zM6 1h1v1H6zM2 2h1v1H2zM5 2h1v1H5zM3 3h2v2H3zM2 5h1v1H2zM5 5h1v1H5zM1 6h1v1H1zM6 6h1v1H6z',
} as const;

export const WinIcon = ({ k }: { k: keyof typeof WIN }) => (
  <svg width="12" height="12" viewBox="0 0 8 8" shapeRendering="crispEdges" aria-hidden="true">
    <path fill="currentColor" d={WIN[k]} />
  </svg>
);
