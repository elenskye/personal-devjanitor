import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { resetMockBackend } from '../../api/mock/backend';
import type { AppRow } from '../../api/types';
import { rowsOf } from './store';

beforeEach(() => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  resetMockBackend({ state: 'done', nodes: 4000, speed: 200 });
  window.location.hash = '#/apps';
});
afterEach(() => { vi.unstubAllGlobals(); localStorage.clear(); window.location.hash = ''; });

const row = (name: RegExp) => screen.findByRole('checkbox', { name });
const twice = (name: RegExp) => { fireEvent.click(screen.getByRole('button', { name })); fireEvent.click(screen.getByRole('button', { name: 'CONFIRM' })); };

describe('rowsOf', () => {
  const a = (name: string, bytes: number | null, opened: number | null, kind: AppRow['kind'] = 'desktop'): AppRow =>
    ({ id: name, name, publisher: 'Pub', version: null, kind, bytes, claimed: false, opened, path: null, ref: null, broken: false, msiError: null });
  const all = [a('b', 5, 300), a('a', null, null), a('c', 9, 100), a('rt', 99, null, 'component'), a('g', 7, null, 'game')];
  const names = (o: Partial<Parameters<typeof rowsOf>[1]>) => rowsOf(all, { query: '', filter: 'all', sort: 'size', parts: false, ...o }).map((x) => x.name);
  it('sorts; unknown sizes and dates go last; components are apart', () => {
    expect(names({})).toEqual(['c', 'g', 'b', 'a']);
    expect(names({ sort: 'name' })).toEqual(['a', 'b', 'c', 'g']);
    expect(names({ sort: 'opened' })).toEqual(['c', 'b', 'a', 'g']);
    expect(names({ filter: 'game' })).toEqual(['g']);
    expect(names({ parts: true })).toEqual(['rt']);
    expect(names({ query: 'PUB' })).toHaveLength(4);
    expect(names({ query: 'zzz' })).toEqual([]);
  });
});

describe('APPS', () => {
  it('lists, folds the components, finds by name', async () => {
    render(<App />);
    await row(/^Docker Desktop/);
    expect(screen.queryByRole('checkbox', { name: /Redistributable/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /COMPONENTS/ }));
    expect(screen.getByRole('checkbox', { name: /Redistributable/ })).toBeTruthy();
    fireEvent.change(screen.getByRole('textbox', { name: '找 App' }), { target: { value: 'postgres' } });
    expect(screen.getAllByRole('checkbox')).toHaveLength(1);
  });

  it('uninstalls the checked ones in turn, then offers what they left', async () => {
    render(<App />);
    fireEvent.click(await row(/^Ollama/));
    fireEvent.click(await row(/^PyCharm/));
    twice(/^UNINSTALL/);
    const queue = await screen.findByRole('region', { name: '卸载' });
    const left = await screen.findByRole('region', { name: '剩下的文件夹' }, { timeout: 5000 });
    expect(queue.textContent).toContain('DONE');
    expect(queue.textContent).toContain('KEPT');
    await waitFor(() => expect(screen.queryByRole('checkbox', { name: /^Ollama version/ })).toBeNull());
    expect((await row(/^PyCharm/)).getAttribute('aria-checked')).toBe('true'); // still there, still checked
    const folder = within(left).getByRole('checkbox', { name: /\.ollama/ });
    expect(folder.getAttribute('aria-checked')).toBe('true');
    twice(/^RECYCLE/);
    await waitFor(() => expect(screen.queryByRole('region', { name: '剩下的文件夹' })).toBeNull());
  });

  it('leaves what may hold saves and what only looks alike unchecked', async () => {
    render(<App />);
    fireEvent.click(await row(/^DBeaver/));
    twice(/^UNINSTALL/);
    const left = await screen.findByRole('region', { name: '剩下的文件夹' }, { timeout: 5000 });
    expect(within(left).getByRole('checkbox', { name: /DBeaverData/ }).getAttribute('aria-checked')).toBe('false');
    expect(within(left).getByRole('button', { name: 'RECYCLE' }).getAttribute('aria-disabled')).toBe('true');
  });

  it('an app Windows Installer fails on says so, and can then be cleared', async () => {
    render(<App />);
    fireEvent.click(await row(/^纸飞机大战/));
    twice(/^UNINSTALL/);
    const queue = await screen.findByRole('region', { name: '卸载' });
    await waitFor(() => expect(queue.textContent).toContain('没卸掉：Windows Installer 报错 1603，它的文件夹已经不在了'), { timeout: 5000 });
    expect(queue.textContent).not.toContain('KEPT');
    await waitFor(() => expect(screen.queryByRole('checkbox', { name: /^纸飞机大战/ })).toBeNull());
    expect(screen.getByText('Windows Installer 卸不掉（1603），只能去掉这条记录')).toBeTruthy();
    const clear = screen.getByText(/卸不掉（1603）/).parentElement!;
    fireEvent.click(within(clear).getByRole('button', { name: 'CLEAR' }));
    fireEvent.click(within(clear).getByRole('button', { name: 'CONFIRM' }));
    await waitFor(() => expect(queue.textContent).toContain('CLEARED'));
    expect(screen.queryByText(/卸不掉（1603）/)).toBeNull();
  });

  it('a broken entry can only be cleared', async () => {
    render(<App />);
    await row(/^Docker Desktop/);
    expect(screen.queryByRole('checkbox', { name: /^Slack/ })).toBeNull();
    twice(/^CLEAR/);
    const queue = await screen.findByRole('region', { name: '卸载' });
    expect(queue.textContent).toContain('CLEARED');
    expect(queue.textContent).toContain('.reg');
    expect(await screen.findByRole('checkbox', { name: /Roaming\\Slack/ })).toBeTruthy();
  });
});
