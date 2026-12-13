import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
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

it('drivesIn: Windows and the drives a command names', async () => {
  const ds = (await store()).get().drives;
  expect(drivesIn('docker system prune -a -f', ds)).toEqual(['C:']);
  expect(drivesIn('Remove-Item "d:\\x" -Recurse', ds)).toEqual(['C:', 'D:']);
  expect(drivesIn('curl https://e.com; $env:TEMP; type E:/a', ds)).toEqual(['C:', 'E:']);
});
