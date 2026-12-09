import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../mock';
import type { UpdateInfo } from '../types';
import { createMockUpdate } from './update';

afterEach(() => vi.useRealTimers());

describe('mock updater', () => {
  it('is part of the mock Api', () => {
    expect(typeof mockApi.update.status).toBe('function');
  });

  it('default flow: idle → checking → latest; CHECK repeats it', async () => {
    vi.useFakeTimers();
    const u = createMockUpdate(null);
    const seen: string[] = [];
    await u.onStatus((i) => seen.push(i.status.state));
    expect((await u.status()).status.state).toBe('idle');
    await vi.advanceTimersByTimeAsync(5000);
    expect(seen).toEqual(['checking', 'latest']);
    await u.check();
    await vi.advanceTimersByTimeAsync(5000);
    expect(seen).toEqual(['checking', 'latest', 'checking', 'latest']);
  });

  it('ready: later → dismissed; install → installing; unsubscribe stops events', async () => {
    const u = createMockUpdate('ready');
    const got: UpdateInfo[] = [];
    const off = await u.onStatus((i) => got.push(i));
    expect((await u.status()).status).toMatchObject({ state: 'ready', version: '1.0.1' });
    expect((await u.later()).dismissed).toBe(true);
    await u.install();
    expect(got.at(-1)?.status).toEqual({ state: 'installing', version: '1.0.1' });
    off();
    await u.later();
    expect(got).toHaveLength(2);
  });

  it('still states for screenshots', async () => {
    for (const [p, st] of [['latest', 'latest'], ['checking', 'checking'], ['downloading', 'downloading'], ['installing', 'installing'], ['error', 'error'], ['noKey', 'off'], ['sandbox', 'off']]) {
      expect((await createMockUpdate(p).status()).status.state).toBe(st);
    }
  });
});
