// SET · SKILL editor (R1-Set-Skill): the instructions sent to the model, as plain text with line numbers; lines that differ from
// the default are marked; RESET (back to the default, asks once) · CANCEL · SAVE. On the right the parts that are always sent
// after it and cannot be edited (FIXED).
import { useMemo, useRef, useState } from 'react';
import type { AgentSkill } from '../../api/types';
import { ConfirmButton } from '../../shell/ConfirmButton';
import { Slot } from '../../shell/Slots';

/** Lines of `text` that are not part of the longest common run with `base` (the changed or new ones), 0-based. */
export function changedLines(text: string, base: string): Set<number> {
  const a = text.split('\n'), b = base.split('\n');
  const n = a.length, m = b.length;
  const t: Uint16Array[] = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) t[i][j] = a[i] === b[j] ? t[i + 1][j + 1] + 1 : Math.max(t[i + 1][j], t[i][j + 1]);
  const same = new Set<number>();
  for (let i = 0, j = 0; i < n && j < m;) {
    if (a[i] === b[j]) { same.add(i); i++; j++; } else if (t[i + 1][j] >= t[i][j + 1]) i++; else j++;
  }
  const out = new Set<number>();
  for (let i = 0; i < n; i++) if (!same.has(i) && !(i === n - 1 && a[i] === '')) out.add(i);
  return out;
}

export function SkillEditor({ skill, save, reset, close }: { skill: AgentSkill; save: (text: string) => Promise<unknown>; reset: () => Promise<unknown>; close: () => void }) {
  const [text, setText] = useState(skill.text);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const gutter = useRef<HTMLDivElement>(null);
  const dirty = text !== skill.text;
  const diff = useMemo(() => changedLines(text, skill.defaultText), [text, skill.defaultText]);
  const edited = text !== skill.defaultText;
  const lines = useMemo(() => text.split('\n'), [text]);
  const onSave = async () => {
    setBusy(true);
    try { await save(text); close(); } catch (e) { setErr(`没存上：${(e as Error)?.message ?? e}`); setBusy(false); }
  };
  const onReset = async () => {
    try { await reset(); close(); } catch (e) { setErr(`没换回：${(e as Error)?.message ?? e}`); }
  };
  return (
    <div className="dj-sk">
      <section className="pk-mod dj-sk-ed" aria-label="发给 Agent 的说明">
        <p className="pk-mod-head">
          <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="回到设置" onClick={close}><i className="pk-i pk-i--undo pk-i--12" /></button>
          <span className="pk-mod-label">SKILL</span><span className="dj-code">SKILL.md</span>
          {edited ? <em className="pk-tag pk-tag--ok">EDITED</em> : <em className="pk-tag pk-tag--rec">DEFAULT</em>}
          <span className="pk-mod-note">{edited ? `和默认的差 ${diff.size} 行` : '就是默认的'}</span>
        </p>
        <div className="dj-sk-text">
          <div className="dj-sk-gutter" ref={gutter} aria-hidden="true">
            {lines.map((l, i) => (
              <div key={i} className={`dj-sk-ln${diff.has(i) ? ' is-changed' : ''}${l.startsWith('#') || l === '---' ? ' is-h' : ''}`}><i>{i + 1}</i></div>))}
          </div>
          <textarea className="dj-sk-ta" value={text} aria-label="SKILL.md" spellCheck={false} wrap="off"
            onChange={(e) => { setText(e.target.value); setErr(null); }}
            onScroll={(e) => { if (gutter.current) gutter.current.scrollTop = e.currentTarget.scrollTop; }} />
        </div>
        {err && <p className="dj-set-err t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />{err}</p>}
        <div className="dj-sk-foot">
          <ConfirmButton key={skill.isDefault ? 'd' : 'e'} label="RESET" busyLabel="…" tone="danger" disabled={skill.isDefault && !edited} onConfirm={onReset} />
          <span className="t-small dj-sk-hint">换回默认，你改的不留</span>
          <span className="dj-sp" />
          <button type="button" className="pk-btn pk-btn--ghost" onClick={close}>CANCEL</button>
          <button type="button" className={`pk-btn pk-btn--primary${!dirty || busy ? ' is-off' : ''}`} aria-disabled={!dirty || busy} onClick={() => { if (dirty && !busy) void onSave(); }}><i className="pk-i pk-i--check" />SAVE</button>
        </div>
      </section>
      <div>
        <section className="pk-mod pk-mod--sunk dj-sk-fix" aria-label="程序自己带的">
          <p className="pk-mod-head"><span className="pk-mod-label">FIXED</span><span className="pk-mod-note">改不了</span></p>
          <ul>{skill.fixed.map((f) => <li key={f}><i className="pk-i pk-i--lock pk-i--12" /><span className="dj-name">{f}</span></li>)}</ul>
          <p className="dj-sk-fixhint t-small">这几样每次都接在说明后面发，说明里写了相反的也不算</p>
        </section>
      </div>
      <Slot name="stripLeft">
        <i className="pk-i pk-i--pen dj-sel-ico" /><span className="dj-code dj-path"><b>SKILL.md</b></span>
        <span className="t-small dj-sk-hint">存了以后，下一问起用新的</span>
      </Slot>
    </div>
  );
}
