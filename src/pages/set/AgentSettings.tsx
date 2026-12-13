// SET · AGENT (designed here in Peck's style, consistent with CLEAN / PRIVACY; R1-Set notes the block as Phase 7):
//   KEY      one per provider: masked input + SAVE (the Key goes to the Credential Manager and is dropped here at once), then 已配 + CLEAR
//   MODEL    two DeepSeek, three Claude (lib/models.ts); the chosen model decides whose Key is used
//   SKILL    the instructions sent to the model: EDIT opens the editor (SkillEditor.tsx)
// and, as its own module, the rules the Agent added (RULE card ADD), each with remove.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { AgentRule, AgentSkill, Provider, Settings } from '../../api/types';
import { defaultModel, MODELS, PROVIDERS, providerOf } from '../../lib/models';
import { useAgent, type AgentStore } from '../agent/store';
import type { Save } from './CleanSettings';

const pickModel = (agent: AgentStore, save: Save, id: string) => save({ agentModel: id }).then((s) => agent.setModel(s.agentModel), () => {});

function KeyRow({ agent, who, saved, hint }: { agent: AgentStore; who: Provider; /** After a Key went in. */ saved: () => void; hint?: string }) {
  const P = PROVIDERS[who];
  const keySet = useAgent(agent, (s) => s.keys[who]);
  // uncontrolled on purpose: the Key lives in the input only, never in React state, and is wiped the moment it is sent
  const input = useRef<HTMLInputElement>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    const el = input.current;
    const key = el?.value.trim() ?? '';
    if (!el || !key) { setErr('先把 Key 贴进来'); return; }
    el.value = '';
    setBusy(true);
    try {
      await agent.saveKey(who, key);
      setErr(null);
      saved();
    } catch (e) {
      setErr(`没存上：${(e as { message?: string })?.message ?? '凭据管理器不让写'}`);
    } finally { setBusy(false); }
  };
  const clear = async () => {
    setBusy(true);
    try { await agent.clearKey(who); setErr(null); } catch (e) { setErr(`没清掉：${(e as { message?: string })?.message ?? ''}`); } finally { setBusy(false); }
  };
  const onKey = (e: KeyboardEvent) => { if (e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); void save(); } };
  return (
    <div className="dj-set-row">
      <span className="dj-name">{P.keyName}</span>
      <div className="dj-set-ctl dj-set-key">
        {keySet
          ? <div className="dj-set-line">
            <span className="dj-set-ok t-small"><i className="pk-i pk-i--check pk-i--12" />已配</span><span className="dj-code dj-set-masked">sk-••••••••</span><span className="dj-sp" />
            <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" disabled={busy} aria-label={`CLEAR ${P.keyName}`} onClick={() => void clear()}><i className="pk-i pk-i--x pk-i--12" />CLEAR</button>
          </div>
          : <div className="dj-set-line">
            <label className={`pk-field dj-set-path${err ? ' dj-set-bad' : ''}`}>
              <span className="pk-prompt" aria-hidden="true">›</span>
              <input ref={input} type="password" autoComplete="off" autoCorrect="off" spellCheck={false} placeholder={P.keyHint} aria-label={P.keyName} aria-invalid={!!err} onKeyDown={onKey} onChange={() => setErr(null)} />
            </label>
            <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" disabled={busy} aria-label={`SAVE ${P.keyName}`} onClick={() => void save()}><i className="pk-i pk-i--check pk-i--12" />SAVE</button>
          </div>}
        {err && <p className="dj-set-err t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />{err}</p>}
        {hint && <p className="dj-set-hint t-small"><i className="pk-i pk-i--lock pk-i--12" />{hint}</p>}
      </div>
    </div>
  );
}

function ModelRow({ settings, save, agent }: { settings: Settings | null; save: Save; agent: AgentStore }) {
  const keys = useAgent(agent, (s) => s.keys);
  const cur = settings?.agentModel ?? MODELS[0].id;
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const pick = (id: string) => { void pickModel(agent, save, id); };
  const onKey = (e: KeyboardEvent) => {
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const j = (MODELS.findIndex((m) => m.id === cur) + step + MODELS.length) % MODELS.length;
    pick(MODELS[j].id);
    refs.current[j]?.focus();
  };
  return (
    <div className="dj-set-row">
      <span className="dj-name">模型</span>
      <div className="dj-set-ctl">
        <div className="dj-set-opts" role="radiogroup" aria-label="Agent 的模型" onKeyDown={onKey}>
          {MODELS.map((m, i) => (
            <button key={m.id} ref={(el) => { refs.current[i] = el; }} type="button" className="pk-opt" role="radio" aria-checked={m.id === cur} tabIndex={m.id === cur ? 0 : -1} onClick={() => pick(m.id)}>
              <span className="pk-radio" />
              <span><b className="pk-opt-name">{m.name}{m.isDefault && <> <em className="pk-tag pk-tag--rec">DEFAULT</em></>}</b><span className="pk-opt-desc">{m.note}{keys[providerOf(m.id)] ? '' : ' · 还没配 Key'}</span></span>
              <span className="pk-opt-key" />
            </button>))}
        </div>
      </div>
    </div>
  );
}

export function AgentSettings({ agent, settings, save, skill, editSkill }: { agent: AgentStore; settings: Settings | null; save: Save; skill: AgentSkill | null; editSkill: () => void }) {
  // a first Key for the other provider than the chosen model's: switch to its default model, or the Agent stays without a Key
  const saved = (who: Provider) => {
    const cur = providerOf(settings?.agentModel ?? MODELS[0].id);
    if (cur !== who && !agent.get().keys[cur]) void pickModel(agent, save, defaultModel(who));
  };
  return (
    <section className="pk-mod" aria-label="Agent">
      <p className="pk-mod-head"><span className="pk-mod-label">AGENT</span><span className="pk-mod-note">DeepSeek · Claude</span></p>
      <KeyRow agent={agent} who="deepseek" saved={() => saved('deepseek')} />
      <KeyRow agent={agent} who="anthropic" saved={() => saved('anthropic')} hint="存进 Windows 凭据管理器，不进数据库和日志" />
      <ModelRow settings={settings} save={save} agent={agent} />
      <div className="dj-set-row">
        <span className="dj-name">说明</span>
        <div className="dj-set-ctl">
          <div className="dj-set-line">
            <i className="pk-i pk-i--pen pk-i--12 dj-set-ico" /><span className="dj-code">SKILL.md</span>
            {skill && (skill.isDefault ? <em className="pk-tag pk-tag--rec">DEFAULT</em> : <em className="pk-tag pk-tag--ok">EDITED</em>)}
            <span className="dj-sp" />
            <button type="button" className="pk-btn pk-btn--sm" onClick={editSkill}><i className="pk-i pk-i--pen pk-i--12" />EDIT</button>
          </div>
          <p className="dj-set-hint t-small"><i className="pk-i pk-i--shield pk-i--12" />发给 Agent 的说明，能改；受保护的地方、隐私文件夹这些固定的改不了</p>
        </div>
      </div>
    </section>
  );
}

/** The rules the Agent added: listed here, removable; CLEAN shows them as the 「Agent 加的」 group. */
export function AgentRules({ agent }: { agent: AgentStore }) {
  const [rules, setRules] = useState<AgentRule[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    agent.api.agent.rules().then((r) => { if (live) setRules(r); }, (e) => { if (live) setErr(`读不出：${(e as Error)?.message ?? e}`); });
    return () => { live = false; };
  }, [agent]);
  const remove = (id: string) => agent.api.agent.ruleRemove(id).then((r) => { setRules(r); setErr(null); }, (e) => setErr(`没移除：${(e as Error)?.message ?? e}`));
  return (
    <section className="pk-mod" aria-label="Agent 加的规则">
      <p className="pk-mod-head"><span className="pk-mod-label">RULES</span><span className="pk-mod-note">{rules ? `Agent 加的 ${rules.length} 条` : ''}</span></p>
      <div className="dj-set-list">
        {(rules ?? []).map((r) => (
          <div key={r.id} className="dj-set-item dj-set-rule">
            <i className="pk-i pk-i--plus pk-i--12" />
            <span className="dj-set-two"><span className="dj-name">{r.name}</span><span className="dj-code" title={r.pattern}>{r.pattern}</span></span>
            <span className="dj-code dj-set-date">{new Date(r.addedAt).toISOString().slice(0, 10)}</span>
            <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label={`移除 ${r.name}`} onClick={() => void remove(r.id)}><i className="pk-i pk-i--x pk-i--12" /></button>
          </div>))}
        {rules && !rules.length && <p className="dj-set-hint t-small">还没有：Agent 提议、你点了 ADD 的规则会列在这里</p>}
      </div>
      {err && <p className="dj-set-err t-small" role="alert" style={{ marginTop: 8 }}><i className="pk-i pk-i--bang pk-i--12" />{err}</p>}
      <p className="dj-set-hint t-small" style={{ marginTop: 10 }}><i className="pk-i pk-i--shield pk-i--12" />在一键清理里单独一类，查的是同一份受保护名单</p>
    </section>
  );
}
