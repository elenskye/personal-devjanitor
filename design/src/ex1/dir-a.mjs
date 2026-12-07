// EX1 · 方向 A「整盘一张图」：树图就是舞台，铺满窗口；别的都是细边条，或者浮在图上。
//   顶上一条：标记、盘（LED 方块）、五个页签、重扫。
//   左上浮着文件树（可收起，次要）；右上浮着 Agent 的回答 + 待批的卡（一整块，琥珀边）。
//   图的下沿接一条「文件类型」：按类别把已用的空间排成一行，像一维的树图。
//   最底一条：选中的东西（路径、大小、占比、三个动作）+ 问 Agent 的输入行。
import { board, esc } from '../lib/board.mjs';
import { DJ_CSS, tm, treeRows } from '../lib/dj.mjs';
import { ROOT, CATS, USED, FREE, DISK, size, pct, count, find, sum } from '../lib/data.mjs';

const W = 1440, H = 900;
const TOP = 44;             // top bar
const STRIP = 52;           // selection + prompt strip
const TYPES = 24;           // file-type bar under the map
const MAP_H = H - TOP - TYPES - STRIP; // 780
const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';

const sel = find('Users', 'me', 'Projects', 'notes-sync', 'target');
const iso = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const old = find('Users', 'me', 'Projects', 'old-experiments');
const auto = sum((n) => n.clean === 'auto');

const css = DJ_CSS + `
.xa{font-family:var(--font-body);color:var(--color-text)}
.xa-name{font:400 12px/18px var(--font-name)}
.xa-code{font:11px/18px var(--font-code)}
.xa-dots{font-family:var(--font-dots);font-weight:900;letter-spacing:.06em}

/* top bar */
.xa-top{position:absolute;left:0;top:0;width:${W}px;height:${TOP}px;display:flex;align-items:center;gap:var(--space-6);padding:0 var(--space-6) 0 var(--space-8)}
.xa-brand{display:flex;align-items:center;gap:var(--space-4);color:var(--color-text);margin-right:var(--space-6)}
.xa-brand svg{display:block;width:16px;height:16px}
.xa-brand b{font:900 14px/16px var(--font-dots);letter-spacing:.08em}
.xa-drive{gap:var(--space-4)}
.xa-drive .xa-meter{display:grid;grid-template-columns:repeat(12,4px);gap:2px}
.xa-drive .xa-meter i{display:block;height:12px;background:var(--color-block-off)}
.xa-drive.is-on .xa-meter i.is-on{background:var(--color-cyan-block);box-shadow:var(--shadow-glow-block)}
.xa-drive:not(.is-on) .xa-meter i.is-on{background:var(--color-line-strong)}
.xa-drive .xa-code{color:var(--color-text-3)}
.xa-drive.is-on .xa-code{color:var(--color-text-2)}
.xa-top .pk-tabs{margin-left:var(--space-8)}
.xa-sp{flex:1}
.xa-meta{color:var(--color-text-3);white-space:nowrap}

/* stage: the map, edge to edge */
.xa-stage{position:absolute;left:0;top:${TOP}px;width:${W}px;height:${MAP_H}px}

/* file types: a one-row treemap of the categories, glued to the map's lower edge */
.xa-types{position:absolute;left:0;top:${TOP + MAP_H}px;width:${W}px;height:${TYPES}px;display:flex;gap:1px;padding-top:1px;background:var(--color-panel-2)}
.xa-types span{display:flex;align-items:center;gap:var(--space-3);min-width:0;padding:0 var(--space-3);overflow:hidden;white-space:nowrap;color:var(--dj-on-cat)}
.xa-types span i{font:11px/18px var(--font-code);font-style:normal;opacity:.78}

/* floating panels over the map */
.xa-float{position:absolute;z-index:5}
.xa-tree{left:${12}px;top:${TOP + 12}px;width:320px;padding:12px 10px 10px}
.xa-tree .pk-mod-head{margin:0 4px 8px}
.xa-ghead{display:grid;grid-template-columns:minmax(0,1fr) 58px 40px;gap:6px;padding:0 6px 4px 24px;margin-bottom:4px;border-bottom:1px dotted var(--color-line-strong)}
.xa-ghead span{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3);text-align:right}
.xa-ghead span:first-child{text-align:left}
.xa-tree .pk-row{grid-template-columns:12px minmax(0,1fr) 58px 40px}
.xa-tree .pk-row>.xa-code{text-align:right;color:var(--color-text-2)}
.xa-tree .pk-row>.xa-pc{color:var(--color-text-3)}
.xa-tree .pk-row.is-on>.xa-code{color:var(--color-text)}
.xa-tree .pk-row--dir .pk-row-name{color:var(--color-text-2)}
.xa-tree .pk-row.is-on .pk-row-name{color:var(--color-text)}

.xa-agent{right:12px;top:${TOP + 12}px;width:384px}
.xa-ask{display:flex;align-items:center;gap:var(--space-4);color:var(--color-text-3);margin-bottom:var(--space-4)}
.xa-ask .pk-prompt{margin:0}
.xa-ans{display:flex;align-items:baseline;gap:var(--space-4);margin-bottom:var(--space-3)}
.xa-ans b{font:900 26px/26px var(--font-dots);color:var(--color-text)}
.xa-ans span{color:var(--color-text-2)}
.xa-ask .xa-name{color:var(--color-text-2)}
.xa-body{font-size:12.5px;line-height:19px;color:var(--color-text-2);margin:0}
.xa-body code{font:11px/18px var(--font-code);color:var(--color-text)}
.xa-card{margin-top:var(--space-7);padding-top:var(--space-7);border-top:1px dotted var(--color-line-strong)}
.xa-card-head{display:flex;align-items:center;gap:var(--space-5);margin-bottom:var(--space-4)}
.xa-ico{display:flex;align-items:center;justify-content:center;width:26px;height:26px;flex:none;clip-path:var(--pk-clip2);background:var(--color-warn-soft);color:var(--color-warn)}
.xa-card-head .xa-name{flex:1}
.xa-card-head b{font:900 17px/17px var(--font-dots);color:var(--color-text)}
.xa-card .pk-row{grid-template-columns:12px minmax(0,1fr) auto;cursor:default}
.xa-card .pk-row-name em{font-style:normal;color:var(--color-text-3)}
.xa-card .pk-row>.xa-code{color:var(--color-text-2)}
.xa-foot{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-6)}

/* bottom strip: the selection, then the prompt */
.xa-strip{position:absolute;left:0;top:${H - STRIP}px;width:${W}px;height:${STRIP}px;display:flex;align-items:center;gap:var(--space-6);padding:0 12px 0 var(--space-8);background:var(--color-panel)}
.xa-sel-ico{color:var(--color-cyan-text)}
.xa-path{white-space:nowrap;color:var(--color-text-3)}
.xa-path b{font-weight:400;color:var(--color-text)}
.xa-size{font:900 17px/17px var(--font-dots);color:var(--color-text);white-space:nowrap}
.xa-share{color:var(--color-text-2);white-space:nowrap}
.xa-acts{display:flex;gap:var(--space-2);margin-left:var(--space-3)}
.xa-strip .pk-field{width:384px;height:38px;margin-left:auto;gap:var(--space-4);padding-right:4px}
.xa-strip .pk-field .pk-prompt{margin-right:0}
.xa-strip .pk-field .xa-ph{flex:1;color:var(--color-text-3);font-size:13px}
.xa-strip .pk-field .pk-caret{margin:0 -4px 0 -2px}
`;

// --- top bar ---
const mark = `<svg viewBox="0 0 8 8" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="M1 0h6v1H1zM0 1h8v6H0zM1 7h6v1H1z"/><path fill="var(--color-page)" d="M2 2h4v1H2zM2 3h1v3H2zM3 5h3v1H3z"/></svg>`;
const meter = (on) => `<span class="xa-meter" aria-hidden="true">${Array.from({ length: 12 }, (_, i) => `<i${i < on ? ' class="is-on"' : ''}></i>`).join('')}</span>`;
const usedBlocks = Math.round((USED / DISK.total) * 12);
const top = `<header class="xa-top">
<span class="xa-brand">${mark}<b>DEVJANITOR</b></span>
<button type="button" class="pk-chip xa-drive is-on" aria-label="C: 已用 ${size(USED)}，剩 ${size(FREE)}">C:${meter(usedBlocks)}<span class="xa-code">${size(FREE)}</span></button>
<button type="button" class="pk-chip xa-drive" aria-label="D:">D:${meter(5)}</button>
<div class="pk-seg pk-tabs" role="tablist"><button type="button" role="tab" aria-selected="true" class="is-on">DISK</button><button type="button" role="tab" aria-selected="false">CLEAN</button><button type="button" role="tab" aria-selected="false">ENV</button><button type="button" role="tab" aria-selected="false">AGENT</button><button type="button" role="tab" aria-selected="false">SET</button></div>
<span class="xa-sp"></span>
<span class="xa-meta xa-code">2.4 s · ${count(ROOT.files)}</span>
<button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--play"></i>RESCAN</button>
</header>`;

// --- stage ---
const stage = `<div class="xa-stage">${tm(ROOT, W, MAP_H, { look: 'cat', selected: [SEL] })}</div>`;

// --- file types bar ---
const SHORT = { sys: '系统', app: '程序', dev: '开发', cache: '缓存', media: '影音', doc: '文档', pack: '安装包', other: '其他' };
const cats = CATS.map((c) => ({ ...c, v: sum((n) => n.cat === c.id) })).filter((c) => c.v > 0.05);
const types = `<div class="xa-types" aria-label="文件类型">${cats.map((c) => `<span style="flex:${c.v.toFixed(2)} 1 0;background:var(--dj-cat-${c.id})" title="${esc(c.name)}"><b class="xa-name" style="font-weight:400">${SHORT[c.id]}</b><i>${size(c.v)}</i></span>`).join('')}</div>`;

// --- tree (floating, secondary) ---
const exp = ['C:\\Users', 'C:\\Users\\me', 'C:\\Users\\me\\Projects', 'C:\\Users\\me\\Projects\\notes-sync'];
const rowsT = treeRows(exp).slice(0, 18);
const tree = `<section class="pk-mod xa-float xa-tree" aria-label="文件树">
<p class="pk-mod-head"><span class="pk-mod-label">TREE</span><span class="pk-mod-note"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起文件树"><i class="pk-i pk-i--collapse"></i></button></p>
<div class="xa-ghead"><span>NAME</span><span>SIZE</span><span>%</span></div>
<div class="pk-tree">${rowsT.map((r) => {
  const icon = r.hasKids ? (r.open ? 'triD' : 'triR') : 'file';
  const on = r.path === SEL;
  return `<button type="button" class="pk-row${r.hasKids ? ' pk-row--dir' : ''}${on ? ' is-on' : ''}" style="padding-left:${6 + r.depth * 12}px"><i class="pk-i pk-i--${icon} pk-i--12"></i><span class="pk-row-name">${esc(r.name)}</span><span class="xa-code">${r.size}</span><span class="xa-code xa-pc">${r.pct}</span></button>`;
}).join('')}</div>
</section>`;

// --- agent answer + pending card: one floating module ---
const agent = `<section class="pk-mod pk-mod--wait xa-float xa-agent" aria-label="Agent">
<span class="pk-card-edge" aria-hidden="true"><i></i><i></i><i></i><i></i></span>
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span><span class="pk-mod-note">等你</span></p>
<p class="xa-ask"><span class="pk-prompt">›</span><span class="xa-name">C 盘还能腾出多少</span></p>
<p class="xa-ans"><b>${size(auto)}</b><span class="xa-name">一键能清</span></p>
<p class="xa-body">大头是 <code>notes-sync\\target</code>。这两样像是用不上了：</p>
<div class="xa-card">
<div class="xa-card-head"><span class="xa-ico"><i class="pk-i pk-i--trash"></i></span><span class="xa-name">移到回收站</span><b>${size(iso.size + old.size)}</b></div>
<div class="pk-tree">
<div class="pk-row"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name"><em>Downloads\\</em>${esc(iso.name)}</span><span class="xa-code">${size(iso.size)}</span></div>
<div class="pk-row"><i class="pk-i pk-i--folder pk-i--12"></i><span class="pk-row-name"><em>Projects\\</em>${esc(old.name)}</span><span class="xa-code">${size(old.size)}</span></div>
</div>
<div class="xa-foot"><button type="button" class="pk-btn pk-btn--ghost">SKIP</button><span class="xa-sp"></span><button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--check"></i>APPROVE</button></div>
</div>
</section>`;

// --- bottom strip: selection + prompt ---
const strip = `<footer class="xa-strip">
<i class="pk-i pk-i--folder xa-sel-ico"></i>
<span class="xa-path xa-code">C:\\Users\\me\\Projects\\notes-sync\\<b>target</b></span>
<span class="xa-size">${size(sel.size)}</span>
<span class="xa-share xa-code">${pct(sel.size)}</span>
<em class="pk-tag pk-tag--ok">CLEAN</em>
<span class="xa-acts">
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--out"></i>SHOW</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--file"></i>COPY PATH</button>
<button type="button" class="pk-btn pk-btn--danger pk-btn--sm"><i class="pk-i pk-i--trash"></i>RECYCLE</button>
</span>
<label class="pk-field"><span class="pk-prompt">›</span><span class="pk-chip pk-chip--sm is-on"><i class="pk-i pk-i--folder pk-i--12"></i>TARGET</span><i class="pk-caret"></i><span class="xa-ph">问 Agent</span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="发送"><i class="pk-i pk-i--send"></i></button></label>
</footer>`;

const body = `${top}${stage}${types}${tree}${agent}${strip}`;

export default { file: 'Main.dc.html', title: 'A · 整盘一张图', w: W, h: H, html: board({ title: 'A · 整盘一张图', w: W, h: H, css, body, rootClass: 'xa' }) };
