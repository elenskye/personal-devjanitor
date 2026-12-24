// Sizes the way the design writes them (design/src/lib/data.mjs size()): binary units, Explorer's look.
//   ≥ 100 GB → "398 GB" · ≥ 1 GB → "78.1 GB" · ≥ 10 MB → "410 MB" · else "4.2 MB".
// Beyond the design: ≥ 1000 GB switches to TB (as Explorer does), < 1 MB to KB / B.
export const KiB = 1024, MiB = KiB ** 2, GiB = KiB ** 3;
const TiB = KiB ** 4;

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

export const DAY = 864e5;

/** "09:12", local time. */
export const hhmm = (ms: number) => { const d = new Date(ms); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; };

/** 1429959 → "1,429,959" (the design's count()). */
export const formatCount = (n: number) => Math.max(0, Math.round(n)).toLocaleString('en-US');

/** Share as the design writes it: "5.0%". */
export const formatPct = (part: number, whole: number) => `${whole > 0 ? ((Math.max(0, part) / whole) * 100).toFixed(1) : '0.0'}%`;

/** Whole days since a Unix-ms stamp; null when unknown (0). */
export const daysSince = (ms: number, now = Date.now()) => (ms > 0 ? Math.max(0, Math.floor((now - ms) / DAY)) : null);

/** "213 天"; "–" when the time is unknown. */
export const formatAge = (ms: number, now = Date.now()) => {
  const d = daysSince(ms, now);
  return d === null ? '–' : `${d} 天`;
};

/** How long a scan took: "2.4 s" under a minute, then "03:41", then "1:02:03". */
export function formatTook(ms: number): string {
  if (!(ms >= 0)) return '–';
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  const s = Math.floor(ms / 1000), h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  const p = (n: number) => String(n).padStart(2, '0');
  return h ? `${h}:${p(m)}:${p(r)}` : `${p(m)}:${p(r)}`;
}

/** When something last happened, for a status line: "今天 09:12" today, else "2026-12-08 09:12". "–" when unknown. Local time. */
export function formatWhen(ms: number, now = Date.now()): string {
  if (!(ms > 0)) return '–';
  const d = new Date(ms);
  const hm = hhmm(ms);
  return d.toDateString() === new Date(now).toDateString() ? `今天 ${hm}` : `${formatDate(ms)} ${hm}`;
}

/** Modified stamp for the wide tree: "2026-05-08"; "–" when unknown. Local date. */
export function formatDate(ms: number): string {
  if (!(ms > 0)) return '–';
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}
