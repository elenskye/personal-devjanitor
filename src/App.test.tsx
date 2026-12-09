import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from './App';
import { MOCK_SETTINGS_KEY } from './api/mock';
import { resetMockBackend } from './api/mock/backend';

beforeEach(() => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  // nothing scanned yet, a small fake drive, scans 50× faster than the screenshots' pace
  resetMockBackend({ state: 'first', nodes: 4000, speed: 50 });
});
afterEach(() => { vi.unstubAllGlobals(); localStorage.clear(); window.location.hash = ''; });

describe('App (mock)', () => {
  it('DISK first open: pick drives, SCAN scans them, then the map and the drive chips show', async () => {
    render(<App />);
    const c = await screen.findByRole('checkbox', { name: /^C: Windows/ });
    const d = screen.getByRole('checkbox', { name: /^D: Data/ });
    expect(c.getAttribute('aria-checked')).toBe('true');
    expect(d.getAttribute('aria-checked')).toBe('false');
    // nothing scanned yet: the top bar has no drive chips (R1-Disk-First)
    expect(document.querySelectorAll('header .dj-drive')).toHaveLength(0);
    fireEvent.click(d);
    fireEvent.click(c);
    expect(d.getAttribute('aria-checked')).toBe('true');
    expect(c.getAttribute('aria-checked')).toBe('false');
    expect((screen.getByRole('button', { name: '发送' }) as HTMLButtonElement).disabled).toBe(true);
    const scan = screen.getByRole('button', { name: 'SCAN' }) as HTMLButtonElement;
    expect(scan.disabled).toBe(false);
    fireEvent.click(d);
    expect(scan.disabled).toBe(true); // nothing picked
    fireEvent.click(d);
    fireEvent.click(scan);
    expect(await screen.findByRole('region', { name: '扫描' })).toBeTruthy();
    await screen.findByRole('button', { name: 'RESCAN' }, { timeout: 5000 });
    expect(document.querySelectorAll('header .dj-drive')).toHaveLength(3); // every drive, scanned or not
    expect(screen.queryByRole('region', { name: '扫描' })).toBeNull();
  });

  it('AGENT opens on its own page: an empty conversation, the map and the cards list', async () => {
    render(<App />);
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: '4', ctrlKey: true })); });
    expect(await screen.findByRole('region', { name: 'Agent' })).toBeTruthy();
    expect(screen.getByRole('region', { name: '这个对话的卡片' })).toBeTruthy();
    expect(screen.getByRole('tabpanel').textContent).not.toContain('Phase');
  });

  it('ENV opens on its own page (modules from the mock report)', async () => {
    render(<App />);
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: '3', ctrlKey: true })); });
    expect(await screen.findByRole('region', { name: 'LANG' })).toBeTruthy();
    expect(screen.getByRole('tabpanel').textContent).not.toContain('Phase');
  });

  it('CLEAN before any scan points back to DISK', async () => {
    render(<App />);
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: '2', ctrlKey: true })); });
    const page = screen.getByRole('tabpanel');
    expect(page.textContent).not.toContain('Phase');
    expect(await within(page).findByRole('button', { name: /DISK/ })).toBeTruthy();
  });

  it('SET → 浅色 redraws the root and persists through the api', async () => {
    const { container } = render(<App />);
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: '5', ctrlKey: true })); });
    expect(container.querySelector('.dj')!.getAttribute('data-theme')).toBe('dark');
    fireEvent.click(await screen.findByRole('radio', { name: '浅色' }));
    expect(container.querySelector('.dj')!.getAttribute('data-theme')).toBe('light');
    await vi.waitFor(() => expect(JSON.parse(localStorage.getItem(MOCK_SETTINGS_KEY) ?? '{}')).toMatchObject({ theme: 'light' }));
    expect(localStorage.getItem('dj.theme')).toBe('light');
    expect(await screen.findByText('MOCK')).toBeTruthy();
  });
});
