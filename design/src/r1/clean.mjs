// R1 · 清理 · 一键清理：四大类，默认勾上下载缓存和 30 天没动的项目；weather-cli 在跑，不能勾。
// Also exports the parts the other two CLEAN boards share (rail, rows, the one-click groups, the three lists).
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { size, find, sum } from '../lib/data.mjs';

// ---------- data: the one-click groups (every node from data.mjs; they add up to sum(clean === 'auto')) ----------
const me = (...s) => find('Users', 'me', ...s);
export const tilde = (p) => p.replace('C:\\Users\\me', '~');
const P = (proj, item, o) => { const n = me('Projects', proj, item); return { name: proj, item, where: tilde(n.path), size: n.size, ...o }; };
const C = (name, n, o = {}) => ({ name, where: tilde(n.path), size: n.size, ...o });

export const GROUPS = [
  { id: 'proj', label: 'PROJECTS', name: '项目依赖和构建产物', idle: true, items: [
    P('notes-sync', 'target', { idle: 74, on: true }),
    P('ml-playground', '.venv', { idle: 41, on: true }),
    P('weather-cli', 'node_modules', { idle: 0, use: 'node.exe' }),
    P('weather-cli', 'dist', { idle: 0 }),
    P('pomelo-site', 'node_modules', { idle: 3 }),
    P('pomelo-site', '.next', { idle: 3 }),
  ] },
  { id: 'dl', label: 'DOWNLOADS', name: '下载缓存', items: [
    C('pnpm', me('AppData', 'Local', 'pnpm', 'store'), { on: true }),
    C('npm', me('AppData', 'Local', 'npm-cache'), { on: true }),
    C('Gradle', me('.gradle', 'caches'), { on: true }),
    C('cargo', me('.cargo', 'registry'), { on: true }),
    C('NuGet', me('.nuget'), { on: true }),
    C('pip', me('AppData', 'Local', 'pip', 'cache'), { on: true }),
    C('Go', me('go', 'pkg', 'mod'), { on: true }),
    C('Bun', me('.bun', 'install', 'cache'), { on: true }),
  ] },
  { id: 'app', label: 'APP CACHE', name: 'App 缓存', items: [
    C('Chrome', me('AppData', 'Local', 'Google', 'Chrome', 'User Data'), { use: 'chrome.exe' }),
    C('JetBrains', me('AppData', 'Local', 'JetBrains')),
    C('Edge', me('AppData', 'Local', 'Microsoft', 'Edge')),
  ] },
  { id: 'sys', label: 'SYSTEM', name: '系统', items: [
    C('用户 Temp', me('AppData', 'Local', 'Temp')),
    C('回收站', find('$Recycle.Bin')),
    C('Windows 更新缓存', find('Windows', 'SoftwareDistribution', 'Download'), { admin: true }),
    C('系统 Temp', find('Windows', 'Temp'), { admin: true }),
  ] },
];
export const AUTO = sum((n) => n.clean === 'auto');
export const gsum = (g, f = () => true) => g.items.filter(f).reduce((a, i) => a + i.size, 0);

// ---------- data: the three "you pick, to the recycle bin" lists + the size-only system items ----------
const iso = me('Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const GB = (mb) => mb / 1024;
export const DUPES = [
  { name: 'ml-dataset-v3.zip', size: 2.4, copies: [
    { dir: '~\\Projects\\ml-playground\\data', t: '2026-03-02', keep: true },
    { dir: '~\\Downloads\\压缩包', t: '2026-03-02', on: true },
    { dir: '~\\Documents\\备份', t: '2026-04-19', on: true },
  ] },
  { name: 'GX010231.MP4', size: 3.6, copies: [
    { dir: '~\\Videos\\2026-08 海边', t: '2026-08-14', keep: true },
    { dir: '~\\Downloads\\视频', t: '2026-08-14', on: true },
  ] },
  { name: '2026 相册导出.zip', size: 1.2, copies: [
    { dir: '~\\Pictures', t: '2026-10-03' },
    { dir: '~\\Downloads\\压缩包', t: '2026-10-03' },
  ] },
  { name: '论文终稿.pdf', size: GB(48), copies: [
    { dir: '~\\Documents\\论文', t: '2026-05-21' },
    { dir: '~\\Desktop', t: '2026-05-21' },
    { dir: '~\\Downloads', t: '2026-05-22' },
  ] },
  { name: 'node-v24.11.0-x64.msi', size: GB(31), copies: [
    { dir: '~\\Downloads', t: '2026-11-02' },
    { dir: '~\\Downloads\\安装包', t: '2026-11-02' },
    { dir: '~\\Documents\\装机', t: '2026-11-03' },
    { dir: '~\\Desktop', t: '2026-11-03' },
  ] },
];
export const dupWaste = DUPES.reduce((a, g) => a + g.size * (g.copies.length - 1), 0);

export const BIG = { count: 31, total: 64.7, rows: [
  { name: iso.name, dir: '~\\Downloads', size: iso.size, age: '7 个月' },
  { name: '2025-12 年会.mp4', dir: '~\\Videos', size: 4.2, age: '12 个月', old: true },
  { name: 'GX010231.MP4', dir: '~\\Videos\\2026-08 海边', size: 3.6, age: '4 个月' },
  { name: 'ml-dataset-v3.zip', dir: '~\\Downloads\\压缩包', size: 2.4, age: '9 个月' },
  { name: '2025-03 组会录屏.mp4', dir: '~\\Documents\\Zoom', size: 1.9, age: '21 个月', old: true },
] };
const dl = me('Downloads');
export const PACKS = { count: 24, total: dl.children.filter((c) => c.cat === 'pack').reduce((a, c) => a + c.size, 0), rows: [
  { name: iso.name, size: iso.size },
  { name: 'ml-dataset-v3.zip', dir: '压缩包', size: 2.4 },
  { name: '2026 相册导出.zip', dir: '压缩包', size: 1.2 },
  { name: 'DockerDesktopInstaller.exe', dir: '安装包', size: GB(594) },
] };
export const SYSTEM = [
  { name: 'Docker 虚拟磁盘', where: tilde(me('AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx').path), size: me('AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx').size },
  { name: 'pagefile.sys', where: 'C:\\pagefile.sys', size: find('pagefile.sys').size, code: true },
  { name: 'hiberfil.sys', where: 'C:\\hiberfil.sys', size: find('hiberfil.sys').size, code: true },
  { name: 'WinSxS', where: 'C:\\Windows\\WinSxS', size: find('Windows', 'WinSxS').size, code: true },
  { name: '还原点', where: 'C:\\System Volume Information', size: find('System Volume Information').size },
  { name: 'WSL 虚拟磁盘', where: tilde(me('AppData', 'Local', 'Packages', 'Ubuntu', 'ext4.vhdx').path), size: me('AppData', 'Local', 'Packages', 'Ubuntu', 'ext4.vhdx').size },
  { name: 'Windows.old', where: 'C:\\Windows.old', size: 0, code: true },
];
export const SYS_TOTAL = SYSTEM.reduce((a, s) => a + s.size, 0);

// ---------- shared markup ----------
export const STAGE_PAD = 16, RAIL_W = 208;
const CHECK = '<span class="pk-check"><i class="pk-i pk-i--check pk-i--12"></i></span>';
export const check = (state) => state === 'part' ? '<span class="pk-check r1c-part"><i></i></span>' : CHECK;

/** Page-level navigation of CLEAN (Peck K8: one English word, a line of Chinese under it). */
export function rail(active, o = {}) {
  const auto = o.auto ?? AUTO;
  const item = (id, label, zh, v) => `<button type="button" class="r1c-nav${id === active ? ' is-on' : ''}"${id === active ? ' aria-current="page"' : ''}><b>${label}</b><span class="dj-code">${v}</span><em>${zh}</em></button>`;
  return `<nav class="r1c-rail" aria-label="清理">
${item('one', 'ONE-CLICK', '一键清理', size(auto))}
<i class="r1c-sep" aria-hidden="true"></i>
${item('big', 'BIG', '大文件', size(BIG.total))}
${item('dupes', 'DUPES', '重复文件', size(dupWaste))}
${item('packs', 'INSTALLERS', '安装包和压缩包', size(PACKS.total))}
<i class="r1c-sep" aria-hidden="true"></i>
${item('sys', 'SYSTEM', '系统占用', size(SYS_TOTAL))}
</nav>`;
}

const idleCell = (i) => {
  if (i.use) return `<span class="r1c-idle"><em class="pk-tag">IN USE</em><span class="dj-code">${esc(i.use)}</span></span>`;
  if (i.admin) return '<span class="r1c-idle"><em class="pk-tag"><i class="pk-i pk-i--shield pk-i--12"></i>ADMIN</em></span>';
  if (i.idle == null) return '<span class="r1c-idle"></span>';
  const old = i.idle >= 30;
  return `<span class="r1c-idle${old ? ' is-old' : ''}">${old ? '<i class="pk-i pk-i--clock pk-i--12"></i>' : ''}<span class="dj-code">${i.idle === 0 ? '今天' : `${i.idle} 天`}</span></span>`;
};

/** One cleanable item: check · name / where · idle or in-use · size. */
export function itemRow(i) {
  const name = i.item ? `<b class="dj-name">${esc(i.name)}</b><span class="dj-code r1c-item">${esc(i.item)}</span>` : `<b class="dj-name">${esc(i.name)}</b>`;
  return `<button type="button" class="r1c-row${i.use || i.admin ? ' is-use' : ''}" role="checkbox" aria-checked="${!!i.on}"${i.use || i.admin ? ' aria-disabled="true"' : ''}>${CHECK}<span class="r1c-what"><span class="r1c-l1">${name}</span><span class="dj-code r1c-where">${esc(i.where)}</span></span>${idleCell(i)}<span class="dj-code r1c-sz">${size(i.size)}</span></button>`;
}

export function groupHead(g, on, total, { note = '', open = true } = {}) {
  const state = on <= 0 ? 'off' : on >= total - 1e-9 ? 'on' : 'part';
  return `<p class="pk-mod-head r1c-ghead"><button type="button" class="r1c-gcheck" role="checkbox" aria-checked="${state === 'on' ? 'true' : state === 'part' ? 'mixed' : 'false'}" aria-label="整类勾选 ${esc(g.name)}">${check(state)}</button><span class="pk-mod-label">${g.label}</span><span class="dj-name r1c-gname">${esc(g.name)}</span>${note}<span class="pk-mod-note">${on > 0 ? `<b class="r1c-gon">${size(on)}</b><span class="dj-code"> / ${size(total)}</span>` : `<span class="dj-code r1c-gtot">${size(total)}</span>`}</span>${open ? '' : '<i class="pk-i pk-i--triR pk-i--12 r1c-tri"></i>'}</p>`;
}

export const cleanCss = (R) => `
.${R} .dj-stage{padding:${STAGE_PAD}px}
.${R} .r1c-main{position:absolute;left:${STAGE_PAD + RAIL_W + STAGE_PAD}px;top:${STAGE_PAD}px;right:${STAGE_PAD}px;bottom:${STAGE_PAD}px}
/* rail */
.${R} .r1c-rail{position:absolute;left:${STAGE_PAD}px;top:${STAGE_PAD}px;width:${RAIL_W}px;display:flex;flex-direction:column;gap:var(--space-1)}
.${R} .r1c-nav{display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:baseline;column-gap:var(--space-4);width:100%;padding:var(--space-4) var(--space-6) var(--space-4) var(--space-7);margin:0;border:0;background:none;clip-path:var(--pk-clip2);text-align:left;cursor:pointer;color:var(--color-text-2)}
.${R} .r1c-nav b{font:900 13px/16px var(--font-dots);letter-spacing:.06em}
.${R} .r1c-nav em{grid-column:1 / -1;font:400 12px/18px var(--font-body);font-style:normal;color:var(--color-text-3)}
.${R} .r1c-nav .dj-code{color:var(--color-text-3)}
.${R} .r1c-nav.is-on{background:var(--color-cyan-soft);color:var(--color-cyan-text);box-shadow:inset 2px 0 0 var(--color-cyan-block)}
.${R} .r1c-nav.is-on .dj-code{color:var(--color-text)}
.${R} .r1c-nav.is-on em{color:var(--color-text-2)}
.${R} .r1c-sep{display:block;height:0;margin:var(--space-4) var(--space-6);border-top:1px dotted var(--color-line-strong)}
/* group module */
.${R} .r1c-ghead{gap:var(--space-4);margin-bottom:var(--space-4)}
.${R} .r1c-gcheck{display:flex;margin:0 var(--space-2) 0 0;padding:0;border:0;background:none;cursor:pointer}
.${R} .r1c-gcheck .pk-check{margin-top:0}
.${R} .r1c-gname{color:var(--color-text-3)}
.${R} .r1c-gon{font:900 17px/17px var(--font-dots);color:var(--color-text)}
.${R} .r1c-ghead .pk-mod-note .r1c-gtot{color:var(--color-text-2)}
.${R} .r1c-ghead .pk-mod-note .dj-code{color:var(--color-text-3)}
.${R} .r1c-part{background:var(--color-cyan)}
.${R} .r1c-part i{position:relative;display:block;width:8px;height:2px;background:var(--color-cyan-text)}
.${R} .r1c-part:before{inset:1px}
.${R} .r1c-tri{color:var(--color-text-3)}
/* item row */
.${R} .r1c-rows{display:flex;flex-direction:column}
.${R} .r1c-row{display:grid;grid-template-columns:16px minmax(0,1fr) 104px 64px;column-gap:var(--space-6);align-items:center;width:100%;height:46px;padding:0 var(--space-4);margin:0;border:0;border-top:1px dotted var(--color-line);background:none;text-align:left;font:inherit;color:inherit;cursor:pointer}
.${R} .r1c-row:first-child{border-top-color:transparent}
.${R} .r1c-row .pk-check{margin-top:0}
.${R} .r1c-what{display:flex;flex-direction:column;min-width:0}
.${R} .r1c-l1{display:flex;align-items:baseline;gap:var(--space-4);min-width:0;white-space:nowrap}
.${R} .r1c-l1 .dj-name{color:var(--color-text);font-weight:400}
.${R} .r1c-item{color:var(--color-text-2)}
.${R} .r1c-where{color:var(--color-text-3);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.${R} .r1c-idle{display:flex;align-items:center;gap:var(--space-3);justify-content:flex-end;color:var(--color-text-3);white-space:nowrap}
.${R} .r1c-idle.is-old{color:var(--color-text)}
.${R} .r1c-idle .pk-tag{height:17px;padding:0 5px;font-size:12px}
.${R} .r1c-sz{text-align:right;color:var(--color-text);white-space:nowrap}
.${R} .r1c-row[aria-checked="false"] .r1c-sz{color:var(--color-text-2)}
.${R} .r1c-admin{display:flex;align-items:center;gap:var(--space-4);margin:var(--space-4) 0 0;padding:var(--space-5) var(--space-4) 0;border-top:1px dotted var(--color-line-strong);color:var(--color-text-3)}
.${R} .r1c-admin .pk-i{flex:none}
.${R} .r1c-row.is-use{cursor:not-allowed}
.${R} .r1c-row.is-use .pk-check{background:var(--color-line)}
.${R} .r1c-row.is-use .pk-check:before{background:var(--color-panel-2)}
.${R} .r1c-row.is-use .r1c-l1 .dj-name,.${R} .r1c-row.is-use .r1c-item,.${R} .r1c-row.is-use .r1c-sz{color:var(--color-text-3)}
/* strip */
.${R} .r1c-sum{display:flex;align-items:center;gap:var(--space-6);white-space:nowrap}
.${R} .r1c-sum .dj-code{color:var(--color-text-2)}
.${R} .r1c-hard{display:inline-flex;align-items:center;gap:var(--space-2);color:var(--color-bad);font:400 12px/18px var(--font-name);white-space:nowrap}
`;

// ---------- this board ----------
const R = 'r1k';
const checked = GROUPS.flatMap((g) => g.items.filter((i) => i.on));
const onSize = checked.reduce((a, i) => a + i.size, 0);

// the strip of blocks: every item at its share of 88.3 GB; green = checked, hatched = in use
function band() {
  const parts = GROUPS.map((g) => `<span class="r1k-bg" style="flex:${gsum(g).toFixed(2)} 1 0">${g.items.map((i) => {
    const w = (i.size / AUTO) * 1150;
    const lab = w >= 70 ? `<span class="dj-code">${esc(i.item ? `${i.name}\\${i.item}` : i.name)}</span><span class="dj-code r1k-bs">${size(i.size)}</span>` : '';
    return `<span class="r1k-b${i.on ? ' is-on' : ''}${i.use || i.admin ? ' is-use' : ''}" style="flex:${i.size.toFixed(2)} 1 0" title="${esc(i.name)} ${size(i.size)}">${lab}</span>`;
  }).join('')}</span>`).join('');
  return `<div class="r1k-band" aria-label="能清的 ${size(AUTO)}，勾上 ${size(onSize)}">${parts}</div>`;
}

const mod = (g) => {
  const note = g.idle ? '<span class="r1k-thr"><i class="pk-i pk-i--clock pk-i--12"></i>30 天</span>' : '';
  const admin = g.items.some((i) => i.admin) ? '<p class="r1c-admin t-small"><i class="pk-i pk-i--shield pk-i--12"></i>要管理员权限，交给 Windows<span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--out pk-i--12"></i>OPEN WINDOWS</button></p>' : '';
  return `<section class="pk-mod r1k-g" aria-label="${esc(g.name)}">${groupHead(g, gsum(g, (i) => i.on), gsum(g), { note })}<div class="r1c-rows">${g.items.map(itemRow).join('')}</div>${admin}</section>`;
};

const css = SHELL_CSS + cleanCss(R) + `
.r1k .r1k-band{display:flex;gap:4px;height:52px;margin-bottom:var(--space-8)}
.r1k .r1k-bg{display:flex;gap:1px;min-width:0}
.r1k .r1k-b{display:flex;flex-direction:column;justify-content:flex-end;min-width:0;padding:0 var(--space-3) var(--space-1);overflow:hidden;background:var(--dj-clean-none)}
.r1k .r1k-b .dj-code{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--color-text-2)}
.r1k .r1k-b.is-on{background:var(--dj-clean-auto)}
.r1k .r1k-b.is-on .dj-code{color:var(--color-text)}
.r1k .r1k-b .r1k-bs{opacity:.78}
.r1k .r1k-b.is-use{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock)}
.r1k .r1k-cols{display:grid;grid-template-columns:1fr 1fr;gap:var(--space-8);align-items:start}
.r1k .r1k-col{display:flex;flex-direction:column;gap:var(--space-8)}
.r1k .r1k-thr{display:inline-flex;align-items:center;gap:var(--space-2);margin-left:var(--space-4);color:var(--color-text-3);font:400 12px/18px var(--font-body)}
`;

const [proj, dlg, app, sys] = GROUPS;
const body = `${topBar({ tab: 'CLEAN', pending: 1 })}
<div class="dj-stage">
${rail('one')}
<div class="r1c-main">
${band()}
<div class="r1k-cols">
<div class="r1k-col">${mod(proj)}${mod(sys)}</div>
<div class="r1k-col">${mod(dlg)}${mod(app)}</div>
</div>
</div>
</div>
${strip({ left: `<span class="r1c-sum"><span class="dj-size">${size(onSize)}</span><span class="dj-code">${checked.length} 项 / ${size(AUTO)}</span></span>
<span class="r1c-hard"><i class="pk-i pk-i--bang pk-i--12"></i>直接删</span>
<button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--trash"></i>CLEAN</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm" title="在用的关掉以后，再查一次"><i class="pk-i pk-i--undo pk-i--12"></i>RECHECK</button>`, ask: { focus: false } })}`;

const title = '清理 · 一键清理';
export default { file: 'R1-Clean.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: R }) };
