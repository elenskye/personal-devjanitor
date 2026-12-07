import { afterEach, describe, expect, it } from 'vitest';
import { wantsMock } from './index';
import { MOCK_SETTINGS_KEY, mockApi } from './mock';
import { formatSize } from '../lib/size';

afterEach(() => localStorage.clear());

describe('mock api', () => {
  it('settings default to system and round-trip through localStorage', async () => {
    expect(await mockApi.settingsGet()).toEqual({ theme: 'system' });
    expect(await mockApi.settingsSet({ theme: 'light' })).toEqual({ theme: 'light' });
    expect(await mockApi.settingsGet()).toEqual({ theme: 'light' });
    expect(JSON.parse(localStorage.getItem(MOCK_SETTINGS_KEY)!)).toEqual({ theme: 'light' });
    expect(await mockApi.settingsSet({})).toEqual({ theme: 'light' }); // empty patch keeps what is stored
  });
  it('survives corrupt storage', async () => {
    localStorage.setItem(MOCK_SETTINGS_KEY, '{nope');
    expect(await mockApi.settingsGet()).toEqual({ theme: 'system' });
  });
  it('lists the three invented drives as the design draws them', async () => {
    const ds = await mockApi.drivesList();
    expect(ds.map((d) => [d.letter, d.label, d.fs, formatSize(d.usedBytes), formatSize(d.totalBytes), d.fast, d.removable])).toEqual([
      ['C:', 'Windows', 'NTFS', '398 GB', '476 GB', true, false],
      ['D:', 'Data', 'NTFS', '318 GB', '931 GB', true, false],
      ['E:', 'USB', 'exFAT', '23.4 GB', '119 GB', false, true],
    ]);
    expect(formatSize(ds[0].totalBytes - ds[0].usedBytes)).toBe('78.1 GB');
  });
  it('reports mock mode', async () => {
    expect((await mockApi.appInfo()).mode).toBe('mock');
  });
});

describe('wantsMock', () => {
  it('mock with ?mock or outside Tauri', () => {
    expect(wantsMock('?mock', { __TAURI_INTERNALS__: {} })).toBe(true);
    expect(wantsMock('', {})).toBe(true);
    expect(wantsMock('', { __TAURI_INTERNALS__: {} })).toBe(false);
  });
});
