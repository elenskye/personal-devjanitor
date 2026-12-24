import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../mock';
import type { AgentCard, AgentTurn, CommandCard, MoveCard, TrashCard } from '../types';
import { resetMockBackend } from './backend';
import { SKILL_DEFAULT } from './agent';

/** Collects the events the way the store sees them. */
async function watch() {
  const turns = new Map<string, AgentTurn>(), cards = new Map<string, AgentCard>();
  const off = await mockApi.agent.onEvent((e) => { if (e.kind === 'turn') turns.set(e.data.id, e.data); else cards.set(e.data.id, e.data); });
  return { turns, cards, off, last: () => [...turns.values()].filter((t) => t.ask !== null).pop()! };
}
const settle = (w: Awaited<ReturnType<typeof watch>>, id: string) => vi.waitFor(() => expect(w.turns.get(id)?.state).not.toBe('running'), { timeout: 5000 });

beforeEach(() => { resetMockBackend({ state: 'done', nodes: 4000, speed: 50 }); localStorage.clear(); });
afterEach(() => { vi.restoreAllMocks(); });

describe('mock Agent: 「C 盘还能腾出多少」', () => {
  it('four steps, a tally (direct = one-click, bin = the two items), a TRASH card; approving moves them out of the tree', async () => {
    const w = await watch();
    const first = await mockApi.agent.ask('C 盘还能腾出多少', null);
    await settle(w, first.id);
    const t = w.turns.get(first.id)!;
    expect(t.state).toBe('done');
    expect(t.steps.map((s) => s.title + (s.code ?? ''))).toEqual(['看了扫描结果', '看了Downloads', '看了Projects\\old-experiments', '跑了docker system df']);
    expect(t.steps.every((s) => s.state === 'ok')).toBe(true);
    expect(t.tookMs).toBe(9000);
    const clean = (await mockApi.clean.items('C:')).reduce((s, i) => s + i.bytes, 0);
    expect(t.tally!.direct).toBe(clean);
    expect(t.tally!.bin).toBeGreaterThan(0);
    expect(t.cardIds).toHaveLength(1);
    const card = w.cards.get(t.cardIds[0]) as TrashCard;
    expect(card).toMatchObject({ kind: 'trash', state: 'waiting', turnId: t.id });
    expect(card.items.map((i) => i.path)).toEqual(['C:\\Users\\me\\Downloads\\ubuntu-26.04-desktop-amd64.iso', 'C:\\Users\\me\\Projects\\old-experiments']);
    expect(card.items.reduce((s, i) => s + i.bytes, 0)).toBe(t.tally!.bin);
    expect(card.items.every((i) => i.checked && !i.protectedWhy)).toBe(true);

    const used = (await mockApi.drivesList())[0].usedBytes;
    await mockApi.agent.card(card.id, { act: 'approve', items: card.items.map((i) => i.id) });
    await vi.waitFor(() => expect(w.cards.get(card.id)!.state).toBe('done'), { timeout: 5000 });
    // really gone from the fake C:
    for (const i of card.items) await expect(mockApi.scan.node('C:', i.nodeId!)).rejects.toMatchObject({ code: 'gone' });
    expect((await mockApi.drivesList())[0].usedBytes).toBe(used); // the Recycle Bin keeps the bytes
    // the result goes back to the model: a fromCard turn with its one-line remark
    await vi.waitFor(() => expect([...w.turns.values()].some((x) => x.fromCard === card.id && x.state === 'done')).toBe(true), { timeout: 5000 });
    const remark = [...w.turns.values()].find((x) => x.fromCard === card.id)!;
    expect(remark).toMatchObject({ ask: null, steps: [] });
    expect(remark.answer).toMatch(/^移好了，清空回收站后才腾出 10\.\d GB。$/);
    expect(w.turns.get(first.id)!.cardIds).toEqual([card.id]);
    // asking again: the two items are gone, no card this time
    const again = await mockApi.agent.ask('C 盘还能腾出多少', null);
    await settle(w, again.id);
    expect(w.turns.get(again.id)!.cardIds).toEqual([]);
    expect(w.turns.get(again.id)!.tally!.bin).toBe(0);
    w.off();
  });

  it('busy while a turn runs; STOP ends it stopped; RETRY runs it again', async () => {
    const w = await watch();
    const t = await mockApi.agent.ask('C 盘还能腾出多少', null);
    await expect(mockApi.agent.ask('再问', null)).rejects.toMatchObject({ code: 'busy' });
    await mockApi.agent.stop();
    expect(w.turns.get(t.id)!.state).toBe('stopped');
    expect(w.turns.get(t.id)!.steps.every((s) => s.state !== 'running')).toBe(true);
    await mockApi.agent.retry(t.id);
    await settle(w, t.id);
    expect(w.turns.get(t.id)!.state).toBe('done');
    w.off();
  });
});

describe('mock Agent: other scenarios', () => {
  it('「这是什么」 on the folder nobody recognises: look, search, read, an answer with its sources, no card', async () => {
    const w = await watch();
    const ctx = { label: '.WDM', path: 'C:\\Users\\me\\.wdm', driveId: 'C:', nodeId: null };
    const t = await mockApi.agent.ask('这是什么', ctx);
    await settle(w, t.id);
    const done = w.turns.get(t.id)!;
    expect(done.context).toEqual(ctx);
    expect(done.steps.map((s) => s.kind)).toEqual(['folder', 'web', 'web']);
    expect(done.answer).toContain('.wdm');
    expect(done.sources.map((s) => s.n)).toEqual([1, 2]);
    for (const s of done.sources) expect(done.answer).toContain(`[${s.n}]`);
    await mockApi.agent.openSource(t.id, 2);
    await expect(mockApi.agent.openSource(t.id, 3)).rejects.toMatchObject({ code: 'refused' });
    expect(done.cardIds).toEqual([]);
    w.off();
  });

  it('docker → COMMAND card; RUN streams output and ends EXIT 0; the admin variant asks first', async () => {
    const w = await watch();
    const t = await mockApi.agent.ask('docker 能清吗', null);
    await settle(w, t.id);
    const c = w.cards.get(w.turns.get(t.id)!.cardIds[0]) as CommandCard;
    expect(c).toMatchObject({ kind: 'command', state: 'waiting', admin: false, risk: 'high', command: 'docker system prune --all --volumes --force' });
    await mockApi.agent.card(c.id, { act: 'approve' });
    await vi.waitFor(() => expect((w.cards.get(c.id) as CommandCard).output).toContain('Deleted Images'), { timeout: 5000 });
    expect(w.cards.get(c.id)!.state).toBe('running');
    await vi.waitFor(() => expect(w.cards.get(c.id)!.state).toBe('done'), { timeout: 5000 });
    expect(w.cards.get(c.id)).toMatchObject({ exitCode: 0 });
    await vi.waitFor(() => expect([...w.turns.values()].some((x) => x.fromCard === c.id && x.state === 'done')).toBe(true), { timeout: 5000 });

    const a = await mockApi.agent.ask('压缩 docker 的虚拟磁盘', null);
    await settle(w, a.id);
    const admin = w.cards.get(w.turns.get(a.id)!.cardIds[0]) as CommandCard;
    expect(admin.admin).toBe(true);
    expect((await mockApi.agent.card(admin.id, { act: 'approve' })).state).toBe('confirm');
    expect((await mockApi.agent.card(admin.id, { act: 'back' })).state).toBe('waiting');
    await mockApi.agent.card(admin.id, { act: 'approve' });
    expect((await mockApi.agent.card(admin.id, { act: 'confirm' })).state).toBe('running');
    w.off();
  });

  it('rule card: ADD puts it in the rules list, UNDO and ruleRemove take it out; ask card: answer', async () => {
    const w = await watch();
    const t = await mockApi.agent.ask('加一条规则', null);
    await settle(w, t.id);
    const r = w.cards.get(w.turns.get(t.id)!.cardIds[0])!;
    await mockApi.agent.card(r.id, { act: 'approve' });
    const rules = await mockApi.agent.rules();
    expect(rules).toHaveLength(1);
    expect(rules[0]).toMatchObject({ name: 'WebDriverManager 下的驱动', pattern: '.wdm\\*' });
    expect(w.cards.get(r.id)).toMatchObject({ state: 'done', ruleId: rules[0].id });
    await mockApi.agent.card(r.id, { act: 'undo' });
    expect(await mockApi.agent.rules()).toEqual([]);

    await vi.waitFor(() => expect([...w.turns.values()].every((x) => x.state !== 'running')).toBe(true), { timeout: 5000 });
    const q = await mockApi.agent.ask('有拿不准的先问我', null);
    await settle(w, q.id);
    const ask = w.cards.get(w.turns.get(q.id)!.cardIds[0])!;
    expect(ask.kind).toBe('ask');
    await mockApi.agent.card(ask.id, { act: 'answer', option: 'keep' });
    expect(w.cards.get(ask.id)).toMatchObject({ state: 'done', answer: 'keep' });
    w.off();
  });
});

describe('mock Agent: Key, skill, state', () => {
  it('keySet / keyClear; asking without a Key is noKey', async () => {
    await mockApi.agent.keyClear('deepseek');
    expect((await mockApi.agent.state()).keySet).toBe(false);
    await expect(mockApi.agent.ask('hi', null)).rejects.toMatchObject({ code: 'noKey' });
    await mockApi.agent.keySet('anthropic', 'sk-test');
    expect((await mockApi.agent.state())).toMatchObject({ keySet: false, keys: { deepseek: false, anthropic: true } });
    await mockApi.agent.keySet('deepseek', 'sk-test');
    expect((await mockApi.agent.state()).keySet).toBe(true);
    expect(JSON.stringify(await mockApi.agent.state())).not.toContain('sk-test');
  });

  it('skill: default text, set, reset with null', async () => {
    const s = await mockApi.agent.skillGet();
    expect(s).toMatchObject({ isDefault: true, text: SKILL_DEFAULT, defaultText: SKILL_DEFAULT });
    expect(s.fixed.length).toBeGreaterThanOrEqual(4);
    const e = await mockApi.agent.skillSet('# mine');
    expect(e).toMatchObject({ isDefault: false, text: '# mine' });
    expect((await mockApi.agent.skillSet(null)).isDefault).toBe(true);
  });

  it('「搬」: a MOVE card; approve moves the folder off C:, MOVE BACK asks nothing more', async () => {
    const b = resetMockBackend({ state: 'done', nodes: 20_000, speed: 400 });
    const last = async () => (await mockApi.agent.state()).cards.at(-1) as MoveCard;
    await mockApi.agent.ask('把旧项目搬走', null);
    await vi.waitFor(async () => expect(await last()).toMatchObject({ kind: 'move', state: 'waiting', to: 'D:\\Moved\\old-experiments' }));
    const c = await last();
    expect(await mockApi.agent.card(c.id, { act: 'approve' })).toMatchObject({ state: 'running' });
    await expect(mockApi.agent.fresh()).rejects.toMatchObject({ code: 'busy' });
    await vi.waitFor(async () => expect((await last()).state).toBe('done'));
    await vi.waitFor(() => expect(b.scanned('C:').exists(c.nodeId!)).toBe(false));
    await mockApi.agent.card(c.id, { act: 'moveBack' });
    await vi.waitFor(async () => expect(await last()).toMatchObject({ state: 'done', back: true }));
  });

  it('?agent=error: the next ask fails with network after its first step, RETRY works; CLEAR empties it', async () => {
    const { resetMockAgent } = await import('./agent');
    const be = resetMockBackend({ state: 'done', nodes: 4000, speed: 50 });
    resetMockAgent(be, { flag: 'error' });
    const w = await watch();
    const t = await mockApi.agent.ask('C 盘还能腾出多少', null);
    await settle(w, t.id);
    expect(w.turns.get(t.id)).toMatchObject({ state: 'failed', error: { code: 'network' } });
    await mockApi.agent.retry(t.id);
    await settle(w, t.id);
    expect(w.turns.get(t.id)!.state).toBe('done');
    const fresh = await mockApi.agent.fresh();
    expect(fresh).toMatchObject({ turns: [], cards: [], busy: false });
    w.off();
  });

  it('?agent=cards preloads one card of every kind waiting; ?agent=done the R1-Agent conversation', async () => {
    const { resetMockAgent } = await import('./agent');
    const be = resetMockBackend({ state: 'done', nodes: 4000, speed: 50 });
    await resetMockAgent(be, { flag: 'cards' });
    const s = await mockApi.agent.state();
    expect(s.cards.map((c) => c.kind)).toEqual(['trash', 'command', 'move', 'rule', 'ask']);
    expect(s.cards.every((c) => c.state === 'waiting')).toBe(true);
    const trash = s.cards[0] as TrashCard;
    expect(trash.items.some((i) => i.protectedWhy && !i.checked)).toBe(true);

    const be2 = resetMockBackend({ state: 'done', nodes: 4000, speed: 50 });
    await resetMockAgent(be2, { flag: 'done' });
    const d = await mockApi.agent.state();
    expect(d.turns).toHaveLength(1);
    expect(d.turns[0]).toMatchObject({ ask: 'C 盘还能腾出多少', state: 'done' });
    expect(d.turns[0].steps).toHaveLength(4);
    expect(d.cards).toHaveLength(1);
  });
});
