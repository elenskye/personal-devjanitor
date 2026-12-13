import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AgentCard, Api } from '../../api/types';
import { mockApi } from '../../api/mock';
import { resetMockBackend } from '../../api/mock/backend';
import { cmd, turn } from './fixtures';
import { AgentStore, chipLabel, selectPending } from './store';

/** An Api whose agent is a recorder: events are pushed by hand. */
function fake(over: Partial<Api['agent']> = {}) {
  let cb: Parameters<Api['agent']['onEvent']>[0] = () => {};
  const agent = {
    ...mockApi.agent,
    state: async () => ({ keySet: true, keys: { deepseek: true, anthropic: false }, model: 'deepseek-flash', turns: [], cards: [], busy: false }),
    onEvent: async (f: typeof cb) => { cb = f; return () => {}; },
    ...over,
  } as Api['agent'];
  return { api: { ...mockApi, agent } as Api, push: (e: Parameters<typeof cb>[0]) => cb(e) };
}

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000, speed: 50 }); });

describe('AgentStore', () => {
  it('loads the state, then merges turn and card events by id (a snapshot replaces, a new id appends)', async () => {
    const { api, push } = fake({ state: async () => ({ keySet: true, keys: { deepseek: true, anthropic: false }, model: 'deepseek-pro', turns: [turn({ state: 'done', answer: 'old' })], cards: [cmd()], busy: false }) });
    const s = new AgentStore(api);
    await s.start();
    expect(s.get()).toMatchObject({ loaded: true, keySet: true, model: 'deepseek-pro' });
    push({ kind: 'turn', data: turn({ id: 't2', ask: 'next' }) });
    push({ kind: 'turn', data: turn({ id: 't2', ask: 'next', answer: 'partial', steps: [{ id: 's', kind: 'scan', title: 'x', code: null, detail: '', state: 'ok', ms: 1 }] }) });
    push({ kind: 'turn', data: turn({ id: 't1', state: 'done', answer: 'new' }) });
    expect(s.get().turns.map((t) => [t.id, t.answer])).toEqual([['t1', 'new'], ['t2', 'partial']]);
    expect(s.get().turns[1].steps).toHaveLength(1);
    push({ kind: 'card', data: cmd({ state: 'running' }) });
    push({ kind: 'card', data: cmd({ id: 'c2' }) });
    expect(s.get().cards.map((c) => [c.id, c.state])).toEqual([['c1', 'running'], ['c2', 'waiting']]);
  });

  it('tells once when a command card ends, not for other cards or a loaded one', async () => {
    const { api, push } = fake({ state: async () => ({ keySet: true, keys: { deepseek: true, anthropic: false }, model: 'deepseek-pro', turns: [], cards: [cmd({ id: 'old', state: 'done' })], busy: false }) });
    const s = new AgentStore(api), ended = vi.fn();
    s.onCommandEnd = ended;
    await s.start();
    for (const state of ['waiting', 'running', 'running', 'done', 'done'] as const) push({ kind: 'card', data: cmd({ state }) });
    expect(ended.mock.calls.map(([c]) => [c.id, c.state])).toEqual([['c1', 'done']]);
    push({ kind: 'card', data: cmd({ state: 'running' }) });
    push({ kind: 'card', data: cmd({ state: 'failed' }) });
    expect(ended).toHaveBeenCalledTimes(2);
  });

  it('pending = cards in waiting or confirm', () => {
    const s = new AgentStore(fake().api);
    const trash = (state: AgentCard['state'], id: string): AgentCard => ({ id, turnId: 't', kind: 'trash', state, at: 1, items: [] });
    for (const [i, st] of (['waiting', 'confirm', 'running', 'done', 'failed', 'skipped', 'partial'] as const).entries()) s.putCard(trash(st, `c${i}`));
    expect(selectPending(s.get())).toBe(2);
  });

  it('ask sends the page context unless the chip was removed; a new selection brings it back', async () => {
    const ask = vi.fn(async () => turn({ id: 'tx' }));
    const { api } = fake({ ask });
    const s = new AgentStore(api);
    const ctx = { label: 'NODE 18', path: 'C:\\x\\v18', driveId: 'C:', nodeId: 7 };
    s.setContext(ctx);
    expect(await s.ask('  这是什么  ', { panel: true })).toBe(true);
    expect(ask).toHaveBeenLastCalledWith('这是什么', ctx);
    expect(s.get().panel).toBe('open');
    expect(s.get().turns.map((t) => t.id)).toEqual(['tx']);
    s.dropContext();
    await s.ask('再问');
    expect(ask).toHaveBeenLastCalledWith('再问', null);
    s.setContext({ ...ctx }); // the same selection published again: still removed
    expect(s.get().ctxOff).toBe(true);
    s.setContext({ ...ctx, label: 'NODE 20' });
    expect(s.get().ctxOff).toBe(false);
    expect(await s.ask('   ')).toBe(false);
  });

  it('noKey flips keySet off; busy says so; neither leaves a turn', async () => {
    const { api } = fake({ ask: async () => { throw { code: 'noKey', message: 'no key' }; } });
    const s = new AgentStore(api);
    expect(await s.ask('hi')).toBe(false);
    expect(s.get()).toMatchObject({ keySet: false, notice: '还没配 Key', turns: [] });
    const b = new AgentStore(fake({ ask: async () => { throw { code: 'busy', message: 'busy' }; } }).api);
    await b.ask('hi');
    expect(b.get().notice).toMatch(/还在答/);
  });

  it('a card action fills in its reply unless an event already moved the card on', async () => {
    let resolve!: (c: AgentCard) => void;
    const { api, push } = fake({ card: () => new Promise<AgentCard>((r) => { resolve = r; }) });
    const s = new AgentStore(api);
    await s.start();
    s.putCard(cmd());
    const p = s.card('c1', { act: 'approve' });
    push({ kind: 'card', data: cmd({ state: 'done', exitCode: 0 }) }); // the event arrives first
    resolve(cmd({ state: 'running' }));                                    // the late reply is older
    await p;
    expect(s.get().cards[0].state).toBe('done');
    // BACK goes down a rank and must still apply when nothing else moved it
    const t = new AgentStore(fake({ card: async () => cmd({ state: 'waiting' }) }).api);
    t.putCard(cmd({ state: 'confirm' }));
    await t.card('c1', { act: 'back' });
    expect(t.get().cards[0].state).toBe('waiting');
  });

  it('a double click on a card button counts once; STOP always goes through', async () => {
    const card = vi.fn(async () => cmd({ state: 'running' }));
    const s = new AgentStore(fake({ card }).api);
    s.putCard(cmd());
    await Promise.all([s.card('c1', { act: 'approve' }), s.card('c1', { act: 'approve' })]);
    await s.card('c1', { act: 'approve' }); // the reply came before the second click
    expect(card).toHaveBeenCalledTimes(1);
    await s.card('c1', { act: 'stop' });
    expect(card).toHaveBeenCalledTimes(2);
  });

  it('the Key is saved through the api and kept nowhere in the store', async () => {
    const keySet = vi.fn(async () => {});
    const s = new AgentStore(fake({ keySet }).api);
    await s.clearKey('deepseek');
    expect(s.get().keySet).toBe(false);
    await s.saveKey('deepseek', 'sk-secret-123');
    expect(keySet).toHaveBeenCalledWith('deepseek', 'sk-secret-123');
    expect(s.get().keySet).toBe(true);
    // each provider has its own; the chosen model says whose counts
    s.setModel('claude-sonnet-5-5');
    expect(s.get().keySet).toBe(false);
    await s.saveKey('anthropic', 'sk-ant-1');
    expect(s.get()).toMatchObject({ keySet: true, keys: { deepseek: true, anthropic: true } });
    expect(JSON.stringify(s.get())).not.toContain('sk-secret-123');
  });

  it('fresh replaces the conversation; chipLabel upper-cases and cuts', async () => {
    const s = new AgentStore(fake({ fresh: async () => ({ keySet: true, keys: { deepseek: true, anthropic: false }, model: 'm', turns: [], cards: [], busy: false }) }).api);
    s.putTurn(turn());
    s.putCard(cmd());
    await s.fresh();
    expect(s.get()).toMatchObject({ turns: [], cards: [] });
    expect(chipLabel('.wdm')).toBe('.WDM');
    expect(chipLabel('a-very-long-folder-name-indeed', 10)).toBe('A-VERY-LO…');
  });
});
