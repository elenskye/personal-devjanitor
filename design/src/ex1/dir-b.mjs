// EX1 · 方向 B「工作台」：Peck 自己的三栏骨架用在磁盘上。左栏导航 + 盘 + 文件类型，中栏文件树（上）和树图（下），右栏 Agent 一直在。
import { board, esc } from '../lib/board.mjs';
import { DJ_CSS, tm, treeRows } from '../lib/dj.mjs';
import { ROOT, USED, FREE, DISK, CATS, size, sum, find, count } from '../lib/data.mjs';

const W = 1440, H = 900;
const MAP_W = 688, MAP_H = 316; // centre column 724 − module padding 2 × 18
const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';
const EXPANDED = ['C:\\Users', 'C:\\Users\\me', 'C:\\Users\\me\\Projects', 'C:\\Users\\me\\Projects\\notes-sync'];
const VISIBLE = 14; // rows that fit the tree module; the rest scrolls

const css = DJ_CSS + `
.xb{padding:var(--width-pad-top) var(--width-pad-x) var(--width-pad-bottom);display:grid;grid-template-columns:var(--width-left) minmax(0,1fr) var(--width-right);gap:var(--width-gap);font-family:var(--font-body);color:var(--color-text)}
.xb p{margin:0}
.xb-col{display:flex;flex-direction:column;gap:14px;min-width:0;min-height:0}
.xb-brand{display:flex;align-items:center;gap:8px;height:44px;flex:none;padding:0 2px}
.xb-brand b{font:900 24px/1 var(--font-dots);letter-spacing:.06em}
.xb-brand i{width:10px;height:20px;background:var(--color-cyan-block);box-shadow:var(--shadow-glow-text)}
.xb-nav{display:flex;flex-direction:column;gap:2px;flex:none;margin-bottom:2px}
.xb-nav a{display:flex;align-items:center;gap:10px;height:30px;padding:0 10px;clip-path:var(--pk-clip2);color:var(--color-text-2);text-decoration:none}
.xb-nav a b{font:900 14px/16px var(--font-dots);letter-spacing:.08em}
.xb-nav a span{margin-left:auto;font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-nav a:hover{background:var(--color-raised);color:var(--color-text)}
.xb-nav a.is-on{background:var(--color-cyan-soft);color:var(--color-cyan-text)}
.xb-nav a.is-on span{color:var(--color-text-2)}
.xb-drv{display:flex;flex-direction:column;gap:6px;width:100%;padding:8px 10px 6px;margin:0 0 2px;border:0;background:none;clip-path:var(--pk-clip2);text-align:left;font:inherit;color:inherit;cursor:pointer}
.xb-drv:hover{background:var(--color-raised)}
.xb-drv.is-on{background:var(--color-cyan-soft)}
.xb-drv-top,.xb-drv-num{display:flex;align-items:baseline;gap:8px}
.xb-drv-top b{font:900 17px/17px var(--font-dots);color:var(--color-text)}
.xb-drv-top span{font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-drv-top em{margin-left:auto;font:11px/18px var(--font-code);font-style:normal;color:var(--color-text-2)}
.xb-drv-num{font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-drv-num b{font:400 11px/18px var(--font-code);color:var(--color-text)}
.xb-drv-num .r{margin-left:auto}
.xb-drv:not(.is-on) .pk-blocks i.is-on{background:var(--color-line-strong);box-shadow:none}
.xb-scan{display:flex;align-items:center;gap:8px;margin-top:10px;padding-top:10px;border-top:1px dotted var(--color-line-strong);font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-scan .pk-i{color:var(--color-ok)}
.xb-scan .pk-btn{margin-left:auto}
.xb-types{flex:1}
.xb-stack{display:flex;gap:2px;height:10px;margin-bottom:10px}
.xb-stack i{display:block;min-width:2px}
.xb-type{display:grid;grid-template-columns:10px minmax(0,1fr) 44px 58px;gap:10px;align-items:center;height:23px}
.xb-type .t-name{color:var(--color-text);white-space:nowrap;overflow:hidden}
.xb-type .p{font:11px/18px var(--font-code);color:var(--color-text-3);text-align:right}
.xb-type .s{font:11px/18px var(--font-code);color:var(--color-text);text-align:right}
.xb-tree{flex:1;display:flex;flex-direction:column}
.xb-tree .pk-mod-head,.xb-map .pk-mod-head,.xb-chat .pk-mod-head{height:26px}
.xb-search{position:relative;isolation:isolate;margin-left:auto;display:flex;align-items:center;width:220px;height:26px;padding:0 8px;clip-path:var(--pk-clip2);background:var(--color-line-strong);font-size:12px;color:var(--color-text-3)}
.xb-search:before{content:"";position:absolute;inset:1px;clip-path:var(--pk-clip2);background:var(--color-panel-2);z-index:-1}
.xb-search .pk-prompt{color:var(--color-text-3);font-size:12px}
.xb-th,.xb .xb-r{display:grid;grid-template-columns:minmax(0,1fr) 64px 104px 72px 80px;gap:10px;align-items:center}
.xb-th{height:23px;padding:0 14px 0 6px;border-bottom:1px dotted var(--color-line-strong);font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.xb-th span{white-space:nowrap}
.xb-th .n{text-align:right}
.xb-th .on{display:flex;align-items:center;justify-content:flex-end;gap:4px;color:var(--color-cyan-text)}
.xb-body{position:relative;padding:2px 8px 0 0}
.xb-thumb{position:absolute;right:0;top:2px;width:4px;background:var(--color-line-strong)}
.xb .xb-r .xb-nm{display:flex;align-items:center;gap:6px;min-width:0}
.xb .xb-r .xb-nm .pk-row-name{min-width:0}
.xb .xb-r .c{font:11px/18px var(--font-code);text-align:right;color:var(--color-text-2);white-space:nowrap}
.xb .xb-r .c.s{color:var(--color-text)}
.xb .xb-r .sh{display:flex;align-items:center;gap:6px}
.xb .xb-r .sh i{display:block;flex:none;width:52px;height:6px;background:var(--color-block-off)}
.xb .xb-r .sh i b{display:block;height:6px;background:var(--color-text-3)}
.xb .xb-r .sh span{flex:1;font:11px/18px var(--font-code);text-align:right;color:var(--color-text-3)}
.xb .xb-r.is-on .pk-row-name{color:var(--color-text)}
.xb .xb-r.is-on .sh i b{background:var(--color-cyan-block);box-shadow:var(--shadow-glow-block)}
.xb .xb-r.is-on .c{color:var(--color-text)}
.xb-sel{position:relative;isolation:isolate;flex:none;display:flex;align-items:center;gap:10px;height:44px;padding:0 6px 0 14px;clip-path:var(--pk-clip2);background:var(--color-line)}
.xb-sel:before{content:"";position:absolute;inset:1px;clip-path:var(--pk-clip2);background:var(--color-panel);z-index:-1}
.xb-sel>.pk-i{color:var(--color-cyan-text)}
.xb-crumb{display:flex;align-items:center;flex:none;font:11px/18px var(--font-code);white-space:nowrap;color:var(--color-text-3)}
.xb-crumb a{color:var(--color-text-2);text-decoration:none}
.xb-crumb a:hover{color:var(--color-cyan-text)}
.xb-crumb a:last-child{color:var(--color-text)}
.xb-crumb i{font-style:normal;padding:0 2px;color:var(--color-text-3)}
.xb-sel .sz{font:11px/18px var(--font-code);color:var(--color-text);white-space:nowrap}
.xb-sel .ok{display:flex;align-items:center;gap:4px;font-size:12px;line-height:18px;color:var(--color-ok);white-space:nowrap}
.xb-sel .sp{flex:1}
.xb-sel .acts{display:flex;gap:4px}
.xb-map{flex:none}
.xb-chat{flex:1;display:flex;flex-direction:column;min-height:0}
.xb-chat .pk-who{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-2)}
.xb-conv{flex:1;display:flex;flex-direction:column;justify-content:flex-end;gap:14px}
.xb-q{align-self:flex-end;max-width:240px;padding:6px 10px;clip-path:var(--pk-clip2);background:var(--color-raised)}
.xb-tool{display:flex;align-items:center;gap:6px;font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-tool .pk-i{color:var(--color-text-3)}
.xb-a{color:var(--color-text)}
.xb-a code{font:11px/18px var(--font-code);color:var(--color-text)}
.xb-card{flex:none}
.xb-card .pk-mod-head .w{color:var(--color-warn)}
.xb-card .pk-opt{grid-template-columns:16px minmax(0,1fr) auto;padding:4px 8px}
.xb-card .pk-opt .t-code{display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--color-text)}
.xb-card .pk-opt-desc{font-family:var(--font-code);font-size:11px;line-height:18px;color:var(--color-text-3)}
.xb-card .pk-opt .z{font:11px/18px var(--font-code);color:var(--color-text);padding-top:0}
.xb-tot{display:flex;align-items:baseline;gap:10px;margin-top:10px;padding-top:10px;border-top:1px dotted var(--color-line-strong);font-size:12px;line-height:18px;color:var(--color-text-3)}
.xb-tot span{margin-left:auto}
.xb-card .pk-ask-foot{margin-top:12px}
.xb-comp{flex:none;padding:12px 16px 10px}
.xb-ctx{display:inline-flex;align-items:center;gap:6px;height:22px;padding:0 4px 0 8px;clip-path:var(--pk-clip2);background:var(--color-panel-2);font:11px/18px var(--font-code);color:var(--color-text-2)}
.xb-ctx .pk-i{color:var(--color-cyan-text)}
.xb-ctx button{display:flex;align-items:center;justify-content:center;width:18px;height:18px;padding:0;margin:0;border:0;background:none;color:var(--color-text-3);cursor:pointer}
.xb-in{display:flex;align-items:center;gap:6px;margin-top:6px}
.xb-in .pk-input{flex:1}
`;

// ---------- left: pages, drives, file types ----------
const NAV = [['DISK', '磁盘', 'folder', true], ['CLEAN', '清理', 'trash'], ['ENV', '环境', 'term'], ['AGENT', 'Agent', 'chat'], ['SET', '设置', 'gear']];
const nav = `<nav class="xb-nav" aria-label="页面">${NAV.map(([en, zh, ic, on]) => `<a href="#${en.toLowerCase()}"${on ? ' class="is-on" aria-current="page"' : ''}><i class="pk-i pk-i--${ic}"></i><b>${en}</b><span>${zh}</span></a>`).join('')}</nav>`;

const blocks = (frac, n = 24) => {
  const lit = Math.round(frac * n);
  return `<div class="pk-blocks pk-blocks--still pk-blocks--sm" style="--pk-n:${n}" aria-hidden="true">${Array.from({ length: n }, (_, i) => `<i class="${i < lit ? 'is-on' : ''}"></i>`).join('')}</div>`;
};
const D2 = { letter: 'D:', label: '数据', total: 931, used: 312 }; // second drive, not scanned in this moment
const drive = ({ letter, label, total, used }, on) => `<button type="button" class="xb-drv${on ? ' is-on' : ''}" aria-pressed="${on}"><span class="xb-drv-top"><b>${letter}</b><span>${label}</span><em>${size(total)}</em></span>${blocks(used / total)}<span class="xb-drv-num">已用 <b>${size(used)}</b><span class="r">剩 <b>${size(total - used)}</b></span></span></button>`;
const drives = `<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">DRIVES</span></p>
${drive({ letter: DISK.letter, label: DISK.label, total: DISK.total, used: USED }, true)}
${drive(D2, false)}
<div class="xb-scan"><i class="pk-i pk-i--check pk-i--12"></i><span>${count(ROOT.files)} 个文件 · 2.4 s</span><button type="button" class="pk-btn pk-btn--sm">RESCAN</button></div>
</section>`;

const cats = CATS.map((c) => ({ ...c, v: sum((n) => n.cat === c.id) })).filter((c) => c.v > 0.05).sort((a, b) => b.v - a.v);
const types = `<section class="pk-mod xb-types"><p class="pk-mod-head"><span class="pk-mod-label">TYPES</span><span class="pk-mod-count" style="margin-left:auto">${cats.length}</span></p>
<div class="xb-stack" aria-hidden="true">${cats.map((c) => `<i style="flex:${c.v.toFixed(1)} 1 0;background:var(--dj-cat-${c.id})"></i>`).join('')}</div>
${cats.map((c) => `<div class="xb-type"><i class="dj-sw" style="background:var(--dj-cat-${c.id})"></i><span class="t-name">${c.name}</span><span class="p">${((c.v / USED) * 100).toFixed(0)}%</span><span class="s">${size(c.v)}</span></div>`).join('')}
</section>`;

const left = `<aside class="xb-col">
<div class="xb-brand"><b>DEVJANITOR</b><i aria-hidden="true"></i></div>
${nav}${drives}${types}
</aside>`;

// ---------- centre: tree table, selection, treemap ----------
const all = treeRows(EXPANDED);
const rowsShown = all.slice(0, VISIBLE);
const row = (r) => {
  const icon = r.hasKids ? (r.open ? 'triD' : 'triR') : 'file';
  const on = r.path === SEL;
  return `<button type="button" class="pk-row xb-r${r.kind === 'dir' ? ' pk-row--dir' : ''}${on ? ' is-on' : ''}"${on ? ' aria-current="true"' : ''}><span class="xb-nm" style="padding-left:${r.depth * 14}px"><i class="pk-i pk-i--${icon} pk-i--12"></i><span class="pk-row-name">${esc(r.name)}</span></span><span class="c s">${r.size}</span><span class="sh"><i><b style="width:${Math.max(1, Math.round(r.share * 52))}px"></b></i><span>${r.pct}</span></span><span class="c">${r.files}</span><span class="c">${r.modified}</span></button>`;
};
const bodyH = VISIBLE * 23;
const tree = `<section class="pk-mod xb-tree"><p class="pk-mod-head"><span class="pk-mod-label">TREE</span><span>${DISK.letter} · ${size(USED)}</span><label class="xb-search"><span class="pk-prompt">›</span><span>搜索</span></label></p>
<div class="xb-th" role="row"><span>NAME</span><span class="on">SIZE<i class="pk-i pk-i--triD pk-i--12"></i></span><span class="n">SHARE</span><span class="n">FILES</span><span class="n">MODIFIED</span></div>
<div class="xb-body"><div class="pk-tree">${rowsShown.map(row).join('')}</div><i class="xb-thumb" style="height:${Math.round((bodyH * VISIBLE) / all.length)}px" aria-hidden="true"></i></div>
</section>`;

const segs = SEL.split('\\');
const target = find('Users', 'me', 'Projects', 'notes-sync', 'target');
const sel = `<div class="xb-sel"><i class="pk-i pk-i--folder"></i><nav class="xb-crumb" aria-label="选中的位置">${segs.map((s) => `<a href="#">${esc(s)}</a>`).join('<i>\\</i>')}</nav><span class="sz">${size(target.size)}</span><span class="ok"><i class="pk-i pk-i--check pk-i--12"></i>一键能清</span><span class="sp"></span><span class="acts"><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="在资源管理器里显示"><i class="pk-i pk-i--out"></i></button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="复制路径"><i class="pk-i pk-i--file"></i></button><button type="button" class="pk-btn pk-btn--danger pk-btn--sm"><i class="pk-i pk-i--trash"></i>RECYCLE</button></span></div>`;

const map = `<section class="pk-mod xb-map"><p class="pk-mod-head"><span class="pk-mod-label">MAP</span><span class="pk-mod-note">按类别</span></p>
${tm(ROOT, MAP_W, MAP_H, { look: 'cat', selected: [SEL] })}
</section>`;

const centre = `<main class="xb-col">${tree}${sel}${map}</main>`;

// ---------- right: the Agent, always there ----------
const iso = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const old = find('Users', 'me', 'Projects', 'old-experiments');
const auto = sum((n) => n.clean === 'auto');
const chat = `<section class="pk-mod xb-chat"><p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-mod-note"><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span></span></p>
<div class="xb-conv">
<p class="xb-q t-name">C 盘还能腾出多少？</p>
<p class="xb-tool"><i class="pk-i pk-i--term pk-i--12"></i>看了扫描结果和 2 个文件夹</p>
<p class="xb-a t-body">一键能清的有 ${size(auto)}，最大的是你选中的 <code>notes-sync\\target</code>：${size(target.size)} 的 Rust 构建产物，下次编译会再生成。另有两样要你定，ubuntu 镜像 ${iso.modified.slice(0, 7)} 以后没打开过，<code>old-experiments</code> 最后改动在 ${old.modified.slice(5)}，合计 ${size(iso.size + old.size)}。</p>
</div>
</section>`;

const opt = (n, where) => `<button type="button" class="pk-opt" role="checkbox" aria-checked="true"><span class="pk-check"><i class="pk-i pk-i--check pk-i--12"></i></span><span><b class="pk-opt-name"><span class="t-code">${esc(n.name)}</span></b><span class="pk-opt-desc">${where} · ${n.modified}</span></span><span class="z">${size(n.size)}</span></button>`;
const card = `<section class="pk-mod pk-mod--wait pk-ask xb-card"><p class="pk-mod-head"><span class="pk-mod-label">RECYCLE</span><span class="pk-mod-note w">等你</span><span class="pk-mod-count">2</span></p>
<div class="pk-ask-opts">${opt(iso, 'Downloads')}${opt(old, 'Projects')}</div>
<div class="xb-tot"><b class="pk-readout pk-readout--num pk-readout--wait">${size(iso.size + old.size)}</b><span>回收站里能放回来</span></div>
<div class="pk-ask-foot"><button type="button" class="pk-btn pk-btn--ghost">LATER</button><span class="pk-sp"></span><button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--trash"></i>RECYCLE</button></div>
</section>`;

const comp = `<section class="pk-mod xb-comp">
<span class="xb-ctx"><i class="pk-i pk-i--folder pk-i--12"></i>notes-sync\\target<button type="button" aria-label="不带上"><i class="pk-i pk-i--x pk-i--12"></i></button></span>
<div class="xb-in"><div class="pk-input"><span class="pk-prompt">›</span><span>问它</span><i class="pk-caret"></i></div><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm">SEND<i class="pk-i pk-i--send"></i></button></div>
</section>`;

const right = `<aside class="xb-col">${chat}${card}${comp}</aside>`;

const body = `${left}${centre}${right}`;

export default { file: 'X1-B-Bench.dc.html', title: 'B · 工作台', w: W, h: H, html: board({ title: 'B · 工作台', w: W, h: H, css, body, rootClass: 'xb' }) };
