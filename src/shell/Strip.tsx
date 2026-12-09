// Bottom strip: the page's slot on the left, the Agent prompt at the right (shell.mjs strip() / prompt()). The prompt is real
// since Phase 7: Enter or send asks the Agent with the page's context chip (removable); asking from any page but AGENT opens the
// floating panel there, on AGENT it joins the conversation. Without a Key it is off (R1-Agent-NoKey) and a click goes to SET.
import { useState, type KeyboardEvent } from 'react';
import type { Page } from '../lib/nav';
import { useAgent, type AgentStore } from '../pages/agent/store';

export function Strip({ leftRef, agent, page, go }: { leftRef: (el: HTMLElement | null) => void; agent: AgentStore; page: Page; go: (p: Page) => void }) {
  const [text, setText] = useState('');
  const keySet = useAgent(agent, (s) => s.keySet);
  const chip = useAgent(agent, (s) => (s.ctxOff ? null : s.context));
  const busy = useAgent(agent, (s) => s.turns.some((t) => t.state === 'running'));
  const send = async () => {
    if (!text.trim() || busy) return;
    const ok = await agent.ask(text, { panel: page !== 'agent' && page !== 'set' });
    if (!ok) return;
    setText('');
    if (page === 'set') go('agent');
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); }
  };
  return (
    <footer className="dj-strip">
      <span className="dj-slot" ref={leftRef} />
      {keySet ? (
        <label className="pk-field">
          <span className="pk-prompt" aria-hidden="true">›</span>
          {chip && (
            <span className="pk-chip pk-chip--sm is-on" title={chip.path ?? chip.label}>
              <i className="pk-i pk-i--folder pk-i--12" />{chip.label}
              <button type="button" className="dj-chip-x" aria-label={`去掉 ${chip.label}`} onClick={() => agent.dropContext()}><i className="pk-i pk-i--x" /></button>
            </span>)}
          <input type="text" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={onKey} placeholder="问 Agent" aria-label="问 Agent" spellCheck={false} />
          <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="发送" disabled={!text.trim() || busy} onClick={() => void send()}><i className="pk-i pk-i--send" /></button>
        </label>
      ) : (
        <button type="button" className="pk-field is-off dj-off" aria-label="先配 Key：去设置" onClick={() => go('set')}>
          <span className="pk-prompt" aria-hidden="true">›</span><span className="dj-ph">先配 Key</span><i className="pk-i pk-i--lock" />
        </button>)}
    </footer>
  );
}
