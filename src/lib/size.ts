// Sizes the way the design writes them (design/src/lib/data.mjs size()): binary units, Explorer's look.
//   ≥ 100 GB → "398 GB" · ≥ 1 GB → "78.1 GB" · ≥ 10 MB → "410 MB" · else "4.2 MB".
// Beyond the design: ≥ 1000 GB switches to TB (as Explorer does), < 1 MB to KB / B.
const KiB = 1024, MiB = KiB ** 2, GiB = KiB ** 3, TiB = KiB ** 4;

export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const gb = bytes / GiB;
  if (gb >= 1000) {
    const tb = bytes / TiB;
    return tb >= 100 ? `${Math.round(tb)} TB` : tb >= 10 ? `${tb.toFixed(1)} TB` : `${tb.toFixed(2)} TB`;
  }
  if (gb >= 100) return `${Math.round(gb)} GB`;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / MiB;
  if (mb >= 10) return `${Math.round(mb)} MB`;
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  const kb = bytes / KiB;
  if (kb >= 1) return `${Math.round(kb)} KB`;
  return `${Math.round(bytes)} B`;
}

/** Lit blocks of an n-block meter for used / total (the design rounds). */
export const litBlocks = (used: number, total: number, n: number) => (total > 0 ? Math.min(n, Math.max(0, Math.round((used / total) * n))) : 0);
