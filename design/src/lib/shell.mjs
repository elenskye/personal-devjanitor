// The window every DevJanitor page is drawn in (direction A, picked 2026-12-07): the stage fills the window,
// a thin bar on top (mark, drives, the five pages, rescan), one strip at the bottom (what is selected + the Agent prompt),
// and panels float over the stage instead of taking columns. Class prefix dj-.
// The window has no system title bar (decided 2026-12-07): the top bar drags the window and ends with the three window buttons.
//   top bar 44 · stage 804 (on DISK: map 774 + legend bar 30) · strip 52   → 1440 × 900
import { esc } from './board.mjs';
import { DJ_CSS, tm, treeRows } from './dj.mjs';
import { ROOT, CATS, USED, FREE, DISK, size, pct, count, sum } from './data.mjs';
import { MARK } from './icon.mjs';

export const W = 1440, H = 900, TOP = 44, STRIP = 52, LEGEND = 30;
export const STAGE_H = H - TOP - STRIP;   // 804: what a page has to itself
export const MAP_H = STAGE_H - LEGEND;    // 774: the treemap on DISK
export const PAGES = ['DISK', 'CLEAN', 'ENV', 'AGENT', 'SET'];
export const SHORT = { sys: '系统', app: '程序', dev: '开发', cache: '缓存', media: '影音', doc: '文档', pack: '安装包', other: '其他' };

export const SHELL_CSS = DJ_CSS + `
.dj{font-family:var(--font-body);color:var(--color-text)}
.dj-name{font:400 12px/18px var(--font-name)}
.dj-code{font:11px/18px var(--font-code)}
.dj-dots{font-family:var(--font-dots);font-weight:900;letter-spacing:.06em}
.dj-sp{flex:1}

/* top bar */
.dj-top{position:absolute;left:0;top:0;width:${W}px;height:${TOP}px;display:flex;align-items:center;gap:var(--space-6);padding:0 var(--space-6) 0 var(--space-8)}
.dj-brand{display:flex;align-items:center;gap:var(--space-4);color:var(--color-text);margin-right:var(--space-6)}
.dj-brand svg{display:block;width:14px;height:14px}
.dj-brand b{font:900 14px/16px var(--font-dots);letter-spacing:.08em}
.dj-drive{gap:var(--space-4)}
.dj-meter{display:grid;grid-template-columns:repeat(12,4px);gap:2px}
.dj-meter i{display:block;height:12px;background:var(--color-block-off)}
.dj-drive.is-on .dj-meter i.is-on{background:var(--color-cyan-block);box-shadow:var(--shadow-glow-block)}
.dj-drive:not(.is-on) .dj-meter i.is-on{background:var(--color-line-strong)}
.dj-drive .dj-code{color:var(--color-text-3)}
.dj-drive.is-on .dj-code{color:var(--color-text-2)}
.dj-top .pk-tabs{margin-left:var(--space-8)}
.dj-tabs em{font-style:normal;margin-left:2px;color:var(--color-warn)}
.dj-meta{color:var(--color-text-3);white-space:nowrap}
.dj-win{display:flex;gap:var(--space-1);margin-left:var(--space-3);padding-left:var(--space-5);border-left:1px dotted var(--color-line-strong)}
.dj-win-close:hover{color:var(--color-bad)}

/* stage */
.dj-stage{position:absolute;left:0;top:${TOP}px;width:${W}px;height:${STAGE_H}px}

/* legend bar under the map: the look switch, then the legend drawn as a one-row treemap */
.dj-legend{position:absolute;left:0;top:${TOP + MAP_H}px;width:${W}px;height:${LEGEND}px;display:flex;align-items:stretch;gap:1px;background:var(--color-panel)}
.dj-look{display:flex;align-items:center;gap:var(--space-1);padding:0 var(--space-4) 0 var(--space-6)}
.dj-legend-row{flex:1;display:flex;gap:1px;min-width:0;padding:1px 0 0}
.dj-legend-row span{display:flex;align-items:center;gap:var(--space-3);min-width:0;padding:0 var(--space-3);overflow:hidden;white-space:nowrap;color:var(--dj-on-cat)}
.dj-legend-row span i{font:11px/18px var(--font-code);font-style:normal;opacity:.78}
.dj-legend--clean .dj-legend-row span{color:var(--color-text)}
.dj-lock{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock)}

/* floating panels: cut out of the map with a ring of page colour, so they read as lying on top in both themes */
.dj-float{position:absolute;z-index:5;padding:4px;background:var(--color-page);clip-path:var(--pk-clip)}
.dj-float>.pk-mod:not(.pk-mod--run):not(.pk-mod--wait):not(.pk-mod--err){--pk-edge:var(--color-line-strong)}
.dj-float--tl{left:8px;top:${TOP + 8}px}
.dj-float--tr{right:8px;top:${TOP + 8}px}
.dj-tree{width:320px;padding:12px 10px 10px}
.dj-tree .pk-mod-head{margin:0 4px 8px}
.dj-ghead{display:grid;grid-template-columns:minmax(0,1fr) 58px 40px;gap:6px;padding:0 6px 4px 24px;margin-bottom:4px;border-bottom:1px dotted var(--color-line-strong)}
.dj-ghead span{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3);text-align:right}
.dj-ghead span:first-child{text-align:left}
.dj-ghead .is-sort{color:var(--color-text)}
.dj-tree .pk-row{grid-template-columns:12px minmax(0,1fr) 58px 40px}
.dj-tree .pk-row>.dj-code{text-align:right;color:var(--color-text-2)}
.dj-tree .pk-row>.dj-pc{color:var(--color-text-3)}
.dj-tree .pk-row.is-on>.dj-code{color:var(--color-text)}
.dj-tree .pk-row--dir .pk-row-name{color:var(--color-text-2)}
.dj-tree .pk-row.is-on .pk-row-name{color:var(--color-text)}
.dj-agent{width:384px}
.dj-tree .pk-mod-head{gap:var(--space-2)}
.dj-sizemode{height:22px;padding:0 6px;font-size:12px}
.dj-tree.is-wide{width:600px}
.dj-tree.is-wide .dj-ghead{grid-template-columns:minmax(0,1fr) 58px 40px 64px 80px}
.dj-tree.is-wide .pk-row{grid-template-columns:12px minmax(0,1fr) 58px 40px 64px 80px}
.dj-tree.is-wide .pk-row>.dj-pc{text-align:right}
.dj-pop{position:absolute;z-index:8;bottom:${STRIP + LEGEND + 4}px;width:420px}
.dj-pop-mod{padding:12px 10px 10px}
.dj-pop-mod .pk-mod-head{margin:0 4px 8px;gap:var(--space-2)}
.dj-pop-gh{grid-template-columns:minmax(0,1fr) 64px 44px 64px}
.dj-pop-row{grid-template-columns:12px minmax(0,1fr) 64px 44px 64px}
.dj-pop-row>.dj-code{text-align:right;color:var(--color-text-2)}
.dj-pop-row>.dj-pc{color:var(--color-text-3)}
.dj-pop-row.is-on>.dj-code{color:var(--color-text)}
.dj-litchip{margin-left:var(--space-4);font-family:var(--font-code);font-weight:400;letter-spacing:0;font-size:11px}

/* bottom strip: what is selected, then the prompt */
.dj-strip{position:absolute;left:0;top:${H - STRIP}px;width:${W}px;height:${STRIP}px;display:flex;align-items:center;gap:var(--space-6);padding:0 12px 0 var(--space-8);background:var(--color-panel)}
.dj-sel-ico{color:var(--color-cyan-text)}
.dj-path{white-space:nowrap;color:var(--color-text-3);overflow:hidden;text-overflow:ellipsis;min-width:0}
.dj-path b{font-weight:400;color:var(--color-text)}
.dj-size{font:900 17px/17px var(--font-dots);color:var(--color-text);white-space:nowrap}
.dj-share{color:var(--color-text-2);white-space:nowrap}
.dj-acts{display:flex;gap:var(--space-2);margin-left:var(--space-3)}
.dj-strip .pk-field{flex:none;width:392px;height:38px;margin-left:auto;gap:var(--space-4);padding-right:4px}
.dj-strip .pk-field .pk-prompt{margin-right:0}
.dj-strip .pk-field .dj-ph{flex:1;color:var(--color-text-3);font-size:13px;white-space:nowrap}
.dj-strip .pk-field .pk-caret{margin:0 -4px 0 -2px}
.dj-strip .pk-field--idle{background:var(--color-line-strong)}
`;

// The mark: the app icon's 14-cell drawing in one colour, 1 px a cell.
export const mark = () => {
  let d = '';
  MARK.forEach((row, y) => [...row].forEach((c, x) => { if (c !== '.') d += `M${x} ${y}h1v1h-1z`; }));
  return `<svg viewBox="0 0 ${MARK.length} ${MARK.length}" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="${d}"></path></svg>`;
};
// The first-round mark (12 × 11, from the old 16 px drawing): kept only for the comparison on the icon sheet.
const MARK_V0 = ['+++.++++....', '###.####....', '###.........', '###.++++....', '###.####....', '............', '+++.+++.+...', '###.##.#....', '###.#.#..#..', '###.#.......', '..........#.'];
export const markV0 = () => {
  let d = '';
  MARK_V0.forEach((row, y) => [...row].forEach((c, x) => { if (c !== '.') d += `M${x} ${y}h1v1h-1z`; }));
  return `<svg viewBox="0 0 12 12" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="${d}"></path></svg>`;
};

// Window buttons (the window has no system title bar: the top bar is the title bar and drags the window).
// 8×8 pixel drawings; close turns red on hover in the app.
const WIN = { min: 'M1 6h6v1H1z', max: 'M1 1h6v1H1zM1 2h1v5H1zM6 2h1v5H6zM2 6h4v1H2z', close: 'M1 1h1v1H1zM6 1h1v1H6zM2 2h1v1H2zM5 2h1v1H5zM3 3h2v2H3zM2 5h1v1H2zM5 5h1v1H5zM1 6h1v1H1zM6 6h1v1H6z' };
const winIcon = (k) => `<svg width="12" height="12" viewBox="0 0 8 8" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="${WIN[k]}"></path></svg>`;
export const winControls = () => `<span class="dj-win"><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="最小化">${winIcon('min')}</button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="最大化">${winIcon('max')}</button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square dj-win-close" aria-label="关闭">${winIcon('close')}</button></span>`;

const meter = (on) => `<span class="dj-meter" aria-hidden="true">${Array.from({ length: 12 }, (_, i) => `<i${i < on ? ' class="is-on"' : ''}></i>`).join('')}</span>`;

/**
 * Top bar.
 * @param {object} [o]
 * @param {'DISK'|'CLEAN'|'ENV'|'AGENT'|'SET'} [o.tab='DISK']
 * @param {number} [o.pending=0]  cards waiting for the owner: an amber count on the AGENT tab
 * @param {string} [o.right]      markup of the right end; default = scan time, file count, RESCAN
 * @param {boolean} [o.drives=true]
 */
export function topBar({ tab = 'DISK', pending = 0, right, drives = true } = {}) {
  const r = right ?? `<span class="dj-meta dj-code">2.4 s · ${count(ROOT.files)}</span>
<button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--play"></i>RESCAN</button>`;
  return `<header class="dj-top">
<span class="dj-brand">${mark()}<b>DEVJANITOR</b></span>
${drives ? `<button type="button" class="pk-chip dj-drive is-on" aria-label="C: 已用 ${size(USED)}，剩 ${size(FREE)}">C:${meter(Math.round((USED / DISK.total) * 12))}<span class="dj-code">${size(FREE)}</span></button>
<button type="button" class="pk-chip dj-drive" aria-label="D:">D:${meter(4)}</button>` : ''}
<div class="pk-seg pk-tabs dj-tabs" role="tablist">${PAGES.map((p) => `<button type="button" role="tab" aria-selected="${p === tab}"${p === tab ? ' class="is-on"' : ''}>${p}${p === 'AGENT' && pending ? `<em>${pending}</em>` : ''}</button>`).join('')}</div>
<span class="dj-sp"></span>
${r}
${winControls()}
</header>`;
}

/** Legend bar under the map: TYPE / CLEAN switch + the legend of the current look, summed over `node` (the folder the map shows). */
export function legendBar({ look = 'cat', node = ROOT } = {}) {
  let row;
  if (look === 'cat') {
    const cats = CATS.map((c) => ({ ...c, v: sum((n) => n.cat === c.id, node) })).filter((c) => c.v > node.size * 0.0002);
    const all = cats.reduce((a, c) => a + c.v, 0);
    // a segment narrower than ~96 px keeps its name and drops the size
    row = cats.map((c) => `<span style="flex:${c.v.toFixed(2)} 1 0;background:var(--dj-cat-${c.id})" title="${esc(c.name)} ${size(c.v)}"><b class="dj-name" style="font-weight:400">${SHORT[c.id]}</b>${(c.v / all) * 1290 >= 96 ? `<i>${size(c.v)}</i>` : ''}</span>`).join('');
  } else {
    const auto = sum((n) => n.clean === 'auto', node), ask = sum((n) => n.clean === 'ask', node), lock = sum((n) => n.clean === 'lock', node);
    const parts = [['auto', '一键能清', auto, 'background:var(--dj-clean-auto)'], ['ask', '要你定', ask, 'background:var(--dj-clean-ask)'], ['none', '不用动', node.size - auto - ask - lock, 'background:var(--dj-clean-none)'], ['lock', '受保护', lock, '']];
    row = parts.map(([k, name, v, bg]) => `<span${k === 'lock' ? ' class="dj-lock"' : ''} style="flex:${Math.max(v, node.size * 0.075).toFixed(2)} 1 0;${bg}"><b class="dj-name" style="font-weight:400">${name}</b><i>${size(v)}</i></span>`).join('');
  }
  return `<div class="dj-legend dj-legend--${look}">
<div class="dj-look" role="group" aria-label="树图上色"><button type="button" class="pk-chip pk-chip--sm${look === 'cat' ? ' is-on' : ''}" aria-pressed="${look === 'cat'}">TYPE</button><button type="button" class="pk-chip pk-chip--sm${look === 'clean' ? ' is-on' : ''}" aria-pressed="${look === 'clean'}">CLEAN</button></div>
<div class="dj-legend-row" aria-label="图例">${row}</div>
</div>`;
}

/** The map on the DISK stage (774 high) + its legend bar. `o` goes to tm(): look, selected, attrs… */
export function mapStage(node = ROOT, o = {}) {
  return `<div class="dj-stage">${tm(node, W, MAP_H, { look: 'cat', ...o })}</div>${legendBar({ look: o.look ?? 'cat', node })}`;
}

/** Left part of the strip for a selected node. `path` = full path; the last segment is emphasised. */
export function selection(node, path, { tag = node.clean === 'auto' ? 'ok' : node.clean === 'ask' ? 'warn' : node.clean === 'lock' ? 'lock' : null, acts = true } = {}) {
  const i = path.lastIndexOf('\\') + 1;
  const TAG = { ok: '<em class="pk-tag pk-tag--ok">CLEAN</em>', warn: '<em class="pk-tag pk-tag--wait">ASK</em>', lock: '<em class="pk-tag"><i class="pk-i pk-i--lock pk-i--12"></i>LOCK</em>' };
  return `<i class="pk-i pk-i--${node.kind === 'file' ? 'file' : 'folder'} dj-sel-ico"></i>
<span class="dj-path dj-code">${esc(path.slice(0, i))}<b>${esc(path.slice(i))}</b></span>
<span class="dj-size">${size(node.size)}</span>
<span class="dj-share dj-code">${pct(node.size)}</span>
${tag ? TAG[tag] : ''}
${acts ? `<span class="dj-acts">
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--out"></i>SHOW</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--file"></i>COPY PATH</button>
${tag === 'lock' ? '' : '<button type="button" class="pk-btn pk-btn--danger pk-btn--sm"><i class="pk-i pk-i--trash"></i>RECYCLE</button>'}
</span>` : ''}`;
}

/**
 * The Agent prompt at the right end of the strip.
 * @param {object} [o]
 * @param {string} [o.ctx]      name of what is attached (the selection), shown as a chip; '' for none
 * @param {string} [o.text]     typed text; default = placeholder「问 Agent」
 * @param {boolean} [o.focus=true]  caret + cyan edge
 */
export function prompt({ ctx = '', text = '', focus = true } = {}) {
  return `<label class="pk-field${focus ? '' : ' pk-field--idle'}"><span class="pk-prompt">›</span>${ctx ? `<span class="pk-chip pk-chip--sm is-on"><i class="pk-i pk-i--folder pk-i--12"></i>${esc(ctx)}</span>` : ''}${text ? `<span class="dj-ph" style="color:var(--color-text)">${esc(text)}</span>` : ''}${focus ? '<i class="pk-caret"></i>' : ''}${text ? '' : '<span class="dj-ph">问 Agent</span>'}<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="发送"><i class="pk-i pk-i--send"></i></button></label>`;
}

/** Bottom strip: `left` markup (selection() or a page's own summary) + the prompt. */
export function strip({ left = '', ask = {} } = {}) {
  return `<footer class="dj-strip">${left}${prompt(ask)}</footer>`;
}

/**
 * Floating file tree (top-left over the map).
 * @param {object} [o]
 * @param {string[]} [o.expanded] paths drawn open
 * @param {string} [o.selected]
 * @param {number} [o.max=18]     rows shown
 */
export function treePanel({ expanded = [], selected = '', max = 18, wide = false } = {}) {
  const rows = treeRows(expanded).slice(0, max);
  return `<div class="dj-float dj-float--tl"><section class="pk-mod dj-tree${wide ? ' is-wide' : ''}" aria-label="文件树">
<p class="pk-mod-head"><span class="pk-mod-label">TREE</span><span class="pk-mod-note"></span>${sizeChip()}${wideBtn(wide)}<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="搜索">${searchIcon()}</button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起文件树"><i class="pk-i pk-i--collapse"></i></button></p>
<div class="dj-ghead"><span>NAME</span><span class="is-sort">SIZE</span><span>%</span>${wide ? '<span>FILES</span><span>MODIFIED</span>' : ''}</div>
<div class="pk-tree">${rows.map((r) => {
    const icon = r.hasKids ? (r.open ? 'triD' : 'triR') : 'file';
    return `<button type="button" class="pk-row${r.hasKids ? ' pk-row--dir' : ''}${r.path === selected ? ' is-on' : ''}" style="padding-left:${6 + r.depth * 12}px"><i class="pk-i pk-i--${icon} pk-i--12"></i><span class="pk-row-name">${esc(r.name)}</span><span class="dj-code">${r.size}</span><span class="dj-code dj-pc">${r.pct}</span>${wide ? `<span class="dj-code dj-pc">${r.hasKids ? r.files : ''}</span><span class="dj-code dj-pc">${r.modified}</span>` : ''}</button>`;
  }).join('')}</div>
</section></div>`;
}

/** ON DISK / LENGTH chip + WIDE toggle of the tree head (the app's 8×8 arrows out / in). */
export const sizeChip = (mode = 'alloc') => `<button type="button" class="pk-chip pk-chip--sm dj-sizemode" aria-label="大小：${mode === 'alloc' ? '占用空间' : '文件长度'}">${mode === 'alloc' ? 'ON DISK' : 'LENGTH'}</button>`;
const WIDE = { wide: 'M0 3h1v2H0zM1 2h1v4H1zM2 3h4v2H2zM6 2h1v4H6zM7 3h1v2H7z', narrow: 'M0 3h3v2H0zM3 2h1v4H3zM4 2h1v4H4zM5 3h3v2H5z' };
export const wideBtn = (on = false) => `<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="${on ? '收窄' : '加宽：文件数和修改时间'}" aria-pressed="${on}"><svg width="12" height="12" viewBox="0 0 8 8" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="${WIDE[on ? 'narrow' : 'wide']}"></path></svg></button>`;

/** A panel put away: one small button in its corner. corner 'tl' (tree) | 'tr' (agent). */
export function panelTab({ corner = 'tl', label = 'TREE', aria = '展开文件树', pending = 0 } = {}) {
  return `<div class="dj-float dj-float--${corner}" style="padding:3px;clip-path:var(--pk-clip2)"><button type="button" class="pk-chip" aria-label="${aria}"><i class="pk-i pk-i--expand pk-i--12"></i>${label}${pending ? `<span style="color:var(--color-warn)">${pending}</span>` : ''}</button></div>`;
}

/** 8×8 magnifier (Peck has no search icon). */
export const searchIcon = () => `<svg width="12" height="12" viewBox="0 0 8 8" shape-rendering="crispEdges" aria-hidden="true"><path fill="currentColor" d="M2 0h3v1H2zM1 1h1v1H1zM5 1h1v1H5zM0 2h1v3H0zM6 2h1v3H6zM1 5h1v1H1zM5 5h1v1H5zM2 6h3v1H2zM6 6h1v1H6zM7 7h1v1H7z"></path></svg>`;

/**
 * Floating Agent panel (top-right over the stage). The caller writes the body.
 * @param {object} o
 * @param {string} o.body
 * @param {boolean} [o.wait=false]  a card is waiting for the owner: amber edge
 * @param {string} [o.note]         right end of the head (e.g. 等你)
 */
export function agentPanel({ body, wait = false, note = '' }) {
  return `<div class="dj-float dj-float--tr"><section class="pk-mod${wait ? ' pk-mod--wait' : ''} dj-agent" aria-label="Agent">
${wait ? '<span class="pk-card-edge" aria-hidden="true"><i></i><i></i><i></i><i></i></span>' : ''}
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span><span class="pk-mod-note">${esc(note)}</span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="收起 Agent"><i class="pk-i pk-i--collapse"></i></button></p>
${body}
</section></div>`;
}
