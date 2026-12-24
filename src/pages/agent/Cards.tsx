// The Agent's cards (R1-Agent-Cards): TRASH · COMMAND · MOVE · RULE · ASK, each in every state of the sheet. Pure views over an
// AgentCard; every button goes to `act` (→ api.agent.card). Card CSS: agent.css (r1g-* in the design → dj-cd-*).
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { AgentCard, AskCard, CardAction, CommandCard, MoveCard, RuleCard, TrashCard, TrashItem } from '../../api/types';
import { formatSize } from '../../lib/size';
import { copyText } from '../../lib/clipboard';
import { Who } from './Who';

export type Act = (id: string, a: CardAction) => void;
type Tone = 'wait' | 'run' | 'bad' | 'ok' | 'off';

const TONE_CLASS: Record<Tone, string> = { wait: ' pk-mod--wait', run: ' pk-mod--run', bad: ' pk-mod--err', ok: '', off: '' };
const toneOf = (c: AgentCard): Tone => (c.state === 'waiting' || c.state === 'confirm' ? 'wait' : c.state === 'running' ? 'run' : c.state === 'done' ? 'ok' : c.state === 'skipped' ? 'off' : 'bad');
export const mmss = (ms: number) => { const s = Math.max(0, Math.round(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };

const Edge = () => <span className="pk-card-edge" aria-hidden="true"><i /><i /><i /><i /></span>;

function Shell({ tone, icon, title, right, foot, label, children }: { tone: Tone; icon: string; title: string; right?: ReactNode; foot?: ReactNode; label: string; children: ReactNode }) {
  return (
    <section className={`pk-mod${TONE_CLASS[tone]} dj-cd`} aria-label={label} data-state={tone}>
      {tone === 'wait' && <Edge />}
      <p className="dj-cd-head">
        <span className={`dj-cd-ico dj-cd-ico--${tone === 'off' ? 'none' : tone}`}><i className={`pk-i pk-i--${icon}`} /></span>
        <span className="dj-cd-title">{title}</span>{right}
      </p>
      {children}
      {foot && <div className="dj-cd-foot">{foot}</div>}
    </section>
  );
}

const Sp = () => <span className="dj-sp" />;
const Hint = ({ icon, children }: { icon: string; children: ReactNode }) => <span className="dj-cd-hint"><i className={`pk-i pk-i--${icon}`} />{children}</span>;
const Btn = ({ label, kind, icon, sm, disabled, onClick }: { label: string; kind?: 'ghost' | 'primary' | 'fill' | 'danger'; icon?: string; sm?: boolean; disabled?: boolean; onClick: () => void }) => (
  <button type="button" className={`pk-btn${kind ? ` pk-btn--${kind}` : ''}${sm ? ' pk-btn--sm' : ''}${disabled ? ' is-off' : ''}`} aria-disabled={disabled || undefined} onClick={() => { if (!disabled) onClick(); }}>
    {icon && <i className={`pk-i pk-i--${icon}`} />}{label}
  </button>
);

/** The second click of a double click on the button that was here before must not count as the yes. */
const CONFIRM_AFTER = 600;
function ConfirmBtn({ onClick, ...p }: Parameters<typeof Btn>[0]) {
  const at = useRef(0);
  useEffect(() => { at.current = performance.now(); }, []);
  return <Btn {...p} onClick={() => { if (performance.now() - at.current >= CONFIRM_AFTER) onClick(); }} />;
}

/** COPY: the clipboard, and the button says so for a moment. */
function CopyBtn({ text, kind, sm }: { text: string; kind?: 'ghost' | 'primary'; sm?: boolean }) {
  const [done, setDone] = useState<null | 'ok' | 'bad'>(null);
  const t = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(t.current), []);
  const go = () => {
    copyText(text).then(() => setDone('ok'), () => setDone('bad'));
    clearTimeout(t.current);
    t.current = setTimeout(() => setDone(null), 1500);
  };
  return <Btn label={done === 'ok' ? 'COPIED' : done === 'bad' ? '复制不了' : 'COPY'} kind={kind} icon={done === 'ok' ? 'check' : 'file'} sm={sm} onClick={go} />;
}

// ---------------------------------------------------------------- TRASH

const split = (p: string) => { const i = p.lastIndexOf('\\') + 1; return [p.slice(0, i), p.slice(i)] as const; };
const shortPath = (p: string) => p.replace(/^C:\\Users\\[^\\]+\\/, '');
const Path = ({ p }: { p: string }) => { const [a, b] = split(shortPath(p)); return <span className="dj-cd-path" title={p}><em>{a}</em>{b}</span>; };
const Lock = () => <em className="pk-tag"><i className="pk-i pk-i--lock" />受保护</em>;

function Item({ it, mark, why, toggle, lock }: { it: TrashItem; mark: 'on' | 'off' | 'ok' | 'bad' | 'run' | 'todo'; why: ReactNode; toggle?: () => void; lock?: boolean }) {
  const line = <span className={`dj-cd-why${mark === 'ok' ? ' dj-cd-why--ok' : mark === 'bad' ? ' dj-cd-why--bad' : mark === 'run' ? ' dj-cd-why--run' : ''}`}>{lock && <Lock />}{why}</span>;
  const mid = <><span style={{ minWidth: 0 }}><Path p={it.path} />{line}</span><span className="dj-cd-size">{formatSize(it.bytes)}</span></>;
  if (mark === 'on' || mark === 'off') {
    return (
      <button type="button" className={`pk-opt dj-cd-item${mark === 'off' ? ' is-off' : ''}`} role="checkbox" aria-checked={mark === 'on'} aria-label={shortPath(it.path)} aria-disabled={!toggle || undefined} onClick={toggle}>
        <span className="pk-check"><i className="pk-i pk-i--check pk-i--12" /></span>{mid}
      </button>
    );
  }
  const node = mark === 'ok' ? <i className="pk-i pk-i--check" style={{ color: 'var(--color-ok)' }} />
    : mark === 'bad' ? <i className="pk-i pk-i--x" style={{ color: 'var(--color-bad)' }} />
      : mark === 'run' ? <span className="pk-twinkle" aria-hidden="true">{Array.from({ length: 9 }, (_, i) => <i key={i} />)}</span>
        : <i className="pk-i pk-i--clock" style={{ color: 'var(--color-text-3)' }} />;
  return <div className="dj-cd-item" data-item={it.state}>{node}{mid}</div>;
}

export function TrashView({ c, act, bin }: { c: TrashCard; act: Act; bin: () => void }) {
  const [on, setOn] = useState<ReadonlySet<string>>(() => new Set(c.items.filter((i) => i.checked).map((i) => i.id)));
  // a card coming back to 'waiting' (BACK, RETRY) takes the backend's marks again
  useEffect(() => { if (c.state === 'waiting') setOn(new Set(c.items.filter((i) => i.checked).map((i) => i.id))); }, [c.state]); // eslint-disable-line react-hooks/exhaustive-deps
  const waiting = c.state === 'waiting', confirm = c.state === 'confirm';
  const ids = c.items.filter((i) => on.has(i.id)).map((i) => i.id);
  const sum = c.items.filter((i) => (waiting ? on.has(i.id) : i.checked)).reduce((s, i) => s + i.bytes, 0);
  const toggle = (id: string) => setOn((s) => { const n = new Set(s); if (!n.delete(id)) n.add(id); return n; });
  const okN = c.items.filter((i) => i.state === 'done').length, doneN = c.items.filter((i) => i.state !== 'skipped').length;
  const whyOf = (i: TrashItem) => (i.state === 'failed' ? i.detail ?? '没移成' : i.state === 'moving' ? i.detail ?? '正在移' : i.state === 'done' ? '已移到回收站' : i.why);

  let right: ReactNode = <span className="dj-cd-sum">{formatSize(sum)}</span>;
  if (c.state === 'running') right = <span className="pk-state">RUN</span>;
  else if (c.state === 'done') right = <span className="pk-state pk-state--done">DONE</span>;
  else if (c.state === 'partial' || c.state === 'failed') right = <span className="pk-state pk-state--err">{okN}/{doneN}</span>;
  else if (c.state === 'skipped') right = <span className="pk-state pk-state--off">SKIP</span>;

  let body: ReactNode;
  if (waiting || confirm) {
    body = <div className="dj-cd-items" role="group" aria-label="要移的">{c.items.map((i) => (
      <Item key={i.id} it={i} mark={waiting ? (on.has(i.id) ? 'on' : 'off') : (i.checked ? 'on' : 'off')} toggle={waiting ? () => toggle(i.id) : undefined} lock={!!i.protectedWhy} why={i.protectedWhy ?? i.why} />))}</div>;
  } else {
    const shown = c.state === 'skipped' ? c.items : c.items.filter((i) => i.state !== 'skipped');
    body = <div className="dj-cd-items">{shown.map((i) => (
      <Item key={i.id} it={i} mark={i.state === 'done' ? 'ok' : i.state === 'failed' ? 'bad' : i.state === 'moving' ? 'run' : 'todo'} why={whyOf(i)} lock={!!i.protectedWhy && i.state !== 'done'} />))}</div>;
  }

  let foot: ReactNode = null;
  if (waiting) {
    foot = <>
      <span className="dj-cd-tot">{ids.length === c.items.length ? `${ids.length} 项` : `${ids.length} / ${c.items.length} 项`}</span><Sp />
      <Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} />
      <Btn label="APPROVE" kind="primary" icon="check" disabled={!ids.length} onClick={() => act(c.id, { act: 'approve', items: ids })} />
    </>;
  } else if (confirm) {
    foot = <>
      <i className="pk-i pk-i--lock" style={{ color: 'var(--color-warn)' }} /><span className="dj-cd-q">受保护的也移走？</span><Sp />
      <Btn label="BACK" kind="ghost" onClick={() => act(c.id, { act: 'back' })} />
      <ConfirmBtn label={`MOVE ${c.items.filter((i) => i.checked).length}`} kind="fill" icon="trash" onClick={() => act(c.id, { act: 'confirm' })} />
    </>;
  } else if (c.state === 'done') {
    foot = <><Hint icon="undo">回收站里能还原 · 清空后才腾出</Hint><Sp /><Btn label="BIN" kind="ghost" icon="out" sm onClick={bin} /></>;
  } else if (c.state === 'partial' || c.state === 'failed') {
    foot = <><Hint icon="undo">回收站里能还原</Hint><Sp /><Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} /><Btn label="RETRY" icon="play" onClick={() => act(c.id, { act: 'retry' })} /></>;
  }
  return <Shell tone={toneOf(c)} icon="trash" title="移到回收站" right={right} foot={foot} label="移到回收站">{body}</Shell>;
}

// ---------------------------------------------------------------- COMMAND

const RISK: Record<CommandCard['risk'], ReactNode> = {
  high: <em className="pk-tag pk-tag--high">HIGH</em>,
  medium: <em className="pk-tag pk-tag--wait">MED</em>,
  low: <em className="pk-tag">LOW</em>,
};

function Elapsed({ since }: { since: number | null }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => { const t = setInterval(() => setNow(Date.now()), 500); return () => clearInterval(t); }, []);
  return <span className="dj-cd-time">{mmss(now - (since ?? now))}</span>;
}

const lines = (s: string, n: number) => s.split('\n').filter((l) => l.trim()).slice(-n);

export function CommandView({ c, act }: { c: CommandCard; act: Act }) {
  const confirm = c.state === 'confirm', waiting = c.state === 'waiting' || confirm;
  const [frees, rest] = (c.frees ?? '').split(' · ', 2);
  const out = (n: number, bad = false) => {
    const ls = lines(c.output, n);
    return ls.length ? <div className="dj-cd-out" aria-label="输出">{ls.map((l, i) => <span key={i} className={bad ? 'is-bad' : i === ls.length - 1 && c.state === 'running' ? 'is-last' : undefined}>{l}</span>)}</div> : null;
  };
  let right: ReactNode = RISK[c.risk];
  if (c.admin && waiting) right = <em className="pk-tag pk-tag--high dj-cd-tagx"><i className="pk-i pk-i--shield" />管理员</em>;
  else if (c.state === 'running') right = <><Elapsed since={c.startedAt} /><span className="pk-state">RUN</span></>;
  else if (c.state === 'done') right = <span className="dj-cd-exit dj-cd-exit--ok">EXIT {c.exitCode ?? 0}</span>;
  else if (c.state === 'failed') right = <span className="dj-cd-exit dj-cd-exit--bad">{c.exitCode === null ? 'STOPPED' : `EXIT ${c.exitCode}`}</span>;
  else if (c.state === 'skipped') right = <span className="pk-state pk-state--off">SKIP</span>;

  const body = (
    <>
      <pre className="dj-cd-code" aria-label="命令"><b>›</b>{c.command}</pre>
      {waiting && <>
        <p className="dj-cd-what">{c.what}</p>
        {(c.frees || c.undo) && <dl className="dj-cd-kv">
          {c.frees && <><dt>腾出</dt><dd><b>{frees}</b>{rest ? ` · ${rest}` : ''}</dd></>}
          {c.undo && <><dt>恢复</dt><dd>{c.undo}</dd></>}
        </dl>}
      </>}
      {c.state === 'running' && out(5)}
      {c.state === 'done' && out(3)}
      {c.state === 'failed' && out(3, true)}
    </>
  );
  let foot: ReactNode = null;
  if (confirm) foot = <><Hint icon="shield">用管理员权限跑，动得了系统</Hint><Sp /><Btn label="BACK" kind="ghost" onClick={() => act(c.id, { act: 'back' })} /><ConfirmBtn label="CONFIRM" kind="danger" icon="play" onClick={() => act(c.id, { act: 'confirm' })} /></>;
  else if (waiting) foot = <><CopyBtn text={c.command} kind="ghost" sm /><Sp /><Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} /><Btn label="RUN" kind="primary" icon="play" onClick={() => act(c.id, { act: 'approve' })} /></>;
  else if (c.state === 'running') foot = <><Hint icon="clock">{c.admin ? '15 分钟' : '60 秒'}没输出就停</Hint><Sp /><Btn label="STOP" icon="stop" onClick={() => act(c.id, { act: 'stop' })} /></>;
  else if (c.state === 'done') foot = <><Hint icon="clock">{mmss(c.tookMs ?? 0)}</Hint><Sp /><CopyBtn text={c.command} kind="ghost" sm /></>;
  else if (c.state === 'failed') foot = <><CopyBtn text={c.command} kind="ghost" sm /><Sp /><Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} /><Btn label="RETRY" icon="play" onClick={() => act(c.id, { act: 'retry' })} /></>;
  return <Shell tone={toneOf(c)} icon={c.admin ? 'shield' : 'term'} title="跑一条命令" right={right} foot={foot} label="跑一条命令">{body}</Shell>;
}

// ---------------------------------------------------------------- MOVE

const STAYS: Record<MoveCard['what'], string> = { known: 'Windows 的「位置」跟着改过去', app: '留一个联接，程序照旧找得到', folder: '什么都不留' };
const PHASE: Record<NonNullable<MoveCard['phase']>, string> = { copy: '复制', check: '逐个文件核对', swap: '换过去', delete: '删原件' };
const driveOf = (p: string) => p.slice(0, 2);

export function MoveView({ c, act }: { c: MoveCard; act: Act }) {
  const confirm = c.state === 'confirm', waiting = c.state === 'waiting' || confirm;
  const [src, dst] = c.back ? [c.to, c.from] : [c.from, c.to];
  const title = c.back ? `搬回 ${driveOf(dst)}` : `搬到 ${driveOf(dst)}`;
  const pickable = !c.back && !c.resume && (c.state === 'waiting' || c.state === 'failed') && c.drives.length > 1;
  const part = c.totalBytes > 0 ? Math.min(1, c.doneBytes / c.totalBytes) : null;
  const pct = part === null ? '' : `${Math.floor(part * 100)}%`;

  let right: ReactNode = <span className="dj-cd-sum">{formatSize(c.bytes)}</span>;
  if (c.admin && waiting) right = <><em className="pk-tag pk-tag--high dj-cd-tagx"><i className="pk-i pk-i--shield" />管理员</em>{right}</>;
  else if (c.state === 'running') right = <>{pct && <span className="dj-cd-time">{pct}</span>}<span className="pk-state">RUN</span></>;
  else if (c.state === 'done') right = <span className="pk-state pk-state--done">DONE</span>;
  else if (c.state === 'failed') right = <span className="pk-state pk-state--err">FAIL</span>;
  else if (c.state === 'skipped') right = <span className="pk-state pk-state--off">SKIP</span>;

  let foot: ReactNode = null;
  if (confirm) {
    foot = <><Hint icon="shield">先退出这个程序</Hint><Sp /><Btn label="BACK" kind="ghost" onClick={() => act(c.id, { act: 'back' })} /><ConfirmBtn label="CONFIRM" kind="primary" icon="send" onClick={() => act(c.id, { act: 'confirm' })} /></>;
  } else if (waiting) {
    foot = <><Hint icon="check">核对一样才删原件</Hint><Sp /><Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} /><Btn label="MOVE" kind="primary" icon="send" onClick={() => act(c.id, { act: 'approve' })} /></>;
  } else if (c.state === 'running') {
    const late = c.phase === 'swap' || c.phase === 'delete';
    foot = <><Hint icon="clock">{late ? '快好了' : '停了就当没搬过'}</Hint><Sp /><Btn label="STOP" icon="stop" disabled={late} onClick={() => act(c.id, { act: 'stop' })} /></>;
  } else if (c.state === 'done') {
    foot = c.back ? <Hint icon="check">回到原来的地方了</Hint>
      : <><Hint icon="check">搬好了</Hint><Sp /><Btn label="MOVE BACK" kind="ghost" icon="undo" sm onClick={() => act(c.id, { act: 'moveBack' })} /></>;
  } else if (c.state === 'failed') {
    const there = !c.resume && c.back && !c.proposedBack;
    foot = <><Hint icon="folder">{c.resume ? '搬到一半，点 RETRY 接着搬' : `东西还在 ${driveOf(src)}`}</Hint><Sp />{there && <Btn label="LEAVE" kind="ghost" onClick={() => act(c.id, { act: 'back' })} />}{!c.resume && !there && <Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} />}<Btn label="RETRY" icon="play" onClick={() => act(c.id, { act: 'retry' })} /></>;
  }
  return (
    <Shell tone={toneOf(c)} icon={c.admin ? 'shield' : 'folder'} title={title} right={right} foot={foot} label="搬家">
      <dl className="dj-cd-kv dj-cd-kv--top">
        <dt>从</dt><dd><code className="dj-cd-full" title={src}>{src}</code></dd>
        <dt>到</dt><dd><code className="dj-cd-full" title={dst}>{dst}</code></dd>
        {waiting && <><dt>老位置</dt><dd>{c.back ? '文件夹回来，那边不留' : STAYS[c.what]}</dd></>}
        {waiting && c.why && c.back === c.proposedBack && <><dt>为什么</dt><dd>{c.why}</dd></>}
      </dl>
      {pickable && (
        <div className="dj-cd-drives" role="radiogroup" aria-label="搬到哪块盘">
          {c.drives.map((d) => (
            <button key={d.id} type="button" role="radio" aria-checked={d.to === c.to} className={`pk-chip pk-chip--sm${d.to === c.to ? ' is-on' : ''}`} onClick={() => act(c.id, { act: 'drive', drive: d.id })}>
              {d.id}<span className="dj-code">空 {formatSize(d.free)}</span>
            </button>))}
        </div>)}
      {c.state === 'running' && (
        <div className="dj-cd-prog">
          <p>{c.phase ? PHASE[c.phase] : '准备'}{part !== null && <span className="dj-code">{formatSize(part * c.bytes)} / {formatSize(c.bytes)}</span>}</p>
          <div className="dj-cd-bar" role="progressbar" aria-label="搬了多少" aria-valuenow={part === null ? undefined : Math.floor(part * 100)} aria-valuemin={0} aria-valuemax={100}><i style={{ width: part === null ? (c.phase ? '100%' : 0) : `${part * 100}%` }} /></div>
        </div>)}
      {c.state === 'failed' && c.detail && <p className="dj-cd-bad">{c.detail}</p>}
      {c.state === 'done' && c.detail && <p className="dj-cd-bad">旧的没删干净，还剩 {c.detail}</p>}
    </Shell>
  );
}

// ---------------------------------------------------------------- RULE

export function RuleView({ c, act }: { c: RuleCard; act: Act }) {
  const waiting = c.state === 'waiting';
  const right = waiting ? <span className="dj-cd-sum">{formatSize(c.bytes)}</span>
    : c.state === 'done' ? <span className="pk-state pk-state--done">DONE</span> : <span className="pk-state pk-state--off">SKIP</span>;
  const foot = waiting ? <><Sp /><Btn label="SKIP" kind="ghost" onClick={() => act(c.id, { act: 'skip' })} /><Btn label="ADD" kind="primary" icon="plus" onClick={() => act(c.id, { act: 'approve' })} /></>
    : c.state === 'done' ? <><Hint icon="check">CLEAN 里单独一类</Hint><Sp /><Btn label="UNDO" kind="ghost" icon="undo" sm onClick={() => act(c.id, { act: 'undo' })} /></> : null;
  return (
    <Shell tone={toneOf(c)} icon="plus" title="加进一键清理" right={right} foot={foot} label="加进一键清理">
      <p className="dj-cd-rule">{c.name}</p>
      <dl className="dj-cd-kv">
        <dt>匹配</dt><dd><code>{c.pattern}</code></dd>
        <dt>重建</dt><dd>{c.rebuild}</dd>
        <dt>默认</dt><dd>{c.defaultOn ? '勾上' : '不勾'}</dd>
        {waiting && <><dt>今天</dt><dd>{c.matches} 处 · <b>{formatSize(c.bytes)}</b></dd></>}
      </dl>
    </Shell>
  );
}

// ---------------------------------------------------------------- ASK

export function AskView({ c, act, at, of }: { c: AskCard; act: Act; at: number; of: number }) {
  const first = c.options.find((o) => o.isDefault) ?? c.options[0];
  const [pick, setPick] = useState(first?.id ?? '');
  const waiting = c.state === 'waiting';
  const onKey = (e: React.KeyboardEvent) => {
    const n = Number(e.key);
    if (waiting && Number.isInteger(n) && n >= 1 && n <= c.options.length) { e.preventDefault(); setPick(c.options[n - 1].id); }
  };
  const tone = toneOf(c);
  return (
    <section className={`pk-mod${TONE_CLASS[tone]} pk-ask dj-cd-ask`} aria-label="Agent 问你" data-state={tone} onKeyDown={onKey}>
      {tone === 'wait' && <Edge />}
      <p className="pk-mod-head"><span className="pk-mod-label">ASK</span><Who /><span className="pk-mod-count" style={{ marginLeft: 'auto' }}>{at}/{of}</span></p>
      <p className="pk-ask-q">{c.question}</p>
      {c.detail && <p className="pk-ask-d">{c.detail}</p>}
      {waiting ? (
        <>
          <div className="pk-ask-opts" role="radiogroup" aria-label={c.question}>
            {c.options.map((o, i) => (
              <button key={o.id} type="button" className="pk-opt" role="radio" aria-checked={pick === o.id} onClick={() => setPick(o.id)}>
                <span className="pk-radio" />
                <span><b className="pk-opt-name">{o.label}{o.isDefault && <> <em className="pk-tag pk-tag--rec">DEFAULT</em></>}</b>{o.hint && <span className="pk-opt-desc">{o.hint}</span>}</span>
                <span className="pk-opt-key">{i + 1}</span>
              </button>))}
          </div>
          <div className="pk-ask-foot">
            <button type="button" className="pk-btn pk-btn--ghost" onClick={() => act(c.id, { act: 'skip' })}>LATER</button><span className="pk-sp" />
            <button type="button" className="pk-btn pk-btn--primary" onClick={() => act(c.id, { act: 'answer', option: pick })}>SUBMIT</button>
          </div>
        </>
      ) : (
        <p className="dj-cd-answered"><i className={`pk-i pk-i--${c.state === 'done' ? 'check' : 'clock'} pk-i--12`} />
          {c.state === 'done' ? `你选了：${c.options.find((o) => o.id === c.answer)?.label ?? c.answer}` : '之后再说'}</p>
      )}
    </section>
  );
}

// ---------------------------------------------------------------- any card

export function CardView({ c, act, bin, cards }: { c: AgentCard; act: Act; bin: () => void; cards: readonly AgentCard[] }) {
  if (c.kind === 'trash') return <TrashView c={c} act={act} bin={bin} />;
  if (c.kind === 'command') return <CommandView c={c} act={act} />;
  if (c.kind === 'move') return <MoveView c={c} act={act} />;
  if (c.kind === 'rule') return <RuleView c={c} act={act} />;
  const asks = cards.filter((x) => x.kind === 'ask');
  return <AskView c={c} act={act} at={asks.findIndex((x) => x.id === c.id) + 1} of={asks.length} />;
}

/** The CARDS list's row for a card: icon, name, count · size, state tag. */
export function cardRow(c: AgentCard): { icon: string; name: string; n: string; tag: { text: string; cls: string } } {
  const tag = c.state === 'waiting' || c.state === 'confirm' ? { text: 'WAIT', cls: 'pk-tag--wait' }
    : c.state === 'running' ? { text: 'RUN', cls: '' }
      : c.state === 'done' ? { text: 'DONE', cls: 'pk-tag--ok' }
        : c.state === 'skipped' ? { text: 'SKIP', cls: '' }
          : c.kind === 'command' && c.exitCode === null ? { text: 'STOP', cls: '' }
            : { text: 'FAIL', cls: 'pk-tag--high' };
  if (c.kind === 'trash') return { icon: 'trash', name: '移到回收站', n: `${c.items.length} 项 · ${formatSize(c.items.reduce((s, i) => s + i.bytes, 0))}`, tag };
  if (c.kind === 'command') return { icon: c.admin ? 'shield' : 'term', name: '跑一条命令', n: c.command.length > 22 ? `${c.command.slice(0, 21)}…` : c.command, tag };
  if (c.kind === 'move') return { icon: c.admin ? 'shield' : 'folder', name: c.back ? `搬回 ${driveOf(c.from)}` : `搬到 ${driveOf(c.to)}`, n: `${split(c.from)[1]} · ${formatSize(c.bytes)}`, tag };
  if (c.kind === 'rule') return { icon: 'plus', name: '加进一键清理', n: `${c.matches} 处 · ${formatSize(c.bytes)}`, tag };
  return { icon: 'ask', name: '问你', n: c.question.length > 20 ? `${c.question.slice(0, 19)}…` : c.question, tag };
}
