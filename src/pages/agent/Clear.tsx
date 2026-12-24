// CLEAR: deletes the conversation, asked once more in place. On AGENT's strip and in the floating panel's head.
import { useEffect, useState } from 'react';
import { AWAY, useAgent, type AgentStore } from './store';

/** [asking, the question's row]; `ask` opens it. It closes itself after a while. */
export function useClear(agent: AgentStore) {
  const [on, setOn] = useState(false);
  const away = useAgent(agent, (s) => s.cards.filter(AWAY).length);
  useEffect(() => {
    if (!on) return;
    const t = setTimeout(() => setOn(false), 8000);
    return () => clearTimeout(t);
  }, [on]);
  const row = on ? (
    <span className="dj-ag-clear" role="group" aria-label="清空对话">
      <span>{away ? `清空？搬走的 ${away} 个以后要叫 Agent 才能搬回来` : '对话和卡片都删掉？'}</span>
      <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={() => setOn(false)}>BACK</button>
      <button type="button" className="pk-btn pk-btn--danger pk-btn--sm" onClick={() => { setOn(false); void agent.clear(); }}><i className="pk-i pk-i--trash" />CONFIRM</button>
    </span>
  ) : null;
  return { row, ask: () => setOn(true) };
}
