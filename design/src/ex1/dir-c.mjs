// EX1 · 方向 C「问出来的盘」：从一句话开始。左边一条流（程序贴的扫描结果、你问的话、Agent 的回答、等你的卡片、底下的输入行），
// 右边是「仪器」：树图 + 跟着选中的那一块走的文件树。流里提到什么，仪器就指着什么（选中的青框，卡片里的两样琥珀框）。
import { board, esc } from '../lib/board.mjs';
import { DJ_CSS, tm, treeRows } from '../lib/dj.mjs';
import { ROOT, USED, FREE, DISK, CATS, find, size, pct, sum, top, count } from '../lib/data.mjs';

const W = 1440, H = 900;
const RW = 520;                 // the instrument column
const MAP_W = RW - 36, MAP_H = 428;

const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';
const ISO = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const OLD = find('Users', 'me', 'Projects', 'old-experiments');
const PEND = [ISO.path, OLD.path];
const sel = find('Users', 'me', 'Projects', 'notes-sync', 'target');
const pendSize = ISO.size + OLD.size;
const auto = sum((n) => n.clean === 'auto');
const builds = ['notes-sync', 'ml-playground', 'weather-cli', 'pomelo-site']
  .reduce((s, p) => s + sum((n) => n.clean === 'auto', find('Users', 'me', 'Projects', p)), 0);

// ---------- LED usage strip: 60 cells of the whole drive, used cells split by category (largest remainder) ----------
const CELLS = 60;
const usedCells = Math.round((USED / DISK.total) * CELLS);
const catSizes = CATS.map((c) => ({ id: c.id, v: sum((n) => n.cat === c.id) }));
const exact = catSizes.map((c) => (c.v / USED) * usedCells);
const cells = exact.map(Math.floor);
exact.map((e, i) => [e - Math.floor(e), i]).sort((a, b) => b[0] - a[0]).slice(0, usedCells - cells.reduce((a, b) => a + b, 0)).forEach(([, i]) => cells[i]++);
const led = catSizes.flatMap((c, i) => Array.from({ length: cells[i] }, () => `<i style="background:var(--dj-cat-${c.id})"></i>`)).join('')
  + Array.from({ length: CELLS - usedCells }, () => '<i></i>').join('');

// ---------- the treemap: one tm() call; the two pending items get data-pend through tm's pass-through attrs ----------
const map = tm(ROOT, MAP_W, MAP_H, { look: 'cat', selected: [SEL], attrs: (n) => (PEND.includes(n.path) ? ' data-pend=""' : '') })
  .replace(/^(<div[^>]*>)/, `$1<div class="dj-tm-h"><b>${DISK.letter}\\</b><i>${size(USED)}</i></div>`); // the root's empty head strip gets the drive's name

// ---------- file tree focused on the selection (C:\Users\me\Projects, notes-sync open) ----------
const PROJ = 'C:\\Users\\me\\Projects';
const tree = treeRows(['C:\\Users', 'C:\\Users\\me', PROJ, 'C:\\Users\\me\\Projects\\notes-sync'])
  .filter((r) => r.path.startsWith(PROJ + '\\'))
  .map((r) => {
    const d = r.depth - 3;
    const on = r.path === SEL, pend = PEND.includes(r.path);
    const tw = r.hasKids ? `<i class="pk-i pk-i--${r.open ? 'triD' : 'triR'} pk-i--12"></i>` : '<i class="pk-i pk-i--file pk-i--12"></i>';
    const bar = Math.max(1, Math.round(r.share * 400));
    return `<button type="button" class="pk-row xc-tr${on ? ' is-on' : ''}${r.hasKids ? ' pk-row--dir' : ''}" style="--d:${d}">
<span class="xc-tr-n">${tw}<span class="pk-row-name">${esc(r.name)}</span>${pend ? '<i class="xc-pm" aria-hidden="true"></i>' : ''}${r.clean === 'auto' && on ? '<em class="pk-tag pk-tag--ok">CLEAN</em>' : ''}</span>
<span class="xc-tr-s">${r.size}</span><span class="xc-tr-p"><i style="width:${bar}%"></i></span><span class="xc-tr-f">${r.files}</span><span class="xc-tr-d">${r.modified.slice(2)}</span></button>`;
  }).join('');

// ---------- biggest three, as the program posted them ----------
const big = top(3).map((n) => {
  const i = n.path.lastIndexOf('\\');
  const on = n.path === SEL;
  return `<button type="button" class="pk-row xc-br${on ? ' is-on' : ''}"><i class="pk-i pk-i--${n.kind === 'file' ? 'file' : 'folder'} pk-i--12"></i>
<span class="pk-row-name"><span class="xc-dim">${esc(n.path.slice(0, i + 1))}</span>${esc(n.name)}</span>
${n.clean === 'auto' ? '<em class="pk-tag pk-tag--ok">CLEAN</em>' : '<span></span>'}<span class="xc-br-s">${size(n.size)}</span><span class="xc-br-p">${pct(n.size)}</span></button>`;
}).join('');

const step = (name, time, desc) => `<li class="pk-step pk-step--ok"><span class="pk-step-node"><i class="pk-i pk-i--check pk-i--12"></i></span><div><p class="pk-step-head"><b class="pk-step-name">${name}</b><span class="pk-step-time">${time}</span></p><p class="pk-step-desc">${desc}</p></div></li>`;

const opt = (n) => {
  const i = n.path.lastIndexOf('\\');
  return `<button type="button" class="pk-opt" role="checkbox" aria-checked="true"><span class="pk-check"><i class="pk-i pk-i--check pk-i--12"></i></span><span><b class="pk-opt-name"><i class="xc-pm" aria-hidden="true"></i><span class="xc-code">${esc(n.name)}</span></b><span class="pk-opt-desc xc-code xc-dim">${esc(n.path.slice(0, i))}</span></span><span class="pk-opt-key">${size(n.size)}</span></button>`;
};

const css = DJ_CSS + `
.xc{padding:22px 30px 28px;display:grid;grid-template-rows:44px minmax(0,1fr);gap:16px;color:var(--color-text)}
.xc-code{font-family:var(--font-code);font-size:11px;line-height:18px;font-weight:400}
.xc-dim{color:var(--color-text-3)}
.xc-top{display:flex;align-items:center;gap:14px}
.xc-brand{font:900 14px/16px var(--font-dots);letter-spacing:.12em;color:var(--color-text)}
.xc-top .pk-seg{margin-left:auto}
.xc-top .pk-tabs>button{flex:none;padding:0 10px}
.xc-api{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.xc-main{display:grid;grid-template-columns:minmax(0,1fr) ${RW}px;gap:16px;min-height:0}
/* the stream */
.xc-stream{display:flex;flex-direction:column;gap:14px;min-height:0}
.xc-log{position:relative;flex:1;min-height:0;display:flex;flex-direction:column;justify-content:flex-end;gap:14px;overflow:hidden}
.xc-log:before{content:"";position:absolute;left:7px;top:0;bottom:0;border-left:1px dotted var(--color-line-strong)}
.xc-e{position:relative;display:grid;grid-template-columns:16px minmax(0,1fr);gap:12px;align-items:start}
.xc-g{position:relative;display:flex;align-items:center;justify-content:center;width:16px;height:16px;margin-top:14px;background:var(--color-page);color:var(--color-text-3)}
.xc-e--q .xc-g{margin-top:7px;color:var(--color-cyan-text)}
.xc-e--ask .xc-g{color:var(--color-warn)}
.xc-sum{display:flex;align-items:flex-end;gap:12px;margin-bottom:10px}
.xc-sum .t-num{color:var(--color-text)}
.xc-sum small{font-size:12px;line-height:18px;color:var(--color-text-3)}
.xc-sum .xc-free{margin-left:auto;font-size:12px;line-height:18px;color:var(--color-text-2)}
.xc-sum .xc-free b{font:900 17px/17px var(--font-dots);color:var(--color-text);margin-right:4px}
.xc-led{display:grid;grid-template-columns:repeat(${CELLS},minmax(0,1fr));gap:3px}
.xc-led i{display:block;height:14px;background:var(--color-block-off)}
.xc-hr{border-top:1px dotted var(--color-line-strong);margin:12px 0 8px}
.xc-br{grid-template-columns:12px minmax(0,1fr) auto 64px 48px}
.xc-br-s,.xc-br-p,.xc-tr-s,.xc-tr-f,.xc-tr-d{font-family:var(--font-code);font-size:11px;text-align:right;white-space:nowrap}
.xc-br-p,.xc-tr-f,.xc-tr-d{color:var(--color-text-3)}
.xc-q{display:flex;align-items:center;gap:10px;height:30px}
.xc-q .pk-input{width:auto;flex:none;font-family:var(--font-name);font-size:18px;line-height:24px}
.xc-q .pk-input .pk-prompt{font-size:18px}
.xc-ctx{display:inline-flex;align-items:center;gap:6px;height:19px;padding:0 6px;clip-path:var(--pk-notch);background:var(--color-raised);color:var(--color-text-2)}
.xc-ctx .pk-i{color:var(--color-cyan-text)}
.xc-t{margin-left:auto;font-size:12px;color:var(--color-text-3)}
.xc-ans{font-size:12.5px;line-height:19px;color:var(--color-text);max-width:640px}
.xc-ans b{font-weight:600}
.xc-steps{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:2px 28px}
.xc-steps .pk-step-name code{font-family:var(--font-code);font-size:11px}
.xc .pk-ask-q{margin-bottom:8px}
.xc .pk-opt-name .xc-code{font-size:11px}
.xc .pk-opt-key{font-size:14px;color:var(--color-text-2)}
.xc-node{display:block;width:6px;height:6px;background:var(--color-text-3)}
.xc-sel{color:var(--color-cyan-text)}
.xc-pm{display:inline-block;width:8px;height:8px;flex:none;box-shadow:inset 0 0 0 2px var(--color-warn)}
.xc-foot-n{font-size:12px;color:var(--color-text-3)}
.xc-in{display:flex;align-items:center;gap:10px}
.xc-in .pk-field{flex:1}
.xc-in .pk-field .xc-ctx{margin-right:10px}
/* the instrument */
.xc-ins{display:flex;flex-direction:column;gap:14px;min-height:0}
.xc-ins .pk-mod{padding:14px 18px 16px}
.xc-ins .pk-mod-head .pk-btn{margin:-6px -8px -6px 0}
.xc-crumb{display:flex;align-items:center;gap:6px;margin:-4px 0 6px;color:var(--color-text-2)}
.xc-crumb .pk-i{color:var(--color-text-3)}
.xc-th,.xc-tr{display:grid;grid-template-columns:minmax(0,1fr) 58px 44px 60px 62px;gap:8px;align-items:center}
.xc-th{height:20px;padding:0 6px;font:900 12px/16px var(--font-dots);letter-spacing:.08em;color:var(--color-text-3)}
.xc-th span{text-align:right}
.xc-th span:first-child{text-align:left}
.xc-tr-n{display:flex;align-items:center;gap:6px;min-width:0;padding-left:calc(var(--d) * 14px)}
.xc-tr-p{display:block;height:6px;background:var(--color-block-off)}
.xc-tr-p i{display:block;height:6px;background:var(--color-text-3)}
.xc-tr.is-on .xc-tr-p i{background:var(--color-cyan-block)}
.xc .dj-tm [data-pend]{outline:2px solid var(--color-warn);outline-offset:-2px;z-index:2}
`;

const body = `<header class="xc-top">
<span class="xc-brand">DEVJANITOR</span>
<button type="button" class="pk-chip pk-chip--sm" aria-label="换盘">${DISK.letter}<i class="pk-i pk-i--triD pk-i--12"></i></button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--undo"></i>RESCAN</button>
<div class="pk-seg pk-seg--sm pk-tabs" role="tablist"><button type="button" role="tab" aria-selected="true">DISK</button><button type="button" role="tab" aria-selected="false">CLEAN</button><button type="button" role="tab" aria-selected="false">ENV</button><button type="button" role="tab" aria-selected="false">AGENT</button><button type="button" role="tab" aria-selected="false">SET</button></div>
<span class="pk-who xc-api"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span>
</header>
<div class="xc-main">
<div class="xc-stream">
<div class="xc-log">

<div class="xc-e"><span class="xc-g"><i class="pk-i pk-i--term pk-i--12"></i></span>
<section class="pk-mod">
<p class="pk-mod-head"><span class="pk-mod-label">SCAN</span><span class="pk-mod-note">14:01 · 2.6 秒 · ${count(ROOT.files)} 个文件</span></p>
<div class="xc-sum"><b class="t-num">${Math.round(USED)}</b><small>/ ${DISK.total} GB</small><span class="xc-free"><b>${size(FREE).replace(' GB', '')}</b>GB 空着</span></div>
<div class="xc-led" aria-hidden="true">${led}</div>
<div class="xc-hr"></div>
<div class="pk-tree">${big}</div>
</section></div>

<div class="xc-e xc-e--q"><span class="xc-g"><i class="xc-node"></i></span>
<div class="xc-q"><div class="pk-input"><span class="pk-prompt">›</span><span class="pk-input-text">C 盘还能腾出多少</span></div><span class="xc-ctx xc-code"><i class="pk-i pk-i--plus pk-i--12"></i>target</span><span class="xc-t">14:02</span></div></div>

<div class="xc-e"><span class="xc-g"><i class="pk-i pk-i--chat pk-i--12"></i></span>
<section class="pk-mod">
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-mod-note">14:02 · 4 步 · 6 秒</span></p>
<p class="xc-ans">能腾出约 <b>${Math.round(auto + pendSize)} GB</b>。${auto.toFixed(1)} GB 是缓存和构建产物，一键就能清，最大的就是你选中的 <span class="xc-code xc-sel">target</span>；下面两样要你点头。</p>
<div class="xc-hr"></div>
<ol class="xc-steps">
${step('看了 Projects', '0:01', `构建产物 ${builds.toFixed(1)} GB`)}
${step('跑了 <code>docker system df</code>', '0:02', '镜像都在用，ext4.vhdx 先不动')}
${step('看了 Downloads', '0:01', `ubuntu 的 ISO，${size(ISO.size)}`)}
${step('看了 old-experiments', '0:02', `${OLD.modified.slice(5, 7).replace(/^0/, '')} 月以后没改过`)}
</ol>
</section></div>

<div class="xc-e xc-e--ask"><span class="xc-g"><i class="pk-i pk-i--ask pk-i--12"></i></span>
<section class="pk-mod pk-mod--wait pk-ask"><span class="pk-card-edge" aria-hidden="true"><i></i><i></i><i></i><i></i></span>
<p class="pk-mod-head"><span class="pk-mod-label">ASK</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK 等你</span><span class="pk-mod-count" style="margin-left:auto">${size(pendSize)}</span></p>
<p class="pk-ask-q">移到回收站？</p>
<div class="pk-ask-opts">${opt(ISO)}${opt(OLD)}</div>
<div class="pk-ask-foot"><button type="button" class="pk-btn pk-btn--ghost">LATER</button><span class="pk-sp"></span><span class="xc-foot-n">回收站里能还原</span><button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--trash"></i>RECYCLE</button></div>
</section></div>

</div>
<div class="xc-in">
<div class="pk-field"><span class="pk-prompt">›</span><span class="xc-ctx xc-code"><i class="pk-i pk-i--plus pk-i--12"></i>target</span><i class="pk-caret"></i></div>
<button type="button" class="pk-btn pk-btn--square" aria-label="发出" style="height:38px;width:38px"><i class="pk-i pk-i--send"></i></button>
</div>
</div>

<aside class="xc-ins">
<section class="pk-mod">
<p class="pk-mod-head"><span class="pk-mod-label">MAP</span><span class="pk-mod-note"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="展开树图"><i class="pk-i pk-i--expand"></i></button></p>
${map}
</section>
<section class="pk-mod">
<p class="pk-mod-head"><span class="pk-mod-label">TREE</span><span class="pk-mod-note"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="在资源管理器里显示"><i class="pk-i pk-i--out"></i></button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="复制路径"><i class="pk-i pk-i--file"></i></button><button type="button" class="pk-btn pk-btn--danger pk-btn--sm pk-btn--square" aria-label="移到回收站"><i class="pk-i pk-i--trash"></i></button></p>
<p class="xc-crumb xc-code"><i class="pk-i pk-i--folder pk-i--12"></i><span>${esc(PROJ)}\\<span style="color:var(--color-text)">notes-sync\\target</span></span></p>
<div class="xc-th"><span>NAME</span><span>SIZE</span><span>%</span><span>FILES</span><span>DATE</span></div>
<div class="pk-tree">${tree}</div>
</section>
</aside>
</div>`;

export default {
  file: 'X1-C-Talk.dc.html',
  title: 'C · 问出来的盘',
  w: W, h: H,
  html: board({ title: 'C · 问出来的盘', w: W, h: H, css, body, rootClass: 'xc' }),
};
