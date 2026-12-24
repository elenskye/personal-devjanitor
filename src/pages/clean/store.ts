// CLEAN's state outside React (like DiskStore): per drive the one-click items and what is checked, the lists; a running
// clean over the shown drives (one after another) and its report, the duplicate search. Data is keyed by the drive's DISK version, so a rescan, a clean or a
// recycle (which bump it) reloads what is shown. Changes to the tree are passed back to the DiskStore.
import { useSyncExternalStore } from 'react';
import type {
  Api, CleanGroup, CleanItem, CleanProgress, CleanReport, CleanRule, CmdError, DupeProgress, DupeResult, Leftover, ListResult, SlimReport, SystemItem,
} from '../../api/types';
import { errText } from '../../lib/errors';
import { formatSize, formatTook } from '../../lib/size';
import type { DiskStore } from '../disk/store';
import { applyCheck, carried, copyKey, editsOf, type Edits, fixPicks, merge, mergedId, picked, splitId, toggleCopy, toggleGroup, toggleItem } from './select';

export type View = 'one' | 'big' | 'dupes' | 'packs' | 'left' | 'sys';
type PickList = 'big' | 'packs' | 'left';
const LIST_LIMIT = 500;

export interface OneClick { key: string; items: CleanItem[] | null; error: string | null; picks: ReadonlySet<string>; checking: boolean; /** The owner's changes to the checks of the lists before this one. */ edits: Edits; /** The scan the items come from. */ scannedAt: number }
export interface Loaded<T> { key: string; data: T | null; error: string | null }
/** One run: a part per drive cleaned; `items` (merged ids) as they were before. */
export interface Report { parts: { driveId: string; report: CleanReport }[]; items: CleanItem[]; at: number; tookMs: number }
interface Dupes { phase: 'idle' | 'run' | 'done' | 'error'; progress: DupeProgress | null; result: DupeResult | null; picks: ReadonlySet<string>; error: string | null; drives: string[] }

/** What a SLIM came to. It is judged by WinSxS's own size (the drive's free space moves with whatever else writes to it):
 *  `before` from the scan it started on, `after` from the first scan newer than `scannedAt` (null until that one is in). */
export interface Slimmed extends SlimReport { driveId: string; before: number; after: number | null; scannedAt: number }
/** SLIM on WinSxS: the run (percent: null until DISM says one), what the last one of this session came to. */
interface Slim { run: { percent: number | null; stopping: boolean } | null; last: Slimmed | null; error: string | null }

export interface CleanState {
  rules: CleanRule[] | null;
  one: Readonly<Record<string, OneClick>>;
  big: Readonly<Record<string, Loaded<ListResult>>>;
  packs: Readonly<Record<string, Loaded<ListResult>>>;
  sys: Readonly<Record<string, Loaded<SystemItem[]>>>;
  left: Readonly<Record<string, Loaded<Leftover[]>>>;
  /** Checked rows of BIG / INSTALLERS / LEFTOVERS (`drive:node`), per list and drive. */
  listPicks: Readonly<Record<string, ReadonlySet<string>>>;
  /** `done` / `freed`: what the drives before the current one came to. */
  run: { driveIds: string[]; progress: CleanProgress | null; startedAt: number; total: number; done: number; freed: number } | null;
  report: Report | null;
  /** Done view: groups opened / shut by hand (the default: open when something is checked). */
  shut: Readonly<Record<string, boolean>>;
  dupes: Dupes;
  slim: Slim;
}

const winsxsSize = (items: readonly SystemItem[] | null | undefined) => items?.find((s) => s.kind === 'winsxs')?.bytes;

const NONE: ReadonlySet<string> = new Set();

export class CleanStore {
  private state: CleanState = {
    rules: null, one: {}, big: {}, packs: {}, sys: {}, left: {}, listPicks: {}, run: null, report: null, shut: {},
    dupes: { phase: 'idle', progress: null, result: null, picks: NONE, error: null, drives: [] },
    slim: { run: null, last: null, error: null },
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
    void this.api.clean.onProgress((p) => this.set((s) => (s.run
      ? { run: { ...s.run, progress: { ...p, done: s.run.done + p.done, total: s.run.total, freedBytes: s.run.freed + p.freedBytes } } } : {}))).catch(() => {});
    void this.api.clean.onSlim(({ percent }) => this.set((s) => (s.slim.run ? { slim: { ...s.slim, run: { ...s.slim.run, percent } } } : {}))).catch(() => {});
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
    const edits = cur?.items ? editsOf(cur.items, cur.picks, cur.edits) : cur?.edits ?? {}, scannedAt = this.disk.get().summaries[driveId]?.finishedAt ?? 0;
    this.set((s) => ({ one: { ...s.one, [driveId]: { key, items: cur?.key === key ? cur.items : null, error: null, picks: cur?.picks ?? NONE, checking: false, edits, scannedAt } } }));
    this.api.clean.items(driveId).then((items) => {
      if (this.keyOf(driveId) !== key) return;
      this.set((s) => ({ one: { ...s.one, [driveId]: { key, items, error: null, picks: carried(items, edits), checking: false, edits, scannedAt } } }));
    }, (e) => this.set((s) => ({ one: { ...s.one, [driveId]: { key, items: null, error: errText(e), picks: NONE, checking: false, edits, scannedAt } } })));
  }
  private setOne(driveId: string, fn: (o: OneClick) => Partial<OneClick>) {
    this.set((s) => { const o = s.one[driveId]; return o ? { one: { ...s.one, [driveId]: { ...o, ...fn(o) } } } : {}; });
  }
  setPicks(driveId: string, picks: ReadonlySet<string>) { this.setOne(driveId, () => ({ picks })); }
  private merged(driveIds: readonly string[]) { return merge(driveIds.flatMap((driveId) => { const o = this.state.one[driveId]; return o ? [{ driveId, ...o }] : []; })); }
  /** A row of the shown list (`mergedId`). */
  toggle(key: string) { const [d, id] = splitId(key); this.setOne(d, (o) => ({ picks: toggleItem(o.items ?? [], o.picks, id) })); }
  toggleGroup(driveIds: readonly string[], g: CleanGroup) {
    const m = this.merged(driveIds), next = toggleGroup(m.items, m.picks, g);
    for (const d of driveIds) this.setOne(d, (o) => ({ picks: new Set((o.items ?? []).filter((i) => next.has(mergedId(d, i.id))).map((i) => i.id)) }));
  }
  /** RECHECK: asks again who holds the in-use items. */
  async recheck(driveIds: readonly string[]) {
    const busy = driveIds.flatMap((d) => { const ids = (this.state.one[d]?.items ?? []).filter((i) => i.inUse).map((i) => i.id); return ids.length ? [{ d, ids }] : []; });
    if (!busy.length) return;
    let free = 0;
    for (const { d } of busy) this.setOne(d, () => ({ checking: true }));
    try {
      for (const { d, ids } of busy) {
        const res = await this.api.clean.check(d, ids);
        this.setOne(d, (cur) => applyCheck(cur.items ?? [], cur.picks, res));
        free += res.filter((r) => !r.inUse).length;
      }
      this.disk.notify(free ? `${free} 项已经没人在用了` : '还在用', free ? 'ok' : 'bad');
    } catch (e) {
      this.disk.notify(`查不了：${errText(e)}`, 'bad');
    }
    for (const { d } of busy) this.setOne(d, () => ({ checking: false }));
  }
  /** CLEAN: the shown drives one after another; a drive that fails is named, the others still run. */
  async run(driveIds: readonly string[]) {
    if (this.state.run) return;
    const jobs = driveIds.flatMap((d) => { const o = this.state.one[d]; const ids = picked(o?.items ?? [], o?.picks ?? NONE).map((i) => i.id); return ids.length ? [{ d, ids, scannedAt: o!.scannedAt }] : []; });
    if (!jobs.length) return;
    const scanning = this.disk.get().run?.driveId;
    if (jobs.some((j) => j.d === scanning)) { this.disk.notify(`正在重扫 ${scanning}，扫完再清`, 'bad'); return; }
    this.disk.hold(true);
    const t0 = Date.now(), items = this.merged(driveIds).items;
    this.set({ run: { driveIds: jobs.map((j) => j.d), progress: null, startedAt: t0, total: jobs.reduce((a, j) => a + j.ids.length, 0), done: 0, freed: 0 }, report: null, shut: {} });
    const parts: Report['parts'] = [];
    for (const { d, ids, scannedAt } of jobs) {
      try {
        const report = await this.api.clean.run(d, ids, scannedAt);
        parts.push({ driveId: d, report });
        // what was added to the defaults was for this time; what was taken out stays out
        this.setOne(d, (o) => {
          const picks = new Set([...o.picks].filter((id) => o.items?.some((i) => i.id === id && i.defaultOn)));
          return { picks, edits: Object.fromEntries(Object.entries(o.edits).filter(([, on]) => !on)) };
        });
        this.disk.changed(d, report.summary);
      } catch (e) {
        this.disk.notify(`${jobs.length > 1 ? `${d} ` : ''}没清成：${errText(e)}`, 'bad');
      }
      this.set((s) => (s.run ? { run: { ...s.run, done: s.run.done + ids.length, freed: parts.reduce((a, p) => a + p.report.freedBytes, 0) } } : {}));
    }
    this.set({ run: null, report: parts.length ? { parts, items, at: Date.now(), tookMs: Date.now() - t0 } : null });
    for (const p of parts) this.loadItems(p.driveId);
    this.disk.hold(false);
  }
  dismissReport() { this.set({ report: null, shut: {} }); }
  setShut(g: CleanGroup, shut: boolean) { this.set((s) => ({ shut: { ...s.shut, [g]: shut } })); }

  // ---------------------------------------------------------------- BIG · INSTALLERS · LEFTOVERS · SYSTEM
  loadList(kind: 'big' | 'packs' | 'left' | 'sys', driveId: string) {
    const key = this.keyOf(driveId), cur = this.state[kind][driveId];
    if (cur?.key === key && (cur.data || cur.error === null)) return;
    // the checks go along to the new list by path: node ids change with every scan
    const rows = (v: unknown) => (Array.isArray(v) ? v : (v as ListResult | null)?.rows ?? []) as { driveId: string; nodeId: number; path: string }[];
    const old = kind === 'sys' ? NONE : this.listPicks(kind, driveId), was = new Set(rows(cur?.data).filter((x) => old.has(copyKey(x))).map((x) => x.path));
    const put = (v: Loaded<unknown>) => this.set((s) => ({ [kind]: { ...s[kind], [driveId]: v } }) as Partial<CleanState>);
    put({ key, data: cur?.key === key ? cur.data : null, error: null });
    const p: Promise<unknown> = kind === 'sys' ? this.api.list.system(driveId)
      : kind === 'left' ? this.api.list.leftovers(driveId) : this.api.list[kind](driveId, LIST_LIMIT);
    p.then((data) => {
      if (this.keyOf(driveId) !== key) return;
      put({ key, data, error: null });
      if (kind === 'sys') this.slimSeen(driveId, data as SystemItem[]);
      else this.set((s) => ({ listPicks: { ...s.listPicks, [`${kind}:${driveId}`]: new Set(rows(data).filter((x) => was.has(x.path)).map(copyKey)) } }));
    }, (e) => put({ key, data: null, error: errText(e) }));
  }
  listPicks(kind: PickList, driveId: string) { return this.state.listPicks[`${kind}:${driveId}`] ?? NONE; }
  isPicked(kind: PickList, x: { driveId: string; nodeId: number }) { return this.listPicks(kind, x.driveId).has(copyKey(x)); }
  toggleRow(kind: PickList, driveId: string, k: string) {
    const next = new Set(this.listPicks(kind, driveId));
    if (!next.delete(k)) next.add(k);
    this.set((s) => ({ listPicks: { ...s.listPicks, [`${kind}:${driveId}`]: next } }));
  }

  // ---------------------------------------------------------------- SLIM
  /** SLIM on a drive's WinSxS; the drive is scanned again afterwards, also after a stop or a failure half-way. */
  async slim(driveId: string) {
    if (this.state.slim.run) return;
    const before = winsxsSize(this.state.sys[driveId]?.data) ?? 0;
    this.set({ slim: { run: { percent: null, stopping: false }, last: null, error: null } });
    try {
      const r = await this.api.clean.slim();
      const scannedAt = this.disk.get().summaries[driveId]?.finishedAt ?? 0;
      await this.disk.refresh([driveId], false); // the rescan is queued before the result shows
      this.set({ slim: { run: null, last: { ...r, driveId, before, after: null, scannedAt }, error: null } });
      this.disk.notify(r.stopped ? '停了' : `WinSxS 瘦完了 · ${formatTook(r.tookMs)}`, 'ok');
    } catch (e) {
      this.set({ slim: { run: null, last: null, error: errText(e) } });
      this.disk.notify(`没瘦成：${errText(e)}`, 'bad');
      void this.disk.refresh([driveId], false);
    }
  }
  /** A drive's system items are in: the last SLIM's `after`, if they are from a scan made since it ended. */
  private slimSeen(driveId: string, items: SystemItem[]) {
    const last = this.state.slim.last, d = this.disk.get();
    if (last?.driveId !== driveId || last.after !== null || d.run?.driveId === driveId || d.queue.includes(driveId)) return;
    if (d.summaries[driveId]?.finishedAt === last.scannedAt) return;
    this.set({ slim: { ...this.state.slim, last: { ...last, after: winsxsSize(items) ?? 0 } } });
  }
  slimStop() {
    this.set((s) => (s.slim.run ? { slim: { ...s.slim, run: { ...s.slim.run, stopping: true } } } : {}));
    void this.api.clean.slimStop();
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
  /** The scans changed: the result in their ids, without what is gone. The checks go along by path. */
  async dupesSync() {
    if (!this.state.dupes.result) return;
    const now = await this.api.list.dupesResult().catch(() => null);
    this.set((s) => {
      const old = s.dupes.result;
      if (!now || !old) return {};
      const on = new Set(old.groups.flatMap((g) => g.copies.filter((c) => s.dupes.picks.has(copyKey(c))).map((c) => c.path)));
      const picks = new Set(now.groups.flatMap((g) => g.copies.filter((c) => on.has(c.path)).map(copyKey)));
      return { dupes: { ...s.dupes, result: now, picks: fixPicks(now.groups, picks) } };
    });
  }
  toggleCopy(gi: number, k: string) {
    const d = this.state.dupes, g = d.result?.groups[gi];
    const c = g?.copies.find((x) => copyKey(x) === k);
    if (!g || !c) return;
    this.set({ dupes: { ...d, picks: toggleCopy(g, d.picks, c) } });
  }

  // ---------------------------------------------------------------- to the Recycle Bin
  /** RECYCLE on BIG / INSTALLERS / DUPES: one Windows operation for all checked rows. */
  async recycle(items: { driveId: string; nodeId: number; path: string }[]) {
    if (!items.length) return;
    try {
      const r = await this.api.item.recycleMany(items);
      for (const d of new Set(r.done.map((x) => x.driveId))) this.disk.changed(d, null);
      const left = r.skipped.length ? `，${r.skipped.length} 个没移（${[...new Set(r.skipped.map((x) => SKIP_ZH[x.reason]))].join('、')}）` : '';
      this.disk.notify(`已移到回收站 · ${formatSize(r.removedBytes)}${left}`, r.done.length ? 'ok' : 'bad');
      const gone = new Set(r.done.map(copyKey));
      await this.dupesSync();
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
