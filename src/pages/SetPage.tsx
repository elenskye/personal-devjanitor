// SET (design/src/r1/set.mjs): LOOK (theme), CLEAN (one-click rules, idle days, big files), PRIVACY (folders), ABOUT
// (version, mode), AGENT (Key, model, SKILL → the editor view; the rules the Agent added). ABOUT's update check (CHECK, 已是最新) with the updater in Phase 8.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { AgentSkill, Api, AppInfo, Mode, Settings, ThemePref } from '../api/types';
import type { AgentStore } from './agent/store';
import { AgentRules, AgentSettings } from './set/AgentSettings';
import { SkillEditor } from './set/SkillEditor';
import { CleanSettings, type Save } from './set/CleanSettings';
import { Privacy } from './set/Privacy';
import './set.css';

const THEMES: { id: ThemePref; name: string }[] = [
  { id: 'system', name: '跟随系统' },
  { id: 'dark', name: '深色' },
  { id: 'light', name: '浅色' },
];

function Look({ pref, setPref }: { pref: ThemePref; setPref: (p: ThemePref) => void }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  // Radio group keys: arrows move and select (WAI-ARIA radio pattern).
  const onKey = (e: KeyboardEvent) => {
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const j = (THEMES.findIndex((t) => t.id === pref) + step + THEMES.length) % THEMES.length;
    setPref(THEMES[j].id);
    refs.current[j]?.focus();
  };
  return (
    <section className="pk-mod" aria-label="外观">
      <p className="pk-mod-head"><span className="pk-mod-label">LOOK</span></p>
      <div className="dj-set-opts" role="radiogroup" aria-label="深色、浅色" onKeyDown={onKey}>
        {THEMES.map((t, i) => (
          <button key={t.id} ref={(el) => { refs.current[i] = el; }} type="button" className="pk-opt" role="radio"
            aria-checked={t.id === pref} tabIndex={t.id === pref ? 0 : -1} onClick={() => setPref(t.id)}>
            <span className="pk-radio" />
            <span><b className="pk-opt-name">{t.name}{t.id === 'system' && <> <em className="pk-tag pk-tag--rec">DEFAULT</em></>}</b></span>
            <span className="pk-opt-key" />
          </button>
        ))}
      </div>
    </section>
  );
}

const MODE: Record<Mode, { label: string; hint?: string }> = {
  real: { label: 'Windows x64' },
  sandbox: { label: 'SANDBOX', hint: '沙盒：扫的、删的都在假 C 盘里' },
  mock: { label: 'MOCK', hint: '浏览器预览：没有 Rust，盘是编的' },
};

function About({ info }: { info: AppInfo | null }) {
  const m = info ? MODE[info.mode] : null;
  return (
    <section className="pk-mod" aria-label="关于">
      <p className="pk-mod-head"><span className="pk-mod-label">ABOUT</span></p>
      <div className="dj-set-ver"><b>{info?.version ?? ''}</b><span className="dj-code">{m?.label ?? ''}</span></div>
      {m?.hint && <p className="dj-set-hint t-small" style={{ marginTop: 10 }}><i className="pk-i pk-i--shield pk-i--12" />{m.hint}</p>}
    </section>
  );
}

export interface SetPageProps {
  pref: ThemePref;
  setPref: (p: ThemePref) => void;
  info: AppInfo | null;
  settings: Settings | null;
  save: Save;
  api: Api;
  agent: AgentStore;
}

export function SetPage({ pref, setPref, info, settings, save, api, agent }: SetPageProps) {
  const [skill, setSkill] = useState<AgentSkill | null>(null);
  const [editing, setEditing] = useState(false);
  useEffect(() => {
    let live = true;
    api.agent.skillGet().then((s) => { if (live) setSkill(s); }, (e) => console.warn('agent_skill_get', e));
    return () => { live = false; };
  }, [api]);
  if (editing && skill) {
    return (
      <SkillEditor key={skill.text} skill={skill} close={() => setEditing(false)}
        save={async (text) => setSkill(await api.agent.skillSet(text))} reset={async () => setSkill(await api.agent.skillSet(null))} />
    );
  }
  return (
    <div className="dj-set">
      <div className="dj-set-col"><AgentSettings agent={agent} settings={settings} save={save} skill={skill} editSkill={() => setEditing(true)} /><Look pref={pref} setPref={setPref} /></div>
      <div className="dj-set-col"><CleanSettings api={api} settings={settings} save={save} /></div>
      <div className="dj-set-col"><Privacy api={api} settings={settings} save={save} inline={info?.mode === 'mock'} /><AgentRules agent={agent} /><About info={info} /></div>
    </div>
  );
}
