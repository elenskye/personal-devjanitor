import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cachePref, cachedPref, resolveTheme, useTheme } from './theme';

function fakeMedia(light: boolean) {
  const listeners = new Set<() => void>();
  const mq = {
    get matches() { return light; },
    addEventListener: (_: string, f: () => void) => listeners.add(f),
    removeEventListener: (_: string, f: () => void) => listeners.delete(f),
  };
  vi.stubGlobal('matchMedia', vi.fn(() => mq));
  return { flip(v: boolean) { light = v; listeners.forEach((f) => f()); }, listeners };
}

afterEach(() => { vi.unstubAllGlobals(); localStorage.clear(); });

describe('resolveTheme', () => {
  it('explicit prefs win, system follows the OS', () => {
    expect(resolveTheme('dark', true)).toBe('dark');
    expect(resolveTheme('light', false)).toBe('light');
    expect(resolveTheme('system', true)).toBe('light');
    expect(resolveTheme('system', false)).toBe('dark');
  });
});

describe('useTheme', () => {
  it('follows prefers-color-scheme live under system, and mirrors it on <html>', () => {
    const media = fakeMedia(false);
    const { result } = renderHook(() => useTheme('system'));
    expect(result.current).toBe('dark');
    act(() => media.flip(true));
    expect(result.current).toBe('light');
    expect(document.documentElement.getAttribute('data-theme')).toBe('light');
  });
  it('ignores the OS (and stops listening) under an explicit pref', () => {
    const media = fakeMedia(true);
    const { result, rerender } = renderHook(({ p }) => useTheme(p), { initialProps: { p: 'system' as 'system' | 'dark' } });
    expect(result.current).toBe('light');
    rerender({ p: 'dark' });
    expect(result.current).toBe('dark');
    expect(media.listeners.size).toBe(0);
    act(() => media.flip(false));
    expect(result.current).toBe('dark');
  });
});

describe('theme cache (read by index.html before first paint)', () => {
  it('round-trips and rejects junk', () => {
    expect(cachedPref()).toBe('system');
    cachePref('light');
    expect(cachedPref()).toBe('light');
    localStorage.setItem('dj.theme', 'pink');
    expect(cachedPref()).toBe('system');
  });
});
