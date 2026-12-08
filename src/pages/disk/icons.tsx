// 8 × 8 pixel drawings Peck doesn't have (design/src/lib/shell.mjs searchIcon(), disk-drill.mjs upIcon()), 1 px a cell.
const D = {
  search: 'M2 0h3v1H2zM1 1h1v1H1zM5 1h1v1H5zM0 2h1v3H0zM6 2h1v3H6zM1 5h1v1H1zM5 5h1v1H5zM2 6h3v1H2zM6 6h1v1H6zM7 7h1v1H7z',
  up: 'M3 0h2v1H3zM2 1h4v1H2zM1 2h6v1H1zM3 3h2v5H3z',
  // app only: wide / narrow panel (arrows out / in)
  wide: 'M0 3h1v2H0zM1 2h1v4H1zM2 3h4v2H2zM6 2h1v4H6zM7 3h1v2H7z',
  narrow: 'M0 3h3v2H0zM3 2h1v4H3zM4 2h1v4H4zM5 3h3v2H5z',
} as const;

export const Px = ({ k }: { k: keyof typeof D }) => (
  <svg width="12" height="12" viewBox="0 0 8 8" shapeRendering="crispEdges" aria-hidden="true"><path fill="currentColor" d={D[k]} /></svg>
);
