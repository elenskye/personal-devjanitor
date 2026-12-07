// R1 · 磁盘 · 没给管理员权限：UAC 被拒，退回普通遍历（几分钟），走到最后的 Windows 了。
// 读不了的文件夹（System Volume Information 这类）只知道名字、不知道大小，图上没法给它们各画一块：
// 它们和还没走到的部分一起落在一整块斜线的「差额」里（= 已用 − 已数），模块里列出读不了的名字，差额单列一行。
// 不用琥珀：扫描照常在走，没有什么停下来等你；以管理员重扫是可选的下一步。
import { board, esc } from '../lib/board.mjs';
import { W, H, MAP_H, SHELL_CSS, SHORT, topBar, strip } from '../lib/shell.mjs';
import { tm } from '../lib/dj.mjs';
import { ROOT, CATS, USED, find, size, count, sum } from '../lib/data.mjs';

const keep = (node, names, inner = {}) => {
  const children = node.children.filter((c) => names.includes(c.name)).map((c) => (inner[c.name] ? inner[c.name](c) : c));
  return { ...node, children, size: children.reduce((s, c) => s + c.size, 0), files: children.reduce((s, c) => s + c.files, 0) };
};
const CUR = find('Windows', 'System32');
// a plain walk never sees NTFS metadata; System Volume Information is denied without admin
const done = keep(ROOT, ['$Recycle.Bin', 'Program Files', 'Program Files (x86)', 'ProgramData', 'Users', 'pagefile.sys', 'hiberfil.sys', 'swapfile.sys', 'Windows'], {
  Windows: (w) => keep(w, ['assembly', 'Fonts', 'Installer', 'SoftwareDistribution', 'System32']),
});
const GAP = { name: '差额', kind: 'file', size: USED - done.size, cat: 'other', clean: null, path: '?', gap: true };
const PART = { ...done, children: [...done.children, GAP] };
const FRAC = done.size / USED;
const DENIED = ['C:\\System Volume Information', 'C:\\Windows\\CSC'];

const legend = (node) => {
  const cats = CATS.map((c) => ({ ...c, v: sum((n) => n.cat === c.id && !n.gap, node) })).filter((c) => c.v > 0.05);
  const segs = cats.map((c) => `<span style="flex:${c.v.toFixed(2)} 1 0;background:var(--dj-cat-${c.id})"><b class="dj-name" style="font-weight:400">${SHORT[c.id]}</b>${(c.v / USED) * 1290 >= 96 ? `<i>${size(c.v)}</i>` : ''}</span>`).join('');
  return `<div class="dj-legend dj-legend--cat">
<div class="dj-look" role="group" aria-label="树图上色"><button type="button" class="pk-chip pk-chip--sm is-on" aria-pressed="true">TYPE</button><button type="button" class="pk-chip pk-chip--sm" aria-pressed="false">CLEAN</button></div>
<div class="dj-legend-row" aria-label="图例">${segs}<span class="dj-lock r1w-gap" style="flex:${Math.max(GAP.size, 30).toFixed(2)} 1 0"><b class="dj-name" style="font-weight:400">差额</b><i>${size(GAP.size)}</i></span></div>
</div>`;
};

const blocks = (n, frac) => {
  const on = Math.floor(frac * n);
  return `<div class="pk-blocks" style="--pk-n:${n}" aria-hidden="true">${Array.from({ length: n }, (_, i) => (i < on ? `<i class="is-on" style="animation-delay:${(i * 0.07).toFixed(2)}s"></i>` : i === on ? '<i class="is-head"></i>' : '<i></i>')).join('')}</div>`;
};

const css = SHELL_CSS + `
.r1w .dj-tm-b[data-gap]{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock)}
.r1w .dj-tm-b[data-gap] .dj-tm-l{color:var(--color-text-2)}
.r1w .dj-tm-b[data-run]{outline:2px solid var(--color-cyan-line);outline-offset:-2px;z-index:2}
.r1w .dj-legend-row .r1w-gap{color:var(--color-text-2)}
.r1w .dj-float>.pk-mod--run{--pk-edge:var(--color-cyan-line)}
.r1w-mod{width:376px}
.r1w-top{display:flex;align-items:center;gap:var(--space-6);margin-bottom:var(--space-6)}
.r1w-top .pk-state{margin-right:auto}
.r1w-read{display:flex;gap:var(--space-11);margin-top:var(--space-7)}
.r1w-read div{display:flex;flex-direction:column;gap:var(--space-2)}
.r1w-read span{font:900 var(--text-label)/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.r1w-read b{white-space:nowrap;color:var(--color-text);text-shadow:none}
.r1w-at{display:flex;align-items:center;gap:var(--space-3);margin:var(--space-7) 0 0;padding-top:var(--space-6);border-top:1px dotted var(--color-line-strong);color:var(--color-text-2);min-width:0}
.r1w-at .dj-code{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0}
.r1w-list{margin-top:var(--space-6);padding-top:var(--space-5);border-top:1px dotted var(--color-line-strong)}
.r1w-list .pk-row{grid-template-columns:12px minmax(0,1fr) auto;cursor:default}
.r1w-list .pk-row-name{color:var(--color-text-2)}
.r1w-list .pk-row>.dj-code{color:var(--color-text-3)}
.r1w-list .r1w-sum .pk-row-name{color:var(--color-text)}
.r1w-list .r1w-sum>.dj-code{color:var(--color-text)}
.r1w-sw{display:block;width:12px;height:12px}
.r1w-foot{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-6);padding-top:var(--space-6);border-top:1px dotted var(--color-line-strong)}
.r1w-hint{display:flex;align-items:center;gap:var(--space-3);font-size:var(--text-small);line-height:18px;color:var(--color-text-3);white-space:nowrap}
`;

const mod = `<div class="dj-float dj-float--tl"><section class="pk-mod pk-mod--run r1w-mod" aria-label="扫描">
<p class="pk-mod-head"><span class="pk-mod-label">SCAN</span><span class="pk-mod-note dj-code">C: · 普通遍历</span></p>
<div class="r1w-top"><span class="pk-state">RUN</span><b class="pk-readout pk-readout--num">${Math.floor(FRAC * 100)}%</b></div>
${blocks(28, FRAC)}
<div class="r1w-read">
<div><span>FILES</span><b class="pk-readout pk-readout--num">${count(done.files)}</b></div>
<div><span>TIME</span><b class="pk-readout pk-readout--num">03:41</b></div>
</div>
<p class="r1w-at"><i class="pk-i pk-i--folder pk-i--12"></i><span class="dj-code">${esc(CUR.path)}</span><span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--stop"></i>STOP</button></p>
<div class="pk-tree r1w-list" aria-label="读不了">
${DENIED.map((p) => `<div class="pk-row"><i class="pk-i pk-i--lock pk-i--12"></i><span class="pk-row-name dj-code">${esc(p)}</span><span class="dj-code">读不了</span></div>`).join('')}
<div class="pk-row r1w-sum"><span class="r1w-sw dj-lock" aria-hidden="true"></span><span class="pk-row-name dj-name">差额</span><span class="dj-code">${size(GAP.size)}</span></div>
</div>
<div class="r1w-foot">
<span class="r1w-hint"><i class="pk-i pk-i--shield pk-i--12"></i>没有管理员权限 · 慢</span>
<span class="dj-sp"></span>
<button type="button" class="pk-btn pk-btn--primary pk-btn--sm"><i class="pk-i pk-i--shield"></i>RESCAN AS ADMIN</button>
</div>
</section></div>`;

const body = `${topBar({ tab: 'DISK', pending: 0, right: '' })}
<div class="dj-stage">${tm(PART, W, MAP_H, { look: 'cat', attrs: (n) => (n.gap ? ' data-gap=""' : n.path === CUR.path ? ' data-run=""' : '') })}</div>
${legend(PART)}
${mod}
${strip({ left: '', ask: { focus: false } })}`;

const title = '磁盘 · 没给管理员权限';
export default { file: 'R1-Disk-Slow.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1w' }) };
