// Search in place of the tree (R1-Disk-Search): the head is a field of token chips (.iso · > 1 GB · > 180 天), the
// list is the largest hits with their folder under the name; the map lights the hits. Esc or x closes.
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { chipOf, isEmptyQuery, parseQuery, toQuery, type Token } from '../../lib/query';
import { formatAge, formatSize } from '../../lib/size';
import { Px } from './icons';
import { useDisk, type DiskStore } from './store';

const LIMIT = 200;

/** Typed text → committed chips + the text still being typed. */
function split(text: string): { chips: Token[]; input: string } {
  const { tokens } = parseQuery(text);
  return { chips: tokens.filter((t) => t.kind !== 'text'), input: tokens.find((t) => t.kind === 'text')?.value ?? '' };
}
const joinText = (chips: Token[], input: string) => [...chips.map((c) => `${c.op}${c.value.replace(' 天', 'd').replace(' ', '')}`), input].join(' ').trim();

export function SearchPanel({ store, driveId }: { store: DiskStore; driveId: string }) {
  const view = useDisk(store, (s) => s.views[driveId]) ?? store.view(driveId);
  const version = useDisk(store, (s) => s.version[driveId] ?? 0);
  const search = view.search!;
  const init = useMemo(() => split(search.text), []);
  const [chips, setChips] = useState<Token[]>(init.chips);
  const [input, setInput] = useState(init.input);
  const field = useRef<HTMLInputElement>(null);
  const text = joinText(chips, input);
  const query = useMemo(() => toQuery([...chips, ...parseQuery(input).tokens]), [chips, input]);
  const seq = useRef(0);

  useEffect(() => { field.current?.focus(); }, []);

  const run = (now = false) => {
    const n = ++seq.current;
    const go = () => {
      if (isEmptyQuery(query)) { store.setSearch(driveId, { text, result: null, busy: false }); return; }
      store.setSearch(driveId, { ...store.view(driveId).search!, text, busy: true });
      performance.mark('dj-search-start');
      store.api.scan.search(driveId, view.root, query, LIMIT).then((result) => {
        performance.measure('dj-search', 'dj-search-start');
        if (n === seq.current && store.view(driveId).search) store.setSearch(driveId, { text, result, busy: false });
      }, (e) => { if (n === seq.current) { store.setSearch(driveId, { text, result: null, busy: false }); store.notify(`搜索出错：${e?.message ?? e}`, 'bad'); } });
    };
    if (now) go(); else setTimeout(() => { if (n === seq.current) go(); }, 250);
  };
  // debounce typing; rerun when the tree changed (a recycle) or the scope did (drill)
  useEffect(() => { run(); }, [text, version, view.root]);

  const close = () => { seq.current++; store.setSearch(driveId, null); };
  const onChange = (v: string) => {
    if (/\s$/.test(v)) {
      const words = v.trim().split(/\s+/);
      for (const n of [2, 1]) {
        if (words.length < n) continue;
        const c = chipOf(words.slice(-n).join(' '));
        if (c) { setChips((cs) => [...cs, c]); setInput(words.slice(0, -n).join(' ')); return; }
      }
    }
    setInput(v);
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') { e.preventDefault(); close(); }
    else if (e.key === 'Enter') { e.preventDefault(); const s = split(text); setChips(s.chips); setInput(s.input); run(true); }
    else if (e.key === 'Backspace' && !input && chips.length) { e.preventDefault(); setChips((cs) => cs.slice(0, -1)); }
  };

  const r = search.result;
  const sel = view.sel?.kind === 'node' ? view.sel.id : -1;
  return (
    <section className="pk-mod dj-tree dj-search" aria-label="搜索">
      <p className="pk-mod-head dj-search-head">
        <label className="pk-field dj-q" onClick={() => field.current?.focus()}>
          <Px k="search" />
          {chips.map((c, i) => (
            <button key={i} type="button" className="pk-chip pk-chip--sm dj-tok" aria-label={`去掉 ${c.op}${c.value}`} onClick={() => setChips((cs) => cs.filter((_, j) => j !== i))}>
              {c.op && <b>{c.op}</b>}{c.value}
            </button>))}
          <input ref={field} type="text" value={input} onChange={(e) => onChange(e.target.value)} onKeyDown={onKey} spellCheck={false}
            aria-label="搜索：名字、.扩展名、>1GB、>180d" placeholder={chips.length ? '' : '名字 .iso >1GB >180d'} />
        </label>
        <button type="button" className="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="关闭搜索" onClick={close}><i className="pk-i pk-i--x" /></button>
      </p>
      <div className="dj-ghead dj-search-gh">
        <span className="dj-hits">{r ? `${r.total.toLocaleString('en-US')} HITS · ${formatSize(r.totalBytes)}` : search.busy ? '…' : isEmptyQuery(query) ? 'SEARCH' : '0 HITS'}</span>
        <span className="is-sort">SIZE</span><span>AGE</span>
      </div>
      <div className="pk-tree dj-hitlist" role="listbox" aria-label="结果">
        {r?.rows.map((h) => (
          <button key={h.id} type="button" role="option" aria-selected={h.id === sel} className={`pk-row dj-hit${h.id === sel ? ' is-on' : ''}`}
            onClick={() => store.select(driveId, { kind: 'node', id: h.id }, true)}>
            <i className={`pk-i pk-i--${h.isDir ? 'folder' : 'file'} pk-i--12`} />
            <span className="pk-row-name">{h.name}</span>
            <span className="dj-code">{formatSize(h.alloc)}</span>
            <span className="dj-code dj-age">{formatAge(h.modified)}</span>
            <span className="dj-hit-in">{h.parentPath}</span>
          </button>))}
        {r && r.total > r.rows.length && <p className="dj-more">只列出最大的 {r.rows.length} 个</p>}
      </div>
    </section>
  );
}
