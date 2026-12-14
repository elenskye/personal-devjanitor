import { act, fireEvent, render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import type { Api } from '../../api/types';
import { useClear } from './Clear';
import { cmd, move } from './fixtures';
import { AgentStore } from './store';

const empty = { keySet: true, keys: { deepseek: true, anthropic: false }, model: 'm', turns: [], cards: [], busy: false };
function T({ s }: { s: AgentStore }) { const c = useClear(s); return <>{c.row}<button type="button" onClick={c.ask}>CLEAR</button></>; }

it('CLEAR asks once more, says what is still away, and empties the conversation', async () => {
  const fresh = vi.fn(async () => empty);
  const s = new AgentStore({ agent: { fresh } } as unknown as Api);
  s.putCard(cmd());
  render(<T s={s} />);
  const click = (n: string) => fireEvent.click(screen.getByRole('button', { name: n }));
  click('CLEAR');
  expect(screen.getByText('对话和卡片都删掉？')).toBeTruthy();
  click('BACK');
  expect(screen.queryByRole('group')).toBeNull();
  act(() => s.putCard(move({ id: 'm1', state: 'done' })));
  click('CLEAR');
  expect(screen.getByText(/搬走的 1 个/)).toBeTruthy();
  expect(fresh).not.toHaveBeenCalled();
  await act(async () => click('CONFIRM'));
  expect(fresh).toHaveBeenCalledTimes(1);
  expect(s.get().cards).toEqual([]);
});

it('a running move keeps the conversation and says why', async () => {
  const s = new AgentStore({ agent: { fresh: async () => { throw { code: 'busy', message: 'x' }; } } } as unknown as Api);
  s.putCard(move({ state: 'running' }));
  await s.clear();
  expect(s.get().cards).toHaveLength(1);
  expect(s.get().notice).toContain('STOP');
});
