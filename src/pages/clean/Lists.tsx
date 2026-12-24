// The lists you pick from (R1-Clean-Lists), the shown drives merged, largest first: DUPES (left, with BIG / INSTALLERS / SYSTEM previews on the right), and the
// full BIG / INSTALLERS / LEFTOVERS (a check per row) and SYSTEM (sizes and how each is handled; only WinSxS has a button, SLIM) views. What is checked
// goes to the Recycle Bin in one Windows operation: RECYCLE in the strip, CONFIRM in place.
import { useEffect, useMemo } from 'react';
import type { DupeGroup, Leftover, ListResult, ListRow, SystemItem } from '../../api/types';
import { daysSince, formatDate, formatSize, formatTook } from '../../lib/size';
import { ConfirmButton } from '../../shell/ConfirmButton';
import { Slot } from '../../shell/Slots';
import { useDisk } from '../disk/store';
import { Blocks, Check, fileName, folderOf, tilde } from './parts';
import { canCheck, copyKey, dupeTotals, keepOf } from './select';
import { useClean, type CleanStore, type Loaded, type Slimmed, type View } from './store';

/** One list kind over the shown drives: what has loaded, as one; null until something has. */
function useMerged<T>(store: CleanStore, kind: 'big' | 'packs' | 'left' | 'sys', driveIds: readonly string[], join: (xs: T[]) => T) {
  const by = useClean(store, (s) => s[kind]) as Readonly<Record<string, Loaded<T>>>;
  const key = driveIds.join(' ');
  return useMemo(() => {
    const got = key.split(' ').flatMap((d) => (by[d] ? [{ d, ...by[d] }] : []));
    const data = got.flatMap((g) => (g.data ? [g.data] : []));
    return { data: data.length ? join(data) : null, error: got.filter((g) => g.error).map((g) => `${driveIds.length > 1 ? `${g.d} ` : ''}${g.error}`).join('；') || null };
  }, [by, key]); // eslint-disable-line react-hooks/exhaustive-deps
}
const joinLists = (xs: ListResult[]): ListResult => ({
  total: xs.reduce((a, x) => a + x.total, 0), totalBytes: xs.reduce((a, x) => a + x.totalBytes, 0),
  rows: xs.flatMap((x) => x.rows).sort((a, b) => b.alloc - a.alloc),
});
const joinLeft = (xs: Leftover[][]) => xs.flat().sort((a, b) => b.bytes - a.bytes);
/** Several drives: only what is there (each would list its own empty rows). */
const joinSys = (xs: SystemItem[][]) => (xs.length > 1 ? xs.flat().filter((s) => s.bytes > 0).sort((a, b) => b.bytes - a.bytes) : xs[0]);

/** "7 个月" / "12 天" (the design's ages). */
export function age(ms: number, now = Date.now()) {
  const d = daysSince(ms, now);
  if (d === null) return '–';
  if (d < 30) return d === 0 ? '今天' : `${d} 天`;
  const m = Math.floor(d / 30.44);
  return m < 24 ? `${m} 个月` : `${Math.floor(m / 12)} 年`;
}

const SYS_NOTE: Record<SystemItem['kind'], string> = {
  pagefile: '虚拟内存：在系统设置里调小或换到别的盘',
  hiberfil: '休眠文件：关休眠可去掉',
  swapfile: '跟着虚拟内存走',
  winsxs: '组件库：SLIM 清掉被新版本换下来的旧文件',
  restore: '还原点：在「系统保护」里删旧的',
  windowsOld: '旧的 Windows：在「存储」里删',
  wsl: 'WSL 的盘：里面清完再压缩',
  docker: 'Docker 的盘：清掉不用的镜像再压缩',
};
const isFileName = (n: string) => /\.[a-z0-9]{2,5}$/i.test(n);

const Expand = ({ zh, go }: { zh: string; go: () => void }) => (
  <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label={`展开${zh}`} title={`展开${zh}`} onClick={go}><i className="pk-i pk-i--expand" /></button>);

function RecycleStrip({ bytes, count, unit = '个文件', onRecycle }: { bytes: number; count: number; unit?: string; onRecycle: () => Promise<void> }) {
  return (
    <Slot name="stripLeft">
      <i className="pk-i pk-i--file dj-sel-ico" />
      <span className="dj-cl-sum"><span className="dj-size">{formatSize(bytes)}</span><span className="dj-code">{count} {unit}</span></span>
      <span className="dj-acts"><ConfirmButton key={count ? 'on' : 'off'} label="RECYCLE" busyLabel="MOVING…" tone="danger" sm disabled={!count} onConfirm={onRecycle} /></span>
    </Slot>
  );
}

// ---------------------------------------------------------------- previews (right of DUPES)

function BigPreview({ r, go }: { r: ListResult | null; go: (v: View) => void }) {
  return (
    <section className="pk-mod" aria-label="大文件">
      <p className="pk-mod-head"><span className="pk-mod-label">BIG</span><span className="dj-name">大文件</span>
        <span className="pk-mod-note dj-code">{r ? `${r.total} 个 · ${formatSize(r.totalBytes)}` : '…'}</span><Expand zh="大文件" go={() => go('big')} /></p>
      <div className="pk-tree">
        {r?.rows.slice(0, 5).map((x) => (
          <div key={`${x.driveId}${x.id}`} className="pk-row dj-cl-r"><i className="pk-i pk-i--file pk-i--12" /><span className="pk-row-name" title={x.path}><em>{folderOf(x.path)}</em>{x.name}</span>
            <span className={`dj-cl-age${x.old ? ' is-old' : ''}`}>{x.old && <i className="pk-i pk-i--clock pk-i--12" />}<span className="dj-code">{age(x.modified)}</span></span>
            <span className="dj-code dj-cl-sz">{formatSize(x.alloc)}</span></div>))}
      </div>
    </section>
  );
}

function PackPreview({ r, go }: { r: ListResult | null; go: (v: View) => void }) {
  return (
    <section className="pk-mod" aria-label="安装包和压缩包">
      <p className="pk-mod-head"><span className="pk-mod-label">INSTALLERS</span><span className="dj-code dj-cl-where" title="~\Downloads · ~\Desktop">~\Downloads · ~\Desktop</span>
        <span className="pk-mod-note dj-code">{r ? `${r.total} 个 · ${formatSize(r.totalBytes)}` : '…'}</span><Expand zh="安装包和压缩包" go={() => go('packs')} /></p>
      <div className="pk-tree">
        {r?.rows.slice(0, 4).map((x) => (
          <div key={`${x.driveId}${x.id}`} className="pk-row dj-cl-r--2"><i className="pk-i pk-i--file pk-i--12" />
            <span className="pk-row-name" title={x.path}><em>{folderOf(x.path).replace(/^~\\(Downloads|Desktop)\\/, '')}</em>{x.name}</span>
            <span className="dj-code dj-cl-sz">{formatSize(x.alloc)}</span></div>))}
      </div>
    </section>
  );
}

function SysPreview({ items, go }: { items: SystemItem[] | null; go: (v: View) => void }) {
  return (
    <section className="pk-mod" aria-label="系统占用">
      <p className="pk-mod-head"><span className="pk-mod-label">SYSTEM</span><span className="dj-name">系统占用</span><span className="pk-mod-note" /><Expand zh="系统占用" go={() => go('sys')} /></p>
      <div className="pk-tree">
        {items?.map((s) => (
          <div key={s.driveId + s.path} className={`pk-row dj-cl-r--sys${s.bytes ? '' : ' is-none'}`} title={SYS_NOTE[s.kind]}>
            <i className={`pk-i pk-i--${isFileName(s.name) || s.kind === 'windowsOld' ? 'file' : 'folder'} pk-i--12`} />
            <span className="dj-cl-sn">{isFileName(s.name) || /^[A-Za-z.]+$/.test(s.name) ? <span className="dj-code">{s.name}</span> : <span className="dj-name">{s.name}</span>}</span>
            <span className="dj-code dj-cl-sz">{s.bytes ? formatSize(s.bytes) : '—'}</span>
          </div>))}
      </div>
    </section>
  );
}

// ---------------------------------------------------------------- DUPES

function DupeGroupView({ store, g, gi, picks }: { store: CleanStore; g: DupeGroup; gi: number; picks: ReadonlySet<string> }) {
  const keep = keepOf(g, picks);
  const out = g.copies.filter((c) => picks.has(copyKey(c))).length;
  // Copies can go by other names than the group's: then each row says its own.
  const named = g.copies.some((c) => fileName(c.path) !== g.name);
  return (
    <div className="dj-cl-dg">
      <p className="dj-cl-dh"><i className="pk-i pk-i--file pk-i--12" /><span className="dj-code dj-cl-dn">{g.name}</span><span className="dj-code dj-cl-each">{formatSize(g.bytes)}</span>
        <b className="dj-cl-x">×{g.copies.length}</b><span className="dj-sp" />{out > 0 && <span className="dj-code dj-cl-out">{formatSize(g.bytes * out)}</span>}</p>
      {g.copies.map((c) => {
        const k = copyKey(c), on = picks.has(k), isKeep = keep === k && !c.lock, off = !on && !canCheck(g, picks, c);
        return (
          <button key={k} type="button" className={`dj-cl-copy${off ? ' is-off' : ''}`} role="checkbox" aria-checked={on} aria-disabled={off}
            title={c.lock ? '受保护的地方，不能移' : isKeep ? '每组至少留一份' : c.path} onClick={() => store.toggleCopy(gi, k)}>
            <Check state={on ? 'on' : 'off'} />
            <span className="dj-code dj-cl-dir"><span>{folderOf(c.path)}</span>{named && <b>{fileName(c.path)}</b>}</span>
            <span className="dj-code dj-cl-t">{formatDate(c.modified)}</span>
            <span className="dj-cl-keep">
              {c.lock ? <em className="pk-tag dj-tag-sm"><i className="pk-i pk-i--lock pk-i--12" />LOCK</em> : isKeep ? <em className="pk-tag dj-tag-sm"><i className="pk-i pk-i--lock pk-i--12" />KEEP</em> : null}
            </span>
          </button>);
      })}
    </div>
  );
}

const PHASE = { size: '比大小', head: '比头尾', full: '比全文' } as const;

function DupesModule({ store, driveIds }: { store: CleanStore; driveIds: string[] }) {
  const d = useClean(store, (s) => s.dupes);
  const r = d.result;
  const where = '在你的用户文件夹（跳过 AppData 和依赖、缓存）和扫过的其他盘里找 ≥ 1 MB 的相同文件。';
  return (
    <section className={`pk-mod dj-cl-full${d.phase === 'run' ? ' pk-mod--run' : d.phase === 'error' ? ' pk-mod--err' : ''}`} aria-label="重复文件">
      <p className="pk-mod-head"><span className="pk-mod-label">DUPES</span><span className="dj-name">重复文件</span>
        {r && d.phase !== 'run' && <span className="dj-cl-head-n"><span className="dj-code">{r.groups.length} 组 · 多占</span><b>{formatSize(r.wasteBytes)}</b></span>}
        {d.phase === 'run'
          ? <button type="button" className="pk-btn pk-btn--sm pk-btn--ghost" style={{ marginLeft: 'auto' }} onClick={() => store.dupesCancel()}><i className="pk-i pk-i--stop pk-i--12" />CANCEL</button>
          : r && <button type="button" className="pk-btn pk-btn--sm pk-btn--ghost" onClick={() => void store.dupesStart(driveIds)}><i className="pk-i pk-i--play pk-i--12" />AGAIN</button>}
      </p>
      <p className="dj-cl-hint t-small"><i className="pk-i pk-i--shield pk-i--12" />内容只在本机比较，不读给别人、不发给模型</p>
      {d.phase === 'run' && (
        <div className="dj-cl-start">
          <p className="dj-cl-run"><span className="pk-state">RUN</span><span className="dj-name">{PHASE[d.progress?.phase ?? 'size']}</span>
            <Blocks frac={d.progress && d.progress.total ? d.progress.done / d.progress.total : 0} />
            <span className="dj-code">{d.progress ? `${d.progress.done} / ${d.progress.total}` : '…'}</span></p>
        </div>)}
      {d.phase !== 'run' && !r && (
        <div className="dj-cl-start">
          <p className="t-small">{where}</p>
          {d.error && <p className="t-small" style={{ color: 'var(--color-bad)' }}><i className="pk-i pk-i--bang pk-i--12" /> 没找完：{d.error}</p>}
          <div><button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={() => void store.dupesStart(driveIds)}><i className="pk-i pk-i--play pk-i--12" />START</button></div>
        </div>)}
      {d.phase !== 'run' && r && (
        <div className="dj-cl-scroll">
          {r.groups.length === 0 ? <p className="dj-cl-msg">没找到重复的文件</p> : r.groups.map((g, gi) => <DupeGroupView key={`${g.name}:${copyKey(g.copies[0])}`} store={store} g={g} gi={gi} picks={d.picks} />)}
        </div>)}
    </section>
  );
}

/** Copies are looked for over every scanned drive (`others` too): one may sit on C:, the other on D:. */
export function DupesView({ store, driveIds, others, go }: { store: CleanStore; driveIds: string[]; others: string[]; go: (v: View) => void }) {
  const big = useMerged(store, 'big', driveIds, joinLists).data;
  const packs = useMerged(store, 'packs', driveIds, joinLists).data;
  const sys = useMerged(store, 'sys', driveIds, joinSys).data;
  const d = useClean(store, (s) => s.dupes);
  const t = d.result ? dupeTotals(d.result.groups, d.picks) : { bytes: 0, count: 0 };
  const items = d.result ? d.result.groups.flatMap((g) => g.copies.filter((c) => d.picks.has(copyKey(c))).map((c) => ({ driveId: c.driveId, nodeId: c.nodeId, path: c.path }))) : [];
  const scans = useDisk(store.disk, (s) => [...driveIds, ...others].map((id) => `${id}${s.version[id] ?? 0}`).join());
  useEffect(() => { void store.dupesSync(); }, [store, scans]);
  return (
    <>
      <div className="dj-cl-main dj-cl-main--fill">
        <div className="dj-cl-grid">
          <DupesModule store={store} driveIds={[...driveIds, ...others]} />
          <div className="dj-cl-side"><BigPreview r={big} go={go} /><PackPreview r={packs} go={go} /><SysPreview items={sys} go={go} /></div>
        </div>
      </div>
      {d.result && d.phase !== 'run' && <RecycleStrip bytes={t.bytes} count={t.count} onRecycle={() => store.recycle(items)} />}
    </>
  );
}

// ---------------------------------------------------------------- BIG · INSTALLERS (full)

function FileRow({ x, on, toggle, ageCol }: { x: ListRow; on: boolean; toggle: () => void; ageCol: boolean }) {
  const off = x.lock;
  return (
    <button type="button" className={`dj-cl-frow${off ? ' is-off' : ''}`} role="checkbox" aria-checked={on && !off} aria-disabled={off}
      title={off ? `${x.path}（受保护，不能移）` : x.path} onClick={off ? undefined : toggle}>
      <Check state={on && !off ? 'on' : 'off'} />
      <span className="pk-row-name">{off && <i className="pk-i pk-i--lock pk-i--12" />}<em>{folderOf(x.path)}</em>{x.name}</span>
      {ageCol ? <span className={`dj-cl-age${x.old ? ' is-old' : ''}`}>{x.old && <i className="pk-i pk-i--clock pk-i--12" />}<span className="dj-code">{age(x.modified)}</span></span> : <span />}
      <span className="dj-code dj-cl-sz">{formatSize(x.alloc)}</span>
    </button>
  );
}

export function FileListView({ store, driveIds, kind, bigMinBytes, bigOldDays }: { store: CleanStore; driveIds: string[]; kind: 'big' | 'packs'; bigMinBytes: number; bigOldDays: number }) {
  const st = useMerged(store, kind, driveIds, joinLists);
  useClean(store, (s) => s.listPicks);
  const r = st.data;
  const rows = r?.rows ?? [];
  const at = (x: ListRow) => ({ driveId: x.driveId, nodeId: x.id });
  const chosen = rows.filter((x) => store.isPicked(kind, at(x)) && !x.lock);
  const big = kind === 'big';
  return (
    <>
      <div className="dj-cl-main dj-cl-main--fill">
        <section className="pk-mod dj-cl-full" aria-label={big ? '大文件' : '安装包和压缩包'}>
          <p className="pk-mod-head">
            <span className="pk-mod-label">{big ? 'BIG' : 'INSTALLERS'}</span>
            {big ? <span className="dj-name">大文件</span> : <span className="dj-code dj-cl-where">~\Downloads · ~\Desktop</span>}
            <span className="dj-cl-head-n"><span className="dj-code">{r ? `${r.total} 个 ·` : '…'}</span>{r && <b>{formatSize(r.totalBytes)}</b>}</span>
          </p>
          <p className="dj-cl-hint t-small">
            {big ? <><i className="pk-i pk-i--clock pk-i--12" />≥ {formatSize(bigMinBytes)}；{bigOldDays} 天没改过的标了钟。选了的移到回收站</>
              : <><i className="pk-i pk-i--file pk-i--12" />下载和桌面里的安装包、压缩包。选了的移到回收站</>}
          </p>
          {st.error && <p className="dj-cl-msg">读不出来：{st.error}</p>}
          {r && (
            <div className="dj-cl-scroll" role="group" aria-label={big ? '大文件' : '安装包和压缩包'}>
              {rows.length === 0 ? <p className="dj-cl-msg">没有</p>
                : rows.map((x) => <FileRow key={copyKey(at(x))} x={x} ageCol={big} on={store.isPicked(kind, at(x))} toggle={() => store.toggleRow(kind, x.driveId, copyKey(at(x)))} />)}
              {r.total > rows.length && <p className="dj-cl-more dj-code">还有 {r.total - rows.length} 个更小的没列出</p>}
            </div>)}
        </section>
      </div>
      <RecycleStrip bytes={chosen.reduce((a, x) => a + x.alloc, 0)} count={chosen.length} onRecycle={() => store.recycle(chosen.map((x) => ({ ...at(x), path: x.path })))} />
    </>
  );
}

// ---------------------------------------------------------------- LEFTOVERS (full)

function LeftRow({ x, on, toggle }: { x: Leftover; on: boolean; toggle: () => void }) {
  const off = x.protected;
  return (
    <button type="button" className={`dj-cl-frow${off ? ' is-off' : ''}`} role="checkbox" aria-checked={on && !off} aria-disabled={off}
      title={off ? `${x.path}（Program Files 受保护：只看大小，用它的卸载程序或问 Agent）` : x.path} onClick={off ? undefined : toggle}>
      <Check state={on && !off ? 'on' : 'off'} />
      <span className="pk-row-name">{off && <i className="pk-i pk-i--lock pk-i--12" />}<em>{folderOf(x.path)}</em>{x.name}</span>
      <span className="dj-cl-age is-old"><i className="pk-i pk-i--clock pk-i--12" /><span className="dj-code">{age(x.modified)}</span></span>
      <span className="dj-code dj-cl-sz">{formatSize(x.bytes)}</span>
    </button>
  );
}

export function LeftoversView({ store, driveIds }: { store: CleanStore; driveIds: string[] }) {
  const st = useMerged(store, 'left', driveIds, joinLeft);
  useClean(store, (s) => s.listPicks);
  const rows = st.data;
  const chosen = (rows ?? []).filter((x) => store.isPicked('left', x) && !x.protected);
  const total = (rows ?? []).reduce((a, x) => a + x.bytes, 0);
  return (
    <>
      <div className="dj-cl-main dj-cl-main--fill">
        <section className="pk-mod dj-cl-full" aria-label="App 残留">
          <p className="pk-mod-head"><span className="pk-mod-label">LEFTOVERS</span><span className="dj-name">App 残留</span>
            <span className="dj-cl-head-n"><span className="dj-code">{rows ? `${rows.length} 个 ·` : '…'}</span>{rows && <b>{formatSize(total)}</b>}</span></p>
          <p className="dj-cl-hint t-small"><i className="pk-i pk-i--clock pk-i--12" />AppData、ProgramData、Program Files 里没有已装程序认领的文件夹（≥ 20 MB，30 天没动）。游戏的可能有存档，看清再选；选了的移到回收站</p>
          {st.error && <p className="dj-cl-msg">读不出来：{st.error}</p>}
          {rows && (
            <div className="dj-cl-scroll" role="group" aria-label="App 残留">
              {rows.length === 0 ? <p className="dj-cl-msg">没有</p>
                : rows.map((x) => <LeftRow key={copyKey(x)} x={x} on={store.isPicked('left', x)} toggle={() => store.toggleRow('left', x.driveId, copyKey(x))} />)}
            </div>)}
        </section>
      </div>
      <RecycleStrip bytes={chosen.reduce((a, x) => a + x.bytes, 0)} count={chosen.length} unit="个文件夹" onRecycle={() => store.recycle(chosen.map((x) => ({ driveId: x.driveId, nodeId: x.nodeId, path: x.path })))} />
    </>
  );
}

// ---------------------------------------------------------------- SYSTEM (full)

/** What the last SLIM did to WinSxS; `scanning`: the scan that will tell is on its way. */
function slimmed(last: Slimmed, scanning: boolean) {
  if (last.after === null) return `${last.stopped ? '停了' : '瘦好了'}，${scanning ? '正在重新扫描…' : '点 RESCAN 看腾出多少'}`;
  const a = formatSize(last.before), b = formatSize(last.after);
  if (last.after >= last.before || a === b) return last.stopped ? '停了，还没腾出空间' : '没有能清的旧版本了';
  return last.stopped ? `停了，${a} → ${b}` : `${a} → ${b} · ${formatTook(last.tookMs)}`;
}

/** WinSxS' row: SLIM (asks once in place), its progress with STOP, what the last one did. */
function SlimCell({ store, driveId }: { store: CleanStore; driveId: string }) {
  const { run, last, error } = useClean(store, (s) => s.slim);
  // a scan is queued or running, or it is done and its list is still loading
  const scanning = useDisk(store.disk, (s) => s.run?.driveId === driveId || s.queue.includes(driveId) || s.summaries[driveId]?.finishedAt !== last?.scannedAt);
  if (run) {
    return (
      <span className="dj-cl-note dj-cl-slim" role="status" aria-label="正在瘦身">
        <span className="pk-state">RUN</span><Blocks frac={(run.percent ?? 0) / 100} n={14} />
        <span className="dj-code">{run.percent === null ? '…' : `${Math.floor(run.percent)} %`}</span>
        <button type="button" className={`pk-btn pk-btn--ghost pk-btn--sm${run.stopping ? ' is-off' : ''}`} aria-disabled={run.stopping} onClick={() => { if (!run.stopping) store.slimStop(); }}>
          <i className="pk-i pk-i--stop pk-i--12" />{run.stopping ? 'STOPPING…' : 'STOP'}</button>
      </span>);
  }
  const said = error ? `没瘦成：${error}` : !last ? SYS_NOTE.winsxs : slimmed(last, scanning);
  return (
    <span className="dj-cl-note dj-cl-slim">
      <span className={error ? 'is-bad' : undefined}>{said}</span>
      <ConfirmButton label="SLIM" busyLabel="SLIM…" tone="primary" sm icon="play" title="Windows 自己的 DISM 来清，要管理员权限，几分钟到十几分钟；已装的更新照样能卸" onConfirm={() => store.slim(driveId)} />
    </span>);
}

export function SystemView({ store, driveIds }: { store: CleanStore; driveIds: string[] }) {
  const st = useMerged(store, 'sys', driveIds, joinSys);
  const items = st.data;
  const total = (items ?? []).reduce((a, s) => a + s.bytes, 0);
  return (
    <div className="dj-cl-main">
      <section className="pk-mod" aria-label="系统占用">
        <p className="pk-mod-head"><span className="pk-mod-label">SYSTEM</span><span className="dj-name">系统占用</span>
          <span className="dj-cl-head-n">{items && <b>{formatSize(total)}</b>}</span></p>
        <p className="dj-cl-hint t-small"><i className="pk-i pk-i--term pk-i--12" />只列大小：这些要用系统自己的办法处理，可以问 Agent 怎么清；WinSxS 能在这里瘦身</p>
        {st.error && <p className="dj-cl-msg">读不出来：{st.error}</p>}
        <div className="pk-tree">
          {items?.map((s) => (
            <div key={s.driveId + s.path} className={`dj-cl-srow${s.bytes ? '' : ' is-none'}`}>
              <i className={`pk-i pk-i--${isFileName(s.name) || s.kind === 'windowsOld' ? 'file' : 'folder'} pk-i--12`} />
              <span className="dj-cl-what">
                {isFileName(s.name) || /^[A-Za-z.]+$/.test(s.name) ? <span className="dj-code">{s.name}</span> : <span className="dj-name">{s.name}</span>}
                <span className="dj-code dj-cl-where" title={s.path}>{tilde(s.path)}</span>
              </span>
              {s.kind === 'winsxs' && s.bytes > 0 ? <SlimCell store={store} driveId={s.driveId} /> : <span className="dj-cl-note">{s.bytes ? SYS_NOTE[s.kind] : '没有'}</span>}
              <span className="dj-code dj-cl-sz">{s.bytes ? formatSize(s.bytes) : '—'}</span>
            </div>))}
          {items?.length === 0 && <p className="dj-cl-msg">没有</p>}
        </div>
      </section>
    </div>
  );
}
