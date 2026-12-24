import { afterEach, describe, expect, it } from 'vitest';
import { MAP_ASK, MAP_AUTO, MAP_PRIVATE, type CleanProgress, type DupeResult } from '../types';
import { MOCK_SETTINGS_KEY } from '../mock';
import { formatSize } from '../../lib/size';
import { resetMockBackend } from './backend';

afterEach(() => localStorage.clear());
const fresh = () => resetMockBackend({ state: 'done', nodes: 20_000, speed: 200 });
const idOf = async (b: ReturnType<typeof fresh>, path: string) => b.scanned('C:').lookup(path);

describe('mock clean: one-click items', () => {
  it('lists the design groups on C: with defaults, in use and admin', async () => {
    const b = fresh();
    const items = await b.clean.items('C:');
    expect(items.map((i) => i.group)).toEqual([...Array(6).fill('proj'), ...Array(8).fill('dl'), ...Array(4).fill('app'), ...Array(6).fill('sys')]);
    const by = (n: string, item: string | null = null) => items.find((i) => i.name === n && i.item === item)!;
    expect(formatSize(by('notes-sync', 'target').bytes)).toBe('19.8 GB');
    expect(by('notes-sync', 'target').defaultOn).toBe(true);
    expect(by('pomelo-site', 'node_modules').defaultOn).toBe(false); // 3 days idle < 30
    expect(by('weather-cli', 'node_modules').inUse).toBe('node.exe');
    expect(by('Chrome').inUse).toBe('chrome.exe');
    expect(by('pnpm').defaultOn).toBe(true);
    expect(by('Windows 更新缓存')).toMatchObject({ admin: true, defaultOn: true });
    expect(by('Dell SupportAssist 快照')).toMatchObject({ group: 'app', admin: true, defaultOn: false });
    expect(by('用户 Temp').defaultOn).toBe(true);
    expect(formatSize(by('没人用的安装包').bytes)).toBe('1.6 GB'); // two packages of Windows\Installer, not the folder
    expect(await b.clean.items('D:').catch((e) => e.code)).toBe('notScanned');
  });
  it('follows the settings: idle days and skipped rules', async () => {
    localStorage.setItem(MOCK_SETTINGS_KEY, JSON.stringify({ idleDays: 2, skipRules: ['chrome', 'pip'] }));
    const items = await fresh().clean.items('C:');
    expect(items.find((i) => i.name === 'pomelo-site')!.defaultOn).toBe(true);
    expect(items.some((i) => i.rule === 'chrome' || i.rule === 'pip')).toBe(false);
  });
  it('runs: deletes, skips what is in use / found in use / partly protected, reports progress and free space', async () => {
    const b = fresh();
    const items = await b.clean.items('C:');
    const pick = items.filter((i) => i.defaultOn || i.rule === 'user-temp' || i.rule === 'chrome');
    const seen: CleanProgress[] = [];
    await b.clean.onProgress((p) => seen.push(p));
    const before = (await b.summary('C:'))!.volumeUsed!;
    const r = await b.clean.run('C:', pick.map((i) => i.id));
    const reasons = Object.fromEntries(r.skipped.map((s) => [items.find((i) => i.id === s.id)!.rule, [s.reason, s.detail]]));
    expect(reasons).toEqual({ venv: ['inUse', 'python.exe'], chrome: ['inUse', 'chrome.exe'], npm: ['failed', '拒绝访问 · 3 个文件'], 'user-temp': ['protected', 'Temp\\DevJanitor'] });
    expect(r.freeAfter - r.freeBefore).toBe(r.freedBytes);
    expect(r.summary.volumeUsed).toBe(before - r.freedBytes);
    expect(seen[seen.length - 1]).toMatchObject({ done: pick.length, total: pick.length, freedBytes: r.freedBytes });
    const npm = r.skipped.find((s) => s.detail?.startsWith('拒绝'))!;
    expect(npm.bytes).toBeGreaterThan(0);
    expect(npm.bytes).toBeLessThanOrEqual(12 * 1024 ** 2);
    // after: target gone, npm keeps its remainder, .venv free again (it was busy only during the run)
    const after = await b.clean.items('C:');
    expect(after.some((i) => i.item === 'target')).toBe(false);
    const venv = after.find((i) => i.rule === 'venv')!;
    expect(venv.inUse).toBe(null);
    expect(await b.clean.check('C:', [venv.id])).toEqual([{ id: venv.id, inUse: null }]);
    expect((await b.drives())[0].usedBytes).toBe(r.summary.volumeUsed);
  });
  it('recycling leaves total, used and gap as they are; emptying the bin frees it', async () => {
    const b = fresh(), first = (await b.summary('C:'))!;
    const bin = async () => (await b.clean.items('C:')).find((i) => i.rule === 'recycle-bin')!;
    const had = await bin(), t = b.tree('C:');
    const paths = ['Downloads\\ubuntu-26.04-desktop-amd64.iso', 'Projects\\old-experiments'].map((p) => `C:\\Users\\me\\${p}`), ids = paths.map((p) => t.lookup(p));
    const one = await b.recycle('C:', ids[0], paths[0]);
    const many = await b.recycleMany([{ driveId: 'C:', nodeId: ids[1], path: paths[1] }]);
    const moved = one.removedBytes + many.removedBytes, s = (await b.summary('C:'))!;
    expect([s.allocBytes, s.volumeUsed, s.gapBytes]).toEqual([first.allocBytes, first.volumeUsed, first.gapBytes]);
    expect((await bin()).bytes).toBe(had.bytes + moved);
    const r = await b.clean.run('C:', [had.id]);
    expect(r.freedBytes).toBe(had.bytes + moved);
    expect([r.summary.gapBytes, r.summary.volumeUsed]).toEqual([first.gapBytes, first.volumeUsed! - r.freedBytes]);
    expect(await bin()).toBeUndefined();
  });
});

describe('mock clean: map flags, privacy', () => {
  it('marks one-click items auto, big files / installers / system items ask, privacy folders closed', async () => {
    const b = fresh();
    const t = b.scanned('C:');
    const target = await idOf(b, 'C:\\Users\\me\\Projects\\notes-sync\\target');
    const iso = await idOf(b, 'C:\\Users\\me\\Downloads\\ubuntu-26.04-desktop-amd64.iso');
    const priv = await idOf(b, 'C:\\Users\\me\\Documents\\私人');
    expect(t.row(target).clean).toBe('auto');
    expect(t.row(iso).clean).toBe('ask');
    expect(t.row(priv)).toMatchObject({ private: true, kids: 0 });
    expect((await b.children('C:', priv, 'alloc', true, 0, 10)).total).toBe(0);
    const me = await idOf(b, 'C:\\Users\\me');
    const m = await b.map('C:', me, 4000);
    const at = (id: number) => m.flags[m.ids.indexOf(id)];
    expect(at(iso) & MAP_ASK).toBeTruthy();
    expect(at(priv) & MAP_PRIVATE).toBeTruthy();
    expect(m.ids.some((id) => t.parent[id] === priv)).toBe(false);
    expect(m.flags.some((f) => f & MAP_AUTO)).toBe(true);
    const [auto, ask, none, lock] = m.cleans;
    expect(auto + ask + none + lock).toBeCloseTo(m.alloc[0], -3);
    expect(formatSize(auto)).toMatch(/GB$/);
    expect((await b.search('C:', 0, { text: '私人', dirs: true }, 10)).total).toBe(1);
    expect((await b.search('C:', priv, {}, 10)).total).toBe(0);
  });
  it('a privacy folder added in the settings closes on the next query', async () => {
    const b = fresh();
    const dl = await idOf(b, 'C:\\Users\\me\\Downloads');
    expect((await b.node('C:', dl)).row.private).toBe(false);
    localStorage.setItem(MOCK_SETTINGS_KEY, JSON.stringify({ privacy: ['c:\\users\\me\\downloads\\'] }));
    expect((await b.node('C:', dl)).row.private).toBe(true);
    expect((await b.clean.packs('C:', 10)).rows.every((x) => x.path.includes('\\Desktop\\'))).toBe(true);
    expect(await b.recycle('C:', dl, 'C:\\Users\\me\\Downloads').catch((e) => e.code)).toBe('protected');
  });
});

describe('mock clean: lists', () => {
  it('big files: ≥ 500 MB, the old ones marked, system items left to SYSTEM', async () => {
    const b = fresh();
    const r = await b.clean.big('C:', 50);
    expect(r.rows.every((x) => x.alloc >= 500 * 1024 ** 2)).toBe(true);
    expect(r.rows.some((x) => x.name === 'pagefile.sys' || x.name === 'ext4.vhdx')).toBe(false);
    expect(r.rows.find((x) => x.name === '2025-12 年会.mp4')!.old).toBe(true);
    expect(r.rows.find((x) => x.name === 'GX010231.MP4')!.old).toBe(true);
    expect(r.rows.find((x) => x.name === 'ubuntu-26.04-desktop-amd64.iso')!.path).toBe('C:\\Users\\me\\Downloads\\ubuntu-26.04-desktop-amd64.iso');
  });
  it('installers and archives under Downloads and Desktop', async () => {
    const r = await fresh().clean.packs('C:', 500);
    expect(r.rows.every((x) => /\\Users\\me\\(Downloads|Desktop)\\/.test(x.path))).toBe(true);
    expect(formatSize(r.totalBytes)).toMatch(/^26\.[89] GB$/); // the design's 26.8 GB of Downloads + the Desktop's
  });
  it('system items: sizes only, Windows.old with nothing', async () => {
    const s = await fresh().clean.system('C:');
    expect(s.map((x) => x.kind)).toEqual(['docker', 'pagefile', 'hiberfil', 'winsxs', 'restore', 'wsl', 'swapfile', 'windowsOld']);
    expect(s.find((x) => x.kind === 'windowsOld')).toMatchObject({ bytes: 0, nodeId: null });
    expect(formatSize(s.find((x) => x.kind === 'hiberfil')!.bytes)).toBe('12.7 GB');
  });
  it('SLIM frees a third of WinSxS; stopped, less; no second one meanwhile', async () => {
    const b = fresh();
    const size = async () => (await b.clean.system('C:')).find((x) => x.kind === 'winsxs')!.bytes;
    const before = await size(), seen: number[] = [];
    await b.clean.onSlim((p) => seen.push(p.percent));
    const going = b.clean.slim();
    expect(await b.clean.slim().catch((e) => e.code)).toBe('busy');
    const r = await going;
    expect(r.stopped).toBe(false);
    expect(seen[seen.length - 1]).toBe(100);
    expect((before - (await size())) / before).toBeGreaterThan(0.25);
    const stop = b.clean.slim();
    await b.clean.slimStop();
    expect((await stop).stopped).toBe(true);
  });
  it('leftovers: the uninstalled Slack folder, nothing on other drives', async () => {
    const b = fresh();
    const l = await b.clean.leftovers('C:');
    expect(l.map((x) => [x.path, x.protected])).toEqual([['C:\\Users\\me\\AppData\\Roaming\\Slack', false]]);
    expect(formatSize(l[0].bytes)).toBe('1.3 GB');
    expect(l[0].idleDays).toBeGreaterThanOrEqual(30);
    expect(await b.clean.leftovers('D:')).toEqual([]);
  });
  it('duplicates: the design groups, oldest first, ~2 s with progress', async () => {
    const b = resetMockBackend({ state: 'done', nodes: 20_000, speed: 4 });
    const events: string[] = [];
    const done = new Promise<DupeResult>((res) => { void b.clean.onDupes((e) => { events.push(e.kind === 'progress' ? e.data.phase : e.kind); if (e.kind === 'done') res(e.data); }); });
    expect(await b.clean.dupesStart(['C:', 'D:'])).toEqual({ started: true });
    expect(await b.clean.dupesStart(['C:'])).toEqual({ started: false });
    const r = await done;
    expect(r.groups.slice(0, 5).map((g) => [g.name, g.copies.length])).toEqual([
      ['ml-dataset-v3.zip', 3], ['GX010231.MP4', 2], ['2026 相册导出.zip', 2], ['论文终稿.pdf', 3], ['node-v24.11.0-x64.msi', 4],
    ]);
    const g = r.groups[0];
    expect(g.copies.map((c) => c.modified)).toEqual([...g.copies.map((c) => c.modified)].sort((a, b2) => a - b2));
    expect(events[events.length - 1]).toBe('done');
    expect(new Set(events)).toEqual(new Set(['size', 'head', 'full', 'done']));
    expect(await b.clean.dupesResult()).toEqual(r);
  });
  it('duplicates: a recycled copy leaves the result, a group of one goes', async () => {
    const b = fresh();
    b.clean.presetDupes(['C:', 'D:']);
    const r = (await b.clean.dupesResult())!, g = r.groups[1], c = g.copies[0];
    await b.recycleMany([{ driveId: c.driveId, nodeId: c.nodeId, path: c.path }]);
    const now = (await b.clean.dupesResult())!;
    expect(g.copies).toHaveLength(2);
    expect(now.groups.map((x) => x.name)).not.toContain(g.name);
    expect(now.files).toBe(r.files - 2);
  });
  it('recycles many at once; protected ones stay', async () => {
    const b = fresh();
    const big = await b.clean.big('C:', 50);
    const iso = big.rows.find((x) => x.name.endsWith('.iso'))!;
    const win = await idOf(b, 'C:\\Windows');
    const at = (nodeId: number, path: string) => ({ driveId: 'C:', nodeId, path });
    const r = await b.recycleMany([at(iso.id, iso.path), at(win, 'C:\\Windows'), at(999_999_999, 'C:\\x'), at(iso.id + 1, 'C:\\of another scan')]);
    expect(r.done).toEqual([{ driveId: 'C:', nodeId: iso.id }]);
    expect(r.removedBytes).toBe(iso.alloc);
    expect(r.skipped.map((s) => s.reason)).toEqual(['protected', 'gone', 'gone']);
    expect((await b.clean.big('C:', 50)).rows.some((x) => x.id === iso.id)).toBe(false);
  });
});
