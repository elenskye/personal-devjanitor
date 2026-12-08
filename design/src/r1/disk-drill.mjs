// R1 · 磁盘 · 钻进一个文件夹：双击进了 C:\Users\me\Projects。图只画这个文件夹；文件树的头换成路径（每段能点、左边一个上一层），树也从这里开始。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, panelTab, sizeChip, wideBtn, searchIcon } from '../lib/shell.mjs';
import { size, pct, find, rows } from '../lib/data.mjs';

const HERE = find('Users', 'me', 'Projects');
const SEL = 'C:\\Users\\me\\Projects\\ml-playground';
const sel = find('Users', 'me', 'Projects', 'ml-playground');

// 8×8 "up one level" arrow (Peck has none)
const upIcon = () => `<svg width="12" height="12" viewBox="0 0 8 8" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="M3 0h2v1H3zM2 1h4v1H2zM1 2h6v1H1zM3 3h2v5H3z"></path></svg>`;

const css = SHELL_CSS + `
.r1r .r1r-crumb{display:flex;align-items:center;gap:var(--space-1);min-width:0;margin-left:-4px}
.r1r .r1r-crumb .pk-btn--square{margin-right:var(--space-2)}
.r1r .r1r-seg{margin:0;padding:0 var(--space-1);border:0;background:none;font:11px/18px var(--font-code);color:var(--color-text-3);cursor:pointer;white-space:nowrap}
.r1r .r1r-seg:hover{color:var(--color-text)}
.r1r .r1r-seg.is-here{color:var(--color-text);cursor:default}
.r1r .r1r-sep{font:11px/18px var(--font-code);color:var(--color-line-strong)}
`;

// tree rooted at the drilled folder; % is of this folder
const expanded = [SEL, 'C:\\Users\\me\\Projects\\notes-sync'];
const tree = rows(expanded, HERE).map(({ node: n, open, hasKids }) => {
  const depth = n.depth - HERE.depth - 1;
  const icon = hasKids ? (open ? 'triD' : 'triR') : 'file';
  return `<button type="button" class="pk-row${hasKids ? ' pk-row--dir' : ''}${n.path === SEL ? ' is-on' : ''}" style="padding-left:${6 + depth * 12}px"><i class="pk-i pk-i--${icon} pk-i--12"></i><span class="pk-row-name">${esc(n.name)}</span><span class="dj-code">${size(n.size)}</span><span class="dj-code dj-pc">${pct(n.size, HERE.size)}</span></button>`;
}).join('');

const segs = ['…', 'Projects']; // deep paths show `… › here` (the app: the head also holds the size chip and three buttons)
const crumb = `<span class="r1r-crumb" aria-label="位置"><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="上一层">${upIcon()}</button>${segs.map((s, i) => i === segs.length - 1
  ? `<span class="r1r-seg is-here" aria-current="location">${esc(s)}</span>`
  : `<button type="button" class="r1r-seg">${esc(s)}</button><span class="r1r-sep" aria-hidden="true">›</span>`).join('')}</span>`;

const treePanel = `<div class="dj-float dj-float--tl"><section class="pk-mod dj-tree" aria-label="文件树">
<p class="pk-mod-head">${crumb}<span class="pk-mod-note"></span>${sizeChip()}${wideBtn()}<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="搜索">${searchIcon()}</button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起文件树"><i class="pk-i pk-i--collapse"></i></button></p>
<div class="dj-ghead"><span>NAME</span><span class="is-sort">SIZE</span><span>%</span></div>
<div class="pk-tree">${tree}</div>
</section></div>`;

const body = `${topBar({ tab: 'DISK', pending: 1 })}
${mapStage(HERE, { look: 'cat', selected: [SEL] })}
${treePanel}
${panelTab({ corner: 'tr', label: 'AGENT', aria: '展开 Agent', pending: 1 })}
${strip({ left: selection(sel, SEL), ask: { ctx: 'ML-PLAYGROUND' } })}`;

const title = '磁盘 · 钻进一个文件夹';
export default { file: 'R1-Disk-Drill.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1r' }) };
