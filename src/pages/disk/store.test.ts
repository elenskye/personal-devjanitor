import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import type { NodeInfo, ScanSummary, TrashCard } from '../../api/types';
import { drivesIn } from '../../lib/drives';
import { DiskStore } from './store';

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000, speed: 50 }); });
afterEach(() => { vi.restoreAllMocks(); });

async function store() {
  const s = new DiskStore(mockApi);
  s.start();
  await vi.waitFor(() => expect(s.get().summaries['C:']).toBeTruthy());
  return s;
}

describe('refresh (after a command, after SLIM)', () => {
  it('reads the scanned drives again; the shown drive stays', async () => {
    const s = await store();
    s.pickDrive('D:');
    const start = vi.spyOn(mockApi.scan, 'start'), list = vi.spyOn(mockApi, 'drivesList');
    await s.refresh(['C:', 'D:']);
    await vi.waitFor(() => expect(s.get().version['C:']).toBe(1), { timeout: 5000 });
    await vi.waitFor(() => expect(list).toHaveBeenCalled()); // the chips' free bytes too
    expect(start.mock.calls).toEqual([['C:']]); // D: was never scanned
    expect(s.get()).toMatchObject({ current: 'D:', picker: true, toast: null });
  });
  it('never makes Windows ask: it says so instead', async () => {
    const s = await store();
    vi.spyOn(mockApi.scan, 'quiet').mockResolvedValue(false);
    const start = vi.spyOn(mockApi.scan, 'start');
    await s.refresh(['C:'], false);
    expect(s.get().toast).toBe(null);
    await s.refresh(['C:']);
    expect(start).not.toHaveBeenCalled();
    expect(s.get().toast?.text).toMatch(/^C: .*RESCAN/);
  });
});

it('a trash card that ends refetches the drives it touched', async () => {
  let tell!: Parameters<typeof mockApi.agent.onEvent>[0];
  vi.spyOn(mockApi.agent, 'onEvent').mockImplementation(async (cb) => { tell = cb; return () => {}; });
  const s = await store();
  const card = (state: TrashCard['state']) => tell({ kind: 'card', data: { id: 'k', kind: 'trash', state, items: [{ driveId: 'C:' }, { driveId: 'D:' }, { driveId: null }] } as unknown as TrashCard });
  card('done'); // an old one, listed again
  expect(s.get().version['C:']).toBeUndefined();
  card('running');
  card('partial');
  expect(s.get().version).toEqual({ 'C:': 1 }); // D: was never scanned
});

it('drivesIn: Windows and the drives a command names', async () => {
  const ds = (await store()).get().drives;
  expect(drivesIn('docker system prune -a -f', ds)).toEqual(['C:']);
  expect(drivesIn('Remove-Item "d:\\x" -Recurse', ds)).toEqual(['C:', 'D:']);
  expect(drivesIn('curl https://e.com; $env:TEMP; type E:/a', ds)).toEqual(['C:', 'E:']);
});

/** Node ids of C:'s folders by path, in the scan it has now. */
async function idOf(path: string) {
  let id = 0;
  for (const n of path.split('\\')) id = (await mockApi.scan.children('C:', id, 'alloc', true, 0, 500)).rows.find((r) => r.name === n)!.id;
  return id;
}
const pathOf = async (id: number) => (await mockApi.scan.node('C:', id)).path;
const rescanned = (s: DiskStore, n = 1) => vi.waitFor(() => expect(s.get().version['C:']).toBe(n), { timeout: 5000 });

describe('a rescan stays where it was', () => {
  it('the drilled folder, the selection and the open folders, by path', async () => {
    const s = await store();
    const [proj, app, src] = [await idOf('Users\\me\\Projects'), await idOf('Users\\me\\Projects\\notes-sync'), await idOf('Users\\me\\Projects\\notes-sync\\target')];
    s.drill('C:', proj);
    s.toggle('C:', app, true);
    s.select('C:', { kind: 'node', id: src });
    s.keepScroll('C:', proj, 230);
    const roots: number[] = [];
    s.subscribe(() => { const r = s.view('C:').root; if (roots.at(-1) !== r) roots.push(r); });
    s.rescan('C:');
    await rescanned(s);
    const v = s.view('C:');
    expect(v.root).not.toBe(proj);
    expect(roots).toEqual([proj, v.root]); // never the drive in between
    expect(await pathOf(v.root)).toBe('C:\\Users\\me\\Projects');
    expect(await Promise.all([...v.expanded].map(pathOf))).toEqual(['C:\\Users\\me\\Projects\\notes-sync']);
    expect(v.selInfo?.path).toBe('C:\\Users\\me\\Projects\\notes-sync\\target');
    expect(v.sel).toEqual({ kind: 'node', id: v.selInfo!.row.id });
    expect(s.get().run).toBe(null);
    expect(s.scrollOf('C:', v.root)).toBe(230);
  });
  it('where the owner went while it was looked up wins', async () => {
    const s = await store();
    const [proj, down] = [await idOf('Users\\me\\Projects'), await idOf('Users\\me\\Downloads')];
    s.drill('C:', proj);
    const real = mockApi.scan.carry, carry = vi.spyOn(mockApi.scan, 'carry').mockImplementation(async (...a) => {
      if (carry.mock.calls.length === 1) s.drill('C:', down);
      return real(...a);
    });
    s.rescan('C:');
    await rescanned(s);
    expect(carry).toHaveBeenCalledTimes(2);
    expect(await pathOf(s.view('C:').root)).toBe('C:\\Users\\me\\Downloads');
  });
  it('a folder that is gone gives the nearest one left; nothing to go by gives the drive', async () => {
    const s = await store();
    s.drill('C:', await idOf('Users\\me\\Projects'), { kind: 'node', id: await idOf('Users\\me\\Projects\\notes-sync') });
    const carry = vi.spyOn(mockApi.scan, 'carry');
    const me = await idOf('Users\\me');
    await mockApi.item.recycle('C:', await idOf('Users\\me\\Projects'), 'C:\\Users\\me\\Projects');
    s.rescan('C:');
    await rescanned(s);
    expect(s.view('C:')).toMatchObject({ sel: null, selInfo: null });
    expect(await pathOf(s.view('C:').root)).toBe('C:\\Users\\me');
    expect(s.view('C:').root).not.toBe(me);
    carry.mockResolvedValue(null);
    s.rescan('C:');
    await rescanned(s, 2);
    expect(s.view('C:')).toMatchObject({ root: 0, sel: null });
  });
});

describe('the start', () => {
  const summary = (id: string) => ({ driveId: id, finishedAt: 1, allocBytes: 5 }) as ScanSummary;
  const stored = (ids: string[]) => {
    vi.spyOn(mockApi.scan, 'list').mockResolvedValue(ids.map((driveId) => ({ driveId }) as Awaited<ReturnType<typeof mockApi.scan.list>>[number]));
    vi.spyOn(mockApi.scan, 'summary').mockImplementation(async (id) => summary(id));
  };
  it('shows the drives before any tree is read; the shown one first, the others after it', async () => {
    stored(['D:', 'E:', 'C:']);
    const reads: string[] = [];
    let go!: () => void;
    vi.spyOn(mockApi.scan, 'node').mockImplementation((id) => { reads.push(id); return new Promise((r) => { go = () => r({} as NodeInfo); }); });
    const s = new DiskStore(mockApi);
    s.start();
    await vi.waitFor(() => expect(reads).toEqual(['C:']));
    expect(s.get()).toMatchObject({ loaded: true, current: 'C:' });
    expect(Object.keys(s.get().summaries).sort()).toEqual(['C:', 'D:', 'E:']);
    go();
    await vi.waitFor(() => expect(reads).toEqual(['C:', 'D:']));
    go();
    await vi.waitFor(() => expect(reads).toEqual(['C:', 'D:', 'E:']));
  });
  it('a stored scan that makes no tree is no scan; the rest goes on', async () => {
    stored(['C:', 'D:']);
    const node = vi.spyOn(mockApi.scan, 'node').mockImplementation(async (id) => { if (id === 'C:') throw { code: 'notScanned', message: '' }; return {} as NodeInfo; });
    const s = new DiskStore(mockApi);
    s.start();
    await vi.waitFor(() => expect(node).toHaveBeenCalledTimes(2));
    expect(Object.keys(s.get().summaries)).toEqual(['D:']);
  });
});
