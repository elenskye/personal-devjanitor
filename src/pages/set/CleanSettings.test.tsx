import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockApi, MOCK_DEFAULTS } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import type { Settings } from '../../api/types';
import { CleanSettings, NumberField, SAVE_MS } from './CleanSettings';
import { Privacy } from './Privacy';

afterEach(() => { vi.useRealTimers(); localStorage.clear(); });

describe('NumberField', () => {
  it('saves a valid number once, after the pause', () => {
    vi.useFakeTimers();
    const onSave = vi.fn(() => Promise.resolve());
    render(<NumberField label="天数" value={30} min={1} max={3650} onSave={onSave} />);
    const input = screen.getByRole('textbox', { name: '天数' });
    fireEvent.change(input, { target: { value: '4' } });
    fireEvent.change(input, { target: { value: '45' } });
    act(() => { vi.advanceTimersByTime(SAVE_MS - 50); });
    expect(onSave).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(100); });
    expect(onSave).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenCalledWith(45);
  });

  it('marks bad input and never sends it', () => {
    vi.useFakeTimers();
    const onSave = vi.fn(() => Promise.resolve());
    render(<NumberField label="天数" value={30} min={1} max={3650} onSave={onSave} />);
    const input = screen.getByRole('textbox', { name: '天数' });
    for (const bad of ['', 'abc', '0', '1.5', '99999']) {
      fireEvent.change(input, { target: { value: bad } });
      expect(input.getAttribute('aria-invalid')).toBe('true');
      expect(screen.getByRole('alert')).toBeTruthy();
      expect(input.closest('label')!.className).toContain('dj-set-bad');
    }
    act(() => { vi.advanceTimersByTime(SAVE_MS * 3); });
    expect(onSave).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: '60' } });
    expect(input.getAttribute('aria-invalid')).toBe('false');
    act(() => { vi.advanceTimersByTime(SAVE_MS); });
    expect(onSave).toHaveBeenCalledWith(60);
  });
});

describe('CleanSettings', () => {
  it('group switches skip their rules; a rule that needs admin switches like the others', async () => {
    resetMockBackend({ state: 'done', nodes: 4000 });
    let s: Settings = { ...MOCK_DEFAULTS };
    const save = vi.fn(async (p: Partial<Settings>) => { s = { ...s, ...p }; return s; });
    const { rerender } = render(<CleanSettings api={mockApi} settings={s} save={save} />);
    const dl = await screen.findByRole('switch', { name: '下载缓存' });
    expect(dl.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(dl);
    expect(save).toHaveBeenCalledTimes(1);
    const skipped = save.mock.calls[0][0].skipRules!;
    expect(skipped).toContain('npm');
    rerender(<CleanSettings api={mockApi} settings={s} save={save} />);
    expect(screen.getByRole('switch', { name: '下载缓存' }).getAttribute('aria-checked')).toBe('false');

    fireEvent.click(screen.getByRole('button', { name: '系统：逐项开关' }));
    const wu = screen.getByRole('switch', { name: 'Windows 更新缓存' });
    expect(wu.getAttribute('aria-checked')).toBe('true');
    fireEvent.click(wu);
    await vi.waitFor(() => expect(s.skipRules).toContain('windows-update'));
  });
});

describe('Privacy', () => {
  const setup = (inline: boolean, pick: string | null = null) => {
    let s: Settings = { ...MOCK_DEFAULTS, privacy: ['D:\\报税'] };
    const save = vi.fn(async (p: Partial<Settings>) => { s = { ...s, ...p }; return s; });
    const api = { ...mockApi, item: { ...mockApi.item, pickFolder: vi.fn(async () => pick) } };
    render(<Privacy api={api} settings={s} save={save} inline={inline} />);
    return { save, api };
  };

  it('removes a folder', async () => {
    const { save } = setup(true);
    fireEvent.click(screen.getByRole('button', { name: '移除 D:\\报税' }));
    await vi.waitFor(() => expect(save).toHaveBeenCalledWith({ privacy: [] }));
  });

  it('mock: ADD opens a field; a bad path is marked and not saved, a good one is normalized and saved', async () => {
    const { save, api } = setup(true);
    fireEvent.click(screen.getByRole('button', { name: /ADD/ }));
    const input = screen.getByRole('textbox', { name: '隐私文件夹的完整路径' });
    fireEvent.change(input, { target: { value: 'diary' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(screen.getByRole('alert')).toBeTruthy();
    expect(input.getAttribute('aria-invalid')).toBe('true');
    fireEvent.change(input, { target: { value: 'e:/diary/' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    await vi.waitFor(() => expect(save).toHaveBeenCalledWith({ privacy: ['D:\\报税', 'E:\\diary'] }));
    expect(save).toHaveBeenCalledTimes(1);
    expect(api.item.pickFolder).not.toHaveBeenCalled();
  });

  it('app: ADD uses the Windows folder picker', async () => {
    const { save, api } = setup(false, 'C:\\Users\\me\\Diary');
    fireEvent.click(screen.getByRole('button', { name: /ADD/ }));
    await vi.waitFor(() => expect(save).toHaveBeenCalledWith({ privacy: ['D:\\报税', 'C:\\Users\\me\\Diary'] }));
    expect(api.item.pickFolder).toHaveBeenCalledTimes(1);
  });
});
