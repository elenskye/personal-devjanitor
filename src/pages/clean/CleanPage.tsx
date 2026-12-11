// CLEAN: the rail (ONE-CLICK · BIG · DUPES · INSTALLERS · LEFTOVERS · SYSTEM) and the chosen view, for the top bar's drive. Works
// from the drive's latest scan; without one it points to DISK. The view lives in the hash (#/clean/dupes) so a reload
// or a screenshot lands on it.
import { useCallback, useEffect, useState } from 'react';
import type { Settings } from '../../api/types';
import { ScanMeta } from '../disk/ScanMeta';
import { useDisk, type DiskStore } from '../disk/store';
import { applyDemo, applyDupesDemo } from './demo';
import { DupesView, FileListView, LeftoversView, SystemView } from './Lists';
import { OneClick } from './OneClick';
import { Rail } from './Rail';
import { useClean, type CleanStore, type View } from './store';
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

export function CleanPage({ store, disk, settings, toDisk }: { store: CleanStore; disk: DiskStore; settings: Settings | null; toDisk: () => void }) {
  const [view, go] = useView();
  const loaded = useDisk(disk, (s) => s.loaded);
  const current = useDisk(disk, (s) => s.current);
  const drive = useDisk(disk, (s) => s.drives.find((d) => d.id === s.current) ?? null);
  const summary = useDisk(disk, (s) => (current ? s.summaries[current] : undefined));
  const version = useDisk(disk, (s) => (current ? s.version[current] ?? 0 : 0));
  const scanning = useDisk(disk, (s) => s.run?.driveId === current);
  const others = useDisk(disk, (s) => Object.keys(s.summaries).filter((d) => d !== s.current).join(','));
  const toast = useDisk(disk, (s) => s.toast);
  const d = current ?? '';
  const items = useClean(store, (s) => s.one[d]?.items);
  const big = useClean(store, (s) => s.big[d]?.data);
  const packs = useClean(store, (s) => s.packs[d]?.data);
  const sys = useClean(store, (s) => s.sys[d]?.data);
  const left = useClean(store, (s) => s.left[d]?.data);
  const dupes = useClean(store, (s) => s.dupes.result);
  const sizes = {
    one: items ? items.reduce((a, i) => a + i.bytes, 0) : null, big: big?.totalBytes ?? null, packs: packs?.totalBytes ?? null,
    dupes: dupes?.wasteBytes ?? null, sys: sys ? sys.reduce((a, x) => a + x.bytes, 0) : null,
    left: left ? left.reduce((a, x) => a + x.bytes, 0) : null,
  };

  useEffect(() => { store.start(); }, [store]);
  // everything the rail sums, for the current drive's current scan
  useEffect(() => {
    if (!current || !summary) return;
    store.loadItems(current);
    store.loadList('big', current); store.loadList('packs', current); store.loadList('left', current); store.loadList('sys', current);
  }, [store, current, summary, version]);
  // mock: run the board's selection (?mock&state=clean-done)
  const ready = useClean(store, (s) => !!(current && s.one[current]?.items));
  useEffect(() => { if (ready && current) void applyDemo(store, current); }, [ready, current, store]);
  useEffect(() => { if (dupes) applyDupesDemo(store); }, [dupes, store]);

  if (!loaded) return null;
  if (!current || !drive || !summary) {
    return (
      <div className="dj-cl">
        <div className="dj-cl-empty">
          <section className="pk-mod" aria-label="清理">
            <p className="pk-mod-head"><span className="pk-mod-label">CLEAN</span></p>
            <p className="t-small"><i className="pk-i pk-i--clock pk-i--12" />{scanning ? `${drive?.letter ?? ''} 正在扫，扫完就能清` : `清理用的是扫描的结果：先在磁盘页扫一遍${drive ? ` ${drive.letter}` : ''}`}</p>
            {!scanning && <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={toDisk}><i className="pk-i pk-i--play pk-i--12" />DISK</button>}
          </section>
        </div>
      </div>
    );
  }
  const s = settings ?? { idleDays: 30, bigMinBytes: 500 * 1024 ** 2, bigOldDays: 90 };
  return (
    <div className="dj-cl">
      <Rail view={view} go={go} sizes={sizes} />
      {view === 'one' && <OneClick store={store} drive={drive} idleDays={s.idleDays} />}
      {view === 'dupes' && <DupesView store={store} driveId={current} others={others ? others.split(',') : []} go={go} />}
      {(view === 'big' || view === 'packs') && <FileListView key={view} store={store} driveId={current} kind={view} bigMinBytes={s.bigMinBytes} bigOldDays={s.bigOldDays} />}
      {view === 'left' && <LeftoversView store={store} driveId={current} />}
      {view === 'sys' && <SystemView store={store} driveId={current} />}
      {toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>}
      <ScanMeta store={disk} driveId={current} />
    </div>
  );
}
