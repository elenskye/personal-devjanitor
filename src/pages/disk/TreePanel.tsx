// The file tree floating top-left (R1-Disk treePanel; drilled: R1-Disk-Drill's crumb head). Virtualized: only the
// rows in view (± a few) exist; children arrive in pages of 500 as they scroll in. NAME · SIZE · % (WIDE adds FILES
// and MODIFIED), sortable; SIZE is the allocated size (ON DISK) or the length (LENGTH).
// Keys: ↑↓ move, → open / first child, ← close / parent, Enter drill into a folder.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import type { NodeInfo, Row, SortKey } from '../../api/types';
import { formatCount, formatDate, formatPct, formatSize } from '../../lib/size';
import { scrollToShow, visibleRange } from '../../lib/vlist';
import { Px } from './icons';
import { useDisk, type DiskStore } from './store';
import { entryAt, flatIndexOf, flatten, PAGE, TreeCache } from './treeData';

export const ROW = 23;

export function useWinH() {
  const [h, setH] = useState(() => (typeof window === 'undefined' ? 900 : window.innerHeight));
  useEffect(() => {
    const on = () => setH(window.innerHeight);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  return h;
}

/** Path → crumb segments with their ids (chain from the drive root). */
export function Crumb({ info, onGo, onUp }: { info: NodeInfo; onGo: (id: number, from: number) => void; onUp: () => void }) {
  const segs = info.path.replace(/\\$/, '').split('\\');
  const last = segs.length - 1;
  // The head also holds the size chip and three buttons, so deep paths show `… › here` (the drive is lit in the top bar);
  // the … goes one level up, the full path is in the title.
  const shown = last > 2 ? [-1, last] : segs.map((_, i) => i);
  return (
    <span className="dj-crumb" aria-label="位置" title={info.path}>
      <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="上一层" title="上一层 (Backspace)" onClick={onUp}><Px k="up" /></button>
      {shown.map((i) => (i === last
        ? <span key={i} className="dj-crumb-seg is-here" aria-current="location">{segs[i]}</span>
        : <span key={i} className="dj-crumb-part">
            {i < 0
              ? <button type="button" className="dj-crumb-seg" aria-label={segs[last - 1]} onClick={() => onGo(info.chain[last - 1], info.chain[last])}>…</button>
              : <button type="button" className="dj-crumb-seg" onClick={() => onGo(info.chain[i], info.chain[i + 1])}>{segs[i]}</button>}
            <span className="dj-crumb-sep" aria-hidden="true">›</span>
          </span>))}
    </span>
  );
}

const COLS: { key: SortKey | 'size' | 'pct'; label: string; wide?: boolean }[] = [
  { key: 'name', label: 'NAME' }, { key: 'size', label: 'SIZE' }, { key: 'pct', label: '%' }, { key: 'files', label: 'FILES', wide: true }, { key: 'modified', label: 'MODIFIED', wide: true },
];

export function TreePanel({ store, driveId }: { store: DiskStore; driveId: string }) {
  const view = useDisk(store, (s) => s.views[driveId]) ?? store.view(driveId);
  const sort = useDisk(store, (s) => s.sort), desc = useDisk(store, (s) => s.desc);
  const sizeMode = useDisk(store, (s) => s.sizeMode), wide = useDisk(store, (s) => s.wide);
  const version = useDisk(store, (s) => s.version[driveId] ?? 0);
  const summary = useDisk(store, (s) => s.summaries[driveId]);
  const api = store.api;
  const root = view.root;

  const [tick, setTick] = useState(0);
  const cache = useMemo(() => new TreeCache((f, o, l) => api.scan.children(driveId, f, sort, desc, o, l), () => setTick((t) => t + 1)),
    [api, driveId, version, sort, desc]);
  useEffect(() => { cache.open(); return () => cache.dispose(); }, [cache]);

  const [rootInfo, setRootInfo] = useState<NodeInfo | null>(null);
  useEffect(() => {
    let live = true;
    api.scan.node(driveId, root).then((i) => { if (live) setRootInfo(i); }, () => { if (live) store.drill(driveId, 0); });
    return () => { live = false; };
  }, [api, store, driveId, root, version]);

  useEffect(() => { void cache.load(root, 0); for (const e of view.expanded) void cache.load(e, 0); }, [cache, root, view.expanded]);
  const flat = useMemo(() => flatten(cache, root, view.expanded), [cache, root, view.expanded, tick]);
  const gap = root === 0 && summary ? summary.gapBytes : 0;
  const count = flat.count + (gap > 0 ? 1 : 0);

  const winH = useWinH();
  const maxH = Math.max(8 * ROW, winH - 456);
  const viewH = Math.min(count * ROW, maxH);
  const scroller = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  // a new tree (rescan, recycle) comes in page by page, and the list is empty in between: `want` puts it back where it was once there
  // are rows enough; another folder or order starts at the top
  const want = useRef<number | null>(null);
  useLayoutEffect(() => { want.current = store.scrollOf(driveId, root); }, [store, cache, root, driveId]);
  useLayoutEffect(() => {
    const el = scroller.current, t = want.current;
    if (!el || t === null) return;
    const max = Math.max(0, count * ROW - viewH), at = Math.min(t, max);
    el.scrollTop = at;
    setTop(at);
    if (t <= max || [root, ...view.expanded].every((id) => cache.folders.get(id)?.total != null)) want.current = null;
  }, [cache, root, driveId, flat, count, viewH, view.expanded]);
  const moved = () => { want.current = null; };
  const { start, end } = visibleRange(top, viewH, ROW, count, 8);

  // rows scrolled into view that aren't loaded yet: ask for their pages
  useEffect(() => {
    for (let k = start; k < Math.min(end, flat.count); k++) {
      const e = entryAt(flat, k);
      if (e && !cache.get(e.folder).rows[e.index]) void cache.load(e.folder, Math.floor(e.index / PAGE));
    }
  }, [cache, flat, start, end]);

  const rowAt = (k: number): { row: Row | null; depth: number; folder: number; gap?: boolean } | null => {
    if (gap > 0 && k === flat.count) return { row: null, depth: 0, folder: root, gap: true };
    const e = entryAt(flat, k);
    return e ? { row: cache.get(e.folder).rows[e.index] ?? null, depth: e.depth, folder: e.folder } : null;
  };
  const selK = useMemo(() => {
    if (view.sel?.kind === 'gap') return gap > 0 ? flat.count : -1;
    if (view.sel?.kind !== 'node') return -1;
    const w = cache.where.get(view.sel.id);
    return w ? flatIndexOf(flat, w.folder, w.index) : -1;
  }, [view.sel, flat, cache, gap]);

  const show = (k: number, center = false) => {
    const el = scroller.current;
    if (!el || k < 0) return;
    moved();
    const t = center ? Math.max(0, k * ROW - (viewH - ROW) / 2) : scrollToShow(k, el.scrollTop, viewH, ROW);
    if (t !== null && t !== el.scrollTop) { el.scrollTop = t; setTop(t); }
  };

  // map click / search hit: load the pages down the chain, then bring the row into view
  const located = useRef(0);
  useEffect(() => {
    const info = view.selInfo;
    if (!view.locate || located.current === view.locate || !info) return;
    located.current = view.locate;
    let live = true;
    (async () => {
      const at = info.chain.indexOf(root);
      if (at < 0) return;
      for (let i = at; i < info.chain.length - 1; i++) if ((await cache.find(info.chain[i], info.chain[i + 1])) < 0) return;
      if (!live) return;
      const w = cache.where.get(info.row.id);
      const fl = flatten(cache, root, store.view(driveId).expanded);
      if (w) show(flatIndexOf(fl, w.folder, w.index), true);
    })();
    return () => { live = false; };
  }, [view.locate, view.selInfo]);

  const pick = (k: number) => {
    const r = rowAt(k);
    if (!r) return;
    if (r.gap) store.select(driveId, { kind: 'gap' });
    else if (r.row) store.select(driveId, { kind: 'node', id: r.row.id });
    else return;
    show(k);
  };
  const onKey = (e: KeyboardEvent) => {
    const k = selK, r = k >= 0 ? rowAt(k) : null, row = r?.row ?? null;
    const open = !!row && view.expanded.has(row.id);
    let handled = true;
    if (e.key === 'ArrowDown') pick(Math.min(count - 1, k + 1));
    else if (e.key === 'ArrowUp') pick(Math.max(0, k < 0 ? 0 : k - 1));
    else if (e.key === 'ArrowRight' && row?.isDir && row.kids) { if (open) pick(k + 1); else store.toggle(driveId, row.id, true); }
    else if (e.key === 'ArrowLeft' && row) {
      if (open) store.toggle(driveId, row.id, false);
      else if (r && r.folder !== root) { store.select(driveId, { kind: 'node', id: r.folder }); const w = cache.where.get(r.folder); if (w) show(flatIndexOf(flat, w.folder, w.index)); }
    } else if (e.key === 'Enter' && row?.isDir && row.kids) store.drill(driveId, row.id);
    else handled = false;
    if (handled) e.preventDefault();
  };

  const base = !rootInfo ? 0 : sizeMode === 'len' ? rootInfo.row.len : root === 0 && summary ? summary.volumeUsed ?? summary.allocBytes : rootInfo.row.alloc;
  const sizeOf = (r: Row) => (sizeMode === 'len' ? r.len : r.alloc);
  const sortKey = (c: (typeof COLS)[number]['key']): SortKey | null => (c === 'size' ? sizeMode : c === 'pct' ? null : c);
  const onSort = (c: (typeof COLS)[number]['key']) => {
    const k = sortKey(c);
    if (!k) return;
    store.setSort(k, k === sort ? !desc : k !== 'name');
  };

  const rows = [];
  for (let k = start; k < end; k++) {
    const r = rowAt(k);
    if (!r) continue;
    const style = { top: k * ROW, paddingLeft: 6 + r.depth * 12 };
    if (r.gap) {
      rows.push(
        <div key="gap" role="treeitem" aria-selected={k === selK} aria-level={1} className={`pk-row dj-trow dj-trow--gap${k === selK ? ' is-on' : ''}`} style={style} onClick={() => pick(k)}>
          <span className="dj-sw dj-lock" aria-hidden="true" /><span className="pk-row-name">差额</span>
          <span className="dj-code">{formatSize(gap)}</span><span className="dj-code dj-pc">{formatPct(gap, base)}</span>
          {wide && <><span className="dj-code dj-pc" /><span className="dj-code dj-pc" /></>}
        </div>);
      continue;
    }
    const row = r.row;
    if (!row) { rows.push(<div key={`w${k}`} className="pk-row dj-trow is-wait" style={style} aria-hidden="true"><i className="pk-i pk-i--file pk-i--12" /><span className="pk-row-name">…</span></div>); continue; }
    const open = view.expanded.has(row.id), kids = row.isDir && row.kids > 0;
    const on = k === selK;
    rows.push(
      <div key={row.id} id={`dj-tr-${row.id}`} role="treeitem" aria-level={r.depth + 1} aria-selected={on} aria-expanded={kids ? open : undefined}
        className={`pk-row dj-trow${row.isDir ? ' pk-row--dir' : ''}${on ? ' is-on' : ''}${row.linkDup ? ' is-dup' : ''}`} style={style}
        onClick={() => pick(k)} onDoubleClick={() => { if (kids) store.drill(driveId, row.id); }}>
        <i className={`pk-i pk-i--${kids ? (open ? 'triD' : 'triR') : row.private ? 'lock' : row.isDir ? 'folder' : 'file'} pk-i--12`}
          onClick={kids ? (e) => { e.stopPropagation(); store.toggle(driveId, row.id); } : undefined} />
        <span className="pk-row-name"><span>{row.name}</span>{row.lock && !row.private && <i className="pk-i pk-i--lock pk-i--12 dj-trow-lock" aria-label="受保护" />}
          {row.private && <em className="pk-tag dj-trow-tag" title="隐私文件夹：不进去看、不清理">PRIVATE</em>}</span>
        <span className="dj-code">{formatSize(sizeOf(row))}</span>
        <span className="dj-code dj-pc">{formatPct(sizeOf(row), base)}</span>
        {wide && <><span className="dj-code dj-pc">{row.isDir ? formatCount(row.files) : ''}</span><span className="dj-code dj-pc">{formatDate(row.modified)}</span></>}
      </div>);
  }

  return (
    <section className={`pk-mod dj-tree${wide ? ' is-wide' : ''}`} aria-label="文件树">
      <p className="pk-mod-head">
        {root === 0 || !rootInfo ? <span className="pk-mod-label">TREE</span>
          : <Crumb info={rootInfo} onUp={() => void store.up(driveId)} onGo={(id, from) => store.drill(driveId, id, { kind: 'node', id: from })} />}
        <span className="pk-mod-note" />
        <button type="button" className="pk-chip pk-chip--sm dj-sizemode" aria-label={sizeMode === 'alloc' ? '大小：占用空间（点一下看文件长度）' : '大小：文件长度（点一下看占用空间）'}
          onClick={() => store.setSizeMode(sizeMode === 'alloc' ? 'len' : 'alloc')}>{sizeMode === 'alloc' ? 'ON DISK' : 'LENGTH'}</button>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label={wide ? '收窄' : '加宽：文件数和修改时间'} aria-pressed={wide} onClick={() => store.setWide(!wide)}><Px k={wide ? 'narrow' : 'wide'} /></button>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="搜索" title="搜索 (Ctrl+F)" onClick={() => store.setSearch(driveId, { text: '', result: null, busy: false })}><Px k="search" /></button>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起文件树" onClick={() => store.setTreeOpen(false)}><i className="pk-i pk-i--collapse" /></button>
      </p>
      <div className="dj-ghead" role="row">
        {COLS.filter((c) => wide || !c.wide).map((c) => {
          const k = sortKey(c.key);
          return k
            ? <button key={c.key} type="button" role="columnheader" aria-sort={k === sort ? (desc ? 'descending' : 'ascending') : 'none'} className={k === sort ? 'is-sort' : undefined} onClick={() => onSort(c.key)}>{c.label}</button>
            : <span key={c.key} role="columnheader">{c.label}</span>;
        })}
      </div>
      <div ref={scroller} className="pk-tree dj-tscroll" role="tree" aria-label="文件" tabIndex={0} style={{ height: viewH }}
        onWheel={moved} onPointerDown={moved}
        onScroll={(e) => { const t = e.currentTarget.scrollTop; setTop(t); if (want.current === null) store.keepScroll(driveId, root, t); }} onKeyDown={onKey} aria-activedescendant={view.sel?.kind === 'node' && selK >= 0 ? `dj-tr-${view.sel.id}` : undefined}>
        <div className="dj-tspace" style={{ height: count * ROW }}>{rows}</div>
      </div>
    </section>
  );
}
