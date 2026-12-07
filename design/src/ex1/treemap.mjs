// EX1 · 树图画法：同一块假 C 盘，三种画法并排。站主挑一种（或说怎么拼）。
import { board } from '../lib/board.mjs';
import { DJ_CSS, tm } from '../lib/dj.mjs';
import { ROOT, CATS, USED, FREE, DISK, size } from '../lib/data.mjs';

const W = 1760, H = 980, TW = 512, TH = 560;

const css = DJ_CSS + `
.x1t{padding:30px 40px;display:flex;flex-direction:column;gap:18px;font-family:var(--font-body);color:var(--color-text)}
.x1t-top{display:flex;align-items:baseline;gap:18px}
.x1t-top h1{margin:0;font:400 24px/30px var(--font-name)}
.x1t-top p{margin:0;font-size:12.5px;line-height:19px;color:var(--color-text-2)}
.x1t-row{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px}
.x1t-mod{display:flex;flex-direction:column;gap:12px}
.x1t-name{margin:0;font:400 18px/24px var(--font-name)}
.x1t-leg{display:flex;flex-wrap:wrap;gap:6px 14px;font-size:12px;line-height:18px;color:var(--color-text-2);min-height:36px;align-content:flex-start}
.x1t-leg span{display:inline-flex;align-items:center;gap:6px}
.x1t-dl{margin:0;display:grid;grid-template-columns:44px minmax(0,1fr);gap:6px 10px;font-size:12.5px;line-height:19px}
.x1t-dl dt{font:900 13px/19px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.x1t-dl dd{margin:0;color:var(--color-text-2)}
.x1t-dl dd b{font-weight:400;color:var(--color-text)}
`;

const catLegend = (v) => CATS.map((c) => `<span><i class="dj-sw" style="background:var(--dj-${v}-${c.id})"></i>${c.name}</span>`).join('');
const cleanLegend = `<span><i class="dj-sw" style="background:var(--dj-clean-auto)"></i>一键能清</span><span><i class="dj-sw" style="background:var(--dj-clean-ask)"></i>要你定</span><span><i class="dj-sw" style="background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock);outline:1px solid var(--color-line-strong);outline-offset:-1px"></i>受保护</span><span><i class="dj-sw" style="background:var(--dj-clean-none)"></i>别的</span>`;

const mod = (code, name, map, legend, bet, cost) => `<section class="pk-mod x1t-mod">
<p class="pk-mod-head"><span class="pk-mod-label">${code}</span><span class="pk-mod-note">${DISK.letter} · 已用 ${size(USED)} · 剩 ${size(FREE)}</span></p>
<h2 class="x1t-name">${name}</h2>
${map}
<div class="x1t-leg">${legend}</div>
<dl class="x1t-dl"><dt>BET</dt><dd>${bet}</dd><dt>COST</dt><dd>${cost}</dd></dl>
</section>`;

const body = `<div class="x1t" style="width:${W}px;height:${H}px">
<div class="x1t-top"><h1>树图怎么画</h1><p>同一块盘、同一种排法，三种上色。选中的那块都是青色描边（图里选中的是 notes-sync 的 target）。</p></div>
<div class="x1t-row">
${mod('T1', '按类别上色', tm(ROOT, TW, TH, { look: 'cat', selected: ['C:\\Users\\me\\Projects\\notes-sync\\target'] }), catLegend('cat'),
  '<b>颜色回答「这是什么」</b>：和 WizTree 一样一眼认出系统、程序、缓存、影音，但只有 8 种平涂的暗色，不抢青色。',
  '看不出哪块能清，要再去清理页；8 种颜色避开了青、绿、琥珀、红，彼此不算很跳。')}
${mod('T2', '按能不能清上色', tm(ROOT, TW, TH, { look: 'clean', selected: ['C:\\Users\\me\\Projects\\notes-sync\\target'] }), cleanLegend,
  '<b>颜色回答「能不能动」</b>：绿的一键能清、琥珀的要你定、斜纹的受保护，其余都是底色。打开就知道这块盘能腾出多少。',
  '认不出文件是什么类型（要靠名字和文件类型那一栏）；整张图大半是底色，没那么「满」。')}
${mod('T3', '点阵', tm(ROOT, TW, TH, { look: 'dots', grid: 4, gap: 4, head: 16, pad: 0, selected: ['C:\\Users\\me\\Projects\\notes-sync\\target'] }), catLegend('led'),
  '<b>整块盘是一面 LED 屏</b>：每块由亮点铺成，按类别发不同颜色的光，最像 Peck。扫描时可以一格一格亮起来。',
  '边缘只能落在 4 像素的格子上，小文件会糊成一片；字要垫一块底才看得清；颜色多了以后青色不再是唯一发光的。')}
</div>
</div>`;

export default { file: 'X1-Treemap.dc.html', title: '树图画法 · T1 类别、T2 能不能清、T3 点阵', w: W, h: H, html: board({ title: '树图画法', w: W, h: H, css, body, rootClass: '' }) };
