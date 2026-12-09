// ENV's state outside React (like DiskStore / CleanStore): the report, a load in flight, the selected row.
// The report is read-only data: reloaded when a scan changes what the sizes come from; the old one stays on screen meanwhile.
import { useSyncExternalStore } from 'react';
import type { Api, CmdError, EnvRef, EnvReport } from '../../api/types';

/** What the strip shows for the selected row (looked up in the report by path, so a reload refreshes it). */
export interface EnvSel { path: string; bytes: number | null; old: boolean; ref: EnvRef | null }

export function findSel(report: EnvReport | null, path: string | null): EnvSel | null {
  if (!report || !path) return null;
  for (const g of report.groups) for (const t of g.tools) {
    const v = t.versions.find((x) => x.path === path);
    if (v) return { path, bytes: v.bytes, old: v.old, ref: v.ref };
    const d = t.data.find((x) => x.path === path);
    if (d) return { path, bytes: d.bytes, old: false, ref: d.ref };
  }
  const u = report.unknown.find((x) => x.path === path);
  return u ? { path, bytes: u.bytes, old: false, ref: u.ref } : null;
}

export interface EnvState {
  report: EnvReport | null;
  loading: boolean;
  error: string | null;
  /** Path of the selected row. */
  sel: string | null;
}

const errText = (e: unknown) => (e && typeof e === 'object' && 'message' in e ? String((e as CmdError).message) : String(e));

export class EnvStore {
  private state: EnvState = { report: null, loading: false, error: null, sel: null };
  private subs = new Set<() => void>();
  private seq = 0;

  constructor(readonly api: Api) {}

  get = () => this.state;
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn); }; };
  private set(patch: Partial<EnvState>) {
    this.state = { ...this.state, ...patch };
    this.subs.forEach((f) => f());
  }

  /** (Re)reads the report. A newer call wins over an older one still in flight. */
  load() {
    const n = ++this.seq;
    this.set({ loading: true, error: null });
    this.api.env.report().then((report) => {
      if (n !== this.seq) return;
      this.set({ report, loading: false, error: null, sel: findSel(report, this.state.sel) ? this.state.sel : null });
    }, (e) => { if (n === this.seq) this.set({ loading: false, error: errText(e) }); });
  }

  select(sel: string | null) { this.set({ sel }); }
}

export function useEnv<T>(store: EnvStore, pick: (s: EnvState) => T): T {
  return useSyncExternalStore(store.subscribe, () => pick(store.get()));
}
