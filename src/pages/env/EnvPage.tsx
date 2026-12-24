// ENV (R1-Env, -More, -None): what languages and tools are installed, how big, which version is the default. Read-only.
// Top row pinned (total + legend), below it three columns that scroll. A click selects a version row / data chip / unknown
// folder; the strip then offers SHOW IN DISK and COPY PATH. ASK on an unknown folder asks the Agent 「这是什么」 with that folder as context.
import { useEffect, useMemo, type KeyboardEvent, type ReactNode } from 'react';
import type { EnvData, EnvTool, EnvUnknown, EnvVersion } from '../../api/types';
import { formatSize } from '../../lib/size';
import type { Page } from '../../lib/nav';
import { Slot } from '../../shell/Slots';
import { copyText } from '../../lib/clipboard';
import { useDisk, type DiskStore } from '../disk/store';
import { bodyOf, cacheOf, groupBytes, halves, hasSize, LABEL, layoutEnv, scaleOf, short, sum, type Group } from './layout';
import { chipLabel, useAgent, useAgentContext, type AgentStore } from '../agent/store';
import { envContext, findSel, useEnv, type EnvStore } from './store';
import './env.css';

const sz = (b: number | null) => (b === null ? '—' : formatSize(b));
/** Reload keys: the report's sizes come from the latest scans. */
const scanKey = (summaries: Record<string, { finishedAt: number }>, version: Record<string, number>) =>
  Object.keys(summaries).sort().map((d) => `${d}:${summaries[d].finishedAt}:${version[d] ?? 0}`).join(',');

export function EnvPage({ store, disk, agent, go }: { store: EnvStore; disk: DiskStore; agent: AgentStore; go: (p: Page) => void }) {
  const report = useEnv(store, (s) => s.report);
  const loading = useEnv(store, (s) => s.loading);
  const error = useEnv(store, (s) => s.error);
  const selPath = useEnv(store, (s) => s.sel);
  const mode = useDisk(disk, (s) => s.mode);
  const toast = useDisk(disk, (s) => s.toast);
  const key = useDisk(disk, (s) => scanKey(s.summaries, s.version));
  const loaded = useDisk(disk, (s) => s.loaded);

  // first open, and again whenever a scan finished or a tree changed (sizes, unknown folders)
  useEffect(() => { if (loaded) store.load(); }, [store, loaded, key]);
  // mock: ?sel=v18.20.8 opens with that row selected (screenshots)
  useEffect(() => {
    if (mode !== 'mock' || !report || selPath) return;
    const want = new URLSearchParams(window.location.search).get('sel');
    if (!want) return;
    const paths = [...report.groups.flatMap((g) => g.tools.flatMap((t) => [...t.versions.map((v) => v.path), ...t.data.map((d) => d.path)])), ...report.unknown.map((u) => u.path)];
    const hit = paths.find((p) => p.toLowerCase().endsWith(want.toLowerCase()));
    if (hit) store.select(hit);
  }, [mode, report, selPath, store]);

  const sel = useMemo(() => findSel(report, selPath), [report, selPath]);
  const keySet = useAgent(agent, (s) => s.keySet);
  useAgentContext(agent, useMemo(() => envContext(report, selPath), [report, selPath]));
  const ask = (u: EnvUnknown) => {
    if (!keySet) { go('set'); return; }
    void agent.ask('这是什么', { context: { label: chipLabel(u.name), path: u.path, driveId: u.ref.driveId, nodeId: u.ref.nodeId }, panel: true });
  };
  const scale = useMemo(() => scaleOf(report?.groups ?? []), [report]);
  const layout = useMemo(() => layoutEnv(report?.groups ?? [], !!report?.unknown.length), [report]);

  if (!report) {
    return (
      <div className="dj-env-empty">
        {error ? (
          <section className="pk-mod pk-mod--err" aria-label="环境">
            <p className="pk-mod-head"><span className="pk-mod-label">ENV</span></p>
            <p className="t-small dj-env-msg"><i className="pk-i pk-i--bang pk-i--12" />读不出环境：{error}</p>
            <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={() => store.load()}>RETRY</button>
          </section>
        ) : (
          <section className="pk-mod pk-mod--sunk" aria-label="环境" aria-busy={loading}>
            <p className="pk-mod-head"><span className="pk-mod-label">ENV</span></p>
            <p className="t-small dj-env-msg"><i className="pk-i pk-i--clock pk-i--12" />正在看装了哪些语言和工具</p>
          </section>
        )}
      </div>
    );
  }

  const tools = report.groups.flatMap((g) => g.tools);
  const body = sum(tools.map(bodyOf)), cache = sum(tools.map(cacheOf)), unk = sum(report.unknown.map((u) => u.bytes));
  const known = tools.some(hasSize);
  const letters = report.unscanned;
  const pick = (path: string) => store.select(path);
  const showInDisk = () => {
    if (!sel?.ref) return;
    const { driveId, nodeId } = sel.ref;
    disk.pickDrive(driveId);
    if (disk.view(driveId).root !== 0) disk.drill(driveId, 0);
    disk.locate(driveId, nodeId);
    go('disk');
  };
  const scanThem = () => { disk.scan(letters); go('disk'); };
  const col = (c: number) => layout.cols[c].map((s) => s.kind === 'unknown'
    ? <UnknownMod key="unknown" items={report.unknown} sel={selPath} scale={scale} pick={pick} ask={ask} keySet={keySet} />
    : <GroupMod key={s.group.id} g={s.group} sel={selPath} scale={scale} pick={pick} />);

  return (
    <div className="dj-env">
      {error && <p className="dj-env-err t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />没刷新成：{error}</p>}
      <div className="dj-env-top">
        {known && <>
          <span className="dj-size">{formatSize(body + cache + unk)}</span>
          <Leg kind="b" name="本体" bytes={body} />
          <Leg kind="k" name="缓存和数据" bytes={cache} />
          {!!report.unknown.length && <Leg kind="q" name="认不出" bytes={unk} />}
        </>}
        {letters.length > 0 && <>
          <span className="dj-env-hint"><i className="pk-i pk-i--clock pk-i--12" />{letters.join('、')} 还没扫过：先扫一遍才有大小和认不出来的文件夹</span>
          <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" onClick={scanThem}><i className="pk-i pk-i--play pk-i--12" />SCAN {letters.join(' ')}</button>
        </>}
      </div>
      <div className="dj-env-scroll">
        <div className="dj-env-grid">
          {layout.wide && <div className="dj-env-wide"><GroupMod g={layout.wide} wide sel={selPath} scale={scale} pick={pick} /></div>}
          {[0, 1, 2].map((i) => <div key={i} className={`dj-env-col dj-env-col--${i + 1}${layout.wide && i < 2 ? '' : ' dj-env-col--full'}`}>{col(i)}</div>)}
        </div>
      </div>
      <Slot name="stripLeft">
        {sel && <Strip path={sel.path} bytes={sel.bytes} old={sel.old} onShow={sel.ref ? showInDisk : null} onCopy={() => copyText(sel.path).then(() => disk.notify('已复制路径', 'ok'), () => disk.notify('复制不了', 'bad'))} />}
      </Slot>
      {toast && <div className="dj-toast" role="status" key={toast.id}><p className="pk-toast">{toast.tone === 'bad' ? <i className="pk-i pk-i--bang" /> : <i className="pk-i pk-i--check" />}{toast.text}</p></div>}
    </div>
  );
}

function Leg({ kind, name, bytes }: { kind: 'b' | 'k' | 'q'; name: string; bytes: number }) {
  return <span className="dj-env-leg"><i className={`dj-env-sw dj-env-sw--${kind}`} /><span className="dj-name">{name}</span><span className="dj-code">{formatSize(bytes)}</span></span>;
}

function Strip({ path, bytes, old, onShow, onCopy }: { path: string; bytes: number | null; old: boolean; onShow: (() => void) | null; onCopy: () => void }) {
  const cut = path.lastIndexOf('\\') + 1;
  return (
    <>
      <i className="pk-i pk-i--folder dj-sel-ico" />
      <span className="dj-path dj-code" title={path}>{path.slice(0, cut)}<b>{path.slice(cut)}</b></span>
      <span className="dj-size">{sz(bytes)}</span>
      {old && <em className="pk-tag dj-env-old" title="官方不再维护，也不是默认用的">OLD</em>}
      <span className="dj-acts">
        {onShow && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={onShow}><i className="pk-i pk-i--out" />SHOW IN DISK</button>}
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={onCopy}><i className="pk-i pk-i--file" />COPY PATH</button>
      </span>
    </>
  );
}

interface Common { sel: string | null; scale: (b: number) => number; pick: (path: string) => void }

function GroupMod({ g, wide, ...c }: { g: Group; wide?: boolean } & Common): ReactNode {
  const total = groupBytes(g);
  const none = g.tools.every((t) => !hasSize(t));
  const list = (ts: EnvTool[]) => ts.map((t) => <Tool key={t.id} t={t} {...c} />);
  const [a, b] = halves(g.tools);
  return (
    <section className="pk-mod dj-env-mod" aria-label={LABEL[g.id]}>
      <p className="pk-mod-head"><span className="pk-mod-label">{LABEL[g.id]}</span><span className="pk-mod-note" /><span className="dj-code dj-env-mtot">{none ? '—' : formatSize(total)}</span></p>
      {wide ? <div className="dj-env-split"><div>{list(a)}</div><div>{list(b)}</div></div> : list(g.tools)}
    </section>
  );
}

function Tool({ t, sel, scale, pick }: { t: EnvTool } & Common) {
  const b = bodyOf(t), k = cacheOf(t);
  const none = !hasSize(t);
  return (
    <div className="dj-env-tool">
      <p className="dj-env-head">
        <span className="dj-env-name">{t.name}</span>
        {t.note ? <span className="dj-env-note"><i className="pk-i pk-i--bang pk-i--12" />{t.note}</span> : <span />}
        <span className="dj-env-bar" aria-hidden="true">{!none && <><i className="dj-env-b" style={{ width: scale(b) }} />{k > 0 && <i className="dj-env-k" style={{ width: scale(k) }} />}</>}</span>
        <span className="dj-env-tot dj-code">{none ? '—' : formatSize(b + k)}</span>
      </p>
      {t.versions.length > 0 && <div className="pk-tree">{t.versions.map((v) => <VersionRow key={v.path} v={v} many={t.versions.length > 1} on={v.path === sel} pick={pick} />)}</div>}
      {t.data.length > 0 && <p className="dj-env-cs">{t.data.map((d) => <Chip key={d.path} d={d} on={d.path === sel} pick={pick} />)}</p>}
    </div>
  );
}

function VersionRow({ v, many, on, pick }: { v: EnvVersion; many: boolean; on: boolean; pick: (p: string) => void }) {
  const title = v.by ? `${v.path}\n${v.by}` : v.path;
  return (
    <button type="button" className={`pk-row dj-env-v${v.isDefault ? ' is-def' : ''}${on ? ' is-on' : ''}`} title={title} aria-pressed={on} onClick={() => pick(v.path)}>
      <i className="dj-env-sw dj-env-sw--b" aria-hidden="true" />
      <span className="pk-row-name">{v.label}</span>
      {v.isDefault && many ? <em className="pk-tag dj-env-def">DEFAULT</em> : v.old ? <em className="pk-tag dj-env-old">OLD</em> : <span />}
      <span className="dj-code dj-env-path">{short(v.path)}</span>
      <span className="dj-code dj-env-sz">{sz(v.bytes)}</span>
    </button>
  );
}

function Chip({ d, on, pick }: { d: EnvData; on: boolean; pick: (p: string) => void }) {
  return (
    <button type="button" className={`dj-env-c${on ? ' is-on' : ''}`} title={d.path} aria-pressed={on} onClick={() => pick(d.path)}>
      <i className="dj-env-sw dj-env-sw--k" aria-hidden="true" /><span>{d.name}</span><b>{sz(d.bytes)}</b>
    </button>
  );
}

function UnknownMod({ items, sel, scale, pick, ask, keySet }: { items: EnvUnknown[]; ask: (u: EnvUnknown) => void; keySet: boolean } & Common) {
  const onKey = (e: KeyboardEvent, path: string) => {
    if (e.target === e.currentTarget && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); pick(path); }
  };
  const date = (ms: number) => new Date(ms).toISOString().slice(0, 10);
  return (
    <section className="pk-mod dj-env-mod" aria-label="UNKNOWN">
      <p className="pk-mod-head"><span className="pk-mod-label">UNKNOWN</span><span className="pk-mod-note" /><span className="dj-code dj-env-mtot">{formatSize(sum(items.map((u) => u.bytes)))}</span></p>
      <div className="pk-tree">
        {items.map((u) => (
          <div key={u.path} className={`pk-row dj-env-u${u.path === sel ? ' is-on' : ''}`} title={u.path} tabIndex={0} aria-current={u.path === sel || undefined} onClick={() => pick(u.path)} onKeyDown={(e) => onKey(e, u.path)}>
            <i className="pk-i pk-i--folder pk-i--12" />
            <span className="pk-row-name">{short(u.path)}</span>
            <span className="dj-code dj-env-date">{date(u.modified)}</span>
            <span className="dj-env-bar" aria-hidden="true"><i className="dj-env-q" style={{ width: scale(u.bytes) || 1 }} /></span>
            <span className="dj-code dj-env-sz">{formatSize(u.bytes)}</span>
            <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" title={keySet ? '问 Agent 这是什么' : '先配 Key'} aria-label={`ASK ${u.name}`} onClick={(e) => { e.stopPropagation(); ask(u); }}><i className="pk-i pk-i--ask" />ASK</button>
          </div>
        ))}
      </div>
    </section>
  );
}
