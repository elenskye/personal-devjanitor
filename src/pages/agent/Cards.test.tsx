import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { AskCard } from '../../api/types';
import { AskView, CommandView, MoveView, RuleView, TrashView } from './Cards';
import { cmd, move, rule, trash } from './fixtures';

const btn = (n: string | RegExp) => screen.getByRole('button', { name: n });
const none = (n: string | RegExp) => expect(screen.queryByRole('button', { name: n })).toBeNull();
const ask = (o: Partial<AskCard> = {}): AskCard => ({
  id: 'c1', turnId: 't1', kind: 'ask', state: 'waiting', at: 1, question: 'ml-playground\\data 能重新下吗', detail: '9.9 GB',
  options: [{ id: 'keep', label: '留着', hint: null, isDefault: true }, { id: 'redo', label: '能重新下', hint: '出一张卡片', isDefault: false }], answer: null, ...o,
});

/** CONFIRM buttons take no click in their first moments. */
function later(f: () => void) {
  const clock = vi.spyOn(performance, 'now').mockReturnValue(performance.now() + 700);
  f();
  clock.mockRestore();
}

describe('MOVE card', () => {
  it('waiting: says from, to and what stays; another drive can be picked', () => {
    const act = vi.fn();
    render(<MoveView c={move()} act={act} />);
    expect(screen.getByText('搬到 D:')).toBeTruthy();
    expect(screen.getByText('D:\\Moved\\old')).toBeTruthy();
    expect(screen.getByText('什么都不留')).toBeTruthy();
    const [d, f] = screen.getAllByRole('radio');
    expect([d, f].map((r) => r.getAttribute('aria-checked'))).toEqual(['true', 'false']);
    fireEvent.click(f);
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'drive', drive: 'F:' });
    fireEvent.click(btn('MOVE'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve' });
  });
  it('admin asks once more; running shows how far and stops until the swap', () => {
    const act = vi.fn();
    const { rerender } = render(<MoveView c={move({ admin: true, what: 'app', link: true, state: 'confirm' })} act={act} />);
    expect(screen.queryAllByRole('radio')).toEqual([]);
    later(() => fireEvent.click(btn('CONFIRM')));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'confirm' });
    rerender(<MoveView c={move({ state: 'running', phase: 'check', doneBytes: 1, totalBytes: 4 })} act={act} />);
    expect(screen.getByText('25%')).toBeTruthy();
    fireEvent.click(btn('STOP'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'stop' });
    act.mockClear();
    rerender(<MoveView c={move({ state: 'running', phase: 'delete' })} act={act} />);
    fireEvent.click(btn('STOP'));
    expect(act).not.toHaveBeenCalled();
  });
  it('done: MOVE BACK once; failed: why, RETRY, and SKIP unless it is away or half-way', () => {
    const act = vi.fn();
    const { rerender } = render(<MoveView c={move({ state: 'done' })} act={act} />);
    fireEvent.click(btn('MOVE BACK'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'moveBack' });
    rerender(<MoveView c={move({ state: 'done', back: true })} act={act} />);
    none('MOVE BACK');
    rerender(<MoveView c={move({ state: 'failed', detail: '盘满了' })} act={act} />);
    expect(screen.getByText('盘满了')).toBeTruthy();
    expect(btn('SKIP')).toBeTruthy();
    expect(screen.getAllByRole('radio').length).toBe(2);
    rerender(<MoveView c={move({ state: 'failed', resume: true })} act={act} />);
    none('SKIP');
    expect(screen.queryAllByRole('radio')).toEqual([]);
    fireEvent.click(btn('RETRY'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'retry' });
  });
});

describe('TRASH card', () => {
  it('waiting: protected rows are unchecked; APPROVE sends the checked ids; checking a protected one changes the count', () => {
    const act = vi.fn();
    render(<TrashView c={trash()} act={act} bin={vi.fn()} />);
    const rows = screen.getAllByRole('checkbox');
    expect(rows.map((r) => r.getAttribute('aria-checked'))).toEqual(['true', 'true', 'false']);
    expect(screen.getByText('受保护')).toBeTruthy();
    expect(screen.getByText('2 / 3 项')).toBeTruthy();
    fireEvent.click(btn('APPROVE'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve', items: ['C:1', 'C:2'] });
    fireEvent.click(rows[1]); // uncheck old-experiments
    expect(screen.getByText('1 / 3 项')).toBeTruthy();
    fireEvent.click(rows[2]); // check the protected one
    expect(screen.getByText('2 / 3 项')).toBeTruthy();
    fireEvent.click(btn('APPROVE'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve', items: ['C:1', 'C:3'] });
    fireEvent.click(btn('SKIP'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'skip' });
  });

  it('nothing checked: APPROVE does nothing', () => {
    const act = vi.fn();
    render(<TrashView c={trash()} act={act} bin={vi.fn()} />);
    for (const r of screen.getAllByRole('checkbox').slice(0, 2)) fireEvent.click(r);
    fireEvent.click(btn('APPROVE'));
    expect(act).not.toHaveBeenCalled();
  });

  it('confirm (protected checked): asks once more with BACK / MOVE n; the rows no longer toggle', () => {
    const act = vi.fn();
    const c = trash({ state: 'confirm', items: trash().items.map((i) => ({ ...i, checked: true })) });
    render(<TrashView c={c} act={act} bin={vi.fn()} />);
    expect(screen.getByText('受保护的也移走？')).toBeTruthy();
    fireEvent.click(screen.getAllByRole('checkbox')[2]);
    expect(screen.getAllByRole('checkbox')[2].getAttribute('aria-checked')).toBe('true');
    fireEvent.click(btn('BACK'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'back' });
    later(() => fireEvent.click(btn('MOVE 3')));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'confirm' });
  });

  it('moving: per-item marks and the running detail; no buttons', () => {
    const items = trash().items.slice(0, 2).map((i, k) => ({ ...i, state: k ? ('moving' as const) : ('done' as const), detail: k ? '正在移 · 29,827 个文件' : null }));
    render(<TrashView c={trash({ state: 'running', items })} act={vi.fn()} bin={vi.fn()} />);
    expect(screen.getByText('RUN')).toBeTruthy();
    expect(screen.getByText('正在移 · 29,827 个文件')).toBeTruthy();
    expect(screen.getByText('已移到回收站')).toBeTruthy();
    expect(screen.queryAllByRole('button')).toHaveLength(0);
  });

  it('done: BIN opens the Recycle Bin and the reminder says it frees only after emptying', () => {
    const bin = vi.fn();
    const items = trash().items.slice(0, 2).map((i) => ({ ...i, state: 'done' as const }));
    render(<TrashView c={trash({ state: 'done', items })} act={vi.fn()} bin={bin} />);
    expect(screen.getByText('DONE')).toBeTruthy();
    expect(screen.getByText(/清空后才腾出/)).toBeTruthy();
    fireEvent.click(btn('BIN'));
    expect(bin).toHaveBeenCalled();
  });

  it('partly failed: 1/2, the reason, SKIP and RETRY', () => {
    const act = vi.fn();
    const [a, b] = trash().items;
    const items = [{ ...a, state: 'done' as const }, { ...b, state: 'failed' as const, detail: 'cache.db 正被 python.exe 用着' }];
    render(<TrashView c={trash({ state: 'partial', items })} act={act} bin={vi.fn()} />);
    expect(screen.getByText('1/2')).toBeTruthy();
    expect(screen.getByText('cache.db 正被 python.exe 用着')).toBeTruthy();
    fireEvent.click(btn('RETRY'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'retry' });
    fireEvent.click(btn('SKIP'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'skip' });
  });
});

describe('COMMAND card', () => {
  const full = { what: '删停掉的容器。', frees: '12.3 GB · 在 Docker 的虚拟磁盘里', undo: '不能，卷里的数据回不来', risk: 'high' as const };

  it('waiting: risk tag, what / frees / undo; RUN approves, SKIP skips, COPY copies the command', async () => {
    const act = vi.fn();
    const write = vi.fn(async () => {});
    Object.assign(navigator, { clipboard: { writeText: write } });
    render(<CommandView c={cmd(full)} act={act} />);
    expect(screen.getByText('HIGH')).toBeTruthy();
    expect(screen.getByText('12.3 GB')).toBeTruthy();
    expect(screen.getByText('不能，卷里的数据回不来')).toBeTruthy();
    fireEvent.click(btn('RUN'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve' });
    fireEvent.click(btn('SKIP'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'skip' });
    fireEvent.click(btn('COPY'));
    expect(write).toHaveBeenCalledWith('docker system prune');
    expect(await screen.findByRole('button', { name: /COPIED/ })).toBeTruthy();
  });

  it('admin: marked 管理员; RUN asks, CONFIRM runs, BACK goes back', () => {
    const act = vi.fn(), c = cmd({ ...full, admin: true, command: 'Optimize-VHD -Path x' });
    const { rerender } = render(<CommandView c={c} act={act} />);
    expect(screen.getByText('管理员')).toBeTruthy();
    fireEvent.click(btn('RUN'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve' });
    rerender(<CommandView c={{ ...c, state: 'confirm' }} act={act} />);
    expect(screen.getByText('管理员')).toBeTruthy();
    none('RUN');
    fireEvent.click(btn('CONFIRM')); // a double click's second half
    expect(act).toHaveBeenCalledTimes(1);
    later(() => fireEvent.click(btn('CONFIRM')));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'confirm' });
    fireEvent.click(btn('BACK'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'back' });
  });

  it('running: elapsed, the last output lines and STOP', () => {
    const act = vi.fn();
    render(<CommandView c={cmd({ state: 'running', startedAt: Date.now() - 14_000, output: 'a\nb\nc\nd\ne\nf\n' })} act={act} />);
    expect(screen.getByText('RUN')).toBeTruthy();
    expect(screen.getByLabelText('输出').textContent).toBe('bcdef');
    fireEvent.click(btn('STOP'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'stop' });
    none('RUN');
  });

  it('done: EXIT 0 and COPY; failed: EXIT n, the error output, RETRY', () => {
    const act = vi.fn();
    const { unmount } = render(<CommandView c={cmd({ state: 'done', exitCode: 0, tookMs: 41_000, output: 'Total reclaimed space: 12.31GB\n' })} act={act} />);
    expect(screen.getByText('EXIT 0')).toBeTruthy();
    expect(screen.getByText('0:41')).toBeTruthy();
    none('RETRY');
    unmount();
    render(<CommandView c={cmd({ state: 'failed', exitCode: 1, output: 'error during connect\n' })} act={act} />);
    expect(screen.getByText('EXIT 1')).toBeTruthy();
    expect(screen.getByText('error during connect')).toBeTruthy();
    fireEvent.click(btn('RETRY'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'retry' });
  });
});

describe('RULE card', () => {
  it('waiting: pattern, rebuild, today; ADD approves; added: UNDO', () => {
    const act = vi.fn();
    const { unmount } = render(<RuleView c={rule()} act={act} />);
    expect(screen.getByText('Projects\\*\\.turbo')).toBeTruthy();
    expect(screen.getByText('下次 turbo build 自己生成')).toBeTruthy();
    expect(screen.getByText('今天')).toBeTruthy();
    fireEvent.click(btn('ADD'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'approve' });
    unmount();
    render(<RuleView c={rule({ state: 'done', ruleId: 'r1' })} act={act} />);
    expect(screen.getByText('DONE')).toBeTruthy();
    expect(screen.queryByText('今天')).toBeNull();
    fireEvent.click(btn('UNDO'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'undo' });
  });
});

describe('ASK card', () => {
  it('the default option is picked; keys and clicks change it; SUBMIT sends it; LATER skips', () => {
    const act = vi.fn();
    render(<AskView c={ask()} act={act} at={1} of={1} />);
    const radios = screen.getAllByRole('radio');
    expect(radios.map((r) => r.getAttribute('aria-checked'))).toEqual(['true', 'false']);
    fireEvent.click(btn('SUBMIT'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'answer', option: 'keep' });
    fireEvent.click(radios[1]);
    fireEvent.click(btn('SUBMIT'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'answer', option: 'redo' });
    fireEvent.keyDown(radios[0], { key: '1' });
    expect(radios[0].getAttribute('aria-checked')).toBe('true');
    fireEvent.click(btn('LATER'));
    expect(act).toHaveBeenLastCalledWith('c1', { act: 'skip' });
  });

  it('answered: says what was picked, no buttons', () => {
    render(<AskView c={ask({ state: 'done', answer: 'redo' })} act={vi.fn()} at={1} of={1} />);
    expect(within(screen.getByLabelText('Agent 问你')).getByText('你选了：能重新下')).toBeTruthy();
    expect(screen.queryAllByRole('button')).toHaveLength(0);
  });
});
