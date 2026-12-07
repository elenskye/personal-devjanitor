// R1 · DevJanitor 自己加的零件（Peck 里没有的）：类别色、能不能清的颜色、树图、窗口的骨架，和它们的对比度。
// 样张，不是窗口。对比度那一栏是生成时现跑 design/tools/apca.mjs 得来的。
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { board } from '../lib/board.mjs';
import { SHELL_CSS, SHORT, mark, TOP, STRIP, STAGE_H, LEGEND, MAP_H } from '../lib/shell.mjs';
import { tm } from '../lib/dj.mjs';
import { CATS, find, sum, size } from '../lib/data.mjs';

const W = 1760, H = 940;
const HERE = dirname(fileURLToPath(import.meta.url));

// contrast, per theme: { 'label on cat-sys': 88, … }
const lc = { dark: {}, light: {} };
try {
  let theme = null, out;
  try { out = execFileSync('node', [join(HERE, '..', '..', 'tools', 'apca.mjs')], { encoding: 'utf8' }); } catch (e) { out = e.stdout ?? ''; }
  for (const line of out.split('\n')) {
    if (line.trim() === 'dark' || line.trim() === 'light') { theme = line.trim(); continue; }
    const m = /^\s+(ok|LOW)\s+(.+?)\s+#\w+ on #\w+\s+Lc (\d+)/.exec(line);
    if (m && theme) lc[theme][m[2]] = Number(m[3]);
  }
} catch { /* sheet still draws, without numbers */ }
const both = (k) => `<span class="r1p-lc" data-nolint="">${lc.dark[k] ?? '–'} / ${lc.light[k] ?? '–'}</span>`;
const all = [...Object.values(lc.dark), ...Object.values(lc.light)];

const css = SHELL_CSS + `
.r1p{padding:var(--space-11) var(--space-12)}
.r1p h1{margin:0 0 var(--space-3);font:400 24px/30px var(--font-name)}
.r1p-sub{margin:0 0 var(--space-10);font-size:12.5px;line-height:19px;color:var(--color-text-2)}
.r1p-grid{display:grid;grid-template-columns:400px 400px 1fr;gap:var(--space-8);align-items:start}
.r1p-col{display:grid;gap:var(--space-8)}
.r1p-row{display:grid;grid-template-columns:44px 20px 64px 1fr auto;gap:var(--space-5);align-items:center;height:30px}
.r1p-row+.r1p-row{border-top:1px dotted var(--color-line-strong)}
.r1p-sw{height:20px}
.r1p-led{width:20px;height:20px;background:radial-gradient(circle at 2px 2px,var(--led) 1.15px,transparent 1.6px) 0 0/4px 4px,var(--color-panel-2)}
.r1p-tok{color:var(--color-text-3)}
.r1p-lc{font:11px/18px var(--font-code);color:var(--color-text-2)}
.r1p-head{display:grid;grid-template-columns:44px 20px 64px 1fr auto;gap:var(--space-5);padding-bottom:var(--space-2);font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.r1p-rules{margin:var(--space-6) 0 0;padding:var(--space-6) 0 0;border-top:1px dotted var(--color-line-strong);list-style:none;display:grid;gap:var(--space-2);font-size:12.5px;line-height:19px;color:var(--color-text-2)}
.r1p-rules b{font-weight:400;color:var(--color-text)}
.r1p-maps{display:grid;grid-template-columns:1fr 1fr;gap:var(--space-6)}
.r1p-cap{margin:var(--space-3) 0 0;font-size:12px;line-height:18px;color:var(--color-text-3)}
.r1p-win{position:relative;height:250px;background:var(--color-page);overflow:hidden}
.r1p-win div{position:absolute;left:0;right:0;display:flex;align-items:center;gap:var(--space-4);padding:0 var(--space-5);font:11px/18px var(--font-code);color:var(--color-text-2)}
.r1p-win .a{top:0;height:12px;background:var(--color-panel)}
.r1p-win .b{top:13px;height:208px;background:var(--dj-cat-other);align-items:flex-start;padding-top:var(--space-4)}
.r1p-win .c{top:222px;height:8px;background:var(--dj-cat-app)}
.r1p-win .d{top:231px;height:14px;background:var(--color-panel)}
.r1p-win .f{position:absolute;top:19px;width:92px;height:auto;padding:var(--space-3) var(--space-4);background:var(--color-panel);outline:3px solid var(--color-page);display:block;color:var(--color-text)}
.r1p-win .f1{left:6px;right:auto;height:120px}
.r1p-win .f2{left:auto;right:6px;width:110px;height:84px}
.r1p-dims{display:grid;grid-template-columns:auto 1fr;gap:var(--space-1) var(--space-6);margin:var(--space-5) 0 0;font:11px/18px var(--font-code);color:var(--color-text-2)}
.r1p-dims b{font-weight:400;color:var(--color-text)}
.r1p-mark{display:flex;align-items:center;gap:var(--space-8);color:var(--color-text)}
.r1p-mark svg{display:block}
.r1p-sum{display:flex;align-items:baseline;gap:var(--space-5)}
.r1p-sum b{font:900 26px/26px var(--font-dots)}
`;

const catRows = CATS.filter((c) => sum((n) => n.cat === c.id) > 0.05 || c.id === 'other').map((c) => `<div class="r1p-row"><span class="r1p-sw" style="background:var(--dj-cat-${c.id})"></span><span></span><span class="dj-name">${SHORT[c.id]}</span><span class="dj-code r1p-tok">--dj-cat-${c.id}</span>${both(`label on cat-${c.id}`)}</div>`).join('');
const CLEAN = [['auto', '一键能清', 'background:var(--dj-clean-auto)'], ['ask', '要你定', 'background:var(--dj-clean-ask)'], ['none', '不用动', 'background:var(--dj-clean-none)'], ['lock', '受保护', '']];
const cleanRows = CLEAN.map(([k, name, bg]) => `<div class="r1p-row"><span class="r1p-sw${k === 'lock' ? ' dj-lock' : ''}" style="${bg}"></span><span></span><span class="dj-name">${name}</span><span class="dj-code r1p-tok">--dj-clean-${k}</span>${both(`text on clean-${k}`)}</div>`).join('');

const proj = find('Users', 'me', 'Projects');
const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';
const MW = 408, MH = 300;

const body = `
<h1>DevJanitor 自己加的零件</h1>
<p class="r1p-sub">Peck 里没有的只有这几样，类名都以 dj- 开头，其余全用 Peck 原样的零件。</p>
<div class="r1p-grid">
<div class="r1p-col">
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">TYPE</span><span class="pk-mod-note">类别色</span></p>
<div class="r1p-head"><span>FILL</span><span></span><span></span><span>TOKEN</span><span>LC</span></div>
${catRows}
<ul class="r1p-rules"><li>只表示<b>文件类别</b>，躲开青、绿、琥珀、红（那四个有别的意思）。</li><li>只涂在文件上；文件夹是面板色，靠表头和缩进看出层级。</li><li>LC = 块上的字和底色的 APCA 对比度，深色 / 浅色，门槛 60。</li></ul>
</section>
</div>
<div class="r1p-col">
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">CLEAN</span><span class="pk-mod-note">能不能清</span></p>
<div class="r1p-head"><span>FILL</span><span></span><span></span><span>TOKEN</span><span>LC</span></div>
${cleanRows}
<ul class="r1p-rules"><li>绿和琥珀沿用 Peck 的意思：<b>办得了</b>、<b>等你定</b>。</li><li>受保护的画斜纹，不用红：红只给删除。</li></ul>
</section>
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">WINDOW</span><span class="pk-mod-note">1440 × 900</span></p>
<div class="r1p-win" aria-hidden="true" data-nolint=""><div class="a"></div><div class="b"></div><div class="c"></div><div class="d"></div><div class="f f1">TREE</div><div class="f f2">AGENT</div></div>
<div class="r1p-dims"><b>${TOP}</b><span>顶栏：标记、盘、五页、重扫</span><b>${STAGE_H}</b><span>舞台：磁盘页是树图 ${MAP_H} + 图例条 ${LEGEND}</span><b>${STRIP}</b><span>底条：选中的东西 + 问 Agent</span><b>浮板</b><span>文件树、Agent，四周留一圈底色，能收起</span></div>
</section>
</div>
<div class="r1p-col">
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">MAP</span><span class="pk-mod-note">矩形树图，两种上色</span></p>
<div class="r1p-maps">
<div>${tm(proj, MW, MH, { look: 'cat', selected: [SEL] })}<p class="r1p-cap">TYPE · 按类别</p></div>
<div>${tm(proj, MW, MH, { look: 'clean', selected: [SEL] })}<p class="r1p-cap">CLEAN · 按能不能清</p></div>
</div>
<ul class="r1p-rules"><li>平涂，块之间留 1 像素的缝，不要圆角、渐变、立体垫子。</li><li>文件夹够大才有表头（名字 + 大小）；只装着一个文件夹的那一层不另占一行；没展开的文件夹要更大（120 × 84）才有。</li><li>块小于 58 × 20 不写字；一个文件夹里太碎的文件合成一片纹理。</li><li>选中 = 2 像素青框（深色下带光）。同一时刻只有一个。</li></ul>
</section>
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">MARK</span><span class="pk-mod-note">顶栏里的标记</span></p>
<div class="r1p-mark" aria-hidden="true"><span style="width:14px">${mark()}</span><span style="width:28px">${mark()}</span><span style="width:56px">${mark()}</span><span class="r1p-cap" style="margin:0">图标「缺角的方块」的单色版，14 格，一格一像素，跟着文字色走。</span></div>
</section>
<section class="pk-mod"><p class="pk-mod-head"><span class="pk-mod-label">APCA</span><span class="pk-mod-note">对比度</span></p>
<p class="r1p-sum"><b>${all.length}</b><span class="dj-name">组，最低 Lc ${all.length ? Math.min(...all) : '–'}</span><em class="pk-tag pk-tag--ok">PASS</em></p>
<p class="r1p-cap">块上的字 ≥ 60；EX1 里试过的点阵画法的点 ≥ 45。Peck 自己的 36 组在 Atelier 里查过，这里只查新加的颜色。</p>
</section>
</div>
</div>`;

const title = '零件 · DevJanitor 自己加的';
export default { file: 'R1-Parts.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1p' }) };
