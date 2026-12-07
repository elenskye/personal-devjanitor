// Bottom strip: the page's slot on the left, the Agent prompt at the right. Ported from strip() / prompt() in design/src/lib/shell.mjs.
import { useState } from 'react';

export function Strip({ leftRef }: { leftRef: (el: HTMLElement | null) => void }) {
  const [text, setText] = useState('');
  return (
    <footer className="dj-strip">
      <span className="dj-slot" ref={leftRef} />
      <label className="pk-field">
        <span className="pk-prompt" aria-hidden="true">›</span>
        <input type="text" value={text} onChange={(e) => setText(e.target.value)} placeholder="问 Agent" aria-label="问 Agent" spellCheck={false} />
        {/* The Agent arrives in Phase 7: until then sending is disabled rather than faked (no canned reply). */}
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="发送" disabled><i className="pk-i pk-i--send" /></button>
      </label>
    </footer>
  );
}
