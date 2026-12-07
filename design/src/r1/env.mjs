// R1 · 环境：装了哪些语言和工具，只看不改。每个工具一行头（名字、一句要留意的、一条共用刻度的大小条、合计），
// 下面每个版本一行（DEFAULT = PATH 上默认用的那个），再一行它的缓存和数据。条分两段：本体（开发色）、缓存和数据（缓存色）。
// 选中 Node 18（没人用的旧版本）。认不出来的文件夹交给 Agent（见 env-ask.mjs）。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { size, find } from '../lib/data.mjs';

const ME = 'C:\\Users\\me';
const at = (...s) => find(...s).size;
const U = (...s) => at('Users', 'me', ...s);
const L = (...s) => U('AppData', 'Local', ...s);
const MB = (n) => n / 1024;

// v: version rows (body) · c: caches and data (the second segment)
// v[i]: { v, def, old, path, size }   c[i]: { name, path, size }
export const GROUPS = [
  { id: 'lang', label: 'LANG', split: 3, tools: [
    { name: 'Node.js', note: '两个管理器', v: [
      { v: '24.12.0', def: true, path: `${ME}\\AppData\\Roaming\\nvm\\v24.12.0`, size: MB(96) },
      { v: '22.21.1', path: `${ME}\\AppData\\Roaming\\nvm\\v22.21.1`, size: MB(91) },
      { v: '18.20.8', old: true, path: `${ME}\\AppData\\Roaming\\nvm\\v18.20.8`, size: MB(81) },
      { v: '20.19.5', path: `${ME}\\scoop\\apps\\nodejs-lts\\20.19.5`, size: MB(88) },
    ], c: [
      { name: 'pnpm store', path: `${ME}\\AppData\\Local\\pnpm\\store`, size: L('pnpm', 'store') },
      { name: 'npm-cache', path: `${ME}\\AppData\\Local\\npm-cache`, size: L('npm-cache') },
      { name: 'npm 全局', path: `${ME}\\AppData\\Roaming\\npm`, size: U('AppData', 'Roaming', 'npm') },
    ] },
    { name: 'Python', note: '两个管理器', v: [
      { v: '3.13.9', def: true, path: `${ME}\\AppData\\Local\\Programs\\Python\\Python313`, size: MB(212) },
      { v: '3.12.10', path: `${ME}\\.pyenv\\pyenv-win\\versions\\3.12.10`, size: MB(198) },
      { v: '3.10.11', old: true, path: `${ME}\\.pyenv\\pyenv-win\\versions\\3.10.11`, size: MB(176) },
    ], c: [
      { name: 'pip cache', path: `${ME}\\AppData\\Local\\pip\\cache`, size: L('pip', 'cache') },
    ] },
    { name: 'Rust', v: [
      { v: 'stable 1.92.0', def: true, path: `${ME}\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc`, size: 1.7 },
      { v: 'nightly 1.94', old: true, path: `${ME}\\.rustup\\toolchains\\nightly-2026-08-02-x86_64-pc-windows-msvc`, size: U('.rustup') - 1.7 },
    ], c: [
      { name: '.cargo\\registry', path: `${ME}\\.cargo\\registry`, size: U('.cargo', 'registry') },
      { name: '.cargo\\bin', path: `${ME}\\.cargo\\bin`, size: U('.cargo', 'bin') },
    ] },
    { name: 'Java', v: [
      { v: '25.0.1', def: true, path: 'C:\\Program Files\\Eclipse Adoptium\\jdk-25.0.1.8-hotspot', size: MB(338) },
      { v: '17.0.17', path: 'C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.17.10-hotspot', size: MB(301) },
    ], c: [
      { name: '.gradle', path: `${ME}\\.gradle`, size: U('.gradle') },
    ] },
    { name: '.NET', v: [
      { v: '10.0.100', def: true, path: 'C:\\Program Files\\dotnet\\sdk\\10.0.100', size: 1.2 },
      { v: '8.0.416', path: 'C:\\Program Files\\dotnet\\sdk\\8.0.416', size: at('Program Files', 'dotnet') - 1.2 },
    ], c: [
      { name: '.nuget', path: `${ME}\\.nuget`, size: U('.nuget') },
    ] },
    { name: 'Go', v: [
      { v: '1.27.3', def: true, path: 'C:\\Program Files\\Go', size: MB(276) },
    ], c: [
      { name: 'go\\pkg\\mod', path: `${ME}\\go\\pkg\\mod`, size: 0.9 },
    ] },
  ] },
  { id: 'pkg', label: 'PKG', tools: [
    { name: 'winget', v: [
      { v: '1.12.350', def: true, path: 'C:\\Program Files\\WindowsApps\\Microsoft.DesktopAppInstaller_1.27.350.0_x64', size: MB(34) },
    ], c: [] },
    { name: 'scoop', v: [
      { v: '0.5.3', def: true, path: `${ME}\\scoop\\apps`, size: 1.1 },
    ], c: [
      { name: 'scoop\\cache', path: `${ME}\\scoop\\cache`, size: 0.4 },
    ] },
  ] },
  { id: 'build', label: 'BUILD', tools: [
    { name: 'Visual Studio', note: '装了两套', v: [
      { v: 'Community 2026', def: true, path: 'C:\\Program Files\\Microsoft Visual Studio\\18\\Community', size: 10.6 },
      { v: 'Build Tools 2022', path: 'C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools', size: at('Program Files', 'Microsoft Visual Studio') - 10.6 },
      { v: 'SDK 10.0.26100', path: 'C:\\Program Files (x86)\\Windows Kits\\10', size: at('Program Files (x86)', 'Windows Kits') },
    ], c: [
      { name: 'Package Cache', path: 'C:\\ProgramData\\Package Cache', size: at('ProgramData', 'Package Cache') },
    ] },
    { name: 'Android SDK', v: [
      { v: 'platforms 36', def: true, path: `${ME}\\AppData\\Local\\Android\\Sdk\\platforms`, size: 1.2 },
      { v: 'system-images', path: `${ME}\\AppData\\Local\\Android\\Sdk\\system-images`, size: 3.0 },
    ], c: [
      { name: '.android\\avd', path: `${ME}\\.android\\avd`, size: 2.6 },
    ] },
    { name: 'JetBrains', v: [
      { v: 'IDEA 2026.3', def: true, path: 'C:\\Program Files\\JetBrains\\IntelliJ IDEA 2026.3', size: 4.1 },
      { v: 'PyCharm 2025.2', old: true, path: 'C:\\Program Files\\JetBrains\\PyCharm 2025.2', size: at('Program Files', 'JetBrains') - 4.1 },
    ], c: [
      { name: 'Local\\JetBrains', path: `${ME}\\AppData\\Local\\JetBrains`, size: L('JetBrains') },
    ] },
    { name: 'VS Code', v: [
      { v: '1.107.1', def: true, path: `${ME}\\AppData\\Local\\Programs\\Microsoft VS Code`, size: MB(412) },
    ], c: [
      { name: 'Roaming\\Code', path: `${ME}\\AppData\\Roaming\\Code`, size: U('AppData', 'Roaming', 'Code') },
      { name: '.vscode', path: `${ME}\\.vscode`, size: U('.vscode') },
    ] },
  ] },
  { id: 'vm', label: 'VM', tools: [
    { name: 'Docker Desktop', note: 'vhdx 只增不减', v: [
      { v: '4.53.0', def: true, path: 'C:\\Program Files\\Docker', size: at('Program Files', 'Docker') },
    ], c: [
      { name: 'ext4.vhdx', path: `${ME}\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx`, size: L('Docker', 'wsl', 'data', 'ext4.vhdx') },
      { name: 'ProgramData\\Docker', path: 'C:\\ProgramData\\Docker', size: at('ProgramData', 'Docker') },
    ] },
    { name: 'WSL', v: [
      { v: '2.6.1', def: true, path: 'C:\\Program Files\\WSL', size: MB(236) },
    ], c: [
      { name: 'Ubuntu-24.04', path: `${ME}\\AppData\\Local\\Packages\\Ubuntu\\ext4.vhdx`, size: L('Packages', 'Ubuntu', 'ext4.vhdx') },
    ] },
  ] },
];

// the folder nobody recognised (handed to the Agent)
export const UNKNOWN = { name: '.wdm', path: `${ME}\\.wdm`, size: MB(712), modified: '2026-03-11' };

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

const bar = (b, c) => `<span class="r1v-bar" aria-hidden="true"><i class="r1v-b" style="width:${px(b)}px"></i>${c > 0 ? `<i class="r1v-k" style="width:${px(c)}px"></i>` : ''}</span>`;

function tool(t, sel) {
  const b = bodyOf(t), c = cacheOf(t);
  return `<div class="r1v-tool">
<p class="r1v-head"><span class="r1v-name">${esc(t.name)}</span>${t.note ? `<span class="r1v-note"><i class="pk-i pk-i--bang pk-i--12"></i>${esc(t.note)}</span>` : '<span></span>'}${bar(b, c)}<span class="r1v-tot dj-code">${size(b + c)}</span></p>
<div class="pk-tree">${t.v.map((x) => `<button type="button" class="pk-row r1v-v${x.def ? ' is-def' : ''}${x.path === sel ? ' is-on' : ''}" title="${esc(x.path)}"><i class="r1v-sw r1v-sw--b" aria-hidden="true"></i><span class="pk-row-name">${esc(x.v)}</span>${x.def && t.v.length > 1 ? '<em class="pk-tag r1v-def">DEFAULT</em>' : x.old ? '<em class="pk-tag r1v-old">OLD</em>' : '<span></span>'}<span class="dj-code r1v-path">${esc(short(x.path))}</span><span class="dj-code r1v-sz">${size(x.size)}</span></button>`).join('')}</div>
${t.c.length ? `<p class="r1v-cs">${t.c.map((x) => `<button type="button" class="r1v-c${x.path === sel ? ' is-on' : ''}" title="${esc(x.path)}"><i class="r1v-sw r1v-sw--k" aria-hidden="true"></i><span>${esc(x.name)}</span><b>${size(x.size)}</b></button>`).join('')}</p>` : ''}
</div>`;
}

const mod = (g, sel, extra = '') => `<section class="pk-mod r1v-mod r1v-mod--${g.id}" aria-label="${g.label}">
<p class="pk-mod-head"><span class="pk-mod-label">${g.label}</span><span class="pk-mod-note"></span><span class="dj-code r1v-mtot">${size(g.tools.reduce((s, t) => s + bodyOf(t) + cacheOf(t), 0))}</span></p>
${g.split ? `<div class="r1v-split"><div>${g.tools.slice(0, g.split).map((t) => tool(t, sel)).join('')}</div><div>${g.tools.slice(g.split).map((t) => tool(t, sel)).join('')}</div></div>` : g.tools.map((t) => tool(t, sel)).join('')}
${extra}</section>`;

/** The ENV stage. `sel` = path of the selected row. */
export function envStage(sel) {
  const [lang, pkg, build, vm] = GROUPS;
  const u = UNKNOWN;
  const unknown = `<section class="pk-mod r1v-mod r1v-mod--unk" aria-label="UNKNOWN">
<p class="pk-mod-head"><span class="pk-mod-label">UNKNOWN</span><span class="pk-mod-note"></span><span class="dj-code r1v-mtot">${size(u.size)}</span></p>
<div class="pk-tree"><div class="pk-row r1v-u${u.path === sel ? ' is-on' : ''}" title="${esc(u.path)}"><i class="pk-i pk-i--folder pk-i--12"></i><span class="pk-row-name">${esc(short(u.path))}</span><span class="dj-code r1v-date">${u.modified}</span><span class="r1v-bar" aria-hidden="true"><i class="r1v-q" style="width:${px(u.size)}px"></i></span><span class="dj-code r1v-sz">${size(u.size)}</span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--ask"></i>ASK</button></div></div>
</section>`;
  return `<div class="dj-stage r1v-stage">
<div class="r1v-top">
<span class="dj-size">${size(BODY + CACHE + u.size)}</span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--b"></i><span class="dj-name">本体</span><span class="dj-code">${size(BODY)}</span></span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--k"></i><span class="dj-name">缓存和数据</span><span class="dj-code">${size(CACHE)}</span></span>
<span class="r1v-leg"><i class="r1v-sw r1v-sw--q"></i><span class="dj-name">认不出</span><span class="dj-code">${size(u.size)}</span></span>
</div>
<div class="r1v-grid">
${mod(lang, sel)}
${mod(pkg, sel)}
${unknown}
<div class="r1v-col3">${mod(build, sel)}${mod(vm, sel)}</div>
</div>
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
.r1v-grid{flex:1;min-height:0;display:grid;align-items:start;grid-template-columns:1fr 1fr 1fr;grid-template-rows:auto 1fr;gap:12px}
.r1v-mod--lang{grid-column:1 / 3;grid-row:1}
.r1v-mod--pkg{grid-column:1;grid-row:2}
.r1v-mod--unk{grid-column:2;grid-row:2}
.r1v-col3{grid-column:3;grid-row:1 / 3;display:flex;flex-direction:column;gap:12px;min-width:0}
.r1v-col3 .r1v-mod--build{flex:none}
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
${strip({ left: envSel(SEL, MB(81), { tag: '<em class="pk-tag r1v-old">OLD</em>' }), ask: { ctx: 'NODE 18', focus: false } })}`;

export default { file: 'R1-Env.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: ENV_CSS, body, rootClass: 'r1v' }) };
