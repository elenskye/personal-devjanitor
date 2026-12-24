import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import type { NodeInfo } from '../../api/types';
import { formatSize } from '../../lib/size';
import { CONFIRM_MS } from '../../shell/ConfirmButton';
import { RecycleButton, Selection } from './Selection';
import { DiskStore, useDisk } from './store';

const C = 'C:';

/** The node at `names` below the root of C:. */
async function find(names: string[]): Promise<NodeInfo> {
  let id = 0;
  for (const n of names) {
    const page = await mockApi.scan.children(C, id, 'alloc', true, 0, 500);
    id = page.rows.find((r) => r.name === n)!.id;
  }
  return mockApi.scan.node(C, id);
}

function Strip({ store, info }: { store: DiskStore; info: NodeInfo }) {
  const summary = useDisk(store, (s) => s.summaries[C]);
  const toast = useDisk(store, (s) => s.toast);
  return (
    <div>
      {summary && <Selection store={store} driveId={C} sel={{ kind: 'node', id: info.row.id }} info={info} summary={summary} root={0} />}
      {toast && <p role="status" data-tone={toast.tone}>{toast.text}</p>}
    </div>
  );
}

async function setup(path: string[]) {
  const store = new DiskStore(mockApi);
  await store.start();
  await vi.waitFor(() => expect(store.get().summaries[C]).toBeTruthy());
  const info = await find(path);
  render(<Strip store={store} info={info} />);
  return { store, info };
}

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000 }); });
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

describe('RecycleButton', () => {
  it('first click asks; CONFIRM goes back to RECYCLE after 3 s without doing anything', () => {
    vi.useFakeTimers();
    const onRecycle = vi.fn(() => Promise.resolve());
    render(<RecycleButton onRecycle={onRecycle} />);
    fireEvent.click(screen.getByRole('button', { name: 'RECYCLE' }));
    expect(screen.getByRole('button', { name: 'CONFIRM' })).toBeTruthy();
    act(() => { vi.advanceTimersByTime(CONFIRM_MS - 1); });
    expect(screen.getByRole('button', { name: 'CONFIRM' })).toBeTruthy();
    act(() => { vi.advanceTimersByTime(1); });
    expect(screen.getByRole('button', { name: 'RECYCLE' })).toBeTruthy();
    expect(onRecycle).not.toHaveBeenCalled();
  });

  it('second click runs it once and shows progress until it settles', async () => {
    let done!: () => void;
    const onRecycle = vi.fn(() => new Promise<void>((r) => { done = r; }));
    render(<RecycleButton onRecycle={onRecycle} />);
    fireEvent.click(screen.getByRole('button', { name: 'RECYCLE' }));
    fireEvent.click(screen.getByRole('button', { name: 'CONFIRM' }));
    const busy = screen.getByRole('button', { name: 'MOVING…' });
    expect(busy.getAttribute('aria-busy')).toBe('true');
    fireEvent.click(busy); // ignored while busy
    expect(onRecycle).toHaveBeenCalledTimes(1);
    await act(async () => { done(); });
    expect(screen.getByRole('button', { name: 'RECYCLE' })).toBeTruthy();
  });
});

describe('Selection strip → item.recycle', () => {
  it('recycles the item, toasts the size, refreshes the drive and selects the parent', async () => {
    const { store, info } = await setup(['Users', 'me', 'Projects', 'old-experiments']);
    const spy = vi.spyOn(mockApi.item, 'recycle');
    const { allocBytes, gapBytes } = store.get().summaries[C]!;
    const v0 = store.get().version[C] ?? 0;
    fireEvent.click(screen.getByRole('button', { name: 'RECYCLE' }));
    expect(spy).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'CONFIRM' }));
    expect(spy).toHaveBeenCalledWith(C, info.row.id, info.path);
    expect((await screen.findByRole('status')).textContent).toBe(`已移到回收站 · ${formatSize(info.row.alloc)}`);
    expect(store.get().summaries[C]).toMatchObject({ allocBytes, gapBytes }); // in the Recycle Bin: still on the drive
    expect(store.get().version[C]).toBe(v0 + 1);
    expect(store.view(C).sel).toEqual({ kind: 'node', id: info.chain[info.chain.length - 2] });
    await expect(mockApi.scan.node(C, info.row.id)).rejects.toMatchObject({ code: 'gone' });
  });

  it('a refusal says why and leaves the drive as it was', async () => {
    const { store, info } = await setup(['Users', 'me', 'Projects', 'old-experiments']);
    vi.spyOn(mockApi.item, 'recycle').mockRejectedValueOnce({ code: 'cancelled', message: 'no' });
    const before = store.get().summaries[C];
    fireEvent.click(screen.getByRole('button', { name: 'RECYCLE' }));
    fireEvent.click(screen.getByRole('button', { name: 'CONFIRM' }));
    const toast = await screen.findByRole('status');
    expect(toast.textContent).toBe('你取消了');
    expect(toast.getAttribute('data-tone')).toBe('bad');
    expect(await screen.findByRole('button', { name: 'RECYCLE' })).toBeTruthy();
    expect(store.get().summaries[C]).toBe(before);
    expect((await mockApi.scan.node(C, info.row.id)).row.id).toBe(info.row.id);
  });

  it('protected places show LOCK and no RECYCLE', async () => {
    await setup(['Windows']);
    expect(screen.getByText('LOCK')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'RECYCLE' })).toBeNull();
    expect(screen.getByRole('button', { name: 'SHOW' })).toBeTruthy();
  });
});
