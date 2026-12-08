// SET · PRIVACY (R1-Set): the privacy folders, each with remove; ADD opens Windows' folder picker (pick_folder). In the
// browser mock there is no picker: ADD opens an inline path field instead (Enter adds, Esc closes).
import { useState } from 'react';
import type { Api, Settings } from '../../api/types';
import { parseFolder } from './fields';
import type { Save } from './CleanSettings';

export function Privacy({ api, settings, save, inline }: { api: Api; settings: Settings | null; save: Save; inline: boolean }) {
  const list = settings?.privacy ?? [];
  const [adding, setAdding] = useState(false);
  const [text, setText] = useState('');
  const [err, setErr] = useState<string | null>(null);
  const put = (privacy: string[]) => save({ privacy }).then(() => setErr(null), (e) => setErr(`没存上：${(e as Error)?.message ?? e}`));
  const add = (raw: string) => {
    const p = parseFolder(raw, list);
    if (!p.ok) { setErr(p.error); return; }
    void put([...list, p.value]).then(() => { setAdding(false); setText(''); });
  };
  const onAdd = async () => {
    if (inline) { setAdding(true); setErr(null); return; }
    try {
      const picked = await api.item.pickFolder();
      if (picked) add(picked);
    } catch (e) { setErr(`打不开选文件夹：${(e as Error)?.message ?? e}`); }
  };
  return (
    <section className="pk-mod" aria-label="隐私文件夹">
      <p className="pk-mod-head"><span className="pk-mod-label">PRIVACY</span><span className="pk-mod-note">{list.length} 个文件夹</span></p>
      <div className="dj-set-list">
        {list.map((p) => {
          const i = p.endsWith('\\') ? p.length : p.lastIndexOf('\\') + 1;
          return (
            <div key={p} className="dj-set-item">
              <i className="pk-i pk-i--lock pk-i--12" />
              <span className="dj-code" title={p}><em>{p.slice(0, i)}</em>{p.slice(i)}</span><span />
              <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label={`移除 ${p}`} onClick={() => void put(list.filter((x) => x !== p))}>
                <i className="pk-i pk-i--x pk-i--12" /></button>
            </div>);
        })}
        {!list.length && <p className="dj-set-hint t-small">还没有</p>}
      </div>
      {adding ? (
        <div className="dj-set-line dj-set-add">
          <label className={`pk-field dj-set-path${err ? ' dj-set-bad' : ''}`}>
            <span className="pk-prompt" aria-hidden="true">›</span>
            <input type="text" autoFocus value={text} placeholder="D:\报税" aria-label="隐私文件夹的完整路径" aria-invalid={!!err} spellCheck={false}
              onChange={(e) => { setText(e.target.value); setErr(null); }}
              onKeyDown={(e) => { if (e.key === 'Enter') add(text); else if (e.key === 'Escape') { setAdding(false); setText(''); setErr(null); } }} />
            <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="加上" onClick={() => add(text)}><i className="pk-i pk-i--check pk-i--12" /></button>
          </label>
        </div>
      ) : (
        <div className="dj-set-line dj-set-add"><button type="button" className="pk-btn pk-btn--sm" onClick={() => void onAdd()}><i className="pk-i pk-i--plus pk-i--12" />ADD</button><span className="dj-sp" /></div>
      )}
      {err && <p className="dj-set-err t-small" role="alert" style={{ marginTop: 8 }}><i className="pk-i pk-i--bang pk-i--12" />{err}</p>}
      <p className="dj-set-hint t-small" style={{ marginTop: 10 }}><i className="pk-i pk-i--shield pk-i--12" />不进去看、不清理，名字也不发给模型</p>
    </section>
  );
}
