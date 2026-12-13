// CLEAN's selection rules, pure (tested in select.test.ts).
// One-click: an item can be checked unless it is in use; defaults = the backend's defaultOn; a group's
// check is on / mixed / off over its checkable items. Several drives shown as one list: `merge`, ids prefixed by drive. Duplicates: nothing checked at first; every group keeps at least one copy unchecked (KEEP).
import type { CleanGroup, CleanItem, DupeCopy, DupeGroup } from '../../api/types';

export type Tri = 'on' | 'part' | 'off';

export const checkable = (i: CleanItem) => !i.inUse;

/** An item's id across drives (a rule's node id is per drive). */
export const mergedId = (driveId: string, id: string) => `${driveId}|${id}`;
export const splitId = (key: string): [string, string] => { const i = key.indexOf('|'); return [key.slice(0, i), key.slice(i + 1)]; };
/** Several drives' items and checks as one list; ids become `mergedId`s. */
export function merge(parts: readonly { driveId: string; items: readonly CleanItem[] | null; picks: ReadonlySet<string> }[]): { items: CleanItem[]; picks: Set<string> } {
  return {
    items: parts.flatMap((p) => (p.items ?? []).map((i) => ({ ...i, id: mergedId(p.driveId, i.id) }))),
    picks: new Set(parts.flatMap((p) => [...p.picks].map((id) => mergedId(p.driveId, id)))),
  };
}

export function defaults(items: readonly CleanItem[]): Set<string> {
  return new Set(items.filter((i) => i.defaultOn && checkable(i)).map((i) => i.id));
}

/** The owner's own changes to the checks, by rule and path: node ids change with every scan. */
export type Edits = Readonly<Record<string, boolean>>;
const editKey = (i: CleanItem) => `${i.rule}|${i.path}`;
export function editsOf(items: readonly CleanItem[], picks: ReadonlySet<string>, before: Edits): Edits {
  const next: Record<string, boolean> = { ...before };
  for (const i of items) {
    if (!checkable(i)) continue;
    if (picks.has(i.id) === i.defaultOn) delete next[editKey(i)]; else next[editKey(i)] = picks.has(i.id);
  }
  return next;
}
/** The checks of a new list: the defaults, and what the owner had changed. */
export function carried(items: readonly CleanItem[], edits: Edits): Set<string> {
  return new Set(items.filter((i) => checkable(i) && (edits[editKey(i)] ?? i.defaultOn)).map((i) => i.id));
}

/** What CLEAN would delete now: checked and still checkable. */
export const picked = (items: readonly CleanItem[], picks: ReadonlySet<string>) => items.filter((i) => picks.has(i.id) && checkable(i));

export function groupState(items: readonly CleanItem[], picks: ReadonlySet<string>, g: CleanGroup): Tri {
  const can = items.filter((i) => i.group === g && checkable(i));
  const on = can.filter((i) => picks.has(i.id)).length;
  return on === 0 ? 'off' : on === can.length ? 'on' : 'part';
}

/** The group check: on → all off; mixed / off → every checkable item on. */
export function toggleGroup(items: readonly CleanItem[], picks: ReadonlySet<string>, g: CleanGroup): Set<string> {
  const next = new Set(picks);
  const can = items.filter((i) => i.group === g && checkable(i));
  if (groupState(items, picks, g) === 'on') can.forEach((i) => next.delete(i.id));
  else can.forEach((i) => next.add(i.id));
  return next;
}

export function toggleItem(items: readonly CleanItem[], picks: ReadonlySet<string>, id: string): Set<string> {
  const it = items.find((i) => i.id === id);
  const next = new Set(picks);
  if (!it || !checkable(it)) return next;
  if (!next.delete(id)) next.add(id);
  return next;
}

export interface Totals { on: number; count: number; all: number }
export function totals(items: readonly CleanItem[], picks: ReadonlySet<string>, g?: CleanGroup): Totals {
  const its = g ? items.filter((i) => i.group === g) : items;
  const on = picked(its, picks);
  return { on: on.reduce((a, i) => a + i.bytes, 0), count: on.length, all: its.reduce((a, i) => a + i.bytes, 0) };
}

/** RECHECK answered: new in-use states; what became in use drops out of the selection. */
export function applyCheck(items: readonly CleanItem[], picks: ReadonlySet<string>, res: readonly { id: string; inUse: string | null }[]) {
  const by = new Map(res.map((r) => [r.id, r.inUse]));
  const next = items.map((i) => (by.has(i.id) ? { ...i, inUse: by.get(i.id) ?? null } : i));
  const keep = new Set([...picks].filter((id) => { const i = next.find((x) => x.id === id); return !!i && checkable(i); }));
  return { items: next, picks: keep };
}

// ---------------------------------------------------------------- duplicates

export const copyKey = (c: Pick<DupeCopy, 'driveId' | 'nodeId'>) => `${c.driveId}:${c.nodeId}`;

/** The copy that must stay: when only one copy of the group is unchecked. */
export function keepOf(g: DupeGroup, picks: ReadonlySet<string>): string | null {
  const left = g.copies.filter((c) => !picks.has(copyKey(c)));
  return left.length === 1 ? copyKey(left[0]) : null;
}

export function canCheck(g: DupeGroup, picks: ReadonlySet<string>, c: DupeCopy): boolean {
  if (c.lock) return false;
  if (picks.has(copyKey(c))) return true; // unchecking is always fine
  return g.copies.filter((x) => !picks.has(copyKey(x))).length > 1;
}

export function toggleCopy(g: DupeGroup, picks: ReadonlySet<string>, c: DupeCopy): Set<string> {
  const next = new Set(picks), k = copyKey(c);
  if (next.has(k)) next.delete(k);
  else if (canCheck(g, picks, c)) next.add(k);
  return next;
}

/** Picks that still exist after the groups changed; any group left without an unchecked copy keeps its oldest. */
export function fixPicks(groups: readonly DupeGroup[], picks: ReadonlySet<string>): Set<string> {
  const next = new Set<string>();
  for (const g of groups) {
    const on = g.copies.filter((c) => picks.has(copyKey(c)) && !c.lock).map(copyKey);
    (on.length >= g.copies.length ? on.slice(1) : on).forEach((k) => next.add(k));
  }
  return next;
}

export function dupeTotals(groups: readonly DupeGroup[], picks: ReadonlySet<string>) {
  let bytes = 0, count = 0;
  for (const g of groups) for (const c of g.copies) if (picks.has(copyKey(c))) { bytes += g.bytes; count++; }
  return { bytes, count };
}
