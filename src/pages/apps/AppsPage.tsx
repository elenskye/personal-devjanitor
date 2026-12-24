// APPS (1.0.3): every installed app with its size and when it was last opened; check some, UNINSTALL runs their own uninstallers one
// after another. The right column is there once something ran: the queue (NEXT / STOP), then the folders that were left behind.
import { useEffect, useMemo } from 'react';
import type { AppRow, Residue } from '../../api/types';
import type { Page } from '../../lib/nav';
import { formatDate, formatSize } from '../../lib/size';
import { ConfirmButton } from '../../shell/ConfirmButton';
import { Slot } from '../../shell/Slots';
import { age } from '../clean/Lists';
import { Check, tilde } from '../clean/parts';
import { useDisk, type DiskStore } from '../disk/store';
import { Px } from '../disk/icons';
import { isLive, rowsOf, useApps, type AppsStore, type Filter, type Sort, type Step } from './store';
import '../clean/clean.css';
import '../disk/disk.css';
import './apps.css';

const scanKey = (summaries: Record<string, { finishedAt: number }>, version: Record<string, number>) =>
  Object.keys(summaries).sort().map((d) => `${d}:${summaries[d].finishedAt}:${version[d] ?? 0}`).join(',');
const sum = (xs: readonly { bytes: number | null }[]) => xs.reduce((a, x) => a + (x.bytes ?? 0), 0);

const FILTERS: readonly { id: Filter; label: string; zh: string }[] = [
  { id: 'all', label: 'ALL', zh: '全部' }, { id: 'desktop', label: 'DESKTOP', zh: '桌面程序' }, { id: 'game', label: 'GAMES', zh: '游戏' }, { id: 'store', label: 'STORE', zh: '商店 App' },
];
/** The list's columns; a click sorts by it. */
const COLS: readonly { id: Sort; label: string; zh: string }[] = [
  { id: 'name', label: 'NAME', zh: '按名字排' }, { id: 'opened', label: 'LAST OPEN', zh: '上次打开：最久没开的在前' }, { id: 'size', label: 'SIZE', zh: '从大到小排' },
];

function Seg<T extends string>({ name, items, at, pick }: { name: string; items: readonly { id: T; label: string; zh: string }[]; at: T; pick: (id: T) => void }) {
  return (
    <div className="pk-seg pk-seg--sm" role="radiogroup" aria-label={name}>
      {items.map((x) => <button key={x.id} type="button" role="radio" aria-checked={x.id === at} aria-label={x.zh} title={x.zh} className={x.id === at ? 'is-on' : undefined} onClick={() => pick(x.id)}>{x.label}</button>)}
    </div>
  );
}

export function AppsPage({ store, disk, go }: { store: AppsStore; disk: DiskStore; go: (p: Page) => void }) {
  const s = useApps(store, (x) => x);
  const key = useDisk(disk, (x) => scanKey(x.summaries, x.version));
  const loaded = useDisk(disk, (x) => x.loaded);
  const toast = useDisk(disk, (x) => x.toast);
  useEffect(() => { store.start(); }, [store]);
  // first open, and again whenever a scan finished or a tree changed (the sizes)
  useEffect(() => { if (loaded) store.load(); }, [store, loaded, key]);

  const { report, query, filter, sort } = s;
  const apps = useMemo(() => report?.apps ?? [], [report]);
  const rows = useMemo(() => rowsOf(apps, { query, filter, sort, parts: false }), [apps, query, filter, sort]);
  const parts = useMemo(() => (filter === 'all' ? rowsOf(apps, { query, filter, sort, parts: true }) : []), [apps, query, filter, sort]);
  // what is checked stays checked when the search or the filter hides it: the strip counts all of it
  const chosen = useMemo(() => rowsOf(apps, { query: '', filter: 'all', sort, parts: false }).concat(rowsOf(apps, { query: '', filter: 'all', sort, parts: true })).filter((a) => s.picks.has(a.id)), [apps, sort, s.picks]);

  if (!report) {
    return (
      <div className="dj-cl-empty">
        <section className={`pk-mod${s.error ? ' pk-mod--err' : ''}`} aria-label="App" aria-busy={s.loading}>
          <p className="pk-mod-head"><span className="pk-mod-label">APPS</span></p>
          {s.error
            ? <><p className="t-small"><i className="pk-i pk-i--bang pk-i--12" />读不出装了什么：{s.error}</p><button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={() => store.load()}>RETRY</button></>
            : <p className="t-small"><i className="pk-i pk-i--clock pk-i--12" />正在看装了哪些 App</p>}
        </section>
      </div>
    );
  }

  const open = s.parts || !!query.trim();
  const one = chosen.length === 1 ? chosen[0].ref : null;
  const showInDisk = () => {
    if (!one) return;
    disk.pickDrive(one.driveId);
    if (disk.view(one.driveId).root !== 0) disk.drill(one.driveId, 0);
    disk.locate(one.driveId, one.nodeId);
    go('disk');
  };
  const row = (a: AppRow) => <Row key={a.id} a={a} on={s.picks.has(a.id)} busy={s.running} store={store} />;
  const listed = apps.filter((a) => a.kind !== 'component');
  return (
    <div className={`dj-cl dj-apps${s.steps.length || s.residues.length ? ' has-side' : ''}`}>
      <section className="pk-mod dj-cl-full" aria-label="App">
        <p className="pk-mod-head"><span className="pk-mod-label">APPS</span><span className="dj-name">装着的 App</span>
          <span className="dj-cl-head-n"><span className="dj-code">{listed.length} 个 ·</span><b>{formatSize(sum(listed))}</b></span></p>
        <div className="dj-apps-tools">
          <label className="pk-field dj-apps-q"><Px k="search" />
            <input type="text" value={query} onChange={(e) => store.view({ query: e.target.value })} onKeyDown={(e) => { if (e.key === 'Escape') store.view({ query: '' }); }} placeholder="名字或厂商" aria-label="找 App" spellCheck={false} />
            {query && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="清空" onClick={() => store.view({ query: '' })}><i className="pk-i pk-i--x pk-i--12" /></button>}
          </label>
          <Seg name="哪一类" items={FILTERS} at={filter} pick={(id) => store.view({ filter: id })} />
        </div>
        {s.error && <p className="dj-cl-hint t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />没刷新成：{s.error}</p>}
        {report.unscanned.length > 0 && (
          <p className="dj-cl-hint t-small"><i className="pk-i pk-i--clock pk-i--12" />{report.unscanned.join('、')} 还没扫过：那里的 App 只有它自己报的大小
            <button type="button" className="pk-btn pk-btn--sm" onClick={() => { disk.scan(report.unscanned); go('disk'); }}><i className="pk-i pk-i--play pk-i--12" />SCAN {report.unscanned.join(' ')}</button></p>)}
        <div className="dj-ghead dj-apps-gh" role="group" aria-label="怎么排">
          {COLS.map((c) => <button key={c.id} type="button" aria-pressed={c.id === sort} aria-label={c.zh} title={c.zh} className={c.id === sort ? 'is-sort' : undefined} onClick={() => store.view({ sort: c.id })}>{c.label}</button>)}
        </div>
        <div className="dj-cl-scroll" role="group" aria-label="App 列表">
          {rows.map(row)}
          {!rows.length && !parts.length && <p className="dj-cl-msg">没有{query.trim() ? `叫「${query.trim()}」的` : ''}</p>}
          {parts.length > 0 && (
            <button type="button" className="dj-apps-parts" aria-expanded={open} onClick={() => store.view({ parts: !s.parts })}>
              <i className={`pk-i pk-i--${open ? 'triD' : 'triR'} pk-i--12`} /><b>COMPONENTS</b><span className="dj-name">组件</span>
              <span className="t-small">驱动、运行库、Windows 自带的：别的 App 可能要用</span>
              <span className="dj-code">{parts.length} 个 · {formatSize(sum(parts))}</span>
            </button>)}
          {open && parts.map(row)}
        </div>
      </section>
      {(s.steps.length > 0 || s.residues.length > 0) && (
        <div className="dj-cl-side">
          {s.steps.length > 0 && <Queue store={store} steps={s.steps} running={s.running} stopping={s.stopping} nexting={s.nexting} left={s.residues.length} />}
          {s.residues.length > 0 && <Residues store={store} rows={s.residues} picks={s.resPicks} />}
        </div>)}
      <Slot name="stripLeft">
        <i className="pk-i pk-i--file dj-sel-ico" />
        <span className="dj-cl-sum"><span className="dj-size">{formatSize(sum(chosen))}</span><span className="dj-code">{chosen.length} 个 App</span></span>
        <span className="dj-acts">
          {one && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={showInDisk}><i className="pk-i pk-i--out" />SHOW IN DISK</button>}
          <ConfirmButton key={chosen.length ? 'on' : 'off'} label="UNINSTALL" busyLabel="RUNNING…" tone="danger" sm disabled={!chosen.length} busy={s.running}
            title="一个接一个打开它们自己的卸载窗口；商店 App 没有窗口，直接卸" onConfirm={() => store.uninstall(chosen)} />
        </span>
      </Slot>
      {toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>}
    </div>
  );
}

const KIND: Record<AppRow['kind'], string | null> = { desktop: null, game: 'GAME', store: 'STORE', component: null };

function Row({ a, on, busy, store }: { a: AppRow; on: boolean; busy: boolean; store: AppsStore }) {
  const what = (
    <span className="dj-cl-what">
      <span className="dj-cl-l1"><b className="dj-name dj-apps-name">{a.name}</b>{KIND[a.kind] && <em className="pk-tag dj-tag-sm">{KIND[a.kind]}</em>}</span>
      <span className="dj-code dj-cl-where">{[a.publisher, a.version].filter(Boolean).join(' · ') || '—'}</span>
    </span>);
  if (a.broken) {
    return (
      <div className="dj-cl-row dj-apps-row is-broken" title={a.path ?? undefined}>
        <i className="pk-i pk-i--bang pk-i--12" />{what}
        <span className="dj-apps-why"><em className="pk-tag dj-tag-sm">BROKEN</em><span className="t-small">{a.msiError === null ? '卸载程序不在了' : `Windows Installer 卸不掉（${a.msiError}）`}，只能去掉这条记录</span>
          <ConfirmButton label="CLEAR" busyLabel="…" tone="danger" sm disabled={busy} title="从 Windows 的已装列表里去掉，先备份成 .reg" onConfirm={() => store.forget(a)} /></span>
      </div>);
  }
  const days = a.opened === null ? null : Math.floor((Date.now() - a.opened) / 864e5);
  return (
    <button type="button" className="dj-cl-row dj-apps-row" role="checkbox" aria-checked={on} aria-disabled={busy} title={a.path ?? undefined} onClick={() => store.toggle(a.id)}>
      <Check state={on ? 'on' : 'off'} />{what}
      <span className={`dj-cl-age${days !== null && days >= 90 ? ' is-old' : ''}`} title={a.opened === null ? '没有打开过的记录' : `上次打开 ${formatDate(a.opened)}`}>
        {days !== null && days >= 90 && <i className="pk-i pk-i--clock pk-i--12" />}<span className="dj-code">{a.opened === null ? '—' : age(a.opened)}</span></span>
      <span className={`dj-code dj-cl-sz${a.claimed ? ' is-claimed' : ''}`} title={a.bytes === null ? '不知道多大' : a.claimed ? '它自己报的，没量过' : undefined}>{a.bytes === null ? '—' : `${a.claimed ? '约 ' : ''}${formatSize(a.bytes)}`}</span>
    </button>
  );
}

const SAYS: Record<Step['at'], { tag: string; zh: string }> = {
  wait: { tag: 'WAIT', zh: '排着队' },
  open: { tag: 'RUN', zh: '它的卸载窗口开着，跟着点完' },
  handed: { tag: 'RUN', zh: '交给别的程序在卸，等它从列表里消失' },
  closing: { tag: 'RUN', zh: '卸掉了，等它的窗口关上' },
  done: { tag: 'DONE', zh: '卸掉了' },
  kept: { tag: 'KEPT', zh: '没卸：窗口关了，它还在' },
  left: { tag: 'LEFT', zh: '没等它：卸没卸完看它自己的窗口' },
  denied: { tag: 'DENIED', zh: '没给管理员权限' },
  failed: { tag: 'FAIL', zh: '没打开它的卸载程序' },
  unremoved: { tag: 'FAIL', zh: '没卸掉' },
  skipped: { tag: 'SKIP', zh: '停了，没轮到' },
  cleared: { tag: 'CLEARED', zh: '记录去掉了' },
};

function Queue({ store, steps, running, stopping, nexting, left }: { store: AppsStore; steps: readonly Step[]; running: boolean; stopping: boolean; nexting: string | null; left: number }) {
  const now = steps.find(isLive);
  const done = steps.filter((s) => s.at === 'done').length;
  return (
    <section className={`pk-mod${running ? ' pk-mod--run' : ''}`} aria-label="卸载" aria-live="polite">
      <p className="pk-mod-head"><span className="pk-mod-label">UNINSTALL</span><span className="pk-mod-note dj-code">{done} / {steps.filter((s) => s.at !== 'cleared').length}</span>
        {!running && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起卸载结果" onClick={() => store.dismiss()}><i className="pk-i pk-i--x pk-i--12" /></button>}</p>
      <div className="pk-tree">
        {steps.map((s) => (
          <div key={s.id} className={`dj-apps-step is-${s.at}${isLive(s) ? ' is-live' : ''}`}>
            <em className={`pk-tag dj-tag-sm${s.at === 'failed' || s.at === 'unremoved' ? ' dj-cl-fail' : ''}`}>{SAYS[s.at].tag}</em>
            <span className="dj-cl-what"><span className="dj-name dj-apps-name">{s.name}</span>
              <span className="t-small" title={s.detail ?? undefined}>{SAYS[s.at].zh}{s.detail ? `${s.at === 'cleared' ? '，备份在 ' : '：'}${tilde(s.detail)}` : ''}</span></span>
          </div>))}
      </div>
      {running && (
        <p className="dj-apps-ctl">
          <button type="button" className={`pk-btn pk-btn--sm${!now || nexting === now.id || stopping ? ' is-off' : ''}`} aria-disabled={!now || nexting === now.id || stopping} title="不等这一个了，开下一个（它的窗口还开着）"
            onClick={() => { if (now && nexting !== now.id && !stopping) store.next(); }}><i className="pk-i pk-i--play pk-i--12" />NEXT</button>
          <button type="button" className={`pk-btn pk-btn--ghost pk-btn--sm${stopping ? ' is-off' : ''}`} aria-disabled={stopping} title="不等这一个，后面的也不卸了" onClick={() => { if (!stopping) store.stop(); }}><i className="pk-i pk-i--stop pk-i--12" />{stopping ? 'STOPPING…' : 'STOP'}</button>
        </p>)}
      {!running && done > 0 && !left && <p className="dj-cl-none t-small">没有剩下的文件夹</p>}
    </section>
  );
}

function Residues({ store, rows, picks }: { store: AppsStore; rows: readonly Residue[]; picks: ReadonlySet<string> }) {
  const on = rows.filter((r) => picks.has(r.id));
  const apps = [...new Set(rows.map((r) => r.app))];
  return (
    <section className="pk-mod" aria-label="剩下的文件夹">
      <p className="pk-mod-head"><span className="pk-mod-label">LEFTOVERS</span><span className="dj-name">剩下的文件夹</span>
        <span className="dj-cl-head-n"><b>{formatSize(sum(rows))}</b></span>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起剩下的文件夹" onClick={() => store.dismissResidues()}><i className="pk-i pk-i--x pk-i--12" /></button></p>
      <p className="dj-cl-hint t-small"><i className="pk-i pk-i--bang pk-i--12" />完全对得上的勾好了，只是像的没勾</p>
      {apps.map((id) => (
        <div key={id} role="group" aria-label={rows.find((r) => r.app === id)!.appName}>
          <p className="dj-apps-from dj-name">{rows.find((r) => r.app === id)!.appName}</p>
          {rows.filter((r) => r.app === id).map((r) => (
            <button key={r.id} type="button" className="dj-cl-frow dj-apps-res" role="checkbox" aria-checked={picks.has(r.id)} title={`${r.path}\n最近改过 ${formatDate(r.modified)}`} onClick={() => store.toggleResidue(r.id)}>
              <Check state={picks.has(r.id) ? 'on' : 'off'} /><span className="pk-row-name">{tilde(r.path)}</span>
              {r.saves ? <em className="pk-tag dj-tag-sm" title="游戏的存档可能在里面">有存档？</em> : <span />}
              <span className="dj-code dj-cl-sz">{formatSize(r.bytes)}</span>
            </button>))}
        </div>))}
      <p className="dj-apps-ctl"><span className="dj-code">{on.length} 个 · {formatSize(sum(on))}</span><span className="dj-sp" />
        <ConfirmButton key={on.length ? 'on' : 'off'} label="RECYCLE" busyLabel="MOVING…" tone="danger" sm disabled={!on.length} title="移进回收站" onConfirm={() => store.recycle()} /></p>
    </section>
  );
}
