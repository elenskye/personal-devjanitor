// R1 · 磁盘 · 正在扫：MFT 读到一半。图按「已用」铺开：数完的顶层文件夹照常上色，正在数的描一圈青，
// 还没数到的那一块是一整块空着的「未扫」，大小 = 这块盘的已用 − 已经数到的（已用开扫前就知道）。
// 同一张图对 MFT（几秒）和普通遍历（几分钟）都成立：进度 = 已数 / 已用。
import { board, esc } from '../lib/board.mjs';
import { W, H, MAP_H, SHELL_CSS, SHORT, topBar, strip } from '../lib/shell.mjs';
import { tm } from '../lib/dj.mjs';
import { ROOT, CATS, USED, find, size, count, sum } from '../lib/data.mjs';

// ---- partial tree: keep only what has been counted so far (sizes recomputed) ----
const keep = (node, names, inner = {}) => {
  const children = node.children.filter((c) => names.includes(c.name)).map((c) => (inner[c.name] ? inner[c.name](c) : c));
  return { ...node, children, size: children.reduce((s, c) => s + c.size, 0), files: children.reduce((s, c) => s + c.files, 0) };
};
const CUR = find('Users', 'me', 'Projects', 'old-experiments');
const done = keep(ROOT, ['$Recycle.Bin', 'Program Files', 'Program Files (x86)', 'ProgramData', 'System Volume Information', 'NTFS 元数据', 'pagefile.sys', 'hiberfil.sys', 'swapfile.sys', 'Users'], {
  Users: (u) => keep(u, ['me'], {
    me: (m) => keep(m, ['.cargo', '.gradle', '.nuget', '.rustup', '.vscode', 'AppData', 'Desktop', 'Documents', 'Downloads', 'Pictures', 'Projects'], {
      Projects: (p) => keep(p, ['ml-playground', 'notes-sync', 'old-experiments']),
    }),
  }),
});
const COUNTED = done.size;
const TODO = { name: '未扫', kind: 'file', size: USED - COUNTED, cat: 'other', clean: null, path: '?', todo: true };
const PART = { ...done, children: [...done.children, TODO] };
const FRAC = COUNTED / USED;

// ---- legend for a partial tree (shell's legendBar always sums the whole drive) ----
const legend = (node) => {
  const cats = CATS.map((c) => ({ ...c, v: sum((n) => n.cat === c.id && !n.todo, node) })).filter((c) => c.v > 0.05);
  const segs = cats.map((c) => `<span style="flex:${c.v.toFixed(2)} 1 0;background:var(--dj-cat-${c.id})"><b class="dj-name" style="font-weight:400">${SHORT[c.id]}</b>${(c.v / USED) * 1290 >= 96 ? `<i>${size(c.v)}</i>` : ''}</span>`).join('');
  return `<div class="dj-legend dj-legend--cat">
<div class="dj-look" role="group" aria-label="树图上色"><button type="button" class="pk-chip pk-chip--sm is-on" aria-pressed="true">TYPE</button><button type="button" class="pk-chip pk-chip--sm" aria-pressed="false">CLEAN</button></div>
<div class="dj-legend-row" aria-label="图例">${segs}<span class="r1n-todo" style="flex:${TODO.size.toFixed(2)} 1 0"><b class="dj-name" style="font-weight:400">未扫</b><i>${size(TODO.size)}</i></span></div>
</div>`;
};

const blocks = (n, frac) => {
  const on = Math.floor(frac * n);
  return `<div class="pk-blocks" style="--pk-n:${n}" aria-hidden="true">${Array.from({ length: n }, (_, i) => (i < on ? `<i class="is-on" style="animation-delay:${(i * 0.07).toFixed(2)}s"></i>` : i === on ? '<i class="is-head"></i>' : '<i></i>')).join('')}</div>`;
};

const css = SHELL_CSS + `
.r1n .dj-tm-b[data-todo]{background:transparent;outline:1px dotted var(--color-line-strong);outline-offset:-1px}
.r1n .dj-tm-b[data-todo] .dj-tm-l{color:var(--color-text-3)}
.r1n .dj-tm-b[data-run]{outline:2px solid var(--color-cyan-line);outline-offset:-2px;z-index:2}
.r1n .dj-legend-row .r1n-todo{background:transparent;outline:1px dotted var(--color-line-strong);outline-offset:-1px;color:var(--color-text-3)}
.r1n .dj-float>.pk-mod--run{--pk-edge:var(--color-cyan-line)}
.r1n-mod{width:360px}
.r1n-top{display:flex;align-items:center;gap:var(--space-6);margin-bottom:var(--space-6)}
.r1n-top .pk-state{margin-right:auto}
.r1n-read{display:flex;gap:var(--space-10);margin-top:var(--space-7)}
.r1n-read div{display:flex;flex-direction:column;gap:var(--space-2)}
.r1n-read span{font:900 var(--text-label)/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.r1n-at{display:flex;align-items:center;gap:var(--space-3);margin-top:var(--space-6);padding-top:var(--space-5);border-top:1px dotted var(--color-line-strong);color:var(--color-text-2);min-width:0}
.r1n-at .dj-code{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0}
`;

const mod = `<div class="dj-float dj-float--tl"><section class="pk-mod pk-mod--run r1n-mod" aria-label="扫描">
<p class="pk-mod-head"><span class="pk-mod-label">SCAN</span><span class="pk-mod-note dj-code">C: · MFT</span></p>
<div class="r1n-top"><span class="pk-state">RUN</span><b class="pk-readout pk-readout--num">${Math.round(FRAC * 100)}%</b></div>
${blocks(28, FRAC)}
<div class="r1n-read">
<div><span>FILES</span><b class="pk-readout pk-readout--num" style="color:var(--color-text);text-shadow:none">${count(done.files)}</b></div>
<div><span>TIME</span><b class="pk-readout pk-readout--num" style="color:var(--color-text);text-shadow:none">1.6 s</b></div>
<span class="dj-sp"></span>
<button type="button" class="pk-btn" style="align-self:flex-end"><i class="pk-i pk-i--stop"></i>STOP</button>
</div>
<p class="r1n-at"><i class="pk-i pk-i--folder pk-i--12"></i><span class="dj-code">${esc(CUR.path)}</span></p>
</section></div>`;

const body = `${topBar({ tab: 'DISK', pending: 0, right: '' })}
<div class="dj-stage">${tm(PART, W, MAP_H, { look: 'cat', attrs: (n) => (n.todo ? ' data-todo=""' : n.path === CUR.path ? ' data-run=""' : '') })}</div>
${legend(PART)}
${mod}
${strip({ left: '', ask: { focus: false } })}`;

const title = '磁盘 · 正在扫';
export default { file: 'R1-Disk-Scan.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1n' }) };
