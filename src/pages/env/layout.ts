// ENV's column layout and small helpers, ported from design/src/r1/env.mjs (envStage, short, px).
// Three columns. LANG spans the first two (its tools split in two halves, ceil(n/2) on the left); every other module,
// in ORDER, goes under the currently shortest column (leftmost on ties). Heights are estimated from the rows.
import type { EnvGroup, EnvReport, EnvTool } from '../../api/types';

export type Group = EnvReport['groups'][number];
export type Slot = { kind: 'group'; group: Group } | { kind: 'unknown' };
export interface Layout { wide: Group | null; cols: [Slot[], Slot[], Slot[]] }

export const ORDER: readonly (EnvGroup | 'unknown')[] = ['lang', 'build', 'unknown', 'vm', 'pkg', 'ai', 'db', 'tools'];
export const LABEL: Record<EnvGroup, string> = { lang: 'LANG', pkg: 'PKG', build: 'BUILD', vm: 'VM', ai: 'AI', db: 'DB', tools: 'TOOLS' };
/** Width of the bar of the biggest tool, px. */
export const BAR = 132;

export const toolH = (t: EnvTool) => 15 + 24 + t.versions.length * 23 + (t.data.length ? 26 : 0) + 1;
export const modH = (tools: readonly EnvTool[]) => 24 + 30 + tools.reduce((s, t) => s + toolH(t), 0);
/** The two halves of a wide module's tools. */
export const halves = (tools: EnvTool[]): [EnvTool[], EnvTool[]] => {
  const half = Math.ceil(tools.length / 2);
  return [tools.slice(0, half), tools.slice(half)];
};

export function layoutEnv(groups: readonly Group[], hasUnknown: boolean): Layout {
  const byId = new Map(groups.map((g) => [g.id as string, g]));
  const cols: Layout['cols'] = [[], [], []];
  const h = [0, 0, 0];
  let wide: Group | null = null;
  for (const id of ORDER) {
    if (id === 'unknown') {
      if (!hasUnknown) continue;
      const i = h.indexOf(Math.min(...h));
      cols[i].push({ kind: 'unknown' });
      h[i] += 24 + 30 + 30 + 12;
      continue;
    }
    const g = byId.get(id);
    if (!g || !g.tools.length) continue;
    if (id === 'lang') {
      const [a, b] = halves(g.tools);
      wide = g;
      h[0] = h[1] = Math.max(modH(a), modH(b)) + 12;
      continue;
    }
    const i = h.indexOf(Math.min(...h));
    cols[i].push({ kind: 'group', group: g });
    h[i] += modH(g.tools) + 12;
  }
  return { wide, cols };
}

// ---- sizes: null = the drive isn't scanned
export const sum = (xs: readonly (number | null)[]) => xs.reduce<number>((s, x) => s + (x ?? 0), 0);
export const allNull = (xs: readonly (number | null)[]) => xs.every((x) => x === null);
export const bodyOf = (t: EnvTool) => sum(t.versions.map((v) => v.bytes));
export const cacheOf = (t: EnvTool) => sum(t.data.map((d) => d.bytes));
export const hasSize = (t: EnvTool) => !allNull([...t.versions.map((v) => v.bytes), ...t.data.map((d) => d.bytes)]);
export const groupBytes = (g: Group) => g.tools.reduce((s, t) => s + bodyOf(t) + cacheOf(t), 0);

/** One scale for every bar: the biggest tool fills BAR px. Returns bytes → px (≥ 1 for anything non-empty, ≤ BAR). */
export function scaleOf(groups: readonly Group[]): (bytes: number) => number {
  const max = Math.max(0, ...groups.flatMap((g) => g.tools.map((t) => bodyOf(t) + cacheOf(t))));
  return (bytes) => (bytes > 0 && max > 0 ? Math.min(BAR, Math.max(1, Math.round((bytes / max) * BAR))) : 0);
}

const HOME = /^[A-Za-z]:\\Users\\[^\\]+/;
/** C:\Users\<name> → ~, then fold the middle so it fits `max` characters (C:\…\last\folders). */
export function short(p: string, max = 21): string {
  const s = p.replace(HOME, '~');
  if (s.length <= max) return s;
  const parts = s.split('\\');
  const head = parts[0];
  let tail = parts[parts.length - 1];
  for (let i = parts.length - 2; i > 0; i--) {
    const next = parts[i] + '\\' + tail;
    if (head.length + 2 + next.length > max) break;
    tail = next;
  }
  return `${head}\\…\\${tail}`;
}
