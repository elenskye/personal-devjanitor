import { describe, expect, it } from 'vitest';
import { CATS, MAP_CUT, MAP_DIR, MAP_LOCK, MAP_REST } from '../types';
import { formatSize } from '../../lib/size';
import { buildC, CAMERA_ROLL } from './drives';
import { TreeBuilder, type FakeTree } from './tree';

const cat = (c: string) => CATS.indexOf(c as never);

/** root ─ big/ (a 600, b 300, 200 small files of 1) ─ mid/ (c 50) ─ tiny (1) */
function small(): FakeTree {
  const b = new TreeBuilder();
  b.open('X:');
  b.open('big');
  b.file('a.iso', 600, 600, 1, cat('pack'));
  b.file('b.mp4', 300, 290, 2, cat('media'));
  for (let i = 0; i < 200; i++) b.file(`s${i}.txt`, 1, 1, 3, cat('doc'));
  b.close();
  b.open('mid', true);
  b.file('c.dll', 50, 50, 4, cat('sys'));
  b.close();
  b.file('tiny', 1, 1, 5, cat('other'));
  return b.build();
}

const find = (t: FakeTree, segs: string[]) => {
  let id = 0;
  for (const s of segs) id = Array.from(t.kidsOf(id)).find((k) => t.names[k] === s)!;
  return id;
};

describe('FakeTree', () => {
  const t = small();
  it('rolls sizes, counts and categories up; children largest first', () => {
    expect(t.alloc[0]).toBe(600 + 300 + 200 + 50 + 1);
    expect(t.files[0]).toBe(204);
    expect(t.dirs[0]).toBe(2);
    expect(Array.from(t.kidsOf(0)).map((k) => t.names[k])).toEqual(['big', 'mid', 'tiny']);
    expect(CATS[t.cat[find(t, ['big'])]]).toBe('pack');
    expect(t.path(find(t, ['big', 'a.iso']))).toBe('X:\\big\\a.iso');
    expect(t.path(0)).toBe('X:\\');
  });

  it('pages and sorts children', () => {
    const big = find(t, ['big']);
    const p = t.children(big, 'alloc', true, 0, 3);
    expect(p.total).toBe(202);
    expect(p.rows.map((r) => r.name)).toEqual(['a.iso', 'b.mp4', 's0.txt']);
    expect(t.children(big, 'name', false, 0, 2).rows.map((r) => r.name)).toEqual(['a.iso', 'b.mp4']);
    expect(t.children(big, 'len', true, 1, 1).rows[0].name).toBe('b.mp4');
    expect(t.children(big, 'alloc', true, 200, 500).rows).toHaveLength(2);
  });

  it('map: largest first, REST for the part left out, CUT for folders with nothing taken', () => {
    const m = t.map(0, 5); // root + big + a + b + mid → mid is cut, big has a rest of 200
    const by = (name: string) => m.names.indexOf(name);
    expect(m.ids.slice(0, 5).map((id) => t.names[id])).toEqual(['X:', 'big', 'a.iso', 'b.mp4', 'mid']);
    m.parent.forEach((p, i) => expect(p).toBeLessThan(i)); // parents before children
    expect(m.flags[by('big')] & MAP_DIR).toBeTruthy();
    expect(m.flags[by('mid')] & (MAP_CUT | MAP_LOCK)).toBe(MAP_CUT | MAP_LOCK);
    expect(CATS[m.cat[by('mid')]]).toBe('sys');
    const rest = m.flags.findIndex((f, i) => f & MAP_REST && m.parent[i] === by('big'));
    expect(m.ids[rest]).toBe(find(t, ['big']));
    expect(m.alloc[rest]).toBe(200);
    expect(CATS[m.cat[rest]]).toBe('doc');
    expect(m.parent[rest]).toBe(by('big'));
    // the root has a rest too: 'tiny' was left out
    expect(m.flags.filter((f) => f & MAP_REST)).toHaveLength(2);
    expect(m.cats[cat('pack')]).toBe(600);
  });

  it('map stops below 1/400 000 of the root', () => {
    const b = new TreeBuilder();
    b.open('Y:');
    b.file('huge', 400_000_000, 1, 1, 0);
    for (let i = 0; i < 50; i++) b.file(`speck${i}`, 100, 1, 1, 0);
    const m = b.build().map(0, 20_000);
    expect(m.ids.filter((_, i) => !(m.flags[i] & MAP_REST))).toHaveLength(2);
    expect(m.alloc[m.flags.findIndex((f) => f & MAP_REST)]).toBe(5000);
  });

  it('search: filters, largest hits first, lit = hits and the folders above', () => {
    const r = t.search(0, { exts: ['.txt'], maxBytes: 1 }, 3, 10);
    expect(r.total).toBe(200);
    expect(r.totalBytes).toBe(200);
    expect(r.rows).toHaveLength(3);
    expect(r.rows[0].parentPath).toBe('X:\\big');
    expect(r.lit).toContain(find(t, ['big']));
    expect(r.lit).toContain(0);
    expect(r.lit).toHaveLength(202);
    expect(t.search(0, { text: 'B.MP' }, 10).rows.map((x) => x.name)).toEqual(['b.mp4']);
    expect(t.search(0, { text: 's1?.txt' }, 50).total).toBe(10);
    expect(t.search(0, { olderDays: 1 }, 50, 864e5 + 3.5).total).toBe(202); // modified 1, 2, 3 are older than a day before 3.5 + 1 day
    expect(t.search(0, { cat: 'sys' }, 9).rows.map((x) => x.name)).toEqual(['c.dll']);
  });

  it('types: by extension, largest first', () => {
    const ty = t.types(0, null, 10);
    expect(ty[0]).toEqual({ ext: '.iso', cat: 'pack', bytes: 600, files: 1 });
    expect(ty.find((x) => x.ext === '.txt')).toEqual({ ext: '.txt', cat: 'doc', bytes: 200, files: 200 });
    expect(t.types(0, 'media', 10)).toEqual([{ ext: '.mp4', cat: 'media', bytes: 300, files: 1 }]);
  });

  it('remove drops the node and rolls sizes up', () => {
    const u = small();
    const a = find(u, ['big', 'a.iso']);
    expect(u.remove(a).bytes).toBe(600);
    expect(u.alloc[0]).toBe(551);
    expect(u.exists(a)).toBe(false);
    expect(u.children(find(u, ['big']), 'alloc', true, 0, 1).rows[0].name).toBe('b.mp4');
    expect(CATS[u.cat[find(u, ['big'])]]).toBe('media');
    expect(u.search(0, { exts: ['.iso'] }, 5).total).toBe(0);
  });
  it('recycle keeps the bytes in the bin, also under new ids, until it is emptied', () => {
    const c = buildC(2000), sum = (i: number) => [c.alloc[i], c.len[i], c.files[i], c.dirs[i]];
    const bin = c.lookup('C:\\$Recycle.Bin'), target = c.lookup('C:\\Users\\me\\Projects\\notes-sync\\target');
    const whole = sum(0), was = c.alloc[bin], moved = c.alloc[target];
    c.classify([bin], [], []);
    const auto = c.map(0, 500).cleans[0];
    expect(c.recycle(target).bytes).toBe(moved);
    expect(sum(0)).toEqual(whole);
    expect([c.alloc[bin], c.exists(target)]).toEqual([was + moved, false]);
    expect(c.children(0, 'alloc', true, 0, 50).rows.map((r) => r.alloc)).toEqual(c.children(0, 'alloc', true, 0, 50).rows.map((r) => r.alloc).sort((a, b) => b - a));
    const m = c.map(0, 500);
    expect(m.cleans[0]).toBe(auto + moved);
    expect(m.cats.reduce((a, b) => a + b, 0)).toBeCloseTo(c.alloc[0], -3);
    // the bin drawn: its children and a rest make up its size
    const b = c.map(bin, 5000);
    expect(b.parent.reduce((a, p, k) => (p === 0 ? a + b.alloc[k] : a), 0)).toBeCloseTo(c.alloc[bin], -3);
    const again = c.renumbered();
    expect(again.alloc[0]).toBe(c.alloc[0]);
    expect(again.alloc[again.lookup('C:\\$Recycle.Bin')]).toBe(was + moved);
    expect(again.emptyBin()).toBe(was + moved);
    expect([again.alloc[again.lookup('C:\\$Recycle.Bin')], again.alloc[0]]).toEqual([0, whole[0] - was - moved]);
  });
});

describe('the mock C: drive', () => {
  const c = buildC(20_000);
  it('is the design drive: same names and sizes', () => {
    expect(c.n).toBeGreaterThan(19_000);
    expect(c.n).toBeLessThan(21_000);
    const vhdx = find(c, ['Users', 'me', 'AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx']);
    expect(formatSize(c.alloc[vhdx])).toBe('38.6 GB');
    expect(formatSize(c.alloc[find(c, ['Users', 'me', 'Projects', 'notes-sync', 'target'])])).toBe('19.8 GB');
    expect(397.9 * 1024 ** 3 - c.alloc[0]).toBeGreaterThan(0.2 * 1024 ** 3);
    expect(397.9 * 1024 ** 3 - c.alloc[0]).toBeLessThan(1024 ** 3); // a small 差额 is left
  });
  it('locks the protected places (whole trees) and the user folders themselves', () => {
    const win = find(c, ['Windows']);
    expect(c.isLock(win)).toBe(true);
    expect(c.isLock(c.kidsOf(c.kidsOf(win)[0])[0])).toBe(true);
    const me = find(c, ['Users', 'me']);
    expect(c.isLock(me)).toBe(true);
    expect(c.isLock(find(c, ['Users', 'me', 'Downloads']))).toBe(false);
  });
  it('has the big flat folder', () => {
    const cr = find(c, CAMERA_ROLL);
    expect(c.kidCount[cr]).toBe(6000);
    expect(buildC(150_000).kidCount[find(buildC(150_000), CAMERA_ROLL)]).toBe(100_000);
  });
});
