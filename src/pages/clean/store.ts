// CLEAN's state outside React (like DiskStore): per drive the one-click items and what is checked, the lists, a running
// clean and its report, the duplicate search. Data is keyed by the drive's DISK version, so a rescan, a clean or a
// recycle (which bump it) reloads what is shown. Changes to the tree are passed back to the DiskStore.
import { useSyncExternalStore } from 'react';
import type {
  Api, CleanGroup, CleanItem, CleanProgress, CleanReport, CleanRule, CmdError, DupeProgress, DupeResult, Leftover, ListResult, SystemItem,
} from '../../api/types';
import { formatSize } from '../../lib/size';
import type { DiskStore } from '../disk/store';
import { applyCheck, copyKey, defaults, fixPicks, picked, toggleCopy, toggleGroup, toggleItem } from './select';

export type View = 'one' | 'big' | 'dupes' | 'packs' | 'left' | 'sys';
export type PickList = 'big' | 'packs' | 'left';
export const LIST_LIMIT = 500;

export interface OneClick { key: string; items: CleanItem[] | null; error: string | null; picks: ReadonlySet<string>; checking: boolean }
export interface Loaded<T> { key: string; data: T | null; error: string | null }
export interface Report { driveId: string; report: CleanReport; items: CleanItem[]; at: number; tookMs: number; ids: string[] }
export interface Dupes { phase: 'idle' | 'run' | 'done' | 'error'; progress: DupeProgress | null; result: DupeResult | null; picks: ReadonlySet<string>; error: string | null; drives: string[] }

export interface CleanState {
  rules: CleanRule[] | null;
  one: Readonly<Record<string, OneClick>>;
  big: Readonly<Record<string, Loaded<ListResult>>>;
  packs: Readonly<Record<string, Loaded<ListResult>>>;
  sys: Readonly<Record<string, Loaded<SystemItem[]>>>;
  left: Readonly<Record<string, Loaded<Leftover[]>>>;
  /** Checked rows of BIG / INSTALLERS / LEFTOVERS (`drive:node`), per list and drive. */
  listPicks: Readonly<Record<string, ReadonlySet<string>>>;
  run: { driveId: string; progress: CleanProgress | null; startedAt: number } | null;
  report: Report | null;
  /** Done view: groups opened / shut by hand (the default: open when something is checked). */
  shut: Readonly<Record<string, boolean>>;
  dupes: Dupes;
}

const errText = (e: unknown) => (e && typeof e === 'object' && 'message' in e ? String((e as CmdError).message) : String(e));
const NONE: ReadonlySet<string> = new Set();

export class CleanStore {
  private state: CleanState = {
    rules: null, one: {}, big: {}, packs: {}, sys: {}, left: {}, listPicks: {}, run: null, report: null, shut: {},
    dupes: { phase: 'idle', progress: null, result: null, picks: NONE, error: null, drives: [] },
  };
  private subs = new Set<() => void>();
  private started = false;

  constructor(readonly api: Api, readonly disk: DiskStore) {}

  get = () => this.state;
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn); }; };
  private set(patch: Partial<CleanState> | ((s: CleanState) => Partial<CleanState>)) {
    this.state = { ...this.state, ...(typeof patch === 'function' ? patch(this.state) : patch) };
    this.subs.forEach((f) => f());
  }
  /** The data key of a drive: its DISK version (bumped by rescans, cleans, recycles, privacy changes). */
  keyOf(driveId: string) { return `${driveId}:${this.disk.get().version[driveId] ?? 0}`; }

  /** Once: progress events, rules, the last duplicate result of this session. */
  start() {
    if (this.started) return;
    this.started = true;
    void this.api.clean.onProgress((p) => this.set((s) => (s.run ? { run: { ...s.run, progress: p } } : {}))).catch(() => {});
    void this.api.list.onDupes((e) => {
      if (e.kind === 'progress') this.set((s) => ({ dupes: { ...s.dupes, phase: 'run', progress: e.data } }));
      else if (e.kind === 'done') this.set((s) => ({ dupes: { ...s.dupes, phase: 'done', result: e.data, picks: NONE, progress: null } }));
      else this.set((s) => ({ dupes: { ...s.dupes, phase: e.data.code === 'cancelled' ? (s.dupes.result ? 'done' : 'idle') : 'error', error: e.data.code === 'cancelled' ? null : e.data.message, progress: null } }));
    }).catch(() => {});
    this.loadRules();
    this.api.list.dupesResult().then((r) => { if (r && this.state.dupes.phase === 'idle') this.set((s) => ({ dupes: { ...s.dupes, phase: 'done', result: r, picks: NONE } })); }, () => {});
  }
  loadRules() { this.api.clean.rules().then((rules) => this.set({ rules }), (e) => console.warn('clean_rules', e)); }

  // ---------------------------------------------------------------- one-click
  loadItems(driveId: string, force = false) {
    const key = this.keyOf(driveId), cur = this.state.one[driveId];
    if (!force && cur?.key === key && (cur.items || cur.error === null)) return;
    this.set((s) => ({ one: { ...s.one, [driveId]: { key, items: cur?.key === key ? cur.items : null, error: null, picks: cur?.picks ?? NONE, checking: false } } }));
    this.api.clean.items(driveId).then((items) => {
      if (this.keyOf(driveId) !== key) return;
      this.set((s) => ({ one: { ...s.one, [driveId]: { key, items, error: null, picks: defaults(items), checking: false } } }));
    }, (e) => this.set((s) => ({ one: { ...s.one, [driveId]: { key, items: null, error: errText(e), picks: NONE, checking: false } } })));
  }
  private setOne(driveId: string, fn: (o: OneClick) => Partial<OneClick>) {
    this.set((s) => { const o = s.one[driveId]; return o ? { one: { ...s.one, [driveId]: { ...o, ...fn(o) } } } : {}; });
  }
  setPicks(driveId: string, picks: ReadonlySet<string>) { this.setOne(driveId, () => ({ picks })); }
  toggle(driveId: string, id: string) { this.setOne(driveId, (o) => ({ picks: toggleItem(o.items ?? [], o.picks, id) })); }
  toggleGroup(driveId: string, g: CleanGroup) { this.setOne(driveId, (o) => ({ picks: toggleGroup(o.items ?? [], o.picks, g) })); }
  /** RECHECK: asks again who holds the in-use items. */
  async recheck(driveId: string) {
    const o = this.state.one[driveId];
    const ids = (o?.items ?? []).filter((i) => i.inUse).map((i) => i.id);
    if (!o || !ids.length) return;
    this.setOne(driveId, () => ({ checking: true }));
    try {
      const res = await this.api.clean.check(ids);
      this.setOne(driveId, (cur) => ({ ...applyCheck(cur.items ?? [], cur.picks, res), checking: false }));
      const free = res.filter((r) => !r.inUse).length;
      this.disk.notify(free ? `${free} 项已经没人在用了` : '还在用', free ? 'ok' : 'bad');
    } catch (e) {
      this.setOne(driveId, () => ({ checking: false }));
      this.disk.notify(`查不了：${errText(e)}`, 'bad');
    }
  }
  async run(driveId: string) {
    const o = this.state.one[driveId];
    if (!o?.items || this.state.run) return;
    const items = o.items, ids = picked(items, o.picks).map((i) => i.id);
    if (!ids.length) return;
    const t0 = Date.now();
    this.set({ run: { driveId, progress: null, startedAt: t0 }, report: null, shut: {} });
    try {
      const report = await this.api.clean.run(driveId, ids);
      this.set({ run: null, report: { driveId, report, items, at: Date.now(), tookMs: Date.now() - t0, ids } });
      this.disk.changed(driveId, report.summary);
      this.loadItems(driveId);
    } catch (e) {
      this.set({ run: null });
      this.disk.notify(`没清成：${errText(e)}`, 'bad');
    }
  }
  dismissReport() { this.set({ report: null, shut: {} }); }
  setShut(g: CleanGroup, shut: boolean) { this.set((s) => ({ shut: { ...s.shut, [g]: shut } })); }
  openWindows() { this.api.clean.openWindows().catch((e) => this.disk.notify(`打不开 Windows 设置：${errText(e)}`, 'bad')); }

  // ---------------------------------------------------------------- BIG · INSTALLERS · LEFTOVERS · SYSTEM
  loadList(kind: 'big' | 'packs' | 'left' | 'sys', driveId: string) {
    const key = this.keyOf(driveId), cur = this.state[kind][driveId];
    if (cur?.key === key && (cur.data || cur.error === null)) return;
    const put = (v: Loaded<unknown>) => this.set((s) => ({ [kind]: { ...s[kind], [driveId]: v } }) as Partial<CleanState>);
    put({ key, data: cur?.key === key ? cur.data : null, error: null });
    const p: Promise<unknown> = kind === 'sys' ? this.api.list.system(driveId)
      : kind === 'left' ? this.api.list.leftovers(driveId) : this.api.list[kind](driveId, LIST_LIMIT);
    p.then((data) => {
      if (this.keyOf(driveId) !== key) return;
      put({ key, data, error: null });
      if (kind !== 'sys') this.set((s) => ({ listPicks: { ...s.listPicks, [`${kind}:${driveId}`]: NONE } }));
    }, (e) => put({ key, data: null, error: errText(e) }));
  }
  listPicks(kind: PickList, driveId: string) { return this.state.listPicks[`${kind}:${driveId}`] ?? NONE; }
  toggleRow(kind: PickList, driveId: string, k: string) {
    const next = new Set(this.listPicks(kind, driveId));
    if (!next.delete(k)) next.add(k);
    this.set((s) => ({ listPicks: { ...s.listPicks, [`${kind}:${driveId}`]: next } }));
  }

  // ---------------------------------------------------------------- duplicates
  async dupesStart(driveIds: string[]) {
    this.set((s) => ({ dupes: { ...s.dupes, phase: 'run', progress: null, error: null, drives: driveIds } }));
    try {
      const r = await this.api.list.dupesStart(driveIds);
      if (!r.started) this.disk.notify('已经在找了', 'bad');
    } catch (e) {
      this.set((s) => ({ dupes: { ...s.dupes, phase: 'error', error: errText(e) } }));
    }
  }
  dupesCancel() { void this.api.list.dupesCancel(); }
  toggleCopy(gi: number, k: string) {
    const d = this.state.dupes, g = d.result?.groups[gi];
    const c = g?.copies.find((x) => copyKey(x) === k);
    if (!g || !c) return;
    this.set({ dupes: { ...d, picks: toggleCopy(g, d.picks, c) } });
  }

  // ---------------------------------------------------------------- to the Recycle Bin
  /** RECYCLE on BIG / INSTALLERS / DUPES: one Windows operation for all checked rows. */
  async recycle(items: { driveId: string; nodeId: number }[]) {
    if (!items.length) return;
    try {
      const r = await this.api.item.recycleMany(items);
      for (const d of new Set(r.done.map((x) => x.driveId))) this.disk.changed(d, null);
      const left = r.skipped.length ? `，${r.skipped.length} 个没移（${[...new Set(r.skipped.map((x) => SKIP_ZH[x.reason]))].join('、')}）` : '';
      this.disk.notify(`已移到回收站 · ${formatSize(r.removedBytes)}${left}`, r.done.length ? 'ok' : 'bad');
      const gone = new Set(r.done.map(copyKey));
      if (this.state.dupes.result && gone.size) {
        const res = await this.api.list.dupesResult().catch(() => null);
        const result = res ?? this.state.dupes.result;
        this.set((s) => ({ dupes: { ...s.dupes, result, picks: fixPicks(result.groups, new Set([...s.dupes.picks].filter((k) => !gone.has(k)))) } }));
      }
      this.set((s) => ({ listPicks: Object.fromEntries(Object.entries(s.listPicks).map(([k, v]) => [k, new Set([...v].filter((x) => !gone.has(x)))])) }));
    } catch (e) {
      const err = e as CmdError;
      this.disk.notify(err?.code === 'cancelled' ? '你取消了' : `没移成：${errText(e)}`, 'bad');
      throw e;
    }
  }
}

export const SKIP_ZH: Record<string, string> = { inUse: '在用', protected: '受保护', private: '隐私', gone: '没了', failed: '失败' };

export function useClean<T>(store: CleanStore, pick: (s: CleanState) => T): T {
  return useSyncExternalStore(store.subscribe, () => pick(store.get()));
}
