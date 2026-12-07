// EX1 · 图标：四个 App 图标候选，和 Peck 的 J2 同一家（32 格像素画、青 #00E5FF + 亮青 #A8F6FF、深海渐变底板占 7/8、圆角 22.5%）。
// 每个候选是数据：g32（32 格，256 以上用），g28（28 格，64 / 32 用；不写就从 g32 裁掉四边各 2 格），g14（14 格，16 用，重画的）。
// 字符：'.' 空，'#' 青，'+' 亮青。每个尺寸一格都是整像素；小尺寸的底板也按像素格画（看到的就是真机上的样子）。
import { board, esc } from '../lib/board.mjs';

const W = 1760, H = 950;
const CYAN = '#00E5FF', HI = '#A8F6FF';

const ICONS = [
  {
    code: 'I1', name: '扫帚',
    bet: '一眼就懂「清理」：最直白的工具，扫出去的灰用 Peck 的溶掉。',
    cost: '扫帚是清理软件最常见的图，和别家撞；看不出「磁盘」和 Agent。',
    g32: [
      '................................',
      '................................',
      '................................',
      '....................++..........',
      '....................##..........',
      '....................##..........',
      '...................##...........',
      '...................##...........',
      '...................##...........',
      '..................##............',
      '..................##............',
      '..................##............',
      '.................##.............',
      '.................##.............',
      '.............++++++++++.........',
      '.............++++++++++.........',
      '.............##########.........',
      '............############........',
      '............############........',
      '...........####.####.####.......',
      '...........####.####.####.......',
      '......#...##.##.####.##.##......',
      '..........##.##.####.##.##......',
      '....#....###.##.##.#.##.###.....',
      '.......#.###.##.##.#.##.###.....',
      '.........#.#.#..#..#..#.#.#.....',
      '.....#..........................',
      '........#.......................',
      '................................',
      '................................',
      '................................',
      '................................',
    ],
    g14: [
      '..............',
      '..........+...',
      '..........#...',
      '.........#....',
      '.........#....',
      '........#.....',
      '......++++....',
      '......####....',
      '.....######...',
      '..#..#.##.#...',
      '....##.##.##..',
      '.#..#..#..#...',
      '..............',
      '..............',
    ],
  },
  {
    code: 'I2', name: '缺角的方块',
    bet: '把「磁盘地图」画成一块，右下角正被清走：不靠工具也说清楚是干什么的。',
    cost: '抽象，第一眼可能只看出「方块」；16 像素时缺角只剩两三颗点。',
    g32: [
      '................................',
      '................................',
      '................................',
      '................................',
      '................................',
      '................................',
      '......+++++++++++.++++++++......',
      '......###########.########......',
      '......###########.########......',
      '......###########.########......',
      '......###########.########......',
      '......###########.########......',
      '......###########...............',
      '......###########.++++++++......',
      '......###########.########......',
      '......###########.########......',
      '......###########.########......',
      '................................',
      '......++++++.++++.++++++.+......',
      '......######.####.#####.#.......',
      '......######.####.####.#.#......',
      '......######.####.###.#.........',
      '......######.####.##.#..#.......',
      '......######.####.#.#...........',
      '......######.####..#..#....#....',
      '......######.####.#.............',
      '.........................#......',
      '......................#.........',
      '................................',
      '................................',
      '................................',
      '................................',
    ],
    g14: [
      '..............',
      '..............',
      '..+++.++++....',
      '..###.####....',
      '..###.........',
      '..###.++++....',
      '..###.####....',
      '..............',
      '..+++.+++.+...',
      '..###.##.#....',
      '..###.#.#..#..',
      '..###.#.......',
      '............#.',
      '..............',
    ],
  },
  {
    code: 'I3', name: '小机器人',
    bet: '一个干活的小家伙：说的是「Agent 替你干」，有表情，任务栏里最好认。',
    cost: '机器人是 AI 产品的老套路；看不出磁盘，也不像 Peck 的鸟。',
    g32: [
      '................................',
      '................................',
      '................................',
      '...............++...............',
      '..............++++..............',
      '...............++...............',
      '...............##...............',
      '...............##...............',
      '........++++++++++++++++........',
      '.......##################.......',
      '.......##################.......',
      '.......####..######..####.......',
      '.......####..######..####.......',
      '.......####..######..####.......',
      '.......##################.......',
      '.......#######....#######.......',
      '.......##################.......',
      '........################........',
      '................................',
      '.........##############.........',
      '......##.##############.##......',
      '......##.##############.##......',
      '.........##############.........',
      '.........##############.........',
      '................................',
      '.........#####....#####.........',
      '..........###......###....#.....',
      '........................#..#....',
      '................................',
      '................................',
      '................................',
      '................................',
    ],
    g14: [
      '..............',
      '......++......',
      '......##......',
      '...++++++++...',
      '..##########..',
      '..##.####.##..',
      '..##.####.##..',
      '..##########..',
      '...########...',
      '..............',
      '.#.########.#.',
      '....######....',
      '....##..##....',
      '..............',
    ],
  },
  {
    code: 'I4', name: 'Peck 家的鸟',
    bet: '和 Peck 一家：同一种冠羽和眼睛，换成飞着叼走一块，两个 App 并排时像兄弟。',
    cost: '站主要先认得 Peck 的鸟才读得出关系；16 像素时块和鸟容易粘成一团。',
    g32: [
      '................................',
      '................................',
      '................................',
      '................................',
      '................................',
      '......+.........................',
      '......#++.......................',
      '......##++++....................',
      '.......###++++..................',
      '........#####++.................',
      '.........#######................',
      '..........######.....###........',
      '...........######...##.##.......',
      '.....####...#############.......',
      '......#####################.....',
      '........###############.........',
      '..........############..........',
      '............########............',
      '..............#..#..............',
      '.............++++++.............',
      '.............######.............',
      '.............######.............',
      '.............######.............',
      '.............#.####.............',
      '..............#.#.#.............',
      '.............#...#..............',
      '...............#................',
      '................................',
      '................................',
      '................................',
      '................................',
      '................................',
    ],
    g14: [
      '..............',
      '..+...........',
      '..#++.........',
      '...##++..##...',
      '....####.#.#..',
      '..###########.',
      '....#######...',
      '......#.#.....',
      '.....++++.....',
      '.....####.....',
      '.....#.##.....',
      '......#..#....',
      '..............',
      '..............',
    ],
  },
];

// ---------- grid → svg ----------
let uid = 0;
function check(g, n, code) {
  if (g.length !== n || g.some((r) => r.length !== n)) throw new Error(`${code}: grid must be ${n}×${n} (rows ${g.map((r) => r.length).join(',')})`);
}
const crop28 = (g) => g.slice(2, 30).map((r) => r.slice(2, 30));
function cells(g, scale, ox, oy) {
  let out = '';
  g.forEach((row, y) => {
    let x = 0;
    while (x < row.length) {
      const c = row[x];
      if (c === '.') { x++; continue; }
      let e = x; while (e < row.length && row[e] === c) e++;
      out += `<rect x="${ox + x * scale}" y="${oy + y * scale}" width="${(e - x) * scale}" height="${scale}" fill="${c === '+' ? HI : CYAN}"></rect>`;
      x = e;
    }
  });
  return out;
}
// plate at pixel level: a pixel is in when its centre is inside the rounded square
function platePixels(px) {
  const off = px / 16, size = px * 7 / 8, r = size * 0.225;
  let out = '';
  for (let y = 0; y < px; y++) {
    let run = -1;
    for (let x = 0; x <= px; x++) {
      const cx = x + 0.5 - off, cy = y + 0.5 - off;
      let inside = x < px && cx >= 0 && cy >= 0 && cx <= size && cy <= size;
      if (inside) {
        const dx = cx < r ? r - cx : cx > size - r ? cx - (size - r) : 0;
        const dy = cy < r ? r - cy : cy > size - r ? cy - (size - r) : 0;
        inside = dx * dx + dy * dy <= r * r;
      }
      if (inside && run < 0) run = x;
      if (!inside && run >= 0) { out += `<rect x="${run}" y="${y}" width="${x - run}" height="1"></rect>`; run = -1; }
    }
  }
  return out;
}
/** One icon at px (256, 64, 32, 16), drawn `zoom` times larger on screen. */
function icon(ic, px, zoom = 1) {
  const id = `xi${++uid}`;
  const grad = `<linearGradient id="${id}g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#16214A"></stop><stop offset="1" stop-color="#050816"></stop></linearGradient>`;
  const off = px / 16, size = px * 7 / 8;
  const g = px >= 128 ? ic.g32 : px >= 32 ? (ic.g28 ?? crop28(ic.g32)) : ic.g14;
  const n = g.length, k = size / n;
  let plate, defs = grad;
  if (px >= 128) {
    plate = `<rect x="${off}" y="${off}" width="${size}" height="${size}" rx="${size * 0.225}" fill="url(#${id}g)"></rect>`;
  } else {
    defs += `<clipPath id="${id}c">${platePixels(px)}</clipPath>`;
    plate = `<rect x="0" y="0" width="${px}" height="${px}" fill="url(#${id}g)" clip-path="url(#${id}c)"></rect>`;
  }
  const glow = px >= 64 ? ` filter="url(#${id}f)"` : '';
  if (glow) defs += `<filter id="${id}f" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="0" stdDeviation="${(0.6 * k).toFixed(2)}" flood-color="${CYAN}" flood-opacity=".55"></feDropShadow></filter>`;
  return `<svg class="xi-svg" aria-hidden="true" viewBox="0 0 ${px} ${px}" width="${px * zoom}" height="${px * zoom}" shape-rendering="crispEdges"><defs>${defs}</defs>${plate}<g${glow}>${cells(g, k, off, off)}</g></svg>`;
}

// ---------- board ----------
const css = `
.xi .xi-wrap{padding:30px 40px;display:flex;flex-direction:column;gap:18px;color:var(--color-text)}
.xi-top{display:flex;align-items:baseline;gap:18px}
.xi-top h1{margin:0}
.xi-top p{margin:0;color:var(--color-text-2)}
.xi-row{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:16px}
.xi-mod{display:flex;flex-direction:column;gap:14px}
.xi-mod .pk-mod-head{margin-bottom:0}
.xi-name{margin:0}
.xi-svg{display:block;flex:none}
.xi-hero{display:flex;gap:16px;align-items:flex-start}
.xi-true{display:flex;flex-direction:column;gap:12px;padding-top:4px}
.xi-fig{margin:0;display:flex;flex-direction:column;gap:4px;align-items:flex-start}
.xi-fig figcaption{color:var(--color-text-3)}
.xi-zoom{display:flex;gap:16px;align-items:flex-end;padding-top:12px;border-top:1px dotted var(--color-line-strong)}
.xi-bars{display:flex;flex-direction:column;gap:6px}
.xi-bar{height:48px;display:flex;align-items:center;justify-content:center;gap:8px}
.xi-bar--d{background:#1C1C1C}
.xi-bar--l{background:#F3F3F3}
.xi-bar b{display:block;width:32px;height:32px;flex:none}
.xi-bar--d b{background:#3A3A3A}
.xi-bar--l b{background:#D4D4D4}
.xi-bar .xi-on{position:relative;width:40px;height:44px;display:flex;align-items:center;justify-content:center;flex:none}
.xi-bar--d .xi-on{background:#2E2E2E}
.xi-bar--l .xi-on{background:#E4E4E4}
.xi-dl{margin:0;display:grid;grid-template-columns:44px minmax(0,1fr);gap:6px 10px}
.xi-dl dt{color:var(--color-text-3)}
.xi-dl dd{margin:0;color:var(--color-text-2)}
`;

const bar = (ic, tone) => `<div class="xi-bar xi-bar--${tone}" data-nolint="">
<b></b><b></b><span class="xi-on">${icon(ic, 32)}</span><b></b><b></b>
</div>`;

const mod = (ic) => `<section class="pk-mod xi-mod">
<p class="pk-mod-head"><span class="pk-mod-label">${ic.code}</span></p>
<h2 class="xi-name t-title">${esc(ic.name)}</h2>
<div class="xi-hero">
<figure class="xi-fig">${icon(ic, 256)}<figcaption class="t-code">256</figcaption></figure>
<div class="xi-true">
<figure class="xi-fig">${icon(ic, 64)}<figcaption class="t-code">64</figcaption></figure>
<figure class="xi-fig">${icon(ic, 32)}<figcaption class="t-code">32</figcaption></figure>
<figure class="xi-fig">${icon(ic, 16)}<figcaption class="t-code">16</figcaption></figure>
</div>
</div>
<div class="xi-zoom">
<figure class="xi-fig">${icon(ic, 32, 6)}<figcaption class="t-code">32 ×6</figcaption></figure>
<figure class="xi-fig">${icon(ic, 16, 6)}<figcaption class="t-code">16 ×6</figcaption></figure>
</div>
<div class="xi-bars">${bar(ic, 'd')}${bar(ic, 'l')}</div>
<dl class="xi-dl"><dt class="t-label">BET</dt><dd class="t-body">${esc(ic.bet)}</dd><dt class="t-label">COST</dt><dd class="t-body">${esc(ic.cost)}</dd></dl>
</section>`;

ICONS.forEach((ic) => {
  check(ic.g32, 32, ic.code); check(ic.g14, 14, ic.code);
  if (ic.g28) check(ic.g28, 28, ic.code);
  else if (ic.g32.some((r, y) => /[^.]/.test(y < 2 || y > 29 ? r : r.slice(0, 2) + r.slice(30)))) throw new Error(`${ic.code}: g32 has pixels in the outer 2 cells, the 28-cell crop would lose them; add g28`);
});

const body = `<div class="xi-wrap" style="width:${W}px;height:${H}px">
<div class="xi-top"><h1 class="t-hero">App 图标</h1><p class="t-body">和 Peck 的 J2 同一家：32 格像素、青和亮青、深海底板。小尺寸是重画的。</p></div>
<div class="xi-row">
${ICONS.map(mod).join('\n')}
</div>
</div>`;

export default { file: 'X1-Icon.dc.html', title: '图标 · I1–I4 候选', w: W, h: H, html: board({ title: '图标', w: W, h: H, css, body, rootClass: 'xi' }) };
