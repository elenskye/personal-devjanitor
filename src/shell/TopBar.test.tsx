import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MOCK_DRIVES } from '../api/mock';
import { MARK } from './icons';
import { TopBar } from './TopBar';

const setup = (page: 'disk' | 'set' | 'clean' = 'disk') => {
  const go = vi.fn(), pickDrive = vi.fn();
  render(<TopBar page={page} go={go} drives={[...MOCK_DRIVES]} drive="C:" pickDrive={pickDrive} rightRef={() => {}} />);
  return { go, pickDrive };
};

describe('TopBar update mark', () => {
  const ready = { state: 'ready', version: '1.0.1', notes: '', date: null, checkedAt: 1 } as const;
  const mark = (update: Parameters<typeof TopBar>[0]['update']) => {
    const go = vi.fn();
    const { container, unmount } = render(<TopBar page="disk" go={go} drives={[]} drive={null} pickDrive={() => {}} rightRef={() => {}} update={update} />);
    const el = container.querySelector('[data-update="mark"]');
    return { go, el, unmount };
  };
  it('shows only for ready and not dismissed, and opens SET', () => {
    const a = mark({ status: ready, dismissed: false });
    expect(a.el?.textContent).toContain('UPDATE');
    expect(a.el?.textContent).toContain('1.0.1');
    expect(a.el?.hasAttribute('data-tauri-drag-region')).toBe(false);
    fireEvent.click(a.el!);
    expect(a.go).toHaveBeenCalledWith('set');
    a.unmount();
    for (const u of [{ status: ready, dismissed: true }, { status: { state: 'latest', checkedAt: 1 } as const, dismissed: false }, { status: { state: 'downloading', version: '1.0.1', got: 1, total: 2, checkedAt: 1 } as const, dismissed: false }, null]) {
      const b = mark(u);
      expect(b.el).toBeNull();
      b.unmount();
    }
  });
});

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

  it('CLEAN has two chips: C: and OTHERS (all the rest, summed)', () => {
    const { pickDrive } = setup('clean');
    expect(screen.getByRole('button', { name: /^C:/ }).className).toContain('is-on');
    expect(screen.queryByRole('button', { name: /^D:/ })).toBeNull();
    const o = screen.getByRole('button', { name: /^其他盘 D: E:/ });
    expect(o.textContent).toContain('OTHERS');
    fireEvent.click(o);
    expect(pickDrive).toHaveBeenCalledWith('D:');
  });

  it('marks the active tab in a proper tablist and moves with arrow keys', () => {
    const { go } = setup('set');
    const tabs = screen.getAllByRole('tab');
    expect(tabs.map((t) => t.textContent)).toEqual(['DISK', 'CLEAN', 'APPS', 'ENV', 'AGENT', 'SET']);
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
