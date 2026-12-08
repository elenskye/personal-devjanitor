// DISK: the drive as one treemap with the file tree floating over it (R1-Disk). States: first open (picker), scanning
// (previous map faded, or one dotted「未扫」block), done, drilled, searching, error, walk fallback.
// All state is in the DiskStore (one per app), so switching pages or drives keeps each drive's view.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { formatCount, formatSize, formatTook, daysSince } from '../../lib/size';
import type { MapLayout } from '../../lib/treemap';
import { Slot } from '../../shell/Slots';
import { applyDemo, demoState } from './demo';
import { FirstOpen } from './FirstOpen';
import { Legend } from './Legend';
import { blockOf, isFolder, MAP_GAP, mapModel, type MapModel } from './mapModel';
import { ScanError, ScanRun } from './ScanModule';
import { SearchPanel } from './SearchPanel';
import { Selection } from './Selection';
import { useDisk, type DiskStore } from './store';
import { Treemap } from './Treemap';
import { TreePanel } from './TreePanel';
import { MAP_PRIVATE, MAP_REST } from '../../api/types';
import './disk.css';

/** Blocks asked of scan_map: enough texture for a full-screen map, still < 50 ms to draw. */
export const MAX_BLOCKS = 16_000;

const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));

export function DiskPage({ store, theme }: { store: DiskStore; theme: string }) {
  const loaded = useDisk(store, (s) => s.loaded);
  const drives = useDisk(store, (s) => s.drives);
  const current = useDisk(store, (s) => s.current);
  const picked = useDisk(store, (s) => s.picked);
  const picker = useDisk(store, (s) => s.picker);
  const mode = useDisk(store, (s) => s.mode);
  const run = useDisk(store, (s) => s.run);
  const fail = useDisk(store, (s) => (current ? s.fails[current] : undefined));
  const summary = useDisk(store, (s) => (current ? s.summaries[current] : undefined));
  const version = useDisk(store, (s) => (current ? s.version[current] ?? 0 : 0));
  const view = useDisk(store, (s) => (current ? s.views[current] : undefined)) ?? store.view(current);
  const treeOpen = useDisk(store, (s) => s.treeOpen);
  const toast = useDisk(store, (s) => s.toast);
  const look = useDisk(store, (s) => s.look);
  const drive = drives.find((d) => d.id === current) ?? null;
  const runHere = run && run.driveId === current ? run : null;
  const busy = !!runHere || !!fail;
  const showPicker = loaded && !!drive && (picker || (!summary && !runHere && !fail));

  // mock: open the view a design board shows (?mock&state=drill …)
  useEffect(() => { if (loaded && mode === 'mock' && summary && current === 'C:') void applyDemo(store, demoState(window.location.search)); }, [loaded, mode, summary, current, store]);

  // the map of the current root
  const [map, setMap] = useState<{ key: string; model: MapModel } | null>(null);
  const key = summary && current ? `${current}:${view.root}:${version}` : '';
  const gapBytes = summary?.gapBytes ?? 0;
  useEffect(() => {
    if (!key || !current) return;
    let live = true;
    performance.mark('dj-map-fetch-start');
    store.api.scan.map(current, view.root, MAX_BLOCKS).then((data) => {
      performance.measure('dj-map-fetch', 'dj-map-fetch-start');
      if (live) setMap({ key, model: mapModel(data, view.root === 0 ? gapBytes : 0) });
    }, (e) => { if (live && e?.code === 'gone') store.drill(current, 0); else console.warn('scan_map', e); });
    return () => { live = false; };
  }, [key]);
  const model = map && map.key.startsWith(`${current}:`) ? map.model : null;

  const lit = useMemo(() => (view.search?.result ? new Set(view.search.result.lit) : view.types?.lit ?? null), [view.search?.result, view.types]);
  const sel = useCallback((L: MapLayout) => {
    if (!model || !view.sel) return -1;
    if (view.sel.kind === 'gap') return model.gap;
    const id = view.sel.id, i = model.byId.get(id);
    if (i !== undefined && L.w[i]) return i;
    return view.selInfo && view.selInfo.row.id === id ? blockOf(model, view.selInfo.chain, (k) => L.w[k] > 0) : -1;
  }, [model, view.sel, view.selInfo]);

  const onPick = (i: number) => {
    if (!model || !current) return;
    if (model.flags[i] & MAP_GAP) store.select(current, { kind: 'gap' });
    else store.locate(current, model.ids[i]); // a REST block selects its folder
  };
  const onDrill = (i: number) => {
    if (!model || !current || model.flags[i] & (MAP_GAP | MAP_PRIVATE)) return;
    const id = model.ids[i];
    if (model.flags[i] & MAP_REST) { if (id !== view.root) store.drill(current, id); }
    else if (isFolder(model, i)) store.drill(current, id);
    else if (model.parent[i] > 0) store.drill(current, model.ids[model.parent[i]], { kind: 'node', id });
  };

  // page keys: Ctrl+F search, Backspace / Alt+← up one level, Esc closes the type highlight
  useEffect(() => {
    if (!current || !summary || busy) return;
    const on = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        store.setTreeOpen(true);
        if (!store.view(current).search) store.setSearch(current, { text: '', result: null, busy: false });
      } else if (!typing(e.target) && ((e.key === 'Backspace' && !e.altKey) || (e.altKey && e.key === 'ArrowLeft'))) {
        if (store.view(current).root) { e.preventDefault(); void store.up(current); }
      } else if (e.key === 'Escape' && !typing(e.target)) {
        if (store.view(current).search) store.setSearch(current, null);
        else if (store.view(current).types) store.setTypes(current, null);
      }
    };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  }, [store, current, summary, busy]);

  if (!loaded) return null;
  const days = summary ? daysSince(summary.finishedAt) ?? 0 : 0;
  const old = !!fail || days >= 1;
  const unscanned = !summary && busy;
  const todo = unscanned && drive ? Math.max(0, drive.usedBytes - (runHere?.progress?.bytes ?? 0)) : 0;

  let panel = null;
  if (drive && runHere) panel = <ScanRun store={store} run={runHere} drive={drive} />;
  else if (drive && fail) panel = <ScanError store={store} fail={fail} drive={drive} mode={mode} />;
  else if (summary && current && !treeOpen) panel = null;
  else if (summary && current) panel = view.search ? <SearchPanel key={`${current}:s`} store={store} driveId={current} /> : <TreePanel store={store} driveId={current} />;

  return (
    <>
      {!showPicker && (
        <div className={`dj-disk-map${busy && summary ? ' is-old' : ''}`}>
          {summary && model && current && (
            <Treemap model={model} sel={sel} lit={lit} theme={theme} look={look} onPick={onPick} onDrill={onDrill}
              label={`${drive?.letter ?? ''} 的矩形树图：点一块选中，双击钻进文件夹`} />)}
          {unscanned && <div className="dj-tm dj-todo"><span className="dj-tm-l"><b>未扫</b><i>{formatSize(todo)}</i></span></div>}
        </div>)}
      {!showPicker && (summary || unscanned) && (
        <Legend cats={summary ? model?.data.cats ?? null : []} gap={summary && view.root === 0 ? gapBytes : 0} todo={unscanned ? todo : 0} faded={busy && !!summary}
          types={summary && !busy && current ? { store, driveId: current, root: view.root, lit: view.types } : undefined}
          look={summary ? { look, set: (l) => store.setLook(l), cleans: model?.data.cleans ?? null } : undefined} />)}
      {!showPicker && panel && <div className="dj-float dj-float--tl">{panel}</div>}
      {!showPicker && !panel && summary && !busy && !treeOpen && (
        <div className="dj-float dj-float--tl dj-tab"><button type="button" className="pk-chip" aria-label="展开文件树" onClick={() => store.setTreeOpen(true)}><i className="pk-i pk-i--expand pk-i--12" />TREE</button></div>)}
      {showPicker && <FirstOpen drives={drives} picked={picked} toggle={store.togglePick} scan={(ids) => store.scan(ids)} mode={mode} />}
      {toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>}

      <Slot name="topRight">
        {summary && !showPicker && (
          <span className={`dj-meta dj-code${old ? ' dj-old' : ''}`} title={new Date(summary.finishedAt).toLocaleString()}>
            {old && <i className="pk-i pk-i--clock pk-i--12" />}{old ? `${days} 天前` : formatTook(summary.tookMs)} · {formatCount(summary.files)}
          </span>)}
        {summary && current && !run && !fail && !showPicker && (
          <button type="button" className="pk-btn pk-btn--sm" onClick={() => store.rescan(current)}><i className="pk-i pk-i--play" />RESCAN</button>)}
      </Slot>
      <Slot name="stripLeft">
        {summary && current && !busy && !showPicker && view.sel && (
          <Selection store={store} driveId={current} sel={view.sel} info={view.selInfo} summary={summary} root={view.root} />)}
      </Slot>
    </>
  );
}


