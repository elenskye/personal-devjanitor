// The conversation: per question its line, the AGENT module (steps, answer, tally), then the cards it proposed, each followed by
// the model's one-line remark once the card finished (a `fromCard` turn, shown compactly). R1-Agent / R1-Agent-NoKey.
import { Fragment, useEffect, useState, type ReactNode } from 'react';
import type { AgentCard, AgentError, AgentStep, AgentTally, AgentTurn } from '../../api/types';
import { formatSize } from '../../lib/size';
import { CardView, mmss, type Act } from './Cards';
import { Markdown } from './markdown';
import { Who } from './Who';

export const hhmm = (ms: number) => { const d = new Date(ms); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; };

// ---------------------------------------------------------------- steps

const STEP_CLASS: Record<AgentStep['state'], string> = { running: 'pk-step--run', ok: 'pk-step--ok', failed: 'pk-step--fail' };
const STEP_ICON: Record<AgentStep['state'], string> = { running: 'clock', ok: 'check', failed: 'x' };

function Step({ s }: { s: AgentStep }) {
  const code = s.code && !s.title.includes(s.code) ? <> <code>{s.code}</code></> : null;
  return (
    <li className={`pk-step ${STEP_CLASS[s.state]}`} data-step={s.kind}>
      <span className="pk-step-node"><i className={`pk-i pk-i--${STEP_ICON[s.state]} pk-i--12`} /></span>
      <div>
        <p className="pk-step-head"><b className="pk-step-name">{s.title}{code}</b><span className="pk-step-time">{s.state === 'running' ? '…' : mmss(s.ms)}</span></p>
        {s.detail && <p className="pk-step-desc">{s.detail}</p>}
      </div>
    </li>
  );
}

// ---------------------------------------------------------------- errors

const ERR_TITLE: Record<AgentError['code'], string> = {
  network: '连不上模型', auth: 'Key 不对或过期了', balance: '账户余额不够', rate: '请求太多，等一会儿',
  server: '模型那边出错了', bad: '请求被拒了', rounds: '查了 12 轮还没答完', noKey: '还没配这个模型的 Key',
};
const ERR_NOTE: Partial<Record<AgentError['code'], string>> = { network: '网络断了，问题和上面这步都留着' };

function useCountdown(sec: number | null, key: string) {
  const [left, setLeft] = useState(sec ?? 0);
  useEffect(() => {
    setLeft(sec ?? 0);
    if (!sec) return;
    const t = setInterval(() => setLeft((l) => Math.max(0, l - 1)), 1000);
    return () => clearInterval(t);
  }, [sec, key]);
  return left;
}

function ErrorFoot({ turn, e, retry, setKey }: { turn: AgentTurn; e: AgentError; retry: () => void; setKey: () => void }) {
  const [open, setOpen] = useState(false);
  const left = useCountdown(e.code === 'rate' ? e.retryAfterSec : null, turn.id);
  const raw = [e.status ? `HTTP ${e.status}` : null, e.message, e.detail].filter(Boolean).join('\n');
  const needKey = e.code === 'auth' || e.code === 'noKey';
  return (
    <>
      <div className="dj-ag-why">
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" aria-expanded={open} onClick={() => setOpen(!open)}><i className={`pk-i pk-i--${open ? 'triD' : 'triR'}`} />DETAILS</button>
        <span className="dj-sp" />
        {needKey
          ? <button type="button" className="pk-btn pk-btn--danger" onClick={setKey}><i className="pk-i pk-i--gear" />SET KEY</button>
          : <>
            {left > 0 && <span className="dj-cd-hint"><i className="pk-i pk-i--clock" />{mmss(left * 1000)}</span>}
            <button type="button" className={`pk-btn pk-btn--danger${left > 0 ? ' is-off' : ''}`} disabled={left > 0} onClick={retry}><i className="pk-i pk-i--play" />RETRY</button>
          </>}
      </div>
      {open && <pre className="dj-ag-raw">{raw}</pre>}
    </>
  );
}

// ---------------------------------------------------------------- tally

const Sw = ({ cls }: { cls: string }) => <i className={`dj-sw ${cls}`} aria-hidden="true" />;

export function Tally({ t, go }: { t: AgentTally; go: () => void }) {
  const rows = t.parts.filter((p) => p.how !== 'bin');
  const bins = t.parts.filter((p) => p.how === 'bin');
  // the big number: what is freed at once; with none of that, what emptying the Recycle Bin frees; never 0 B
  const big = t.direct > 0 ? { bytes: t.direct, label: '直接能腾出', after: '能腾出' } : { bytes: t.bin, label: '清空回收站后能腾出', after: '清空回收站后腾出' };
  return (
    <div className="dj-ag-tally">
      {big.bytes > 0 && <p className="dj-ag-big" aria-label={big.label}><span className="dj-name">约</span><b>{formatSize(big.bytes)}</b><span className="dj-name">{big.after}</span></p>}
      <div className="dj-ag-parts">
        {rows.map((p, i) => (
          <Fragment key={i}>
            <span className="dj-name"><Sw cls={p.how === 'clean' ? 'dj-ag-sw--auto' : 'dj-ag-sw--ask'} />{p.label}</span>
            <b>{formatSize(p.bytes)}</b>
            {p.how === 'clean'
              ? <span><button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={go}><i className="pk-i pk-i--out" />CLEAN</button></span>
              : <span className="dj-ag-note">{p.note}</span>}
          </Fragment>))}
        {t.bin > 0 && (bins.length ? bins : [{ label: '移到回收站的', bytes: t.bin, note: null }]).map((p, i) => (
          <Fragment key={`b${i}`}>
            <span className="dj-name dj-ag-binrow"><Sw cls="dj-ag-sw--ask dj-ag-sw--pend" />{p.label}</span>
            <b className="dj-ag-binrow">{formatSize(p.bytes)}</b>
            <span className="dj-ag-note dj-ag-binrow"><i className="pk-i pk-i--trash" />清空后才腾出</span>
          </Fragment>))}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- sources

const host = (url: string) => { try { return new URL(url).host.replace(/^www\./, ''); } catch { return url; } };

/** The pages behind the answer's [n]: a click opens one in the default browser. */
function Sources({ turn, open }: { turn: AgentTurn; open: ViewProps['source'] }) {
  if (!turn.sources.length) return null;
  return (
    <div className="dj-ag-src">
      <span className="pk-mod-label">SOURCES</span>
      <ol aria-label="网页来源">
        {turn.sources.map((s) => (
          <li key={s.n}>
            <button type="button" className="pk-row dj-ag-srcrow" title={s.url} onClick={() => open(turn.id, s.n)}>
              <span className="dj-code">[{s.n}]</span><span className="dj-ag-srcname">{s.title}</span><span className="dj-code">{host(s.url)}</span><i className="pk-i pk-i--out" />
            </button>
          </li>))}
      </ol>
    </div>
  );
}

// ---------------------------------------------------------------- one turn

export interface ViewProps {
  turns: readonly AgentTurn[];
  cards: readonly AgentCard[];
  act: Act;
  bin: () => void;
  source: (turnId: string, n: number) => void;
  stop: () => void;
  retry: (turnId: string) => void;
  go: (p: 'clean' | 'set') => void;
  /** The panel is narrower: no map, tighter. */
  compact?: boolean;
}

export function TurnView({ turn, source, stop, retry, go, compact }: { turn: AgentTurn } & Pick<ViewProps, 'source' | 'stop' | 'retry' | 'go' | 'compact'>) {
  const failed = turn.state === 'failed' && turn.error;
  const running = turn.state === 'running';
  const lastFailed = turn.steps.length > 0 && turn.steps[turn.steps.length - 1].state === 'failed';
  const err = turn.error;
  return (
    <Wrap flat={!!compact} className={`dj-ag-turn${failed ? ' dj-ag-fail' : ''}`} err={!!failed} busy={running} state={turn.state}>
      {!compact && <p className="pk-mod-head">
        <span className="pk-mod-label">AGENT</span><Who />
        <span className="pk-mod-note dj-code">{turn.steps.length} 步{turn.tookMs > 0 ? ` · ${mmss(turn.tookMs)}` : ''}</span>
        {running && <button type="button" className="pk-btn pk-btn--sm" onClick={stop}><i className="pk-i pk-i--stop" />STOP</button>}
      </p>}
      {compact && running && <p className="dj-ag-stop"><button type="button" className="pk-btn pk-btn--sm" onClick={stop}><i className="pk-i pk-i--stop" />STOP</button></p>}
      {(turn.steps.length > 0 || failed) && (
        <ol className="dj-ag-steps">
          {turn.steps.map((s) => <Step key={s.id} s={s} />)}
          {failed && err && !lastFailed && <Step s={{ id: 'err', kind: 'scan', title: ERR_TITLE[err.code], code: null, detail: ERR_NOTE[err.code] ?? err.message, state: 'failed', ms: 0 }} />}
        </ol>
      )}
      {turn.answer && <div className="dj-ag-answer"><Markdown text={turn.answer} /></div>}
      <Sources turn={turn} open={source} />
      {turn.tally && <Tally t={turn.tally} go={() => go('clean')} />}
      {running && !turn.answer && turn.steps.every((s) => s.state !== 'running') && <p className="dj-ag-wait"><span className="pk-twinkle" aria-hidden="true">{Array.from({ length: 9 }, (_, i) => <i key={i} />)}</span>在想</p>}
      {turn.state === 'stopped' && (
        <div className="dj-ag-why"><span className="dj-cd-hint"><i className="pk-i pk-i--stop" />你让它停了</span><span className="dj-sp" /><button type="button" className="pk-btn" onClick={() => retry(turn.id)}><i className="pk-i pk-i--play" />RETRY</button></div>)}
      {failed && err && <ErrorFoot turn={turn} e={err} retry={() => retry(turn.id)} setKey={() => go('set')} />}
    </Wrap>
  );
}

/** The turn's frame: a Peck module on the page, nothing around it inside the floating panel (which is the module). */
function Wrap({ flat, className, err, busy, state, children }: { flat: boolean; className: string; err: boolean; busy: boolean; state: string; children: ReactNode }) {
  return flat
    ? <div className={`${className} dj-ag-flat`} aria-label="Agent 的回答" aria-busy={busy} data-turn={state}>{children}</div>
    : <section className={`pk-mod ${className}${err ? ' pk-mod--err' : ''}`} aria-label="Agent 的回答" aria-busy={busy} data-turn={state}>{children}</section>;
}

/** The model's remark on a finished card: one line under it. */
function Remark({ turn, source, retry, go }: { turn: AgentTurn } & Pick<ViewProps, 'source' | 'retry' | 'go'>) {
  if (turn.state === 'failed' && turn.error) {
    return (
      <p className="dj-ag-remark dj-ag-remark--bad" data-remark="failed"><i className="pk-i pk-i--x pk-i--12" />{ERR_TITLE[turn.error.code]}
        {turn.error.code === 'auth' || turn.error.code === 'noKey'
          ? <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => go('set')}>SET KEY</button>
          : <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => retry(turn.id)}>RETRY</button>}</p>);
  }
  return (
    <>
      <div className="dj-ag-remark" data-remark={turn.state}><i className="pk-i pk-i--chat pk-i--12" /><Markdown text={turn.answer || (turn.state === 'running' ? '…' : '')} /></div>
      <Sources turn={turn} open={source} />
    </>
  );
}

/** Everything in order. Cards sit under the turn that proposed them; their `fromCard` turns under the card, with what those propose. */
export function Conversation(p: ViewProps & { asked: (t: AgentTurn) => ReactNode }) {
  const { turns, cards } = p;
  const cardIds = new Set(cards.map((c) => c.id));
  const cardsOf = (turnId: string): ReactNode => cards.filter((c) => c.turnId === turnId).map((c) => (
    <div key={c.id} id={`dj-card-${c.id}`} className="dj-ag-cardwrap">
      <CardView c={c} act={p.act} bin={p.bin} cards={cards} />
      {turns.filter((t) => t.fromCard === c.id).map((r) => <Fragment key={r.id}><Remark turn={r} source={p.source} retry={p.retry} go={p.go} />{cardsOf(r.id)}</Fragment>)}
    </div>));
  return (
    <>
      {turns.map((t) => {
        if (t.fromCard && cardIds.has(t.fromCard)) return null; // shown under its card
        return (
          <Fragment key={t.id}>
            {t.ask !== null && p.asked(t)}
            {t.fromCard ? <Remark turn={t} source={p.source} retry={p.retry} go={p.go} /> : <TurnView turn={t} source={p.source} stop={p.stop} retry={p.retry} go={p.go} compact={p.compact} />}
            {cardsOf(t.id)}
          </Fragment>
        );
      })}
    </>
  );
}

export function Question({ t }: { t: AgentTurn }) {
  return (
    <p className="dj-ag-me">
      <span className="pk-prompt">›</span>
      {t.context && <span className="pk-chip pk-chip--sm is-on dj-ag-ctx"><i className="pk-i pk-i--folder pk-i--12" />{t.context.label}</span>}
      <span className="dj-name">{t.ask}</span><span className="dj-ag-at dj-code">{hhmm(t.at)}</span>
    </p>
  );
}
