import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { mockApi } from '../../api/mock';
import type { Api, AppInfo, UpdateInfo, UpdateStatus } from '../../api/types';
import { About } from './About';

const info: AppInfo = { version: '1.0.0', mode: 'real', dataDir: 'C:\\x' };
const NOW = Date.now();
const ready: UpdateStatus = { state: 'ready', version: '1.0.1', notes: '修了一个问题\n又修了一个', date: NOW, checkedAt: NOW };

function setup(status: UpdateStatus, dismissed = false, up: Partial<Api['update']> = {}) {
  const update = { ...mockApi.update, install: vi.fn(async () => {}), later: vi.fn(async () => ({ status, dismissed: true })), check: vi.fn(async () => ({ status, dismissed })), ...up };
  const api = { ...mockApi, update } as Api;
  const u: UpdateInfo = { status, dismissed };
  const r = render(<About info={info} api={api} update={u} />);
  return { update, ...r };
}

describe('ABOUT update', () => {
  it('off/sandbox shows no update line; off/noKey says so and has no CHECK', () => {
    const a = setup({ state: 'off', reason: 'sandbox' });
    expect(screen.queryByText(/更新/)).toBeNull();
    expect(screen.queryByRole('button', { name: /CHECK/ })).toBeNull();
    a.unmount();
    setup({ state: 'off', reason: 'noKey' });
    expect(screen.getByText('这一版没配自动更新')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /CHECK/ })).toBeNull();
    expect(screen.queryByText(/更新来自 GitHub/)).toBeNull();
  });

  it('checking: text and a disabled CHECK', () => {
    setup({ state: 'checking' });
    expect(screen.getByText('正在查…')).toBeTruthy();
    expect((screen.getByRole('button', { name: /CHECK/ }) as HTMLButtonElement).disabled).toBe(true);
  });

  it('latest: 已是最新, when checked, CHECK works, hint stays', () => {
    const { update } = setup({ state: 'latest', checkedAt: NOW });
    expect(screen.getByText('已是最新')).toBeTruthy();
    expect(screen.getByText(/今天 \d\d:\d\d 查过/)).toBeTruthy();
    expect(screen.getByText('更新来自 GitHub Release，打开 App 时自己查')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /CHECK/ }));
    expect(update.check).toHaveBeenCalled();
  });

  it('downloading: percent, or none when the total is unknown', () => {
    const a = setup({ state: 'downloading', version: '1.0.1', got: 37, total: 100, checkedAt: NOW });
    expect(screen.getByText('有新版本 1.0.1 · 正在下载 37%')).toBeTruthy();
    a.unmount();
    setup({ state: 'downloading', version: '1.0.1', got: 37, total: null, checkedAt: NOW });
    expect(screen.getByText('有新版本 1.0.1 · 正在下载')).toBeTruthy();
  });

  it('ready: notes, INSTALL calls install, LATER calls later', () => {
    const { update } = setup(ready);
    expect(screen.getByLabelText('更新说明').textContent).toBe('修了一个问题\n又修了一个');
    expect(screen.getByText('装完 App 会自己重开')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'LATER' }));
    expect(update.later).toHaveBeenCalled();
    fireEvent.click(document.querySelector('[data-update="install"]')!);
    expect(update.install).toHaveBeenCalled();
  });

  it('ready + dismissed: no LATER, INSTALL stays', () => {
    setup(ready, true);
    expect(screen.queryByRole('button', { name: 'LATER' })).toBeNull();
    expect(document.querySelector('[data-update="install"]')).toBeTruthy();
  });

  it('INSTALL rejected busy shows the note; other errors show the message', async () => {
    const install = vi.fn().mockRejectedValueOnce({ code: 'busy', message: 'x' }).mockRejectedValueOnce({ code: 'unsupported', message: '这里不能装' });
    setup(ready, false, { install });
    const btn = document.querySelector('[data-update="install"]')!;
    fireEvent.click(btn);
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('扫描、清理或 Agent 在跑，等它停下再装'));
    fireEvent.click(btn);
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('这里不能装'));
  });

  it('installing: text, no buttons; error: message + CHECK', () => {
    const a = setup({ state: 'installing', version: '1.0.1' });
    expect(screen.getByText('正在安装 1.0.1，App 会关掉再打开')).toBeTruthy();
    expect(screen.queryAllByRole('button')).toHaveLength(0);
    a.unmount();
    setup({ state: 'error', message: '超时', checkedAt: NOW });
    expect(screen.getByText('没查到更新：超时')).toBeTruthy();
    expect(screen.getByRole('button', { name: /CHECK/ })).toBeTruthy();
  });
});
