// SET · CLEAN (R1-Set's middle column): which one-click rules run (a switch per group, its rules listed; ▾ opens a switch per rule; admin rules
// shown, not switchable),
// 很久没动 N 天, 大文件 ≥ N MB / N 天. Numbers save 600 ms after the last key; bad input is marked and not sent.
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react';
import { CLEAN_GROUPS, type Api, type CleanGroup, type CleanRule, type Settings } from '../../api/types';
import { GROUP } from '../clean/parts';
import { groupOn, LIMITS, MiB, parseWhole, toggleGroupSkip, toggleRuleSkip } from './fields';

export const SAVE_MS = 600;
export type Save = (patch: Partial<Settings>) => Promise<Settings>;

export function NumberField({ label, value, min, max, onSave, width = 76 }: { label: string; value: number; min: number; max: number; onSave: (n: number) => Promise<unknown>; width?: number }) {
  const [text, setText] = useState(String(value));
  const [err, setErr] = useState<string | null>(null);
  const focused = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => { if (!focused.current) { setText(String(value)); setErr(null); } }, [value]);
  useEffect(() => () => clearTimeout(timer.current), []);
  const change = (t: string) => {
    setText(t);
    clearTimeout(timer.current);
    const p = parseWhole(t, min, max);
    if (!p.ok) { setErr(p.error); return; }
    setErr(null);
    if (p.value === value) return;
    timer.current = setTimeout(() => { onSave(p.value).catch((e) => setErr(`没存上：${(e as Error)?.message ?? e}`)); }, SAVE_MS);
  };
  return (
    <span className="dj-set-num">
      <label className={`pk-field${err ? ' dj-set-bad' : ''}`} style={{ width }}>
        <span className="pk-prompt" aria-hidden="true">›</span>
        <input type="text" inputMode="numeric" value={text} aria-label={label} aria-invalid={!!err} spellCheck={false}
          onFocus={() => { focused.current = true; }} onBlur={() => { focused.current = false; if (!err) setText(String(value)); }}
          onChange={(e) => change(e.target.value)} />
      </label>
      {err && <span className="dj-set-err t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />{err}</span>}
    </span>
  );
}

const Sw = ({ on, name, disabled, title, onClick }: { on: boolean; name: string; disabled?: boolean; title?: string; onClick?: () => void }) => (
  <button type="button" className="pk-switch" role="switch" aria-checked={on} disabled={disabled} title={title ?? name} onClick={onClick}>
    <span className="pk-switch-track"><i /></span><span className="dj-set-swn">{name}</span>
  </button>
);

const row = (name: string, ctl: ReactNode) => <div className="dj-set-row"><span className="dj-name">{name}</span><div className="dj-set-ctl">{ctl}</div></div>;

export function CleanSettings({ api, settings, save }: { api: Api; settings: Settings | null; save: Save }) {
  const [rules, setRules] = useState<CleanRule[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [open, setOpen] = useState<ReadonlySet<CleanGroup>>(new Set());
  const flip = (g: CleanGroup) => setOpen((o) => { const n = new Set(o); if (!n.delete(g)) n.add(g); return n; });
  useEffect(() => {
    let live = true;
    api.clean.rules().then((r) => { if (live) setRules(r); }, (e) => { if (live) setErr(String((e as Error)?.message ?? e)); });
    return () => { live = false; };
  }, [api]);
  const skip = settings?.skipRules ?? [];
  const put = (patch: Partial<Settings>) => save(patch).catch((e) => setErr(`没存上：${(e as Error)?.message ?? e}`));
  return (
    <section className="pk-mod" aria-label="一键清理">
      <p className="pk-mod-head"><span className="pk-mod-label">CLEAN</span><span className="pk-mod-note">一键清理</span></p>
      {row('清哪几类', (
        <>
          <div className="dj-set-sw">
            {rules && CLEAN_GROUPS.map((g) => {
              const rs = rules.filter((r) => r.group === g);
              if (!rs.length) return null;
              return (
                <div key={g} className="dj-set-cat" role="group" aria-label={GROUP[g].name}>
                  <div className="dj-set-cath">
                    <Sw on={groupOn(rules, skip, g)} name={GROUP[g].name} onClick={() => void put({ skipRules: toggleGroupSkip(rules, skip, g) })} />
                    <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm dj-set-more" aria-expanded={open.has(g)} aria-label={`${GROUP[g].name}：逐项开关`}
                      title="逐项开关" onClick={() => flip(g)}><i className={`pk-i pk-i--${open.has(g) ? 'triD' : 'triR'} pk-i--12`} /></button>
                  </div>
                  {open.has(g)
                    ? <div className="dj-set-rules">
                        {rs.map((r) => (
                          <Sw key={r.id} name={r.name} on={!r.admin && !skip.includes(r.id)} disabled={r.admin}
                            title={r.admin ? `${r.name}：要管理员权限，只列大小，交给 Windows` : r.name} onClick={() => void put({ skipRules: toggleRuleSkip(skip, r.id) })} />))}
                      </div>
                    : <p className="dj-set-names dj-code" title={rs.map((r) => r.name).join(' · ')}>
                        {rs.map((r, k) => <Fragment key={r.id}>{k ? ' · ' : ''}<span className={!r.admin && skip.includes(r.id) ? 'is-off' : undefined}>{r.name}</span></Fragment>)}
                      </p>}
                </div>);
            })}
            {!rules && !err && <span className="dj-code">…</span>}
          </div>
          <p className="dj-set-hint t-small"><i className="pk-i pk-i--shield pk-i--12" />要管理员权限的几项只列大小，交给 Windows</p>
          <p className="dj-set-hint t-small"><i className="pk-i pk-i--bang pk-i--12" />回收站清了就找不回</p>
          {err && <p className="dj-set-err t-small" role="alert"><i className="pk-i pk-i--bang pk-i--12" />{err}</p>}
        </>))}
      {settings && row('很久没动', (
        <>
          <div className="dj-set-days"><NumberField label="很久没动的天数" value={settings.idleDays} {...LIMITS.idleDays} onSave={(n) => save({ idleDays: n })} /><span className="dj-name">天</span></div>
          <p className="dj-set-hint t-small">超过这么久的项目，依赖和构建产物默认勾上</p>
        </>))}
      {settings && row('大文件', (
        <>
          <div className="dj-set-days">
            <span className="dj-name">≥</span>
            <NumberField label="大文件至少多少 MB" value={Math.round(settings.bigMinBytes / MiB)} {...LIMITS.bigMinMb} width={96} onSave={(n) => save({ bigMinBytes: n * MiB })} />
            <span className="dj-name">MB</span>
          </div>
          <div className="dj-set-days">
            <NumberField label="多少天没改过算旧" value={settings.bigOldDays} {...LIMITS.bigOldDays} onSave={(n) => save({ bigOldDays: n })} />
            <span className="dj-name">天没改过的标出来</span>
          </div>
        </>))}
    </section>
  );
}
