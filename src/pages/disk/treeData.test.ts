import { describe, expect, it } from 'vitest';
import type { Page, Row } from '../../api/types';
import { entryAt, flatIndexOf, flatten, PAGE, TreeCache } from './treeData';

// folder 0: 5 kids (ids 1..5); folder 2: 1200 kids (ids 1000…); folder 4: 2 kids (ids 50, 51)
const kids: Record<number, number[]> = { 0: [1, 2, 3, 4, 5], 2: Array.from({ length: 1200 }, (_, i) => 1000 + i), 4: [50, 51] };
const row = (id: number): Row => ({ id, name: `n${id}`, isDir: id in kids, len: 1, alloc: 1, files: 1, dirs: 0, kids: kids[id]?.length ?? 0, modified: 0, cat: 'other', lock: false, linkDup: false, clean: null, private: false });
const calls: [number, number][] = [];
const fetch = async (folder: number, offset: number, limit: number): Promise<Page<Row>> => {
  calls.push([folder, offset]);
  const all = kids[folder] ?? [];
  return { total: all.length, rows: all.slice(offset, offset + limit).map(row) };
};

describe('tree segments', () => {
  it('unfolds open folders in place and maps flat indexes both ways', async () => {
    let changes = 0;
    const c = new TreeCache(fetch, () => changes++);
    await c.load(0, 0);
    await c.load(2, 0);
    await c.load(4, 0);
    const f = flatten(c, 0, new Set([2, 4]));
    // 1, 2, [1200 of 2], 3, 4, [50, 51], 5
    expect(f.count).toBe(5 + 1200 + 2);
    expect(entryAt(f, 0)).toEqual({ folder: 0, depth: 0, index: 0 });
    expect(entryAt(f, 1)).toEqual({ folder: 0, depth: 0, index: 1 });
    expect(entryAt(f, 2)).toEqual({ folder: 2, depth: 1, index: 0 });
    expect(entryAt(f, 1201)).toEqual({ folder: 2, depth: 1, index: 1199 });
    expect(entryAt(f, 1202)).toEqual({ folder: 0, depth: 0, index: 2 });
    expect(entryAt(f, 1204)).toEqual({ folder: 4, depth: 1, index: 0 });
    expect(entryAt(f, 1206)).toEqual({ folder: 0, depth: 0, index: 4 });
    expect(entryAt(f, 1207)).toBeNull();
    for (let k = 0; k < f.count; k += 97) {
      const e = entryAt(f, k)!;
      expect(flatIndexOf(f, e.folder, e.index)).toBe(k);
    }
    expect(changes).toBe(3);
  });

  it('pages: rows not loaded yet are holes; find() loads pages in order until the id shows up', async () => {
    calls.length = 0;
    const c = new TreeCache(fetch, () => {});
    await c.load(0, 0);
    await c.load(2, 0);
    expect(c.get(2).rows[PAGE]).toBeUndefined();
    expect(c.get(2).total).toBe(1200);
    expect(await c.find(2, 1000 + 1100)).toBe(1100);
    expect(calls.filter(([f]) => f === 2).map(([, o]) => o)).toEqual([0, 500, 1000]);
    expect(await c.find(2, 99_999)).toBe(-1);
    await c.load(2, 1); // asked already: no second request
    expect(calls.filter(([f]) => f === 2)).toHaveLength(3);
  });

  it('a closed or unloaded folder adds nothing', async () => {
    const c = new TreeCache(fetch, () => {});
    await c.load(0, 0);
    expect(flatten(c, 0, new Set([2])).count).toBe(5); // 2 is open but its rows aren't in yet
    expect(flatten(c, 7, new Set()).count).toBe(0);
  });
});
