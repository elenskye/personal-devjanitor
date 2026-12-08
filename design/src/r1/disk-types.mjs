// R1 · 磁盘 · 类型：图例条里的「影音」点开，上面浮出这一类的扩展名（EXT · SIZE · % · FILES）；点一个，图上只亮这个扩展名的文件，别的压暗（和搜索同一个画法）。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, treePanel, panelTab } from '../lib/shell.mjs';
import { ROOT, CATS, size, pct, count, find, sum } from '../lib/data.mjs';

const media = sum((n) => n.cat === 'media');
const VIDEO = ['视频', 'Videos'];

// .mp4 = about 6 in 10 of the grains inside the video folders (deterministic, by size)
const lit = new Set();
const videos = [];
let mp4Bytes = 0;
(function walk(n) {
  if (n.children) return n.children.forEach(walk);
  if (n.grains && n.cat === 'media' && VIDEO.includes(n.name)) {
    videos.push(n);
    for (const g of n.grains) if ((Math.floor(g.size * 1e6) % 100) < 62) { lit.add(g); mp4Bytes += g.size; }
  }
})(ROOT);
const videoBytes = videos.reduce((s, n) => s + n.size, 0);
const videoFiles = videos.reduce((s, n) => s + n.files, 0);
const picBytes = media - videoBytes;
const picFiles = Math.round(picBytes * 520);
const rest = videoBytes - mp4Bytes;
// ext → [bytes, files]
const rows = [
  ['.mp4', mp4Bytes, Math.round(videoFiles * 0.5)],
  ['.jpg', picBytes * 0.47, Math.round(picFiles * 0.48)],
  ['.mov', rest * 0.68, Math.round(videoFiles * 0.34)],
  ['.png', picBytes * 0.27, Math.round(picFiles * 0.3)],
  ['.heic', picBytes * 0.17, Math.round(picFiles * 0.12)],
  ['.mkv', rest * 0.32, Math.round(videoFiles * 0.16)],
  ['.gif', picBytes * 0.05, Math.round(picFiles * 0.06)],
  ['.webp', picBytes * 0.04, Math.round(picFiles * 0.04)],
].sort((a, b) => b[1] - a[1]);
const SELECTED = '.mp4';

// where the 影音 segment starts in the legend row (row = 1440 − the TYPE/CLEAN group, ~131 px)
const ROW_X = 131, ROW_W = W - ROW_X;
const all = CATS.reduce((a, c) => a + sum((n) => n.cat === c.id), 0);
const before = CATS.slice(0, CATS.findIndex((c) => c.id === 'media')).reduce((a, c) => a + sum((n) => n.cat === c.id), 0);
const left = Math.round(Math.min(ROW_X + (before / all) * ROW_W, W - 420 - 8));

const css = SHELL_CSS + `
/* map: only the lit extension keeps its colour; the rest sinks back (as on R1-Disk-Search) */
.r1t .dj-tm-leaf{opacity:.22}
.r1t .dj-tm [data-hit],.r1t .dj-tm [data-hit] .dj-tm-leaf{opacity:1}
.r1t .dj-tm-h{opacity:.55}
.r1t .dj-legend-row span[title^="影音"]{box-shadow:inset 0 -2px 0 var(--color-text)}
.r1t .dj-legend-row span{opacity:.5}.r1t .dj-legend-row span[title^="影音"]{opacity:1}
`;

const map = mapStage(undefined, { look: 'cat', attrs: (n) => (lit.has(n) ? ' data-hit=""' : '') })
  .replace('>CLEAN</button>', `>CLEAN</button><button type="button" class="pk-chip pk-chip--sm is-on dj-litchip" aria-label="不再点亮 ${SELECTED}">${SELECTED}<i class="pk-i pk-i--x pk-i--12"></i></button>`);

const pop = `<div class="dj-float dj-pop" style="left:${left}px" role="dialog" aria-label="影音图片的扩展名"><section class="pk-mod dj-pop-mod">
<p class="pk-mod-head"><span class="pk-mod-label">TYPES</span><span class="dj-sw" style="background:var(--dj-cat-media);margin-left:2px"></span><span class="pk-mod-note dj-name">影音图片</span></p>
<div class="dj-ghead dj-pop-gh"><span>EXT</span><span>SIZE</span><span>%</span><span>FILES</span></div>
<div class="pk-tree">${rows.map(([e, b, f]) => `<button type="button" class="pk-row dj-pop-row${e === SELECTED ? ' is-on' : ''}"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name">${esc(e)}</span><span class="dj-code">${size(b)}</span><span class="dj-code dj-pc">${pct(b, media)}</span><span class="dj-code dj-pc">${count(f)}</span></button>`).join('')}</div>
</section></div>`;

const vid = find('Users', 'me', 'Videos');
const body = `${topBar({ tab: 'DISK', pending: 1 })}
${map}
${treePanel({ expanded: ['C:\\Users', 'C:\\Users\\me'], max: 14 })}
${panelTab({ corner: 'tr', label: 'AGENT', aria: '展开 Agent', pending: 1 })}
${pop}
${strip({ left: selection(vid, 'C:\\Users\\me\\Videos'), ask: { focus: false } })}`;

const title = '磁盘 · 类型（点开影音）';
export default { file: 'R1-Disk-Types.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1t' }) };
