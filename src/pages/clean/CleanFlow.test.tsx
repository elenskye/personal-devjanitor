import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import { CONFIRM_MS } from '../../shell/ConfirmButton';
import { SlotContext } from '../../shell/Slots';
import { DiskStore } from '../disk/store';
import { FileListView } from './Lists';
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
  it('in-use rows cannot be checked, admin rows are never by default; CLEAN asks once, then runs and shows the result', async () => {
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
    expect(ids.every((id) => { const i = items.find((x) => x.id === id)!; return !i.admin && !i.inUse; })).toBe(true);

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
