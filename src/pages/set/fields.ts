// SET's input rules, pure (fields.test.ts). Bad input is shown in the field and never sent.
import type { CleanGroup, CleanRule } from '../../api/types';

export const MiB = 1024 ** 2;

export type Parsed = { ok: true; value: number } | { ok: false; error: string };

/** A whole number in [min, max] typed into a field ("30", " 30 "). */
export function parseWhole(text: string, min: number, max: number): Parsed {
  const t = text.trim();
  if (!t) return { ok: false, error: '要填一个数' };
  if (!/^\d+$/.test(t)) return { ok: false, error: '只能是整数' };
  const n = Number(t);
  if (n < min || n > max) return { ok: false, error: `${min} 到 ${max} 之间` };
  return { ok: true, value: n };
}

export const LIMITS = {
  idleDays: { min: 1, max: 3650 },
  bigOldDays: { min: 1, max: 3650 },
  /** The big-file threshold, typed in MB. */
  bigMinMb: { min: 1, max: 1024 * 1024 },
} as const;

/** A privacy folder as typed: a full path on a drive (`D:\报税`); trailing \ dropped (a drive root keeps it). */
export function parseFolder(text: string, existing: readonly string[]): { ok: true; value: string } | { ok: false; error: string } {
  let t = text.trim().replace(/\//g, '\\');
  if (!/^[A-Za-z]:\\/.test(t)) return { ok: false, error: '要完整路径，比如 D:\\报税' };
  if (/[<>:"|?*]/.test(t.slice(2))) return { ok: false, error: '路径里有不能用的字符' };
  t = t.slice(0, 1).toUpperCase() + t.slice(1).replace(/\\+$/, '');
  if (t.length === 2) t += '\\';
  if (existing.some((e) => e.toLowerCase() === t.toLowerCase())) return { ok: false, error: '已经在里面了' };
  return { ok: true, value: t };
}

/** A group switch: on when none of its rules (that can be switched) is skipped. */
export function groupOn(rules: readonly CleanRule[], skip: readonly string[], g: CleanGroup): boolean {
  return rules.filter((r) => r.group === g && !r.admin).every((r) => !skip.includes(r.id));
}

/** The group switch flipped: on → every switchable rule of the group skipped; off / partly → none of them. */
export function toggleGroupSkip(rules: readonly CleanRule[], skip: readonly string[], g: CleanGroup): string[] {
  const ids = rules.filter((r) => r.group === g && !r.admin).map((r) => r.id);
  const rest = skip.filter((s) => !ids.includes(s));
  return groupOn(rules, skip, g) ? [...rest, ...ids] : rest;
}

export function toggleRuleSkip(skip: readonly string[], id: string): string[] {
  return skip.includes(id) ? skip.filter((s) => s !== id) : [...skip, id];
}
