import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import { CONFIRM_MS } from '../../shell/ConfirmButton';
import { SlotContext } from '../../shell/Slots';
import { DiskStore } from '../disk/store';
import { DupesView, FileListView, SystemView } from './Lists';
import { OneClick } from './OneClick';
import { CleanStore } from './store';

const C = 'C:';

function Shell({ children }: { children: React.ReactNode }) {
  const [el, setEl] = useState<HTMLElement | null>(null);
  return (
    <SlotContext.Provider value={{ stripLeft: el }}>
      <div>{children}</div>
      <footer ref={setEl} aria-label="strip" />
    </SlotContext.Provider>
  );
}

async function setup() {
  const disk = new DiskStore(mockApi);
  await disk.start();
  await vi.waitFor(() => expect(disk.get().summaries[C]).toBeTruthy());
  const clean = new CleanStore(mockApi, disk);
  return { disk, clean, drive: disk.get().drives.find((d) => d.id === C)! };
}

const strip = () => screen.getByRole('contentinfo', { name: 'strip' });

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000, speed: 50 }); });
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

describe('ONE-CLICK', () => {
  it("a huge NVIDIA shader cache says how big, why and where to limit it; it is cleaned as ever", async () => {
    resetMockBackend({ state: 'clean-nvidia', nodes: 4000, speed: 50 });
    const { clean, drive } = await setup();
    clean.loadItems(C);
    await vi.waitFor(() => expect(clean.get().one[C]?.items).toBeTruthy());
    expect(clean.get().one[C]!.items!.filter((i) => i.note).map((i) => i.rule)).toEqual(['gpu-nvidia']);
    render(<Shell><OneClick store={clean} drives={[drive]} idleDays={30} /></Shell>);
    const row = screen.getAllByRole('checkbox').find((b) => b.textContent?.includes('NVIDIA'))!;
    expect(row.getAttribute('aria-checked')).toBe('true');
    expect(row.nextElementSibling!.textContent).toMatch(/^占了 23\.4 GB：.*无限制.*NVIDIA 控制面板 → 管理 3D 设置 → 着色器缓存大小/);
  });
  it('in-use rows cannot be checked, admin rows are by default where the rule says so; CLEAN asks once, then runs and shows the result', async () => {
    const { clean, drive } = await setup();
    clean.loadItems(C);
    await vi.waitFor(() => expect(clean.get().one[C]?.items).toBeTruthy());
    const run = vi.spyOn(mockApi.clean, 'run');
    render(<Shell><OneClick store={clean} drives={[drive]} idleDays={30} /></Shell>);

    const busy = screen.getAllByRole('checkbox').find((b) => b.textContent?.includes('weather-cli') && b.textContent.includes('node_modules'))!;
    expect(busy.getAttribute('aria-checked')).toBe('false');
    fireEvent.click(busy);
    expect(busy.getAttribute('aria-checked')).toBe('false');

    const btn = within(strip()).getByRole('button', { name: /CLEAN/ });
    fireEvent.click(btn);
    expect(btn.textContent).toContain('CONFIRM');
    expect(run).not.toHaveBeenCalled();
    fireEvent.click(btn);
    expect(run).toHaveBeenCalledTimes(1);
    const ids = run.mock.calls[0][1];
    const items = clean.get().one[C]!.items!;
    expect(ids.every((id) => { const i = items.find((x) => x.id === id)!; return i.defaultOn && !i.inUse; })).toBe(true);
    expect(ids.map((id) => id.split(':')[0])).toEqual(expect.arrayContaining(['user-temp', 'windows-temp', 'installer-orphans']));
    expect(items.find((i) => i.rule === 'dell-snapshots')).toMatchObject({ admin: true, defaultOn: false });

    await vi.waitFor(() => expect(clean.get().report).toBeTruthy(), { timeout: 5000 });
    expect(await screen.findByRole('region', { name: '清理结果' })).toBeTruthy();
    expect(clean.get().report!.parts[0].report.skipped.some((s) => s.reason === 'inUse' && s.detail === 'python.exe')).toBe(true);
  });

  it('CONFIRM falls back to CLEAN after 3 s without running', async () => {
    const { clean, drive } = await setup();
    clean.loadItems(C);
    await vi.waitFor(() => expect(clean.get().one[C]?.items).toBeTruthy());
    const run = vi.spyOn(mockApi.clean, 'run');
    vi.useFakeTimers();
    render(<Shell><OneClick store={clean} drives={[drive]} idleDays={30} /></Shell>);
    const btn = within(strip()).getByRole('button', { name: /CLEAN/ });
    fireEvent.click(btn);
    expect(btn.textContent).toContain('CONFIRM');
    act(() => { vi.advanceTimersByTime(CONFIRM_MS + 10); });
    expect(btn.textContent).toContain('CLEAN');
    expect(btn.textContent).not.toContain('CONFIRM');
    expect(run).not.toHaveBeenCalled();
  });
});

describe('OTHERS', () => {
  it('D: and E: are one list; one CLEAN cleans both, the result names each', async () => {
    const { disk, clean } = await setup();
    for (const d of ['D:', 'E:']) {
      if (!disk.get().summaries[d]) { disk.scan([d]); await vi.waitFor(() => expect(disk.get().summaries[d]).toBeTruthy(), { timeout: 8000 }); }
      clean.loadItems(d);
      await vi.waitFor(() => expect(clean.get().one[d]?.items?.length).toBeGreaterThan(0));
    }
    const run = vi.spyOn(mockApi.clean, 'run');
    render(<Shell><OneClick store={clean} drives={disk.get().drives.filter((x) => x.id !== C)} idleDays={30} /></Shell>);
    fireEvent.click(screen.getByRole('checkbox', { name: /整类勾选 系统/ }));
    const btn = within(strip()).getByRole('button', { name: /CLEAN/ });
    fireEvent.click(btn);
    fireEvent.click(btn);
    await vi.waitFor(() => expect(clean.get().report?.parts.map((p) => p.driveId)).toEqual(['D:', 'E:']), { timeout: 8000 });
    expect(run.mock.calls.map((c) => c[0])).toEqual(['D:', 'E:']);
    expect(await screen.findByLabelText(/^D: 可用 .*；E: 可用 /)).toBeTruthy();
  }, 20_000);
});

describe('a rescan in the background', () => {
  it('keeps the changed checks; CLEAN waits for it, and it for CLEAN', async () => {
    resetMockBackend({ state: 'done', nodes: 4000, speed: 10 });
    const { clean, disk } = await setup();
    clean.loadItems(C);
    await vi.waitFor(() => expect(clean.get().one[C]?.items).toBeTruthy());
    const of = (rule: string) => clean.get().one[C]!.items!.find((i) => i.rule === rule)!;
    const on = (rule: string) => clean.get().one[C]!.picks.has(of(rule).id);
    clean.toggle(`${C}|${of('user-temp').id}`);
    clean.toggle(`${C}|${of('dell-snapshots').id}`);
    expect([on('user-temp'), on('dell-snapshots'), on('windows-temp')]).toEqual([false, true, true]);

    const run = vi.spyOn(mockApi.clean, 'run'), scan = vi.spyOn(mockApi.scan, 'start');
    await disk.refresh([C]);
    await clean.run([C]);
    expect(run).not.toHaveBeenCalled();
    expect(disk.get().toast?.text).toMatch(/正在重扫/);
    await vi.waitFor(() => expect(disk.get().version[C]).toBe(1), { timeout: 5000 });
    clean.loadItems(C);
    await vi.waitFor(() => expect(clean.get().one[C]?.items).toBeTruthy());
    expect([on('user-temp'), on('dell-snapshots'), on('windows-temp')]).toEqual([false, true, true]);

    const going = clean.run([C]);
    await disk.refresh([C]);
    expect(scan).toHaveBeenCalledTimes(1);
    await going;
    expect(run.mock.calls[0][2]).toBe(clean.get().one[C]!.scannedAt);
    await vi.waitFor(() => expect(scan).toHaveBeenCalledTimes(2));
    // taken out stays out, added was for that once
    expect(Object.values(clean.get().one[C]!.edits)).toEqual([false]);
  }, 15000);
});

describe('SYSTEM → SLIM', () => {
  it('only WinSxS has a button; it asks once, shows progress with STOP, reads the drive again and says how much smaller WinSxS got', async () => {
    resetMockBackend({ state: 'done', nodes: 4000, speed: 10 });
    const { clean, disk } = await setup();
    clean.start();
    clean.loadList('sys', C);
    await vi.waitFor(() => expect(clean.get().sys[C]?.data).toBeTruthy());
    const slim = vi.spyOn(mockApi.clean, 'slim'), scan = vi.spyOn(mockApi.scan, 'start');
    render(<Shell><SystemView store={clean} driveIds={[C]} /></Shell>);
    expect(screen.getAllByRole('button')).toHaveLength(1);
    const btn = screen.getByRole('button', { name: /SLIM/ });
    fireEvent.click(btn);
    expect(slim).not.toHaveBeenCalled();
    fireEvent.click(btn);
    expect(slim).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole('button', { name: /STOP/ })).toBeTruthy();
    expect(await screen.findByText('瘦好了，正在重新扫描…', undefined, { timeout: 5000 })).toBeTruthy();
    expect(scan).toHaveBeenCalledWith(C);
    await vi.waitFor(() => expect(disk.get().version[C]).toBeGreaterThan(0), { timeout: 5000 });
    act(() => { clean.loadList('sys', C); }); // the page reloads its lists on a new scan
    expect(await screen.findByText(/^[\d.]+ GB → [\d.]+ GB · /)).toBeTruthy();
  });
  it('WinSxS no smaller after the rescan: says so, stopped or not', async () => {
    const { clean, disk } = await setup();
    clean.loadList('sys', C);
    await vi.waitFor(() => expect(clean.get().sys[C]?.data).toBeTruthy());
    render(<Shell><SystemView store={clean} driveIds={[C]} /></Shell>);
    for (const [stopped, said] of [[true, '停了，还没腾出空间'], [false, '没有能清的旧版本了']] as const) {
      vi.spyOn(mockApi.clean, 'slim').mockResolvedValue({ stopped, tookMs: 1000 });
      const seen = disk.get().version[C] ?? 0;
      await act(async () => { await clean.slim(C); });
      await vi.waitFor(() => expect(disk.get().version[C] ?? 0).toBeGreaterThan(seen), { timeout: 5000 });
      act(() => { clean.loadList('sys', C); });
      expect(await screen.findByText(said)).toBeTruthy();
    }
  });
  it('no rescan without a question from Windows: says to RESCAN', async () => {
    const { clean } = await setup();
    clean.loadList('sys', C);
    await vi.waitFor(() => expect(clean.get().sys[C]?.data).toBeTruthy());
    vi.spyOn(mockApi.clean, 'slim').mockResolvedValue({ stopped: true, tookMs: 1000 });
    vi.spyOn(mockApi.scan, 'quiet').mockResolvedValue(false);
    render(<Shell><SystemView store={clean} driveIds={[C]} /></Shell>);
    await act(async () => { await clean.slim(C); });
    expect(screen.getByText('停了，点 RESCAN 看腾出多少')).toBeTruthy();
  });
  it('a failure says why and SLIM is there again', async () => {
    const { clean } = await setup();
    clean.loadList('sys', C);
    await vi.waitFor(() => expect(clean.get().sys[C]?.data).toBeTruthy());
    vi.spyOn(mockApi.clean, 'slim').mockRejectedValue({ code: 'failed', message: 'Windows 还有更新没装完，重启以后再来' });
    render(<Shell><SystemView store={clean} driveIds={[C]} /></Shell>);
    await act(async () => { await clean.slim(C); });
    expect(screen.getByText(/重启以后再来/)).toBeTruthy();
    expect(screen.getByRole('button', { name: /SLIM/ })).toBeTruthy();
  });
});

describe('BIG → RECYCLE', () => {
  it('moves the checked rows in one call after CONFIRM, then they leave the list', async () => {
    const { clean, disk } = await setup();
    clean.loadList('big', C);
    await vi.waitFor(() => expect(clean.get().big[C]?.data).toBeTruthy());
    const recycle = vi.spyOn(mockApi.item, 'recycleMany');
    render(<Shell><FileListView store={clean} driveIds={[C]} kind="big" bigMinBytes={500 * 1024 ** 2} bigOldDays={90} /></Shell>);

    const rows = within(screen.getByRole('group', { name: '大文件' })).getAllByRole('checkbox');
    const free = rows.filter((r) => r.getAttribute('aria-disabled') !== 'true');
    fireEvent.click(free[0]);
    fireEvent.click(free[1]);
    const locked = rows.find((r) => r.getAttribute('aria-disabled') === 'true');
    if (locked) { fireEvent.click(locked); expect(locked.getAttribute('aria-checked')).toBe('false'); }
    expect(within(strip()).getByText(/2 个文件/)).toBeTruthy();

    const btn = within(strip()).getByRole('button', { name: /RECYCLE/ });
    fireEvent.click(btn);
    expect(recycle).not.toHaveBeenCalled();
    fireEvent.click(btn);
    expect(recycle).toHaveBeenCalledTimes(1);
    expect(recycle.mock.calls[0][0]).toHaveLength(2);
    const v0 = disk.get().version[C] ?? 0;
    await vi.waitFor(() => expect(disk.get().version[C] ?? 0).toBeGreaterThan(v0));
    await vi.waitFor(() => expect(disk.get().toast?.text).toMatch(/回收站/));
  });
});

describe('DUPES', () => {
  it('copies that go by different names say their own; those of one name only their folder', async () => {
    resetMockBackend({ state: 'clean-dupes', nodes: 4000, speed: 50 });
    const r = structuredClone((await mockApi.list.dupesResult())!), one = r.groups[0]!, two = r.groups[1]!;
    two.copies[1] = { ...two.copies[1]!, path: 'C:\\Users\\me\\Other\\renamed (1).bin' };
    vi.spyOn(mockApi.list, 'dupesResult').mockResolvedValue(r);
    const { clean } = await setup();
    clean.start();
    await vi.waitFor(() => expect(clean.get().dupes.result).toBeTruthy());
    render(<Shell><DupesView store={clean} driveIds={[C]} others={[]} go={() => {}} /></Shell>);
    const row = (path: string) => screen.getAllByTitle(path)[0]!.querySelector('.dj-cl-dir')!.textContent!;
    expect(row(two.copies[1]!.path)).toBe('~\\Other\\renamed (1).bin');
    expect(row(two.copies[0]!.path).endsWith(two.name)).toBe(true);
    expect(row(one.copies[0]!.path).endsWith('\\')).toBe(true);
  });
});
