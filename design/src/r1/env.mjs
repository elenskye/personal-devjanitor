// R1 · 环境：装了哪些语言和工具，只看不改。每个工具一行头（名字、一句要留意的、一条共用刻度的大小条、合计），
// 下面每个版本一行（DEFAULT = PATH 上默认用的那个），再一行它的缓存和数据。条分两段：本体（开发色）、缓存和数据（缓存色）。
// 选中 Node 18（没人用的旧版本）。认不出来的文件夹交给 Agent（见 env-ask.mjs）。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { size } from '../lib/data.mjs';

import { GROUPS, UNKNOWN, ME } from './env-data.mjs';

export { GROUPS, UNKNOWN };

const ALL = GROUPS.flatMap((g) => g.tools);
const bodyOf = (t) => t.v.reduce((s, x) => s + x.size, 0);
const cacheOf = (t) => t.c.reduce((s, x) => s + x.size, 0);
const BODY = ALL.reduce((s, t) => s + bodyOf(t), 0);
const CACHE = ALL.reduce((s, t) => s + cacheOf(t), 0);

// one scale for every bar on the page: the biggest tool fills BAR px
const BAR = 132;
const MAX = Math.max(...ALL.map((t) => bodyOf(t) + cacheOf(t)));
const px = (gb) => Math.max(1, Math.round((gb / MAX) * BAR));

/** C:\Users\me → ~, then fold the middle so it fits `max` characters. */
export function short(p, max = 21) {
  let s = p.startsWith(ME) ? '~' + p.slice(ME.length) : p;
  if (s.length <= max) return s;
  const parts = s.split('\\');
  const head = parts[0];
  let tail = parts[parts.length - 1];
  for (let i = parts.length - 2; i > 0; i--) {
    const next = parts[i] + '\\' + tail;
    if (head.length + 2 + next.length > max) break;
    tail = next;
  }
  return `${head}\\…\\${tail}`;
}

const bar = (b, c, none) => none
  ? '<span class="r1v-bar" aria-hidden="true"></span>'
  : `<span class="r1v-bar" aria-hidden="true"><i class="r1v-b" style="width:${px(b)}px"></i>${c > 0 ? `<i class="r1v-k" style="width:${px(c)}px"></i>` : ''}</span>`;
// sizes on a drive that isn't scanned yet: "—"
const sz = (gb, none) => (none ? '—' : size(gb));

function tool(t, sel, none) {
  const b = bodyOf(t), c = cacheOf(t);
  return `<div class="r1v-tool">
<p class="r1v-head"><span class="r1v-name">${esc(t.name)}</span>${t.note ? `<span class="r1v-note"><i class="pk-i pk-i--bang pk-i--12"></i>${esc(t.note)}</span>` : '<span></span>'}${bar(b, c, none)}<span class="r1v-tot dj-code">${sz(b + c, none)}</span></p>
${t.v.length ? `<div class="pk-tree">${t.v.map((x) => `<button type="button" class="pk-row r1v-v${x.def ? ' is-def' : ''}${x.path === sel ? ' is-on' : ''}" title="${esc(x.path)}"><i class="r1v-sw r1v-sw--b" aria-hidden="true"></i><span class="pk-row-name">${esc(x.v)}</span>${x.def && t.v.length > 1 ? '<em class="pk-tag r1v-def">DEFAULT</em>' : x.old ? '<em class="pk-tag r1v-old">OLD</em>' : '<span></span>'}<span class="dj-code r1v-path">${esc(short(x.path))}</span><span class="dj-code r1v-sz">${sz(x.size, none)}</span></button>`).join('')}</div>` : ''}
${t.c.length ? `<p class="r1v-cs">${t.c.map((x) => `<button type="button" class="r1v-c${x.path === sel ? ' is-on' : ''}" title="${esc(x.path)}"><i class="r1v-sw r1v-sw--k" aria-hidden="true"></i><span>${esc(x.name)}</span><b>${sz(x.size, none)}</b></button>`).join('')}</p>` : ''}
</div>`;
}

const groupSize = (g) => g.tools.reduce((s, t) => s + bodyOf(t) + cacheOf(t), 0);

function mod(g, sel, none) {
  const half = Math.ceil(g.tools.length / 2);
  const inner = g.wide
    ? `<div class="r1v-split"><div>${g.tools.slice(0, half).map((t) => tool(t, sel, none)).join('')}</div><div>${g.tools.slice(half).map((t) => tool(t, sel, none)).join('')}</div></div>`
    : g.tools.map((t) => tool(t, sel, none)).join('');
  return `<section class="pk-mod r1v-mod" aria-label="${g.label}">
<p class="pk-mod-head"><span class="pk-mod-label">${g.label}</span><span class="pk-mod-note"></span><span class="dj-code r1v-mtot">${sz(groupSize(g), none)}</span></p>
${inner}</section>`;
}

function unknownMod(sel) {
  const u = UNKNOWN;
  return `<section class="pk-mod r1v-mod" aria-label="UNKNOWN">
<p class="pk-mod-head"><span class="pk-mod-label">UNKNOWN</span><span class="pk-mod-note"></span><span class="dj-code r1v-mtot">${size(u.size)}</span></p>
<div class="pk-tree"><div class="pk-row r1v-u${u.path === sel ? ' is-on' : ''}" title="${esc(u.path)}"><i class="pk-i pk-i--folder pk-i--12"></i><span class="pk-row-name">${esc(short(u.path))}</span><span class="dj-code r1v-date">${u.modified}</span><span class="r1v-bar" aria-hidden="true"><i class="r1v-q" style="width:${px(u.size)}px"></i></span><span class="dj-code r1v-sz">${size(u.size)}</span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--ask"></i>ASK</button></div></div>
</section>`;
}

// ---- layout: three columns; LANG spans the first two (its tools split in two), then every other module goes
// under the shortest column (leftmost on ties). Heights are estimated from rows, the same way the app does.
const toolH = (t) => 15 + 24 + t.v.length * 23 + (t.c.length ? 26 : 0) + 1;
const modH = (tools) => 24 + 30 + tools.reduce((s, t) => s + toolH(t), 0);
export const ORDER = ['lang', 'build', 'unknown', 'vm', 'pkg', 'ai', 'db', 'tools'];

/** The ENV stage. `sel` = path of the selected row; `scroll` = px scrolled; `none` = C: not scanned yet. */
export function envStage(sel, { scroll = 0, none = false } = {}) {
  const u = UNKNOWN;
  const byId = Object.fromEntries(GROUPS.map((g) => [g.id, g]));
  const cols = [[], [], []];
  const h = [0, 0, 0];
  let wide = '';
  for (const id of ORDER) {
    if (id === 'unknown') {
      if (none) continue; // unknown folders come from a scan
      const i = h.indexOf(Math.min(...h));
      cols[i].push(unknownMod(sel));
      h[i] += 24 + 30 + 30 + 12;
      continue;
    }
    const g = byId[id];
    if (!g || !g.tools.length) continue;
    if (id === 'lang') {
      const half = Math.ceil(g.tools.length / 2);
      wide = mod({ ...g, wide: true }, sel, none);
      h[0] = h[1] = Math.max(modH(g.tools.slice(0, half)), modH(g.tools.slice(half))) + 12;
      continue;
    }
    const i = h.indexOf(Math.min(...h));
    cols[i].push(mod(g, sel, none));
    h[i] += modH(g.tools) + 12;
  }
  const top = none
    ? `<div class="r1v-top"><span class="r1v-hint"><i class="pk-i pk-i--clock pk-i--12"></i>C: 还没扫过：先扫一遍才有大小和认不出来的文件夹</span><button type="button" class="pk-btn pk-btn--primary pk-btn--sm"><i class="pk-i pk-i--play pk-i--12"></i>SCAN C:</button></div>`
    : `<div class="r1v-top">
<span class="dj-size">${size(BODY + CACHE + u.size)}</span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--b"></i><span class="dj-name">本体</span><span class="dj-code">${size(BODY)}</span></span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--k"></i><span class="dj-name">缓存和数据</span><span class="dj-code">${size(CACHE)}</span></span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--q"></i><span class="dj-name">认不出</span><span class="dj-code">${size(u.size)}</span></span>
</div>`;
  return `<div class="dj-stage r1v-stage">
${top}
<div class="r1v-scroll"><div class="r1v-grid" style="transform:translateY(-${scroll}px)">
${wide ? `<div class="r1v-wide">${wide}</div>` : ''}
${cols.map((c, i) => `<div class="r1v-col r1v-col--${i + 1}${wide && i < 2 ? '' : ' r1v-col--full'}">${c.join('')}</div>`).join('')}
</div></div>
</div>`;
}

/** Strip, left part: the selected item + SHOW IN DISK / COPY PATH (nothing here can change the machine). */
export function envSel(path, gb, { icon = 'folder', tag = '' } = {}) {
  const i = path.lastIndexOf('\\') + 1;
  return `<i class="pk-i pk-i--${icon} dj-sel-ico"></i>
<span class="dj-path dj-code">${esc(path.slice(0, i))}<b>${esc(path.slice(i))}</b></span>
<span class="dj-size">${size(gb)}</span>
${tag}
<span class="dj-acts">
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--out"></i>SHOW IN DISK</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--file"></i>COPY PATH</button>
</span>`;
}

export const ENV_CSS = SHELL_CSS + `
.r1v-stage{padding:14px 16px 16px;display:flex;flex-direction:column;gap:var(--space-6)}
.r1v-top{display:flex;align-items:center;gap:var(--space-10);height:24px;padding:0 var(--space-2)}
.r1v-top .dj-size{margin-right:var(--space-2)}
.r1v-leg{display:flex;align-items:center;gap:var(--space-4);color:var(--color-text-2)}
.r1v-leg .dj-code{color:var(--color-text-3)}
.r1v-sw{display:inline-block;width:8px;height:8px;flex:none}
.r1v-sw--b{background:var(--dj-cat-dev)}
.r1v-sw--k{background:var(--dj-cat-cache)}
.r1v-sw--q{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-cat-other);box-shadow:inset 0 0 0 1px var(--color-line-strong)}
.r1v-scroll{flex:1;min-height:0;overflow:hidden}
.r1v-grid{display:grid;align-items:start;grid-template-columns:1fr 1fr 1fr;grid-template-rows:auto auto;gap:12px}
.r1v-wide{grid-column:1 / 3;grid-row:1;min-width:0}
.r1v-col{display:flex;flex-direction:column;gap:12px;min-width:0}
.r1v-col--1{grid-column:1;grid-row:2}
.r1v-col--2{grid-column:2;grid-row:2}
.r1v-col--3{grid-column:3;grid-row:1 / 3}
.r1v-col--1.r1v-col--full{grid-row:1 / 3}
.r1v-col--2.r1v-col--full{grid-row:1 / 3}
.r1v-hint{display:flex;align-items:center;gap:var(--space-3);color:var(--color-text-2)}
.r1v-hint .pk-i{color:var(--color-text-3)}
.r1v-mod{padding:12px 16px 12px}
.r1v-mod .pk-mod-head{margin-bottom:6px}
.r1v-mtot{color:var(--color-text-3)}
.r1v-split{display:grid;grid-template-columns:1fr 1fr;gap:28px}
.r1v-split>div{min-width:0}
.r1v-tool{padding:7px 0 8px}
.r1v-tool+.r1v-tool{border-top:1px dotted var(--color-line-strong)}
.r1v-head{display:grid;grid-template-columns:auto minmax(0,1fr) ${BAR}px 52px;align-items:center;gap:var(--space-5);height:24px;margin:0;padding:0 6px}
.r1v-name{font:400 12px/18px var(--font-name);color:var(--color-text);white-space:nowrap}
.r1v-note{display:flex;align-items:center;gap:var(--space-2);font-size:12px;line-height:18px;color:var(--color-text-2);white-space:nowrap;overflow:hidden}
.r1v-note .pk-i{color:var(--color-text-2)}
.r1v-bar{display:flex;gap:1px;height:10px;background:var(--color-panel-2)}
.r1v-bar i{display:block;height:10px;flex:none}
.r1v-b{background:var(--dj-cat-dev)}
.r1v-k{background:var(--dj-cat-cache)}
.r1v-q{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-cat-other);box-shadow:inset 0 0 0 1px var(--color-line-strong)}
.dj[data-theme="light"] .r1v-b,.dj[data-theme="light"] .r1v-sw--b{background:var(--dj-led-dev)}
.dj[data-theme="light"] .r1v-k,.dj[data-theme="light"] .r1v-sw--k{background:var(--dj-led-cache)}
.r1v-u .r1v-bar{background:none}
.r1v-tot{text-align:right;color:var(--color-text)}
.r1v-mod .pk-row.r1v-v{grid-template-columns:8px 112px 62px minmax(0,1fr) 50px;gap:var(--space-4);height:23px}
.r1v-v .pk-row-name{color:var(--color-text-2)}
.r1v-v.is-def .pk-row-name{color:var(--color-text)}
.r1v-v .r1v-path{color:var(--color-text-3);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1v-v.is-on .r1v-path{color:var(--color-text-2)}
.r1v-sz{text-align:right;color:var(--color-text-2);white-space:nowrap}
.r1v-v.is-on .r1v-sz,.r1v-v.is-on .pk-row-name{color:var(--color-text)}
.r1v-stage .pk-tag.r1v-def{background:var(--color-text-2);color:var(--color-panel)}
.dj .pk-tag.r1v-old{background:none;color:var(--color-text-3);box-shadow:inset 0 0 0 1px var(--color-line-strong)}
.r1v-cs{display:flex;flex-wrap:wrap;gap:2px var(--space-2);margin:2px 0 0;padding:0}
.r1v-c{display:inline-flex;align-items:center;gap:var(--space-3);height:22px;padding:0 6px;margin:0;border:0;background:none;clip-path:var(--pk-clip2);font:11px/18px var(--font-code);color:var(--color-text-3);cursor:pointer;white-space:nowrap}
.r1v-c b{font-weight:400;color:var(--color-text-2)}
.r1v-c:hover{background:var(--color-raised)}
.r1v-c.is-on{background:var(--color-cyan-soft)}
.r1v-mod .pk-row.r1v-u{grid-template-columns:12px auto auto minmax(0,1fr) 52px auto;gap:var(--space-5);height:30px;cursor:default}
.r1v-u .r1v-date{color:var(--color-text-3);white-space:nowrap}
.r1v-u .pk-btn{margin-left:var(--space-2)}
`;

const SEL = `${ME}\\AppData\\Roaming\\nvm\\v18.20.8`;
const title = '环境';
const body = `${topBar({ tab: 'ENV', pending: 1 })}
${envStage(SEL)}
${strip({ left: envSel(SEL, ALL.flatMap((t) => t.v).find((x) => x.path === SEL).size, { tag: '<em class="pk-tag r1v-old">OLD</em>' }), ask: { ctx: 'NODE 18', focus: false } })}`;

export default { file: 'R1-Env.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: ENV_CSS, body, rootClass: 'r1v' }) };
