// SET → ABOUT: version, mode and the self-update (R1-Set `about`). The update state comes from App (update://status);
// the buttons call the commands and the next status arrives by event.
import { useState, type ReactNode } from 'react';
import type { Api, AppInfo, CmdError, Mode, UpdateInfo } from '../../api/types';
import { formatDate, formatSize, formatWhen } from '../../lib/size';

const MODE: Record<Mode, { label: string; hint?: string }> = {
  real: { label: 'Windows x64' },
  sandbox: { label: 'SANDBOX', hint: '沙盒：扫的、删的都在假 C 盘里' },
  mock: { label: 'MOCK', hint: '浏览器预览：没有 Rust，盘是编的' },
};

const errMessage = (e: unknown) => (e && typeof e === 'object' && 'message' in e ? String((e as CmdError).message) : String(e));

function Meter({ part, total }: { part: number; total: number }) {
  const on = total > 0 ? Math.round((Math.min(part, total) / total) * 12) : 0;
  return <span className="dj-meter dj-set-meter" aria-hidden="true">{Array.from({ length: 12 }, (_, i) => <i key={i} className={i < on ? 'is-on' : undefined} />)}</span>;
}

function CheckBtn({ disabled, onCheck }: { disabled?: boolean; onCheck: () => void }) {
  return <button type="button" className="pk-btn pk-btn--sm" disabled={disabled} onClick={onCheck}><i className="pk-i pk-i--globe pk-i--12" />CHECK</button>;
}

export function About({ info, api, update }: { info: AppInfo | null; api: Api; update: UpdateInfo | null }) {
  const m = info ? MODE[info.mode] : null;
  const [note, setNote] = useState<string | null>(null);
  const s = update?.status;
  const check = () => { setNote(null); api.update.check().catch((e) => setNote(errMessage(e))); };
  const install = () => {
    setNote(null);
    api.update.install().catch((e: unknown) => setNote((e as CmdError | undefined)?.code === 'busy' ? '扫描、清理或 Agent 在跑，等它停下再装' : errMessage(e)));
  };
  const later = () => { api.update.later().catch((e) => console.warn('update_later', e)); };

  let line: ReactNode = null;
  let extra: ReactNode = null;
  if (s) {
    switch (s.state) {
      case 'off':
        if (s.reason === 'noKey') line = <span className="dj-set-hint t-small">这一版没配自动更新</span>;
        break;
      case 'idle':
      case 'checking':
        line = <><span className="dj-set-hint t-small">正在查…</span><span className="dj-sp" /><CheckBtn disabled onCheck={check} /></>;
        break;
      case 'latest':
        line = <><span className="dj-set-ok t-small"><i className="pk-i pk-i--check pk-i--12" />已是最新</span><span className="dj-code dj-set-date">{formatWhen(s.checkedAt)} 查过</span><span className="dj-sp" /><CheckBtn onCheck={check} /></>;
        break;
      case 'downloading':
        line = <>
          <span className="t-small">有新版本 {s.version} · 正在下载{s.total ? ` ${Math.min(100, Math.floor((s.got / s.total) * 100))}%` : ''}</span>
          <span className="dj-sp" />
          {s.total ? <Meter part={s.got} total={s.total} /> : <span className="dj-code dj-set-date">{formatSize(s.got)}</span>}
        </>;
        break;
      case 'ready':
        line = <><span className="t-small"><b>{s.version}</b> 已下好</span>{s.date ? <span className="dj-code dj-set-date">{formatDate(s.date)}</span> : null}</>;
        extra = <>
          {s.notes.trim() && <pre className="dj-set-notes t-small" tabIndex={0} aria-label="更新说明">{s.notes.trim()}</pre>}
          <div className="dj-set-line" style={{ marginTop: 12 }}>
            <button type="button" className="pk-btn pk-btn--primary pk-btn--sm" data-update="install" onClick={install}>INSTALL</button>
            {!update.dismissed && <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm" onClick={later}>LATER</button>}
          </div>
          <p className="dj-set-hint t-small" style={{ marginTop: 8 }}>装完 App 会自己重开</p>
        </>;
        break;
      case 'installing':
        line = <span className="t-small">正在安装 {s.version}，App 会关掉再打开</span>;
        break;
      case 'error':
        line = <><span className="dj-set-err t-small">没查到更新：{s.message}</span><span className="dj-sp" /><CheckBtn onCheck={check} /></>;
        break;
    }
  }
  return (
    <section className="pk-mod" aria-label="关于">
      <p className="pk-mod-head"><span className="pk-mod-label">ABOUT</span></p>
      <div className="dj-set-ver"><b>{info?.version ?? ''}</b><span className="dj-code">{m?.label ?? ''}</span></div>
      {line && <div className="dj-set-line dj-set-upd" data-state={s?.state}>{line}</div>}
      {extra}
      {note && <p className="dj-set-err t-small" role="alert" style={{ marginTop: 8 }}>{note}</p>}
      {m?.hint && <p className="dj-set-hint t-small" style={{ marginTop: 10 }}><i className="pk-i pk-i--shield pk-i--12" />{m.hint}</p>}
      {s && s.state !== 'off' && <p className="dj-set-hint t-small" style={{ marginTop: 10 }}>更新来自 GitHub Release，打开 App 时自己查</p>}
    </section>
  );
}
