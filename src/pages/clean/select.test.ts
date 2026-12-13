import { describe, expect, it } from 'vitest';
import type { CleanItem, DupeCopy, DupeGroup } from '../../api/types';
import { applyCheck, canCheck, checkable, copyKey, defaults, fixPicks, groupState, keepOf, merge, picked, splitId, toggleCopy, toggleGroup, toggleItem, totals } from './select';

const item = (id: string, o: Partial<CleanItem> = {}): CleanItem => ({
  id, rule: id, group: 'proj', name: id, item: null, driveId: 'C:', nodeId: 1, path: `C:\\${id}`, bytes: 100,
  idleDays: null, defaultOn: true, inUse: null, admin: false, ...o,
} as CleanItem);

const ITEMS = [
  item('a', { bytes: 100 }),
  item('b', { bytes: 200, defaultOn: false }),
  item('busy', { bytes: 400, inUse: 'node.exe' }),
  item('npm', { group: 'dl', bytes: 10 }),
  item('wu', { group: 'sys', bytes: 1000, admin: true, defaultOn: false }),
];

describe('one-click selection', () => {
  it('defaults: defaultOn and checkable only (never in use)', () => {
    expect([...defaults(ITEMS)].sort()).toEqual(['a', 'npm']);
    expect(checkable(ITEMS[2])).toBe(false);
    expect(checkable(ITEMS[4])).toBe(true); // admin: the elevated helper cleans it
  });

  it('items in use cannot be toggled on, admin ones can', () => {
    const p = new Set<string>();
    expect(toggleItem(ITEMS, p, 'busy').has('busy')).toBe(false);
    expect(toggleItem(ITEMS, p, 'wu').has('wu')).toBe(true);
    expect(toggleItem(ITEMS, p, 'b').has('b')).toBe(true);
    expect(toggleItem(ITEMS, new Set(['b']), 'b').has('b')).toBe(false);
  });

  it('group check is tri-state over checkable items and flips them all', () => {
    expect(groupState(ITEMS, new Set(), 'proj')).toBe('off');
    expect(groupState(ITEMS, new Set(['a']), 'proj')).toBe('part');
    expect(groupState(ITEMS, new Set(['a', 'b']), 'proj')).toBe('on'); // busy does not count
    const on = toggleGroup(ITEMS, new Set(['a']), 'proj');
    expect([...on].sort()).toEqual(['a', 'b']);
    expect(toggleGroup(ITEMS, on, 'proj').size).toBe(0);
    expect([...toggleGroup(ITEMS, new Set(), 'sys')]).toEqual(['wu']);
  });

  it('totals count checked checkable items, over everything listed', () => {
    const p = new Set(['a', 'busy', 'npm', 'wu']);
    expect(picked(ITEMS, p).map((i) => i.id)).toEqual(['a', 'npm', 'wu']);
    expect(totals(ITEMS, p)).toEqual({ on: 1110, count: 3, all: 1710 });
    expect(totals(ITEMS, p, 'proj')).toEqual({ on: 100, count: 1, all: 700 });
  });

  it('merge: two drives as one list, the same id on both stays apart', () => {
    const bin = (driveId: string, bytes: number) => item('recycle-bin:7', { driveId, bytes, group: 'sys' });
    const m = merge([{ driveId: 'D:', items: [bin('D:', 3)], picks: new Set(['recycle-bin:7']) }, { driveId: 'E:', items: [bin('E:', 5)], picks: new Set() }, { driveId: 'F:', items: null, picks: new Set() }]);
    expect(totals(m.items, m.picks)).toEqual({ on: 3, count: 1, all: 8 });
    expect(groupState(m.items, m.picks, 'sys')).toBe('part');
    expect(splitId(m.items[1].id)).toEqual(['E:', 'recycle-bin:7']);
  });

  it('RECHECK: what became free can be checked, what became busy drops out', () => {
    const r = applyCheck(ITEMS, new Set(['a', 'npm']), [{ id: 'busy', inUse: null }, { id: 'a', inUse: 'python.exe' }]);
    expect(r.items.find((i) => i.id === 'busy')!.inUse).toBe(null);
    expect(r.items.find((i) => i.id === 'a')!.inUse).toBe('python.exe');
    expect([...r.picks]).toEqual(['npm']);
  });
});

const copy = (nodeId: number, lock = false): DupeCopy => ({ driveId: 'C:', nodeId, path: `C:\\f${nodeId}`, modified: nodeId, lock });
const G: DupeGroup = { name: 'x.zip', bytes: 50, copies: [copy(1), copy(2), copy(3)] };

describe('duplicates keep one', () => {
  it('the last unchecked copy is KEEP and cannot be checked', () => {
    let p = new Set<string>();
    expect(keepOf(G, p)).toBe(null);
    p = toggleCopy(G, p, G.copies[0]);
    p = toggleCopy(G, p, G.copies[1]);
    expect(keepOf(G, p)).toBe(copyKey(G.copies[2]));
    expect(canCheck(G, p, G.copies[2])).toBe(false);
    expect(toggleCopy(G, p, G.copies[2]).has(copyKey(G.copies[2]))).toBe(false);
    // unchecking is always allowed
    expect(canCheck(G, p, G.copies[0])).toBe(true);
    expect(toggleCopy(G, p, G.copies[0]).size).toBe(1);
  });

  it('protected copies are never checkable', () => {
    const g: DupeGroup = { ...G, copies: [copy(1), copy(2, true)] };
    expect(canCheck(g, new Set(), g.copies[1])).toBe(false);
  });

  it('fixPicks drops gone copies and frees one copy when a group is fully checked', () => {
    const all = new Set(G.copies.map(copyKey));
    const fixed = fixPicks([G], all);
    expect(fixed.size).toBe(2);
    expect(keepOf(G, fixed)).toBe(copyKey(G.copies[0]));
    expect(fixPicks([], all).size).toBe(0);
  });
});
