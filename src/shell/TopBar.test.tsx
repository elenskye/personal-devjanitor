import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MOCK_DRIVES } from '../api/mock';
import { MARK } from './icons';
import { TopBar } from './TopBar';

const setup = (page: 'disk' | 'set' = 'disk') => {
  const go = vi.fn(), pickDrive = vi.fn();
  render(<TopBar page={page} go={go} drives={[...MOCK_DRIVES]} drive="C:" pickDrive={pickDrive} rightRef={() => {}} />);
  return { go, pickDrive };
};

describe('TopBar', () => {
  it('renders a chip per drive; the selected one shows its free space', () => {
    const { pickDrive } = setup();
    const c = screen.getByRole('button', { name: /^C: 已用 398 GB，剩 78\.1 GB$/ });
    expect(c.className).toContain('is-on');
    expect(c.textContent).toContain('78.1 GB');
    const d = screen.getByRole('button', { name: /^D:/ });
    expect(d.className).not.toContain('is-on');
    expect(d.textContent).not.toContain('GB');
    expect(screen.getByRole('button', { name: /^E:/ })).toBeTruthy();
    fireEvent.click(d);
    expect(pickDrive).toHaveBeenCalledWith('D:');
  });

  it('marks the active tab in a proper tablist and moves with arrow keys', () => {
    const { go } = setup('set');
    const tabs = screen.getAllByRole('tab');
    expect(tabs.map((t) => t.textContent)).toEqual(['DISK', 'CLEAN', 'ENV', 'AGENT', 'SET']);
    const on = screen.getByRole('tab', { selected: true });
    expect(on.textContent).toBe('SET');
    expect(on.tabIndex).toBe(0);
    expect(tabs.filter((t) => t.tabIndex === 0)).toHaveLength(1);
    fireEvent.keyDown(on, { key: 'ArrowRight' });
    expect(go).toHaveBeenLastCalledWith('disk');
    fireEvent.keyDown(on, { key: 'ArrowLeft' });
    expect(go).toHaveBeenLastCalledWith('agent');
    fireEvent.click(tabs[1]);
    expect(go).toHaveBeenLastCalledWith('clean');
  });

  it('has the window buttons and a drag region on the bar', () => {
    setup();
    for (const n of ['最小化', '最大化', '关闭']) expect(screen.getByRole('button', { name: n })).toBeTruthy();
    expect(document.querySelector('header.dj-top')!.hasAttribute('data-tauri-drag-region')).toBe(true);
    // nothing clickable carries the attribute (it would turn a click into a drag)
    expect(document.querySelectorAll('button[data-tauri-drag-region]')).toHaveLength(0);
  });

  it('draws the mark from the design grid', async () => {
    // Read straight from the canvas source (untyped .mjs) so the port can't drift.
    const { MARK: DESIGN_MARK } = (await import('../../design/src/lib/icon.mjs' as string)) as { MARK: string[] };
    expect(MARK).toEqual(DESIGN_MARK);
  });
});
