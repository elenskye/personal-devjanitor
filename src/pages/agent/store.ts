// The Agent's state outside React (like DiskStore / CleanStore): the one conversation (turns and cards as the backend sends
// them), what the page selected (the prompt's context chip), the floating panel, the asks in flight. Turn and card
// snapshots from agent://turn / agent://card are merged by id; the replies of ask / card actions fill gaps only.
import { useEffect, useSyncExternalStore } from 'react';
import type { AgentCard, AgentContext, AgentKeys, AgentState, AgentTurn, Api, CardAction, CmdError, CommandCard, MoveCard, Provider } from '../../api/types';
import { providerOf } from '../../lib/models';

export type PanelMode = 'none' | 'open' | 'tab';

export interface AgentUi {
  loaded: boolean;
  /** The chosen model's Key is there. */
  keySet: boolean;
  keys: AgentKeys;
  model: string;
  turns: AgentTurn[];
  cards: AgentCard[];
  /** The page's selection (null = nothing selected); `ctxOff`: the chip was removed for this selection. */
  context: AgentContext | null;
  ctxOff: boolean;
  /** Floating panel over DISK / CLEAN / ENV. */
  panel: PanelMode;
  /** Last failed ask / action, shown by the page that asked (cleared by the next ask). */
  notice: string | null;
}

const errOf = (e: unknown): CmdError => (e && typeof e === 'object' && 'code' in e ? (e as CmdError) : { code: 'io', message: String((e as Error)?.message ?? e) });
/** Moved and not back: its card is the one place that brings it back with a click. */
export const AWAY = (c: AgentCard) => c.kind === 'move' && !c.proposedBack && ((c.state === 'done' && !c.back) || (c.back && c.state !== 'done'));
export const WAITING = (c: AgentCard) => c.state === 'waiting' || c.state === 'confirm';
const rank = (c: AgentCard) => (c.state === 'waiting' ? 0 : c.state === 'confirm' ? 1 : c.state === 'running' ? 2 : 3);

/** Same context twice (a page re-publishing the selection) is not a change. */
const sameCtx = (a: AgentContext | null, b: AgentContext | null) => a === b || (!!a && !!b && a.label === b.label && a.path === b.path && a.driveId === b.driveId && a.nodeId === b.nodeId);

export class AgentStore {
  private state: AgentUi = { loaded: false, keySet: true, keys: { deepseek: false, anthropic: false }, model: '', turns: [], cards: [], context: null, ctxOff: false, panel: 'none', notice: null };
  private subs = new Set<() => void>();
  private started = false;

  /** A command or move card has just ended (done, failed or stopped): what is on the drives may have changed. */
  onCardEnd: ((c: CommandCard | MoveCard) => void) | null = null;

  constructor(readonly api: Api) {}

  get = () => this.state;
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn); }; };
  private set(patch: Partial<AgentUi> | ((s: AgentUi) => Partial<AgentUi>)) {
    this.state = { ...this.state, ...(typeof patch === 'function' ? patch(this.state) : patch) };
    this.subs.forEach((f) => f());
  }

  /** Once per app: the conversation so far, then turn / card events. */
  start() {
    if (this.started) return;
    this.started = true;
    void this.api.agent.onEvent((e) => (e.kind === 'turn' ? this.putTurn(e.data) : this.putCard(e.data))).catch((e) => console.warn('agent events', e));
    return this.reload();
  }
  reload() {
    return this.api.agent.state().then((s) => this.load(s), (e) => { console.warn('agent_state', e); this.set({ loaded: true }); });
  }
  private load(s: AgentState) { this.set({ loaded: true, keySet: s.keySet, keys: s.keys, model: s.model, turns: s.turns, cards: s.cards }); }

  // ---------------------------------------------------------------- merging
  /** An event's snapshot always wins (events come in order). */
  putTurn(t: AgentTurn) {
    this.set((s) => {
      const i = s.turns.findIndex((x) => x.id === t.id);
      return { turns: i < 0 ? [...s.turns, t] : s.turns.map((x, k) => (k === i ? t : x)) };
    });
  }
  putCard(c: AgentCard) {
    const was = this.state.cards.find((x) => x.id === c.id)?.state;
    this.set((s) => {
      const i = s.cards.findIndex((x) => x.id === c.id);
      return { cards: i < 0 ? [...s.cards, c] : s.cards.map((x, k) => (k === i ? c : x)) };
    });
    if ((c.kind === 'command' || c.kind === 'move') && was === 'running' && c.state !== 'running') this.onCardEnd?.(c);
  }
  private putTurnIfMissing(t: AgentTurn) { this.set((s) => (s.turns.some((x) => x.id === t.id) ? {} : { turns: [...s.turns, t] })); }

  // ---------------------------------------------------------------- asking
  get busy() { return this.state.turns.some((t) => t.state === 'running'); }

  /** Sends a question with the page's context (unless the chip was removed). Resolves true when the Agent took it. */
  async ask(text: string, opts: { context?: AgentContext | null; panel?: boolean } = {}): Promise<boolean> {
    const q = text.trim();
    if (!q) return false;
    const ctx = opts.context === undefined ? (this.state.ctxOff ? null : this.state.context) : opts.context;
    this.set({ notice: null });
    try {
      const t = await this.api.agent.ask(q, ctx);
      this.putTurnIfMissing(t);
      if (opts.panel) this.set({ panel: 'open' });
      return true;
    } catch (e) {
      const err = errOf(e);
      if (err.code === 'noKey') this.set({ keySet: false });
      this.set({ notice: err.code === 'noKey' ? '还没配 Key' : err.code === 'busy' ? 'Agent 还在答上一个问题' : `问不了：${err.message}` });
      return false;
    }
  }
  stop() { void this.api.agent.stop().catch((e) => this.set({ notice: errOf(e).message })); }
  retry(turnId: string) {
    this.set({ notice: null });
    return this.api.agent.retry(turnId).then((t) => this.putTurn(t), (e) => this.set({ notice: errOf(e).message }));
  }
  /** CLEAR: the conversation is deleted (the backend refuses while a folder is being moved). */
  clear() {
    return this.api.agent.fresh().then((s) => { this.load(s); this.set({ panel: 'none', notice: null }); }, (e) => {
      const err = errOf(e);
      this.set({ notice: err.code === 'busy' ? '正在搬文件夹：搬完或点 STOP 再清' : err.message });
    });
  }

  /** A card button. The reply fills in only if no event has moved the card on meanwhile. */
  async card(id: string, action: CardAction): Promise<void> {
    if (action.act === 'stop') return this.act(id, action);
    if (this.acting.has(id)) return; // a double click: the first one is on its way
    this.acting.add(id);
    try { await this.act(id, action); } finally { setTimeout(() => this.acting.delete(id), 300); }
  }
  private acting = new Set<string>();
  private async act(id: string, action: CardAction): Promise<void> {
    const before = this.state.cards.find((c) => c.id === id);
    this.set({ notice: null });
    try {
      const c = await this.api.agent.card(id, action);
      const now = this.state.cards.find((x) => x.id === id);
      if (!now || !before || now.state === before.state || rank(c) >= rank(now)) this.putCard(c);
    } catch (e) {
      const err = errOf(e);
      this.set({ notice: err.code === 'busy' ? '这张卡片正在跑' : `没成：${err.message}` });
    }
  }
  openSource(turnId: string, n: number) { this.api.agent.openSource(turnId, n).catch((e) => this.set({ notice: `打不开网页：${errOf(e).message}` })); }
  openBin() { this.api.agent.openBin().catch((e) => this.set({ notice: `打不开回收站：${errOf(e).message}` })); }

  // ---------------------------------------------------------------- Key
  /** Saves the Key and drops it: it is never kept here. */
  async saveKey(who: Provider, key: string): Promise<void> {
    await this.api.agent.keySet(who, key);
    this.putKey(who, true);
  }
  async clearKey(who: Provider): Promise<void> {
    await this.api.agent.keyClear(who);
    this.putKey(who, false);
  }
  private putKey(who: Provider, on: boolean) {
    this.set((s) => ({ keys: { ...s.keys, [who]: on }, keySet: providerOf(s.model) === who ? on : s.keySet }));
  }
  /** The model was changed in the settings (a sandbox's scripted one stays what answers). */
  setModel(model: string) { this.set((s) => (s.model === 'mock' ? {} : { model, keySet: s.keys[providerOf(model)] })); }

  // ---------------------------------------------------------------- context and panel
  /** A page publishes (or, on leaving, withdraws) what is selected; a new selection brings a removed chip back. */
  setContext(context: AgentContext | null) {
    if (sameCtx(this.state.context, context)) return;
    this.set({ context, ctxOff: false });
  }
  dropContext() { this.set({ ctxOff: true }); }
  setPanel(panel: PanelMode) { this.set({ panel }); }
}

export function useAgent<T>(store: AgentStore, pick: (s: AgentUi) => T): T {
  return useSyncExternalStore(store.subscribe, () => pick(store.get()));
}

/** Cards in 'waiting' / 'confirm': the AGENT tab's badge. */
export const selectPending = (s: AgentUi) => s.cards.filter(WAITING).length;

/** A page publishes its selection while it is mounted. */
export function useAgentContext(store: AgentStore, ctx: AgentContext | null) {
  const key = ctx ? `${ctx.label}|${ctx.path}|${ctx.driveId}|${ctx.nodeId}` : '';
  useEffect(() => {
    store.setContext(ctx);
    return () => store.setContext(null);
    // `key` stands for ctx
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [store, key]);
}

/** 'NODE 18' · '.WDM': the chip's text for a name, short and upper-case. */
export const chipLabel = (name: string, max = 16) => {
  const up = name.toUpperCase();
  return up.length > max ? `${up.slice(0, max - 1)}…` : up;
};
