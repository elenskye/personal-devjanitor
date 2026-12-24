// The floating Agent panel over DISK / CLEAN / ENV (R1-Env-Ask): top-right, the latest question with its steps, answer and
// cards; collapsible to a small tab that keeps the count of cards waiting. Asking from the strip (or an ASK button) opens it.
import { useEffect, useRef } from 'react';
import type { AgentTurn } from '../../api/types';
import { useClear } from './Clear';
import { Conversation } from './Conversation';
import { selectPending, useAgent, WAITING, type AgentStore } from './store';
import './agent.css';
import { Who } from './Who';

function Ask({ t }: { t: AgentTurn }) {
  return (
    <p className="dj-ap-ask">
      <span className="pk-prompt">›</span>
      {t.context && <span className="pk-chip pk-chip--sm is-on"><i className="pk-i pk-i--folder pk-i--12" />{t.context.label}</span>}
      <span className="dj-name">{t.ask}</span>
    </p>
  );
}

export function AgentPanel({ agent, go }: { agent: AgentStore; go: (p: 'clean' | 'set' | 'agent') => void }) {
  const mode = useAgent(agent, (s) => s.panel);
  const allTurns = useAgent(agent, (s) => s.turns);
  const allCards = useAgent(agent, (s) => s.cards);
  const pending = useAgent(agent, selectPending);
  const clear = useClear(agent);
  const body = useRef<HTMLDivElement>(null);

  // from the latest question on: its turn, its cards and what the cards answered
  const from = allTurns.reduce((k, t, i) => (t.ask !== null ? i : k), -1);
  const turns = from < 0 ? [] : allTurns.slice(from);
  const ids = new Set(turns.map((t) => t.id));
  const cards = allCards.filter((c) => ids.has(c.turnId));
  const last = turns[turns.length - 1];
  const tail = last ? `${turns.length}:${last.answer.length}:${last.steps.length}:${cards.length}` : '';
  useEffect(() => { body.current?.scrollTo?.({ top: body.current.scrollHeight }); }, [tail, mode]);

  if (mode === 'none' || !turns.length) return null;
  if (mode === 'tab') {
    return (
      <div className="dj-float dj-float--tr dj-ap-tab">
        <button type="button" className="pk-chip" aria-label="展开 Agent" onClick={() => agent.setPanel('open')}><i className="pk-i pk-i--expand pk-i--12" />AGENT{pending > 0 && <span className="dj-ap-n">{pending}</span>}</button>
      </div>
    );
  }
  const wait = cards.some(WAITING);
  const running = turns.some((t) => t.state === 'running');
  const failed = last.state === 'failed';
  const note = running ? '在答' : wait ? '等你' : failed ? '没答完' : '完成';
  return (
    <div className="dj-float dj-float--tr dj-ap">
      <section className={`pk-mod dj-agent dj-ap-mod${wait ? ' pk-mod--wait' : ''}`} aria-label="Agent">
        {wait && <span className="pk-card-edge" aria-hidden="true"><i /><i /><i /><i /></span>}
        <p className="pk-mod-head">
          <span className="pk-mod-label">AGENT</span><Who /><span className="pk-mod-note">{note}</span>
          <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="清空对话" title="清空对话" onClick={clear.ask}><i className="pk-i pk-i--trash" /></button>
          <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="全屏看对话" title="在 AGENT 页看" onClick={() => go('agent')}><i className="pk-i pk-i--out" /></button>
          <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起 Agent" onClick={() => agent.setPanel('tab')}><i className="pk-i pk-i--collapse" /></button>
        </p>
        {clear.row}
        <div className="dj-ap-body" ref={body}>
          <Conversation turns={turns} cards={cards} compact act={(id, a) => void agent.card(id, a)} bin={() => agent.openBin()} source={(id, n) => agent.openSource(id, n)}
            stop={() => agent.stop()} retry={(id) => void agent.retry(id)} go={go} asked={(t) => <Ask t={t} />} />
        </div>
      </section>
    </div>
  );
}
