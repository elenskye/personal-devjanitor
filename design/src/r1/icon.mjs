// R1 · 图标定稿：I2「缺角的方块」。一张样张，不是窗口。
// Data: every size is one hand-drawn grid × an integer (no fractional scaling, no resampling):
//   16 = g16×1 · 20 = g20×1 · 24 = g24×1 · 32 = g32×1 · 40 = g20×2 · 48 = g24×2 · 64 = g32×2 · 256 = g32×8
// A grid gN is N×N cells = the whole icon square at 1×; the drawing is centred, the plate (7/8, radius 22.5 %) is drawn per size.
// Chars: '.' empty · '#' cyan #00E5FF · '+' highlight #A8F6FF (the top row of every block). mark: one colour, '#' only.
// The build makes the .ico from ICON (named export): grids + SIZES + colours.
import { board, esc } from '../lib/board.mjs';
import { mark as oldMark } from '../lib/shell.mjs';

const W = 1760, H = 770;
const CYAN = '#00E5FF', HI = '#A8F6FF', PLATE = ['#16214A', '#050816'];

// ---------- the drawings (content only; pad() centres them in the full grid) ----------
// master, 22×22 content in a 32 grid: one big block, two medium, small ones; the lower-right corner goes as a 45° staircase.
const C32 = [
  '+++++++++++++.++++++++',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.########',
  '#############.........',
  '#############.++++++++',
  '#############.########',
  '#############.########',
  '#############.######..',
  '..............######..',
  '++++++++.++++.........',
  '########.####.++++..#.',
  '########.####.##......',
  '########.####.##......',
  '########.####...#.....',
  '########.####.........',
  '########.###.....#....',
];
// 24 / 48: 16×16 content in a 24 grid
const C24 = [
  '+++++++++.++++++',
  '#########.######',
  '#########.######',
  '#########.######',
  '#########.######',
  '#########.######',
  '#########.......',
  '#########.++++++',
  '#########.######',
  '#########.####..',
  '..........####..',
  '++++++.++.......',
  '######.##.++..#.',
  '######.##.#.....',
  '######.##...#...',
  '######.#........',
];
// 20 / 40: 14×14 content in a 20 grid
const C20 = [
  '++++++++.+++++',
  '########.#####',
  '########.#####',
  '########.#####',
  '########.#####',
  '########......',
  '########.+++++',
  '########.#####',
  '########.###..',
  '..............',
  '+++++.++.++..#',
  '#####.##.#....',
  '#####.##...#..',
  '#####.#.......',
];
// 16: 10×10 content in a 16 grid. Four blocks, not six; the bite takes a quarter of the square.
const C16 = [
  '++++++.+++',
  '######.###',
  '######.###',
  '######....',
  '######.++.',
  '######.#..',
  '..........',
  '+++++.+..#',
  '#####.....',
  '####...#..',
];
// top-bar mark: g20's drawing in one colour, 14×14 at 1 px (the old one was 12×11 drawn into 16 px = 1.33 px a cell)
const MARK = C20.map((r) => r.replace(/\+/g, '#'));

const pad = (c, n) => {
  const o = (n - c.length) / 2;
  if (o !== Math.floor(o) || c.some((r) => r.length !== c.length)) throw new Error(`grid ${c.length} does not centre in ${n}`);
  const blank = '.'.repeat(n);
  return [...Array(o).fill(blank), ...c.map((r) => '.'.repeat(o) + r + '.'.repeat(o)), ...Array(o).fill(blank)];
};
const g32 = pad(C32, 32), g24 = pad(C24, 24), g20 = pad(C20, 20), g16 = pad(C16, 16);
const GRIDS = { g32, g24, g20, g16 };
const SIZES = { 16: ['g16', 1], 20: ['g20', 1], 24: ['g24', 1], 32: ['g32', 1], 40: ['g20', 2], 48: ['g24', 2], 64: ['g32', 2], 256: ['g32', 8] };

export const ICON = { g32, g24, g20, g16, mark: MARK, sizes: SIZES, colors: { cyan: CYAN, highlight: HI, plate: PLATE }, plate: { inset: 1 / 16, size: 7 / 8, radius: 0.225 }, glowFrom: 64 };

// ---------- grid → svg ----------
let uid = 0;
function cells(g, k, colors = { '#': CYAN, '+': HI }) {
  let out = '';
  g.forEach((row, y) => {
    let x = 0;
    while (x < row.length) {
      const c = row[x];
      if (c === '.') { x++; continue; }
      let e = x; while (e < row.length && row[e] === c) e++;
      out += `<rect x="${x * k}" y="${y * k}" width="${(e - x) * k}" height="${k}" fill="${colors[c]}"></rect>`;
      x = e;
    }
  });
  return out;
}
// plate at pixel level for the small sizes: a pixel is in when its centre is inside the rounded square
function platePixels(px) {
  const off = px / 16, s = px * 7 / 8, r = s * 0.225;
  let out = '';
  for (let y = 0; y < px; y++) {
    let run = -1;
    for (let x = 0; x <= px; x++) {
      const cx = x + 0.5 - off, cy = y + 0.5 - off;
      let inside = x < px && cx >= 0 && cy >= 0 && cx <= s && cy <= s;
      if (inside) {
        const dx = cx < r ? r - cx : cx > s - r ? cx - (s - r) : 0;
        const dy = cy < r ? r - cy : cy > s - r ? cy - (s - r) : 0;
        inside = dx * dx + dy * dy <= r * r;
      }
      if (inside && run < 0) run = x;
      if (!inside && run >= 0) { out += `<rect x="${run}" y="${y}" width="${x - run}" height="1"></rect>`; run = -1; }
    }
  }
  return out;
}
/** The icon at px, shown `zoom` times larger. */
function icon(px, zoom = 1, grid) {
  const id = `ri${++uid}`;
  const [name, k] = grid ? [null, px / grid.length] : SIZES[px];
  const g = grid ?? GRIDS[name];
  let defs = `<linearGradient id="${id}g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${PLATE[0]}"></stop><stop offset="1" stop-color="${PLATE[1]}"></stop></linearGradient>`;
  let plate;
  if (px >= 128) {
    plate = `<rect x="${px / 16}" y="${px / 16}" width="${px * 7 / 8}" height="${px * 7 / 8}" rx="${px * 7 / 8 * 0.225}" fill="url(#${id}g)"></rect>`;
  } else {
    defs += `<clipPath id="${id}c">${platePixels(px)}</clipPath>`;
    plate = `<rect x="0" y="0" width="${px}" height="${px}" fill="url(#${id}g)" clip-path="url(#${id}c)"></rect>`;
  }
  const glow = px >= 64 ? ` filter="url(#${id}f)"` : '';
  if (glow) defs += `<filter id="${id}f" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="0" stdDeviation="${(0.6 * k).toFixed(2)}" flood-color="${CYAN}" flood-opacity=".55"></feDropShadow></filter>`;
  return `<svg class="r1i-svg" aria-hidden="true" viewBox="0 0 ${px} ${px}" width="${px * zoom}" height="${px * zoom}" shape-rendering="crispEdges"><defs>${defs}</defs>${plate}<g${glow}>${cells(g, k)}</g></svg>`;
}
const markSvg = (zoom = 1) => `<svg class="r1i-svg" aria-hidden="true" viewBox="0 0 14 14" width="${14 * zoom}" height="${14 * zoom}" shape-rendering="crispEdges">${cells(MARK, 1, { '#': 'currentColor' })}</svg>`;

// the 16 px drawing before this round (ex1 I2 g14), for comparison
const OLD16 = ['..............', '..............', '..+++.++++....', '..###.####....', '..###.........', '..###.++++....', '..###.####....', '..............', '..+++.+++.+...', '..###.##.#....', '..###.#.#..#..', '..###.#.......', '............#.', '..............'];
const old16 = (zoom) => {
  const id = `ri${++uid}`;
  return `<svg class="r1i-svg" aria-hidden="true" viewBox="0 0 16 16" width="${16 * zoom}" height="${16 * zoom}" shape-rendering="crispEdges"><defs><linearGradient id="${id}g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${PLATE[0]}"></stop><stop offset="1" stop-color="${PLATE[1]}"></stop></linearGradient><clipPath id="${id}c">${platePixels(16)}</clipPath></defs><rect x="0" y="0" width="16" height="16" fill="url(#${id}g)" clip-path="url(#${id}c)"></rect><g transform="translate(1 1)">${cells(OLD16, 1)}</g></svg>`;
};

// ---------- sheet ----------
const css = `
.r1i .r1i-wrap{position:relative;width:${W}px;height:${H}px;padding:28px 30px;display:flex;flex-direction:column;gap:16px;color:var(--color-text)}
.r1i-top{display:flex;align-items:baseline;gap:18px}
.r1i-top h1{margin:0}
.r1i-top .t-code{color:var(--color-text-3)}
.r1i-row{display:flex;gap:16px;align-items:stretch}
.r1i-row>.pk-mod{flex:1 1 auto}
.r1i .pk-mod-head{margin-bottom:14px}
.r1i-svg{display:block;flex:none}
.r1i-fig{margin:0;display:flex;flex-direction:column;gap:6px;align-items:flex-start}
.r1i-fig figcaption{display:flex;flex-direction:column;color:var(--color-text-3)}
.r1i-fig figcaption b{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text)}
.r1i-fig figcaption span{font:11px/16px var(--font-code)}
.r1i-sizes{display:flex;gap:26px;align-items:flex-end}
.r1i-zoom{display:flex;gap:22px;align-items:flex-end}
.r1i-old{opacity:.55}
.r1i-sep{align-self:stretch;width:0;border-left:1px dotted var(--color-line-strong)}
.r1i-notes{margin:0;padding:0;list-style:none;display:flex;flex-direction:column;gap:8px}
.r1i-notes li{display:grid;grid-template-columns:48px minmax(0,1fr);gap:10px;color:var(--color-text-2)}
.r1i-notes li b{font:900 13px/18px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.r1i-cx{display:grid;grid-template-columns:auto auto;gap:8px 16px;align-content:start}
.r1i-mark-col{width:380px;flex:none}
.r1i-cap{grid-column:1 / -1;color:var(--color-text-3);margin-top:4px}
/* Windows chrome replicas: fixed colours of the real shell, flat (no radius, no shadow) */
.r1i-tb{display:flex;align-items:center;justify-content:center;gap:4px;width:420px;height:48px}
.r1i-tb--d{background:#1C1C1C}.r1i-tb--l{background:#EEEEEE}
.r1i-tb s{display:block;width:24px;height:24px;margin:0 8px;text-decoration:none}
.r1i-tb--d s{background:#4A4A4A}.r1i-tb--l s{background:#C8C8C8}
.r1i-tb .r1i-on{position:relative;width:40px;height:40px;display:flex;align-items:center;justify-content:center}
.r1i-tb--d .r1i-on{background:#2E2E2E}.r1i-tb--l .r1i-on{background:#FBFBFB}
.r1i-tb .r1i-on:after{content:"";position:absolute;left:14px;bottom:2px;width:12px;height:3px}
.r1i-tb--d .r1i-on:after{background:#7FD8E8}.r1i-tb--l .r1i-on:after{background:#00799A}
.r1i-title{display:flex;align-items:center;gap:8px;width:420px;height:32px;padding-left:10px;font:12px/16px "Segoe UI",var(--font-body)}
.r1i-title--d{background:#202020;color:#FFFFFF}.r1i-title--l{background:#F3F3F3;color:#1A1A1A}
.r1i-title .dj-sp{flex:1}
.r1i-title i{display:block;width:46px;height:32px;position:relative}
.r1i-title i:before{content:"";position:absolute;left:18px;top:15px;width:10px;height:1px;background:currentColor}
.r1i-title i.r1i-x:before{display:none}
.r1i-title i.r1i-x svg{position:absolute;left:18px;top:11px}
.r1i-title i.r1i-max:before{top:11px;height:10px;width:10px;background:none;border:1px solid currentColor}
.r1i-desk{display:flex;gap:18px;align-items:flex-start;padding:12px 16px}
.r1i-desk--d{background:#1F2A36;color:#FFFFFF}.r1i-desk--l{background:#DCE3EA;color:#1A1A1A}
.r1i-desk figure{margin:0;width:76px;display:flex;flex-direction:column;align-items:center;gap:4px;font:12px/16px "Segoe UI",var(--font-body)}
.r1i-start{display:flex;gap:6px;padding:10px 12px}
.r1i-start--d{background:#2B2B2B;color:#FFFFFF}.r1i-start--l{background:#F9F9F9;color:#1A1A1A}
.r1i-start figure{margin:0;width:84px;height:84px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:8px;font:12px/16px "Segoe UI",var(--font-body)}
.r1i-start s{display:block;width:32px;height:32px;text-decoration:none}
.r1i-start--d s{background:#4A4A4A}.r1i-start--l s{background:#C8C8C8}
.r1i-bar{display:flex;align-items:center;gap:var(--space-4);height:44px;padding:0 16px;background:var(--color-page)}
.r1i-bar b{font:900 14px/16px var(--font-dots);letter-spacing:.08em}
.r1i-bar .r1i-svg{color:var(--color-text)}
.r1i-mk{display:flex;gap:22px;align-items:flex-end;color:var(--color-text)}
.r1i-mk .r1i-old{color:var(--color-text)}
.r1i-mk .r1i-old svg{display:block;width:72px;height:66px}
`;

const fig = (inner, label, sub) => `<figure class="r1i-fig">${inner}<figcaption><b>${label}</b>${sub ? `<span>${esc(sub)}</span>` : ''}</figcaption></figure>`;
const sub = (px) => { const [g, k] = SIZES[px]; return `${g}×${k}`; };

const sizes = `<section class="pk-mod" aria-label="各尺寸">
<p class="pk-mod-head"><span class="pk-mod-label">SIZES</span><span class="pk-mod-note">原大</span></p>
<div class="r1i-sizes">
${[256, 64, 48, 40, 32, 24, 20, 16].map((px) => fig(icon(px), px, sub(px))).join('\n')}
</div>
</section>`;

const zoom = `<section class="pk-mod" aria-label="放大 6 倍">
<p class="pk-mod-head"><span class="pk-mod-label">×6</span><span class="pk-mod-note">小尺寸都是手画的</span></p>
<div class="r1i-zoom">
${fig(icon(32, 6), '32', 'g32 母版')}
${fig(icon(24, 6), '24', 'g24')}
${fig(icon(20, 6), '20', 'g20')}
${fig(icon(16, 6), '16', 'g16 重画')}
<span class="r1i-sep" aria-hidden="true"></span>
<div class="r1i-old">${fig(old16(6), '16', '上一稿')}</div>
</div>
</section>`;

const tb = (tone) => `<div class="r1i-tb r1i-tb--${tone}" data-nolint=""><s></s><s></s><span class="r1i-on">${icon(24)}</span><s></s><s></s><s></s></div>`;
const title = (tone) => `<div class="r1i-title r1i-title--${tone}" data-nolint="">${icon(16)}<span>DevJanitor</span><span class="dj-sp"></span><i></i><i class="r1i-max"></i><i class="r1i-x"><svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 0L10 10M10 0L0 10" stroke="currentColor" stroke-width="1"></path></svg></i></div>`;
const desk = (tone) => `<div class="r1i-desk r1i-desk--${tone}" data-nolint=""><figure>${icon(48)}<span>DevJanitor</span></figure></div>`;
const start = (tone) => `<div class="r1i-start r1i-start--${tone}" data-nolint=""><figure><s></s><span>设置</span></figure><figure>${icon(32)}<span>DevJanitor</span></figure><figure><s></s><span>终端</span></figure></div>`;

const context = `<section class="pk-mod" aria-label="在 Windows 里">
<p class="pk-mod-head"><span class="pk-mod-label">IN WINDOWS</span><span class="pk-mod-note">100% 缩放</span></p>
<div class="r1i-cx">
${tb('d')}${tb('l')}
${title('d')}${title('l')}
<div style="display:flex;gap:8px">${desk('d')}${start('d')}</div><div style="display:flex;gap:8px">${desk('l')}${start('l')}</div>
<p class="r1i-cap t-small">任务栏 24 · 标题栏 16 · 开始菜单 32 · 桌面快捷方式 48</p>
</div>
</section>`;

const markMod = `<section class="pk-mod r1i-mark-col" aria-label="顶栏的标">
<p class="pk-mod-head"><span class="pk-mod-label">MARK</span><span class="pk-mod-note">单色 · 14 格</span></p>
<div class="r1i-bar">${markSvg()}<b>DEVJANITOR</b></div>
<div class="r1i-mk" style="margin-top:16px">
${fig(markSvg(6), '14', '新 · 1 格 1 像素')}
<span class="r1i-sep" aria-hidden="true"></span>
<div class="r1i-old">${fig(`<span style="display:block;width:72px;height:66px;overflow:hidden">${oldMark()}</span>`, '12×11', '上一稿 · 放进 16')}</div>
</div>
</section>`;

const NOTES = [
  ['GRID', '每个尺寸是一张手画格子的整数倍：16、20、24、32 各画一张，40、48、64、256 是 ×2 或 ×8。'],
  ['16', '重画：四块，右下角缺一个 45° 台阶，飞出两颗点。'],
  ['32', '母版照真的树图排：一大、两中、几小，每块顶上一行亮青。'],
  ['FILL', '图占底板约 4/5，各尺寸一样，正好居中，没有半像素。'],
  ['PLATE', '只有底板有渐变和圆角；64 以下按像素画边。'],
  ['GLOW', '64 以上加淡青光，小的不加。'],
  ['MARK', '顶栏的标 = g20 单色，14 像素一格一点。'],
];
const notes = `<section class="pk-mod" style="width:440px;flex:none" aria-label="为什么这样定">
<p class="pk-mod-head"><span class="pk-mod-label">WHY</span></p>
<ul class="r1i-notes">${NOTES.map(([k, t]) => `<li><b>${k}</b><span class="t-small">${esc(t)}</span></li>`).join('')}</ul>
</section>`;

const body = `<div class="r1i-wrap">
<div class="r1i-top"><h1 class="t-hero">App 图标 · 定稿</h1><span class="t-code">I2 缺角的方块 · 16 20 24 32 40 48 64 256</span></div>
<div class="r1i-row">${sizes}${zoom}</div>
<div class="r1i-row">${context}${markMod}${notes}</div>
</div>`;

const t = '图标 · 定稿';
export default { file: 'R1-Icon.dc.html', title: t, w: W, h: H, html: board({ title: t, w: W, h: H, css, body, rootClass: 'r1i' }) };
