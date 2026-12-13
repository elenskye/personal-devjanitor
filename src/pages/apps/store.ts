// APPS' state outside React (like EnvStore / CleanStore): the list, what is checked, the uninstall queue, the leftovers it found.
// The queue runs on the Rust side (apps_uninstall answers when the last app ended); apps://step says where each one is.
import { useSyncExternalStore } from 'react';
import type { Api, AppAt, AppKind, AppRow, AppsReport, AppStep, CmdError, Residue } from '../../api/types';
import { formatSize } from '../../lib/size';
import { SKIP_ZH } from '../clean/store';
import type { DiskStore } from '../disk/store';

export type Sort = 'size' | 'opened' | 'name';
export type Filter = 'all' | Exclude<AppKind, 'component'>;

/** One app of the queue, or an entry that was cleared (`cleared`: where its backup is). */
export interface Step { id: string; name: string; at: AppAt | 'wait' | 'cleared'; detail: string | null }

export interface AppsState {
  report: AppsReport | null;
  loading: boolean;
  error: string | null;
  query: string;
  filter: Filter;
  sort: Sort;
  /** The COMPONENTS group is open. */
  parts: boolean;
  picks: ReadonlySet<string>;
  running: boolean;
  /** STOP was clicked / NEXT was clicked for this app. */
  stopping: boolean;
  nexting: string | null;
  steps: readonly Step[];
  residues: readonly Residue[];
  resPicks: ReadonlySet<string>;
}

const NONE: ReadonlySet<string> = new Set();
const errText = (e: unknown) => (e && typeof e === 'object' && 'message' in e ? String((e as CmdError).message) : String(e));
const LIVE: readonly Step['at'][] = ['open', 'handed', 'closing'];
export const isLive = (s: Step) => LIVE.includes(s.at);

/** The rows of one view: largest first · by name · longest not opened first (no record: at the end). */
export function rowsOf(apps: readonly AppRow[], o: { query: string; filter: Filter; sort: Sort; parts: boolean }): AppRow[] {
  const q = o.query.trim().toLowerCase();
  const name = (a: AppRow, b: AppRow) => a.name.localeCompare(b.name, 'zh');
  const by: Record<Sort, (a: AppRow, b: AppRow) => number> = {
    size: (a, b) => (b.bytes ?? -1) - (a.bytes ?? -1) || name(a, b),
    opened: (a, b) => (a.opened ?? Infinity) - (b.opened ?? Infinity) || name(a, b),
    name,
  };
  return apps
    .filter((a) => (a.kind === 'component') === o.parts && (o.parts || o.filter === 'all' || a.kind === o.filter)
      && (!q || a.name.toLowerCase().includes(q) || !!a.publisher?.toLowerCase().includes(q)))
    .sort((a, b) => { const d = by[o.sort](a, b); return Number.isNaN(d) ? name(a, b) : d; });
}

export class AppsStore {
  private state: AppsState = {
    report: null, loading: false, error: null, query: '', filter: 'all', sort: 'size', parts: false, picks: NONE,
    running: false, stopping: false, nexting: null, steps: [], residues: [], resPicks: NONE,
  };
  private subs = new Set<() => void>();
  private seq = 0;
  private started = false;

  constructor(readonly api: Api, readonly disk: DiskStore) {}

  get = () => this.state;
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn); }; };
  private set(patch: Partial<AppsState> | ((s: AppsState) => Partial<AppsState>)) {
    this.state = { ...this.state, ...(typeof patch === 'function' ? patch(this.state) : patch) };
    this.subs.forEach((f) => f());
  }

  /** Once per app: the queue's events. */
  start() {
    if (this.started) return;
    this.started = true;
    this.api.apps.onStep((s) => this.onStep(s)).catch((e) => console.warn('apps://step', e));
  }

  /** (Re)reads the list; not while the queue runs (its end does). */
  load() {
    if (this.state.running) return;
    const n = ++this.seq;
    this.set({ loading: true, error: null });
    this.api.apps.list().then((report) => {
      if (n !== this.seq) return;
      const ok = new Set(report.apps.filter((a) => !a.broken).map((a) => a.id));
      this.set((s) => ({ report, loading: false, picks: new Set([...s.picks].filter((id) => ok.has(id))) }));
    }, (e) => { if (n === this.seq) this.set({ loading: false, error: errText(e) }); });
  }

  view(patch: Partial<Pick<AppsState, 'query' | 'filter' | 'sort' | 'parts'>>) { this.set(patch); }
  toggle(id: string) { if (!this.state.running) this.set((s) => ({ picks: flip(s.picks, id) })); }
  toggleResidue(id: string) { this.set((s) => ({ resPicks: flip(s.resPicks, id) })); }

  private onStep(e: AppStep) {
    this.set((s) => ({
      steps: s.steps.map((x) => (x.id === e.id ? { ...x, at: e.at, detail: e.detail } : x)),
      nexting: s.nexting === e.id && !LIVE.includes(e.at) ? null : s.nexting,
    }));
  }

  /** UNINSTALL: these, one after another, in the order they are shown. */
  async uninstall(apps: readonly AppRow[]) {
    if (this.state.running || !apps.length) return;
    this.set((s) => ({ running: true, stopping: false, nexting: null, steps: apps.map((a) => ({ id: a.id, name: a.name, at: 'wait', detail: null })), residues: s.residues }));
    try {
      const r = await this.api.apps.uninstall(apps.map((a) => a.id));
      for (const s of r.steps) this.onStep(s);
      const done = new Set(r.steps.filter((s) => s.at === 'done').map((s) => s.id));
      this.set((s) => ({ running: false, picks: new Set([...s.picks].filter((id) => !done.has(id))) }));
      this.addResidues(r.residues);
      this.touched(apps.filter((a) => done.has(a.id)).flatMap((a) => [a.path ?? 'C:', 'C:']), true);
    } catch (e) {
      this.set({ running: false, steps: [] });
      this.disk.notify(`没开始卸：${errText(e)}`, 'bad');
    }
    this.load();
  }
  next() {
    const on = this.state.steps.find(isLive);
    if (!on) return;
    this.set({ nexting: on.id });
    void this.api.apps.next(on.id);
  }
  stop() { this.set({ stopping: true }); void this.api.apps.stop(); }

  /** CLEAR: a broken app's entry leaves Windows' list. */
  async forget(a: AppRow) {
    try {
      const r = await this.api.apps.forget(a.id);
      this.set((s) => ({ steps: [...s.steps.filter((x) => x.id !== a.id), { id: a.id, name: a.name, at: 'cleared', detail: r.backup }] }));
      this.addResidues(r.residues);
      this.load();
    } catch (e) {
      const err = e as CmdError;
      this.disk.notify(err?.code === 'uacDenied' ? '没给管理员权限，没清' : err?.code === 'gone' ? '这条记录已经不在了' : `没清成：${errText(e)}`, 'bad');
      this.load();
      throw e;
    }
  }

  private addResidues(more: readonly Residue[]) {
    this.set((s) => {
      const had = new Set(s.residues.map((r) => r.id));
      const add = more.filter((r) => !had.has(r.id));
      return { residues: [...s.residues, ...add], resPicks: new Set([...s.resPicks, ...add.filter((r) => r.sure && !r.saves).map((r) => r.id)]) };
    });
  }
  /** RECYCLE: the checked leftovers to the Recycle Bin. */
  async recycle() {
    const { residues, resPicks } = this.state;
    const chosen = residues.filter((r) => resPicks.has(r.id));
    if (!chosen.length) return;
    this.disk.hold(true);
    try {
      const r = await this.api.apps.recycle(chosen.map((x) => x.id));
      const out = new Set([...r.done, ...r.skipped.filter((x) => x.reason === 'gone').map((x) => x.id)]);
      this.set((s) => ({ residues: s.residues.filter((x) => !out.has(x.id)), resPicks: new Set([...s.resPicks].filter((id) => !out.has(id))) }));
      const left = r.skipped.length ? `，${r.skipped.length} 个没移（${[...new Set(r.skipped.map((x) => SKIP_ZH[x.reason]))].join('、')}）` : '';
      this.disk.notify(`已移到回收站 · ${formatSize(r.removedBytes)}${left}`, r.done.length ? 'ok' : 'bad');
      this.touched(chosen.filter((x) => r.done.includes(x.id)).map((x) => x.path), false);
    } catch (e) {
      this.disk.notify((e as CmdError)?.code === 'cancelled' ? '你取消了' : `没移成：${errText(e)}`, 'bad');
      throw e;
    } finally {
      this.disk.hold(false);
    }
  }

  /** The drives of these paths changed; `rescan`: more than the paths may have (an uninstaller ran). */
  private touched(paths: readonly string[], rescan: boolean) {
    const ids = [...new Set(paths.map((p) => p.slice(0, 2).toUpperCase()))].filter((d) => this.disk.get().summaries[d]);
    for (const d of ids) this.disk.changed(d, null);
    if (rescan) void this.disk.refresh(ids);
  }

  dismiss() { if (!this.state.running) this.set({ steps: [] }); }
  dismissResidues() { this.set({ residues: [], resPicks: NONE }); }
}

function flip(s: ReadonlySet<string>, id: string): ReadonlySet<string> {
  const n = new Set(s);
  if (!n.delete(id)) n.add(id);
  return n;
}

export function useApps<T>(store: AppsStore, pick: (s: AppsState) => T): T {
  return useSyncExternalStore(store.subscribe, () => pick(store.get()));
}
