// DISK's state in one place, outside React: which drive is shown, scans (running, failed, finished) and each drive's
// view (drill root, selection, open folders, search, type highlight). Lives as long as the app, so switching pages or
// drives keeps every drive's view. Nothing here is persisted (settings stay as they are).
import { useSyncExternalStore } from 'react';
import type { Api, Cat, CmdError, Drive, Mode, NodeInfo, ScanEvent, ScanProgress, ScanSummary, TrashCard, SearchResult, SortKey } from '../../api/types';
import { formatSize } from '../../lib/size';
import type { Look } from './mapDraw';

export type Sel = { kind: 'node'; id: number } | { kind: 'gap' };
export interface Run { driveId: string; progress: ScanProgress | null; startedAt: number; restart?: boolean }
export interface Fail { driveId: string; code: string; message: string; frac: number | null; source: 'mft' | 'walk' }
export interface SearchState { text: string; result: SearchResult | null; busy: boolean }
export interface TypeLit { cat: Cat; ext: string; lit: ReadonlySet<number> }
export interface View {
  root: number;
  sel: Sel | null;
  /** Of the selected node: path, chain, row (strip and map highlight). */
  selInfo: NodeInfo | null;
  expanded: ReadonlySet<number>;
  search: SearchState | null;
  types: TypeLit | null;
  /** Bumped to ask the tree to scroll the selection into view (map click, search hit). */
  locate: number;
}
export interface Toast { id: number; text: string; tone: 'ok' | 'bad' }
export interface DiskState {
  loaded: boolean;
  mode: Mode | null;
  drives: Drive[];
  current: string | null;
  picked: ReadonlySet<string>;
  /** The first-open picker is shown for the current drive even though another drive has a scan. */
  picker: boolean;
  summaries: Readonly<Record<string, ScanSummary>>;
  run: Run | null;
  queue: readonly string[];
  fails: Readonly<Record<string, Fail>>;
  /** Bumped when a drive's tree changed (rescan, recycle): maps and tree pages refetch. */
  version: Readonly<Record<string, number>>;
  views: Readonly<Record<string, View>>;
  sort: SortKey; desc: boolean;
  sizeMode: 'alloc' | 'len';
  wide: boolean;
  treeOpen: boolean;
  /** The map's colours: by category or by what can be cleaned (the legend bar's TYPE / CLEAN). */
  look: Look;
  toast: Toast | null;
}

export const freshView = (): View => ({ root: 0, sel: null, selInfo: null, expanded: new Set(), search: null, types: null, locate: 0 });

/** Scan progress 0…1: bytes / the volume's used bytes, else done / total. */
export function progressFrac(p: ScanProgress | null, used: number | null | undefined): number {
  if (!p) return 0;
  if (p.phase === 'build') return 1; // everything is read; its counts are of the tree being built
  const f = used && used > 0 ? p.bytes / used : p.total > 0 ? p.done / p.total : 0;
  return Math.max(0, Math.min(0.999, f));
}

/** Anything a new scan's ids matter for. */
const holds = (v: View) => v.root !== 0 || v.sel !== null || v.expanded.size > 0;
const defaultDrive = (ds: Drive[]) => (ds.find((d) => d.letter.toUpperCase() === 'C:') ?? ds[0])?.id ?? null;
const errOf = (e: unknown): CmdError => (e && typeof e === 'object' && 'code' in e ? (e as CmdError) : { code: 'io', message: String((e as Error)?.message ?? e) });

export class DiskStore {
  private state: DiskState = {
    loaded: false, mode: null, drives: [], current: null, picked: new Set(), picker: false, summaries: {}, run: null, queue: [], fails: {},
    version: {}, views: {}, sort: 'alloc', desc: true, sizeMode: 'alloc', wide: false, treeOpen: true, look: 'cat', toast: null,
  };
  private subs = new Set<() => void>();
  private started = false;
  private held = false;
  /** How far the tree is scrolled, per drive and the folder it shows; no state, or every scrolled row would redraw the page. */
  private scrolls = new Map<string, { root: number; top: number }>();
  private toastTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(readonly api: Api) {}

  get = () => this.state;
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn); }; };
  private set(patch: Partial<DiskState> | ((s: DiskState) => Partial<DiskState>)) {
    const p = typeof patch === 'function' ? patch(this.state) : patch;
    this.state = { ...this.state, ...p };
    this.subs.forEach((f) => f());
  }
  view(driveId: string | null): View { return (driveId && this.state.views[driveId]) || EMPTY_VIEW; }
  private setView(driveId: string, fn: (v: View) => Partial<View>) {
    this.set((s) => {
      const v = s.views[driveId] ?? freshView();
      return { views: { ...s.views, [driveId]: { ...v, ...fn(v) } } };
    });
  }
  drive(id: string | null) { return this.state.drives.find((d) => d.id === id) ?? null; }

  /** Once per app: drives, mode, stored scans, scan events. */
  start() {
    if (this.started) return;
    this.started = true;
    const api = this.api;
    void api.scan.onEvent((e) => this.onEvent(e)).catch((e) => console.warn('scan events', e));
    void api.agent.onEvent((e) => { if (e.kind === 'card' && e.data.kind === 'trash') this.trashed(e.data); }).catch((e) => console.warn('agent events', e));
    api.appInfo().then((i) => this.set({ mode: i.mode }), (e) => console.warn('app_info', e));
    Promise.all([
      api.drivesList(),
      api.scan.list().then((ls) => Promise.all(ls.map((l) => api.scan.summary(l.driveId)))).catch((e) => { console.warn('scan_list', e); return []; }),
    ]).then(([ds, sums]) => {
      const summaries: Record<string, ScanSummary> = { ...this.state.summaries };
      for (const s of sums) if (s) summaries[s.driveId] = s;
      const cur = this.state.current ?? (this.state.run?.driveId ?? defaultDrive(ds));
      this.set({ drives: ds, summaries, current: cur, picked: new Set(cur ? [cur] : []), loaded: true });
      void this.warm(cur, Object.keys(summaries));
    }, (e) => { console.warn('drives_list', e); this.set({ loaded: true }); });
  }

  /** Summaries come without the trees, which Rust reads from scan.db on first use: the shown drive's now, then the others', so CLEAN, APPS, ENV
   *  and a switch of drives find them there. */
  private async warm(cur: string | null, ids: string[]) {
    for (const id of ids.sort((a, b) => Number(b === cur) - Number(a === cur))) {
      try { await this.api.scan.node(id, 0); } catch (e) {
        if (errOf(e).code === 'notScanned') this.set((s) => ({ summaries: omit(s.summaries, id) })); // its rows don't make a tree: as never scanned
        else console.warn('scan_node', e);
      }
    }
  }

  // ---------------------------------------------------------------- scans
  onEvent(e: ScanEvent) {
    const id = e.data.driveId;
    if (e.kind === 'progress') {
      this.set((s) => ({ run: s.run?.driveId === id ? { ...s.run, progress: e.data } : { driveId: id, progress: e.data, startedAt: Date.now() }, current: s.run?.driveId === id ? s.current : s.current ?? id }));
      return;
    }
    if (e.kind === 'done') { void this.finish(e.data); return; }
    const run = this.state.run?.driveId === id ? this.state.run : null;
    const d = this.drive(id);
    const p = run?.progress ?? null;
    if (e.data.code === 'cancelled') {
      this.set({ run: null, queue: run?.restart ? this.state.queue : [] });
      if (run?.restart) { void this.begin(id); return; }
    } else {
      this.set((s) => ({ run: null, fails: { ...s.fails, [id]: { driveId: id, code: e.data.code, message: e.data.message, frac: p ? progressFrac(p, d?.usedBytes) : null, source: p?.at != null || (d && !d.fast) ? 'walk' : 'mft' } } }));
    }
    this.next();
  }

  /** A scan is in: its summary and the view on it go in together, so a rescan stays in the folder it was in. Node ids are new with every scan;
   *  until Rust has said the new ones the old map stands (`run` too, so nothing is picked by an old id). Moved on meanwhile: asked again. */
  private async finish(sum: ScanSummary) {
    const id = sum.driveId, from = this.state.summaries[id]?.finishedAt;
    let at: View, view: View;
    do {
      at = this.view(id);
      view = from !== undefined && holds(at) ? await this.carried(sum, from, at) : freshView();
    } while (this.view(id) !== at);
    const sc = this.scrolls.get(id);
    if (sc?.root === at.root && (view.root !== 0 || at.root === 0)) sc.root = view.root;
    else this.scrolls.delete(id);
    this.set((s) => ({
      run: null, summaries: { ...s.summaries, [id]: sum }, fails: omit(s.fails, id), version: { ...s.version, [id]: (s.version[id] ?? 0) + 1 },
      views: { ...s.views, [id]: view }, picker: s.current === id ? false : s.picker,
    }));
    this.reloadDrives(); // the chips' used / free
    this.next();
  }
  /** `at`, a view on the scan finished at `from`, on the new scan; the search and the type highlight end with the old one. */
  private async carried(sum: ScanSummary, from: number, at: View): Promise<View> {
    const id = sum.driveId, gap = at.sel?.kind === 'gap' && sum.gapBytes > 0 ? at.sel : null;
    const to = await this.api.scan.carry(id, from, { root: at.root, sel: at.sel?.kind === 'node' ? at.sel.id : null, expanded: [...at.expanded] })
      .catch((e) => { console.warn('scan_carry', e); return null; });
    if (!to) return freshView();
    const info = to.sel === null ? null : await this.api.scan.node(id, to.sel).catch(() => null);
    return { ...freshView(), root: to.root, expanded: new Set(to.expanded), sel: info ? { kind: 'node', id: info.row.id } : gap && !to.root ? gap : null, selInfo: info };
  }

  /** SCAN on the picker: the picked drives one after another. */
  scan(ids: readonly string[]) {
    if (!ids.length) return;
    this.set((s) => ({ queue: [...s.queue, ...ids.filter((i) => !s.queue.includes(i))], picker: false, current: ids[0] }));
    if (!this.state.run) this.next();
  }
  private next() {
    const [id, ...rest] = this.state.queue;
    if (!id || this.state.run || this.held) return;
    this.set({ queue: rest });
    void this.begin(id);
  }
  private async begin(id: string) {
    this.set((s) => ({ run: { driveId: id, progress: null, startedAt: Date.now() }, fails: omit(s.fails, id), current: s.current ?? id }));
    try {
      const r = await this.api.scan.start(id);
      if (!r.started) { this.set({ run: null }); this.notify('另一个扫描还没完', 'bad'); }
    } catch (e) {
      const err = errOf(e);
      this.set((s) => ({ run: null, fails: { ...s.fails, [id]: { driveId: id, code: err.code, message: err.message, frac: null, source: this.drive(id)?.fast ? 'mft' : 'walk' } } }));
      this.next();
    }
  }
  rescan(id: string) { this.scan([id]); }
  /** CLEAN runs: scans wait until it is done, or they would bring back what it has just deleted. */
  hold(on: boolean) { this.held = on; if (!on) this.next(); }
  /** Something outside changed what is on these drives (a command, SLIM): the scanned ones are read again in the background, the shown drive
   *  stays. Never at the price of a Windows question or a slow walk: then it is said instead (`tell`), and RESCAN is the owner's click. */
  async refresh(ids: readonly string[], tell = true) {
    const want = ids.filter((id) => this.state.summaries[id]);
    if (!want.length) return;
    const quiet = await this.api.scan.quiet().catch(() => false);
    const now = want.filter((id) => quiet && this.drive(id)?.fast), not = want.filter((id) => !now.includes(id));
    if (now.length) {
      this.set((s) => ({ queue: [...s.queue, ...now.filter((i) => !s.queue.includes(i))] }));
      if (!this.state.run) this.next();
    }
    if (not.length && tell) this.notify(`${not.join(' ')} 上的大小可能变了，点 RESCAN 再扫一遍`, 'ok');
  }
  dismiss(id: string) { this.set((s) => ({ fails: omit(s.fails, id) })); }
  retry(id: string) { this.scan([id]); }
  stop() { void this.api.scan.cancel(); }
  /** The walk fallback runs: stop it and start again (the MFT path asks for admin once more). */
  rescanAsAdmin() {
    const r = this.state.run;
    if (!r) return;
    this.set({ run: { ...r, restart: true } });
    void this.api.scan.cancel();
  }

  // ---------------------------------------------------------------- drives
  pickDrive = (id: string) => {
    const s = this.state;
    const known = !!s.summaries[id] || s.run?.driveId === id || !!s.fails[id];
    this.set({ current: id, picker: !known, picked: known ? s.picked : new Set([id]) });
  };
  togglePick = (id: string) => this.set((s) => {
    const n = new Set(s.picked);
    if (!n.delete(id)) n.add(id);
    return { picked: n };
  });

  // ---------------------------------------------------------------- view of a drive
  select(driveId: string, sel: Sel | null, locate = false) {
    this.setView(driveId, (v) => ({ sel, selInfo: sel?.kind === 'node' && v.selInfo?.row.id === sel.id ? v.selInfo : null, locate: locate ? v.locate + 1 : v.locate }));
    if (sel?.kind !== 'node') return;
    this.api.scan.node(driveId, sel.id).then((info) => {
      const v = this.view(driveId);
      if (v.sel?.kind === 'node' && v.sel.id === sel.id) this.setView(driveId, () => ({ selInfo: info }));
    }, (e) => { if (errOf(e).code === 'gone') this.setView(driveId, () => ({ sel: null, selInfo: null })); });
  }
  /** Map click: select and open the folders above it in the tree. */
  locate(driveId: string, id: number) {
    this.select(driveId, { kind: 'node', id }, true);
    this.api.scan.node(driveId, id).then((info) => {
      const v = this.view(driveId);
      const at = info.chain.indexOf(v.root);
      if (at < 0) return;
      const above = info.chain.slice(at + 1, -1);
      if (above.every((a) => v.expanded.has(a))) return;
      this.setView(driveId, (w) => ({ expanded: new Set([...w.expanded, ...above]) }));
    }, () => {});
  }
  toggle(driveId: string, id: number, open?: boolean) {
    this.setView(driveId, (v) => {
      const e = new Set(v.expanded);
      if (open ?? !e.has(id)) e.add(id); else e.delete(id);
      return { expanded: e };
    });
  }
  drill(driveId: string, root: number, sel: Sel | null = null) {
    this.setView(driveId, () => ({ root, sel: null, selInfo: null, expanded: new Set(), types: null }));
    if (sel) this.select(driveId, sel);
  }
  /** Up one level: the parent of the drilled folder becomes the root; the folder stays selected. */
  async up(driveId: string) {
    const v = this.view(driveId);
    if (!v.root) return;
    try {
      const info = await this.api.scan.node(driveId, v.root);
      const parent = info.chain[info.chain.length - 2] ?? 0;
      this.drill(driveId, parent, { kind: 'node', id: v.root });
    } catch { this.drill(driveId, 0); }
  }
  setSearch(driveId: string, search: SearchState | null) { this.setView(driveId, () => ({ search })); }
  setTypes(driveId: string, types: TypeLit | null) { this.setView(driveId, () => ({ types })); }
  scrollOf(driveId: string, root: number) { const s = this.scrolls.get(driveId); return s?.root === root ? s.top : 0; }
  keepScroll(driveId: string, root: number, top: number) { this.scrolls.set(driveId, { root, top }); }
  setSort(sort: SortKey, desc: boolean) { this.scrolls.clear(); this.set({ sort, desc }); }
  setSizeMode(sizeMode: 'alloc' | 'len') { this.set((s) => ({ sizeMode, sort: s.sort === 'alloc' || s.sort === 'len' ? sizeMode : s.sort })); }
  setWide(wide: boolean) { this.set({ wide }); }
  setTreeOpen(treeOpen: boolean) { this.set({ treeOpen }); }
  setLook(look: Look) { this.set({ look }); }

  // ---------------------------------------------------------------- changes made elsewhere (CLEAN, settings)
  /** A drive's tree changed outside DISK (a clean run, a recycle of many): the new summary, maps and pages refetch, the chips re-read. */
  changed(driveId: string, summary: ScanSummary | null) {
    this.set((s) => ({ summaries: summary ? { ...s.summaries, [driveId]: summary } : s.summaries, version: { ...s.version, [driveId]: (s.version[driveId] ?? 0) + 1 } }));
    if (!summary) this.api.scan.summary(driveId).then((sm) => { if (sm) this.set((s) => ({ summaries: { ...s.summaries, [driveId]: sm } })); }, () => {});
    this.reloadDrives();
  }
  /** Trash cards at work: once one ends, what it moved is off its drives' trees. */
  private trashing = new Set<string>();
  private trashed(c: TrashCard) {
    if (c.state === 'running') { this.trashing.add(c.id); return; }
    if (!this.trashing.delete(c.id)) return;
    for (const d of new Set(c.items.map((i) => i.driveId))) if (d && this.state.summaries[d]) this.changed(d, null);
  }
  private reloadDrives() { this.api.drivesList().then((drives) => this.set({ drives }), () => {}); }
  /** Settings that decide what is private / cleanable changed: every scanned drive refetches. */
  touchAll() {
    this.set((s) => ({ version: { ...s.version, ...Object.fromEntries(Object.keys(s.summaries).map((id) => [id, (s.version[id] ?? 0) + 1])) } }));
  }

  // ---------------------------------------------------------------- row actions
  async recycle(driveId: string, info: NodeInfo): Promise<void> {
    try {
      const r = await this.api.item.recycle(driveId, info.row.id);
      const parent = info.chain[info.chain.length - 2] ?? 0;
      this.set((s) => ({ summaries: { ...s.summaries, [driveId]: r.summary }, version: { ...s.version, [driveId]: (s.version[driveId] ?? 0) + 1 } }));
      this.select(driveId, parent === this.view(driveId).root ? null : { kind: 'node', id: parent });
      this.notify(`已移到回收站 · ${formatSize(r.removedBytes)}`, 'ok');
    } catch (e) {
      const err = errOf(e);
      if (err.code === 'gone') this.changed(driveId, null);
      this.notify(RECYCLE_ERR[err.code] ?? `没移成：${err.message}`, 'bad');
      throw err;
    }
  }
  async show(driveId: string, id: number) {
    try { await this.api.item.show(driveId, id); } catch (e) { const err = errOf(e); this.notify(err.code === 'gone' ? '它已经不在盘上了' : `打不开资源管理器：${err.message}`, 'bad'); }
  }
  notify(text: string, tone: Toast['tone']) {
    clearTimeout(this.toastTimer);
    this.set({ toast: { id: Date.now(), text, tone } });
    this.toastTimer = setTimeout(() => this.set({ toast: null }), 3500);
  }
}

const RECYCLE_ERR: Record<string, string> = { protected: '受保护的地方，不能移', gone: '它已经不在盘上了', cancelled: '你取消了' };
const EMPTY_VIEW = freshView();
function omit<T>(o: Readonly<Record<string, T>>, k: string): Record<string, T> { const r = { ...o }; delete r[k]; return r; }

export function useDisk<T>(store: DiskStore, pick: (s: DiskState) => T): T {
  return useSyncExternalStore(store.subscribe, () => pick(store.get()));
}
