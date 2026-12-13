// The 30 px bar under the map (R1-Disk legendBar): TREE while the tree is shut, TYPE / CLEAN, then the map root's bytes as one row of blocks —
// by category (TYPE), or by cleanability (CLEAN, R1-Disk-Clean: 一键能清 · 要你定 · 不用动 · 受保护). Clicking a category
// opens its extensions above it (decided 2026-12-08); clicking an extension lights those files on the map.
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { CATS, type Cat, type TypeRow } from '../../api/types';
import { formatCount, formatPct, formatSize } from '../../lib/size';
import type { Look } from './mapDraw';
import type { DiskStore } from './store';

export const SHORT: Record<Cat, string> = { sys: '系统', app: '程序', dev: '开发', cache: '缓存', media: '影音', doc: '文档', pack: '安装包', other: '其他' };
const NAME: Record<Cat, string> = { sys: '系统', app: '程序', dev: '开发', cache: '缓存', media: '影音图片', doc: '文档', pack: '安装包和压缩包', other: '其他' };

export interface LegendProps {
  /** Bytes per category (MapData.cats); null while there is no map. */
  cats: number[] | null;
  /** 差额 (drive root only) and 未扫 (scanning without a map) segments. */
  gap?: number;
  todo?: number;
  faded?: boolean;
  /** Types popover + lighting; absent while scanning. */
  types?: { store: DiskStore; driveId: string; root: number; lit: { cat: Cat; ext: string } | null };
  /** The look switch; absent = TYPE only (no clean data yet). */
  look?: { look: Look; set: (l: Look) => void; cleans: number[] | null };
  /** The shut file tree's button (here, not over the map: it hid a block's name); absent while the tree is open. */
  openTree?: () => void;
}

const CLEAN_SEGS = [
  { k: 'auto', name: '一键能清', title: '一键清理能清的' }, { k: 'ask', name: '要你定', title: '只列出来、由你挑的：大文件、安装包、系统占用' },
  { k: 'none', name: '不用动', title: '别的' }, { k: 'lock', name: '受保护', title: '受保护的地方和隐私文件夹' },
] as const;

/** The CLEAN legend: [auto, ask, none, lock] bytes, each at least 7.5 % wide so the four names always show (as the design does). */
export function cleanSegs(cleans: readonly number[]) {
  const all = cleans.reduce((a, b) => a + b, 0);
  return CLEAN_SEGS.map((c, i) => ({ ...c, v: cleans[i] ?? 0, flex: Math.max(cleans[i] ?? 0, all * 0.075) }));
}

function TypesPop({ store, driveId, root, cat, left, total, onClose }: { store: DiskStore; driveId: string; root: number; cat: Cat; left: number; total: number; onClose: () => void }) {
  const [rows, setRows] = useState<TypeRow[] | null>(null);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let live = true;
    setRows(null);
    store.api.scan.types(driveId, root, cat, 50).then((r) => { if (live) setRows(r); }, () => { if (live) setRows([]); });
    return () => { live = false; };
  }, [store, driveId, root, cat]);
  useEffect(() => {
    const off = (e: MouseEvent) => { if (box.current && !box.current.contains(e.target as Node) && !(e.target as Element).closest?.('.dj-legend-row')) onClose(); };
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); onClose(); } };
    document.addEventListener('mousedown', off);
    document.addEventListener('keydown', esc, true);
    return () => { document.removeEventListener('mousedown', off); document.removeEventListener('keydown', esc, true); };
  }, [onClose]);
  const light = async (ext: string) => {
    onClose();
    try {
      const r = await store.api.scan.search(driveId, root, { exts: [ext], cat }, 1);
      store.setTypes(driveId, { cat, ext, lit: new Set(r.lit) });
    } catch (e) { store.notify(`没找出来：${(e as Error)?.message ?? e}`, 'bad'); }
  };
  return (
    <div ref={box} className="dj-float dj-pop" style={{ left }} role="dialog" aria-label={`${NAME[cat]}的扩展名`}>
      <section className="pk-mod dj-pop-mod">
        <p className="pk-mod-head"><span className="pk-mod-label">TYPES</span><span className="dj-sw" style={{ background: `var(--dj-cat-${cat})` }} /><span className="pk-mod-note dj-name">{NAME[cat]}</span></p>
        <div className="dj-ghead dj-pop-gh"><span>EXT</span><span>SIZE</span><span>%</span><span>FILES</span></div>
        <div className="pk-tree dj-pop-list">
          {rows === null ? <p className="dj-more">…</p> : rows.length === 0 ? <p className="dj-more">没有文件</p> : rows.map((r) => (
            <button key={r.ext} type="button" className="pk-row dj-pop-row" onClick={() => void light(r.ext)} title="在图上点亮">
              <i className="pk-i pk-i--file pk-i--12" /><span className="pk-row-name">{r.ext || '无扩展名'}</span>
              <span className="dj-code">{formatSize(r.bytes)}</span><span className="dj-code dj-pc">{formatPct(r.bytes, total)}</span><span className="dj-code dj-pc">{formatCount(r.files)}</span>
            </button>))}
        </div>
      </section>
    </div>
  );
}

export function Legend({ cats, gap = 0, todo = 0, faded, types, look, openTree }: LegendProps) {
  const row = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(1290);
  const [pop, setPop] = useState<{ cat: Cat; left: number } | null>(null);
  useLayoutEffect(() => {
    const el = row.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(el.clientWidth || 1290));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => setPop(null), [types?.root, types?.driveId]);

  const all = (cats ?? []).reduce((a, b) => a + b, 0) + gap + todo;
  const segs = (cats ?? []).map((v, i) => ({ cat: CATS[i], v })).filter((c) => c.v > all * 0.0002);
  const wide = (v: number) => all > 0 && (v / all) * w >= 96;
  const lit = types?.lit ?? null;
  const clean = look?.look === 'clean';
  const chip = (l: Look, label: string) => (
    <button type="button" className={`pk-chip pk-chip--sm${(look?.look ?? 'cat') === l ? ' is-on' : ''}`} aria-pressed={(look?.look ?? 'cat') === l}
      disabled={!look} onClick={() => { setPop(null); look?.set(l); }}>{label}</button>);
  return (
    <div className={`dj-legend dj-legend--${clean ? 'clean' : 'cat'}${faded ? ' is-faded' : ''}`}>
      {openTree && <div className="dj-look dj-treechip"><button type="button" className="pk-chip pk-chip--sm" aria-label="展开文件树" onClick={openTree}><i className="pk-i pk-i--expand pk-i--12" />TREE</button></div>}
      <div className="dj-look" role="group" aria-label="树图上色">
        {chip('cat', 'TYPE')}
        {chip('clean', 'CLEAN')}
        {lit && types && (
          <button type="button" className="pk-chip pk-chip--sm is-on dj-litchip" aria-label={`不再点亮 ${lit.ext || '无扩展名'}`} onClick={() => types.store.setTypes(types.driveId, null)}>
            {lit.ext || '无扩展名'}<i className="pk-i pk-i--x pk-i--12" /></button>)}
      </div>
      <div ref={row} className="dj-legend-row" aria-label="图例">
        {clean && cleanSegs(look?.cleans ?? [0, 0, 0, 0]).map((c) => (
          <span key={c.k} className={c.k === 'lock' ? 'dj-lock' : undefined} style={{ flex: `${c.flex} 1 0`, background: c.k === 'lock' ? undefined : `var(--dj-clean-${c.k})` }}
            title={`${c.title} ${formatSize(c.v)}`}><b className="dj-name">{c.name}</b><i>{formatSize(c.v)}</i></span>))}
        {!clean && segs.map((c) => {
          const label = <><b className="dj-name">{SHORT[c.cat]}</b>{wide(c.v) && <i>{formatSize(c.v)}</i>}</>;
          const style = { flex: `${c.v} 1 0`, background: `var(--dj-cat-${c.cat})` };
          return types
            ? <button key={c.cat} type="button" className={`dj-seg${pop?.cat === c.cat ? ' is-open' : ''}`} style={style} title={`${NAME[c.cat]} ${formatSize(c.v)}`}
              aria-expanded={pop?.cat === c.cat} onClick={(e) => {
                const r = (e.currentTarget as HTMLElement).getBoundingClientRect(), pr = row.current!.parentElement!.getBoundingClientRect();
                setPop((p) => (p?.cat === c.cat ? null : { cat: c.cat, left: Math.max(8, Math.min(r.left - pr.left, pr.width - 420)) }));
              }}>{label}</button>
            : <span key={c.cat} style={style} title={`${NAME[c.cat]} ${formatSize(c.v)}`}>{label}</span>;
        })}
        {!clean && gap > 0 && <span className="dj-lock dj-seg-gap" style={{ flex: `${Math.max(gap, all * 0.02)} 1 0` }} title={`差额 ${formatSize(gap)}`}><b className="dj-name">差额</b>{wide(Math.max(gap, all * 0.06)) && <i>{formatSize(gap)}</i>}</span>}
        {!clean && todo > 0 && <span className="dj-seg-todo" style={{ flex: `${todo} 1 0` }}><b className="dj-name">未扫</b><i>{formatSize(todo)}</i></span>}
      </div>
      {pop && types && <TypesPop store={types.store} driveId={types.driveId} root={types.root} cat={pop.cat} left={pop.left} total={(cats ?? [])[CATS.indexOf(pop.cat)] ?? 0} onClose={() => setPop(null)} />}
    </div>
  );
}
