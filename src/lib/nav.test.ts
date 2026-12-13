import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { pageForKey, pageFromHash, useHashPage } from './nav';

const key = (k: string, mods: Partial<KeyboardEvent> = {}) => ({ key: k, ctrlKey: true, altKey: false, metaKey: false, shiftKey: false, ...mods });

afterEach(() => { window.location.hash = ''; });

describe('pageFromHash', () => {
  it('reads #/page, defaults to disk', () => {
    expect(pageFromHash('#/set')).toBe('set');
    expect(pageFromHash('#/AGENT')).toBe('agent');
    expect(pageFromHash('#clean')).toBe('clean');
    expect(pageFromHash('')).toBe('disk');
    expect(pageFromHash('#/nope')).toBe('disk');
  });
});

describe('pageForKey', () => {
  it('maps Ctrl+1…6 only', () => {
    expect(pageForKey(key('1'))).toBe('disk');
    expect(pageForKey(key('3'))).toBe('apps');
    expect(pageForKey(key('6'))).toBe('set');
    expect(pageForKey(key('7'))).toBeNull();
    expect(pageForKey(key('2', { ctrlKey: false }))).toBeNull();
    expect(pageForKey(key('2', { shiftKey: true }))).toBeNull();
    expect(pageForKey(key('2', { altKey: true }))).toBeNull();
  });
});

describe('useHashPage', () => {
  it('starts from the hash, follows hashchange, writes the hash, answers Ctrl+N', () => {
    window.location.hash = '#/env';
    const { result } = renderHook(() => useHashPage());
    expect(result.current[0]).toBe('env');

    act(() => result.current[1]('set'));
    expect(result.current[0]).toBe('set');
    expect(window.location.hash).toBe('#/set');

    act(() => { window.location.hash = '#/clean'; window.dispatchEvent(new HashChangeEvent('hashchange')); });
    expect(result.current[0]).toBe('clean');

    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: '5', ctrlKey: true })); });
    expect(result.current[0]).toBe('agent');
    expect(window.location.hash).toBe('#/agent');
  });
});
