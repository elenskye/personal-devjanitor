// CLEAN's small shared parts (design/src/r1/clean.mjs: check(), itemRow(), groupHead()) and path / label helpers.
import type { ReactNode } from 'react';
import type { CleanGroup, CleanItem } from '../../api/types';
import { formatSize } from '../../lib/size';
import type { Tri } from './select';

/** `C:\Users\me\…` → `~\…` (the design's tilde()); other paths unchanged. */
export const tilde = (p: string) => p.replace(/^[A-Za-z]:\\Users\\(?!Public\\|Default\\)[^\\]+(?=\\|$)/, '~');
/** The folder a file sits in, with a trailing \ (the lists' dim part). */
export const folderOf = (path: string) => { const i = path.lastIndexOf('\\'); return i < 0 ? '' : `${tilde(path.slice(0, i))}\\`; };
export const fileName = (path: string) => path.slice(path.lastIndexOf('\\') + 1);
export const label = (i: Pick<CleanItem, 'name' | 'item'>) => (i.item ? `${i.name}\\${i.item}` : i.name);

export const GROUP: Record<CleanGroup, { label: string; name: string }> = {
  proj: { label: 'PROJECTS', name: '项目依赖和构建产物' },
  dl: { label: 'DOWNLOADS', name: '下载缓存' },
  app: { label: 'APP CACHE', name: 'App 缓存' },
  sys: { label: 'SYSTEM', name: '系统' },
  agent: { label: 'AGENT', name: 'Agent 加的' },
};

export function Check({ state }: { state: Tri }) {
  if (state === 'part') return <span className="pk-check dj-cl-part" aria-hidden="true"><i /></span>;
  return <span className="pk-check" aria-hidden="true"><i className="pk-i pk-i--check pk-i--12" /></span>;
}

const N = 28;
/** Peck's block progress (pk-blocks), as in the scan module. */
export function Blocks({ frac, n = N }: { frac: number; n?: number }) {
  const on = Math.floor(Math.max(0, Math.min(1, frac)) * n);
  return (
    <div className="pk-blocks" style={{ ['--pk-n' as string]: n }} aria-hidden="true">
      {Array.from({ length: n }, (_, i) => <i key={i} className={i < on ? 'is-on' : i === on ? 'is-head' : undefined} style={i < on ? { animationDelay: `${(i * 0.07).toFixed(2)}s` } : undefined} />)}
    </div>
  );
}

function Idle({ i, idleDays }: { i: CleanItem; idleDays: number }) {
  if (i.inUse) return <span className="dj-cl-idle" title={`${i.inUse} 正在用：关掉它再点 RECHECK`}><em className="pk-tag">IN USE</em><span className="dj-code">{i.inUse}</span></span>;
  if (i.admin) return <span className="dj-cl-idle" title="要管理员权限：由管理员助手清，每次开 App 问一次"><em className="pk-tag"><i className="pk-i pk-i--shield pk-i--12" />ADMIN</em></span>;
  if (i.idleDays == null) return <span className="dj-cl-idle" />;
  const old = i.idleDays >= idleDays;
  return (
    <span className={`dj-cl-idle${old ? ' is-old' : ''}`} title={`${i.idleDays} 天没动过`}>
      {old && <i className="pk-i pk-i--clock pk-i--12" />}<span className="dj-code">{i.idleDays === 0 ? '今天' : `${i.idleDays} 天`}</span>
    </span>
  );
}

/** One cleanable item: check · name / where · idle, in use or admin · size; `drive`: its drive as a tag (several drives in one list). */
export function ItemRow({ i, on, idleDays, toggle, drive }: { i: CleanItem; on: boolean; idleDays: number; toggle: () => void; drive?: boolean }) {
  const off = !!i.inUse;
  const row = (
    <button type="button" className={`dj-cl-row${off ? ' is-off' : ''}`} role="checkbox" aria-checked={on && !off} aria-disabled={off} onClick={off ? undefined : toggle}>
      <Check state={on && !off ? 'on' : 'off'} />
      <span className="dj-cl-what">
        <span className="dj-cl-l1">{drive && <em className="pk-tag dj-tag-sm">{i.driveId}</em>}<b className="dj-name">{i.name}</b>{i.item && <span className="dj-code dj-cl-item">{i.item}</span>}</span>
        <span className="dj-code dj-cl-where" title={i.path}>{tilde(i.path)}</span>
      </span>
      <Idle i={i} idleDays={idleDays} />
      <span className="dj-code dj-cl-sz">{formatSize(i.bytes)}</span>
    </button>
  );
  return i.note ? <>{row}<p className="dj-cl-big t-small"><i className="pk-i pk-i--bang pk-i--12" /><span>占了 {formatSize(i.bytes)}：{i.note}</span></p></> : row;
}

interface GroupHeadProps {
  g: CleanGroup; state: Tri; on: number; total: number; can: boolean; toggle: () => void;
  note?: ReactNode;
  /** Done view: the group can be shut; absent = always open. */
  open?: { open: boolean; set: (open: boolean) => void };
}

export function GroupHead({ g, state, on, total, can, toggle, note, open }: GroupHeadProps) {
  const G = GROUP[g];
  return (
    <p className="pk-mod-head dj-cl-ghead">
      <button type="button" className="dj-cl-gcheck" role="checkbox" aria-checked={state === 'on' ? true : state === 'part' ? 'mixed' : false}
        aria-label={`整类勾选 ${G.name}`} disabled={!can} onClick={toggle}><Check state={state} /></button>
      <span className="pk-mod-label">{G.label}</span><span className="dj-name dj-cl-gname">{G.name}</span>{note}
      <span className="pk-mod-note">
        {on > 0 ? <><b className="dj-cl-gon">{formatSize(on)}</b><span className="dj-code"> / {formatSize(total)}</span></> : <span className="dj-code dj-cl-gtot">{formatSize(total)}</span>}
      </span>
      {open && (
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-expanded={open.open} aria-label={open.open ? `收起${G.name}` : `展开${G.name}`} onClick={() => open.set(!open.open)}>
          <i className={`pk-i pk-i--${open.open ? 'triD' : 'triR'} pk-i--12 dj-cl-tri`} /></button>)}
    </p>
  );
}
