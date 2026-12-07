// R1 · 磁盘 · 搜索：文件树的头变成搜索框，大小、时间、扩展名各是一个小片；树变成一列结果；图上只亮命中的块（别的压暗，命中的描一圈字色）。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, panelTab, searchIcon } from '../lib/shell.mjs';
import { ROOT, size, find } from '../lib/data.mjs';

const TODAY = Date.UTC(2026, 11, 7);
const age = (n) => Math.round((TODAY - Date.parse(n.modified)) / 864e5);

// the query: .vhdx .iso · > 1 GB · > 180 天 → real files of the drive
const q = { ext: ['.vhdx', '.iso'], minGB: 1, minDays: 180 };
const hits = [];
(function walk(n) {
  if (n.children) return n.children.forEach(walk);
  if (n.kind === 'file' && q.ext.some((e) => n.name.endsWith(e)) && n.size > q.minGB && age(n) > q.minDays) hits.push(n);
})(ROOT);
hits.sort((a, b) => b.size - a.size);
const total = hits.reduce((s, n) => s + n.size, 0);

const sel = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const SEL = sel.path;
const isHit = new Set(hits.map((n) => n.path));

const css = SHELL_CSS + `
/* map: everything that is not a hit sinks back; hits keep their colour and get a text-colour ring (cyan stays = selected) */
.r1s .dj-tm-leaf{opacity:.22}
.r1s .dj-tm [data-hit],.r1s .dj-tm [data-hit] .dj-tm-leaf{opacity:1}
.r1s .dj-tm [data-hit]:not(.is-sel){outline:2px solid var(--color-text);outline-offset:-2px;z-index:2}
.r1s .dj-tm-h{opacity:.55}
/* panel head = the query */
.r1s .r1s-head{margin:0 0 8px}
.r1s .r1s-q{flex:1;min-width:0;height:30px;padding:0 6px 0 8px;gap:var(--space-2)}
.r1s .r1s-q>svg{flex:none;color:var(--color-cyan-text);margin-right:var(--space-1)}
.r1s .r1s-tok{height:20px;padding:0 5px;gap:0;font:11px/18px var(--font-code);letter-spacing:0;color:var(--color-text)}
.r1s .r1s-tok b{font-weight:400;color:var(--color-text-3);margin-right:3px}
.r1s .r1s-q .pk-caret{margin-left:var(--space-1)}
.r1s .r1s-gh{grid-template-columns:minmax(0,1fr) 58px 44px}
.r1s .r1s-gh .r1s-n{color:var(--color-text)}
/* result rows: name + size + age, parent path dimmed under the name */
.r1s .r1s-hit{grid-template-columns:12px minmax(0,1fr) 58px 44px;grid-template-rows:18px 16px;row-gap:0;height:auto;padding-top:3px;padding-bottom:3px;align-items:center}
.r1s .r1s-hit>.dj-code{text-align:right;color:var(--color-text-2)}
.r1s .r1s-hit>.r1s-age{color:var(--color-text-3)}
.r1s .r1s-hit.is-on>.dj-code{color:var(--color-text)}
.r1s .r1s-hit .r1s-in{grid-column:2 / 5;grid-row:2;font:11px/16px var(--font-code);color:var(--color-text-3);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1s .r1s-hit .pk-row-name{color:var(--color-text)}
`;

const tok = (k, v) => `<button type="button" class="pk-chip pk-chip--sm r1s-tok" aria-label="去掉 ${esc(k + v)}"><b>${esc(k)}</b>${esc(v)}</button>`;

const panel = `<div class="dj-float dj-float--tl"><section class="pk-mod dj-tree" aria-label="搜索">
<p class="pk-mod-head r1s-head"><label class="pk-field r1s-q">${searchIcon()}${tok('', '.vhdx')}${tok('', '.iso')}${tok('>', '1 GB')}${tok('>', '180 天')}<i class="pk-caret"></i></label><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="关闭搜索"><i class="pk-i pk-i--x"></i></button></p>
<div class="dj-ghead r1s-gh"><span class="r1s-n">${hits.length} HITS · ${size(total)}</span><span class="is-sort">SIZE</span><span>AGE</span></div>
<div class="pk-tree">${hits.map((n) => {
  const i = n.path.lastIndexOf('\\');
  return `<button type="button" class="pk-row r1s-hit${n.path === SEL ? ' is-on' : ''}"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name">${esc(n.name)}</span><span class="dj-code">${size(n.size)}</span><span class="dj-code r1s-age">${age(n)} 天</span><span class="r1s-in">${esc(n.path.slice(0, i))}</span></button>`;
}).join('')}</div>
</section></div>`;

const body = `${topBar({ tab: 'DISK', pending: 1 })}
${mapStage(undefined, { look: 'cat', selected: [SEL], attrs: (n) => (isHit.has(n.path) ? ' data-hit=""' : '') })}
${panel}
${panelTab({ corner: 'tr', label: 'AGENT', aria: '展开 Agent', pending: 1 })}
${strip({ left: selection(sel, SEL), ask: { ctx: 'UBUNTU-26.04…ISO', focus: false } })}`;

const title = '磁盘 · 搜索';
export default { file: 'R1-Disk-Search.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1s' }) };
