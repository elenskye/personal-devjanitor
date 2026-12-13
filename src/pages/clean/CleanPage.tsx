// CLEAN: the rail (ONE-CLICK · BIG · DUPES · INSTALLERS · LEFTOVERS · SYSTEM) and the chosen view, for C: or for all the other
// drives at once (the top bar's two chips). Works from each drive's latest scan; drives without one are named under the rail
// with a SCAN button. The view lives in the hash (#/clean/dupes) so a reload
// or a screenshot lands on it.
import { useCallback, useEffect, useMemo, useState } from 'react';
import type { Drive, Settings } from '../../api/types';
import { scopeDrives } from '../../lib/drives';
import { ScanMeta } from '../disk/ScanMeta';
import { useDisk, type DiskStore } from '../disk/store';
import { applyDemo, applyDupesDemo } from './demo';
import { DupesView, FileListView, LeftoversView, SystemView } from './Lists';
import { OneClick } from './OneClick';
import { Rail } from './Rail';
import { useClean, type CleanState, type CleanStore, type View } from './store';
import './clean.css';

const VIEWS: readonly View[] = ['one', 'big', 'dupes', 'packs', 'left', 'sys'];
export const viewFromHash = (hash: string): View => {
  const v = hash.replace(/^#\/?/, '').split('/')[1] as View;
  return VIEWS.includes(v) ? v : 'one';
};

function useView(): [View, (v: View) => void] {
  const [view, setView] = useState<View>(() => viewFromHash(window.location.hash));
  useEffect(() => {
    const on = () => setView(viewFromHash(window.location.hash));
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);
  const go = useCallback((v: View) => {
    const h = v === 'one' ? '#/clean' : `#/clean/${v}`;
    if (window.location.hash !== h) window.history.replaceState(null, '', h);
    setView(v);
  }, []);
  return [view, go];
}

/** The shown drives without a scan: what each is doing, SCAN. */
function Unscanned({ disk, drives }: { disk: DiskStore; drives: Drive[] }) {
  const running = useDisk(disk, (s) => s.run?.driveId);
  const queue = useDisk(disk, (s) => s.queue);
  const fails = useDisk(disk, (s) => s.fails);
  return (
    <div className="dj-cl-miss" role="group" aria-label="还没扫的盘">
      {drives.map((d) => {
        const busy = running === d.id ? '正在扫' : queue.includes(d.id) ? '排着队' : null;
        return (
          <p key={d.id}><span className="dj-code">{d.letter}</span><span className="t-small">{busy ?? (fails[d.id] ? '没扫成' : '还没扫')}</span>
            {!busy && <button type="button" className="pk-btn pk-btn--sm" aria-label={`扫 ${d.letter}`} onClick={() => disk.scan([d.id])}><i className="pk-i pk-i--play pk-i--12" />SCAN</button>}</p>);
      })}
    </div>
  );
}

/** A rail size over the shown drives: null until every one is in. */
function sum<T>(by: Readonly<Record<string, T>>, ids: readonly string[], of: (x: T) => number | undefined): number | null {
  let n = 0;
  for (const d of ids) { const v = by[d] && of(by[d]); if (v === undefined) return null; n += v; }
  return n;
}
const bytes = (xs: readonly { bytes: number }[] | null | undefined) => xs?.reduce((a, x) => a + x.bytes, 0);

export function CleanPage({ store, disk, settings }: { store: CleanStore; disk: DiskStore; settings: Settings | null }) {
  const [view, go] = useView();
  const loaded = useDisk(disk, (s) => s.loaded);
  const current = useDisk(disk, (s) => s.current);
  const all = useDisk(disk, (s) => s.drives);
  const summaries = useDisk(disk, (s) => s.summaries);
  const version = useDisk(disk, (s) => s.version);
  const toast = useDisk(disk, (s) => s.toast);
  const scope = useMemo(() => scopeDrives(all, current), [all, current]);
  const drives = scope.filter((d) => summaries[d.id]), ids = drives.map((d) => d.id);
  const missing = scope.filter((d) => !summaries[d.id]);
  const others = Object.keys(summaries).filter((d) => !ids.includes(d));
  const st = useClean<CleanState>(store, (s) => s);
  const dupes = st.dupes.result;
  const sizes = {
    one: sum(st.one, ids, (o) => bytes(o.items)), big: sum(st.big, ids, (x) => x.data?.totalBytes), packs: sum(st.packs, ids, (x) => x.data?.totalBytes),
    dupes: dupes?.wasteBytes ?? null, sys: sum(st.sys, ids, (x) => bytes(x.data)), left: sum(st.left, ids, (x) => bytes(x.data)),
  };

  useEffect(() => { store.start(); }, [store]);
  // everything the rail sums, for the shown drives' current scans
  const key = ids.map((d) => `${d}${version[d] ?? 0}`).join(' ');
  useEffect(() => {
    for (const d of ids) {
      store.loadItems(d);
      store.loadList('big', d); store.loadList('packs', d); store.loadList('left', d); store.loadList('sys', d);
    }
  }, [store, key]); // eslint-disable-line react-hooks/exhaustive-deps
  // mock: run the board's selection (?mock&state=clean-done)
  const ready = useClean(store, (s) => !!(current && s.one[current]?.items));
  useEffect(() => { if (ready && current) void applyDemo(store, current); }, [ready, current, store]);
  useEffect(() => { if (dupes) applyDupesDemo(store); }, [dupes, store]);

  if (!loaded) return null;
  if (!current || !drives.length) {
    return (
      <div className="dj-cl">
        <div className="dj-cl-empty">
          <section className="pk-mod" aria-label="清理">
            <p className="pk-mod-head"><span className="pk-mod-label">CLEAN</span></p>
            <p className="t-small"><i className="pk-i pk-i--clock pk-i--12" />清理用的是扫描的结果：先扫一遍</p>
            <Unscanned disk={disk} drives={missing} />
          </section>
        </div>
      </div>
    );
  }
  const s = settings ?? { idleDays: 30, bigMinBytes: 500 * 1024 ** 2, bigOldDays: 90 };
  return (
    <div className="dj-cl">
      <Rail view={view} go={go} sizes={sizes} foot={missing.length ? <Unscanned disk={disk} drives={missing} /> : null} />
      {view === 'one' && <OneClick store={store} drives={drives} idleDays={s.idleDays} />}
      {view === 'dupes' && <DupesView store={store} driveIds={ids} others={others} go={go} />}
      {(view === 'big' || view === 'packs') && <FileListView key={view} store={store} driveIds={ids} kind={view} bigMinBytes={s.bigMinBytes} bigOldDays={s.bigOldDays} />}
      {view === 'left' && <LeftoversView store={store} driveIds={ids} />}
      {view === 'sys' && <SystemView store={store} driveIds={ids} />}
      {toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>}
      <ScanMeta store={disk} drives={ids} />
    </div>
  );
}
