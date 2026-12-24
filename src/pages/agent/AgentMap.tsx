// The AGENT page's MAP: the drive as one treemap in the CLEAN look (green = one-click, amber = for you to decide, hatched =
// protected), with what the cards touch outlined amber. Reuses DISK's Treemap and its map model.
import { useEffect, useMemo, useState } from 'react';
import type { AgentCard } from '../../api/types';
import type { MapLayout } from '../../lib/treemap';
import { blockOf, mapModel, type MapModel } from '../disk/mapModel';
import { useDisk, type DiskStore } from '../disk/store';
import { Treemap } from '../disk/Treemap';
import { WAITING } from './store';

const MAP_BLOCKS = 4000;
const FLAT = { head: 0 } as const; // the design's map has no folder headers (tm(…, head: 0))
const Sw = ({ cls }: { cls: string }) => <i className={`dj-sw ${cls}`} aria-hidden="true" />;

/** What the cards still touch (trash items and folders not yet moved) on a drive: node id → path. */
export function touched(cards: readonly AgentCard[], driveId: string): Map<number, string> {
  const at = new Map<number, string>();
  for (const c of cards) {
    if (c.kind === 'move' && !c.back && c.nodeId !== null && c.from.startsWith(driveId) && (WAITING(c) || c.state === 'running' || c.state === 'failed')) at.set(c.nodeId, c.from);
    if (c.kind !== 'trash' || !(WAITING(c) || c.state === 'running' || c.state === 'partial' || c.state === 'failed')) continue;
    for (const i of c.items) if (i.driveId === driveId && i.nodeId !== null && i.state !== 'done' && i.state !== 'skipped') at.set(i.nodeId, i.path);
  }
  return at;
}

export function AgentMap({ disk, cards, theme }: { disk: DiskStore; cards: readonly AgentCard[]; theme: string }) {
  const current = useDisk(disk, (s) => s.current);
  const summary = useDisk(disk, (s) => (current ? s.summaries[current] : undefined));
  const version = useDisk(disk, (s) => (current ? s.version[current] ?? 0 : 0));
  const [model, setModel] = useState<{ key: string; m: MapModel } | null>(null);
  const [chains, setChains] = useState<Map<number, readonly number[]>>(new Map());
  const key = summary && current ? `${current}:${version}` : '';
  const at = useMemo(() => (current ? touched(cards, current) : new Map<number, string>()), [cards, current]);
  const ids = useMemo(() => [...at.keys()], [at]);
  const idKey = ids.join(',');

  useEffect(() => {
    if (!key || !current) return;
    let live = true;
    disk.api.scan.map(current, 0, MAP_BLOCKS).then((data) => { if (live) setModel({ key, m: mapModel(data, summary?.gapBytes ?? 0) }); }, (e) => console.warn('scan_map', e));
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  // a node inside a folder the map draws only as a block: its chain says which block to outline. An id from before a
  // rescan can be something else by now: only what still has the card's path counts
  useEffect(() => {
    if (!current || !ids.length) { setChains(new Map()); return; }
    let live = true;
    Promise.all(ids.map((id) => disk.api.scan.node(current, id).then((n) => [id, n.chain, n.path] as const, () => null))).then((rs) => {
      if (live) setChains(new Map(rs.flatMap((r) => (r && at.get(r[0]) === r[2] ? [[r[0], r[1]] as [number, readonly number[]]] : []))));
    });
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current, idKey, version]);

  const m = model && model.key === key ? model.m : null;
  const marks = useMemo(() => (L: MapLayout) => {
    if (!m) return [];
    const out = new Set<number>();
    for (const id of ids) {
      const chain = chains.get(id);
      const i = chain ? blockOf(m, chain, (k) => L.w[k] > 0) : -1;
      if (i > 0) out.add(i);
    }
    return [...out];
  }, [m, ids, chains]);

  return (
    <section className="pk-mod dj-ag-map" aria-label="卡片碰到的地方">
      <p className="pk-mod-head"><span className="pk-mod-label">MAP</span><span className="pk-mod-note">{ids.length ? `卡片碰到的 ${ids.length} 项` : current ?? ''}</span></p>
      <div className="dj-ag-mapbox">
        {m
          ? <Treemap model={m} sel={() => -1} lit={null} theme={theme} look="clean" layoutOpts={FLAT} marks={marks} onPick={() => {}} onDrill={() => {}} label={`${current ?? ''} 的矩形树图：琥珀框是卡片碰到的`} />
          : <p className="dj-ag-nomap t-small"><i className="pk-i pk-i--clock pk-i--12" />{current ? '要先在磁盘页扫一遍' : ''}</p>}
      </div>
      <p className="dj-ag-key"><span><Sw cls="dj-ag-sw--auto" />一键能清</span><span><Sw cls="dj-ag-sw--ask" />要你定</span><span><Sw cls="dj-lock" />受保护</span><span><Sw cls="dj-ag-sw--pend" />卡片里的</span></p>
    </section>
  );
}
