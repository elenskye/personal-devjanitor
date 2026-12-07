// R1 · 清理 · 只列出来的三张清单：重复文件开着（每组至少留一份），大文件、安装包和系统占用在右边。选了的进回收站。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { size } from '../lib/data.mjs';
import { rail, cleanCss, check, DUPES, dupWaste, BIG, PACKS, SYSTEM } from './clean.mjs';

const R = 'r1l';
const picked = DUPES.flatMap((g) => g.copies.filter((c) => c.on).map(() => g.size));
const pickedSize = picked.reduce((a, b) => a + b, 0);

const dupGroup = (g) => {
  const n = g.copies.length, on = g.copies.filter((c) => c.on).length;
  // keep at least one: when only one copy is left unchecked it is locked as KEEP
  const lastLeft = on === n - 1;
  const rows = g.copies.map((c) => {
    const keep = lastLeft && !c.on;
    return `<button type="button" class="r1l-copy${keep ? ' is-keep' : ''}" role="checkbox" aria-checked="${!!c.on}"${keep ? ' aria-disabled="true"' : ''}>${check(c.on ? 'on' : 'off')}<span class="dj-code r1l-dir">${esc(c.dir)}\\</span><span class="dj-code r1l-t">${c.t}</span><span class="r1l-keep">${keep ? '<em class="pk-tag"><i class="pk-i pk-i--lock pk-i--12"></i>KEEP</em>' : ''}</span></button>`;
  }).join('');
  return `<div class="r1l-dg">
<p class="r1l-dh"><i class="pk-i pk-i--file pk-i--12"></i><span class="dj-code r1l-dn">${esc(g.name)}</span><span class="dj-code r1l-each">${size(g.size)}</span><b class="r1l-x">×${n}</b><span class="dj-sp"></span>${on ? `<span class="dj-code r1l-free">${size(g.size * on)}</span>` : ''}</p>
${rows}
</div>`;
};

const expand = (zh) => `<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="展开${zh}"><i class="pk-i pk-i--expand"></i></button>`;

const bigRows = BIG.rows.map((r) => `<div class="pk-row r1l-r"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name"><em>${esc(r.dir)}\\</em>${esc(r.name)}</span><span class="r1l-age${r.old ? ' is-old' : ''}">${r.old ? '<i class="pk-i pk-i--clock pk-i--12"></i>' : ''}<span class="dj-code">${r.age}</span></span><span class="dj-code r1l-sz">${size(r.size)}</span></div>`).join('');
const packRows = PACKS.rows.map((r) => `<div class="pk-row r1l-r r1l-r--2"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name">${r.dir ? `<em>${esc(r.dir)}\\</em>` : ''}${esc(r.name)}</span><span class="dj-code r1l-sz">${size(r.size)}</span></div>`).join('');
const sysRows = SYSTEM.map((s) => s.size > 0
  ? `<div class="pk-row r1l-r r1l-r--sys"><i class="pk-i pk-i--${s.code ? 'file' : 'folder'} pk-i--12"></i><span class="r1l-sn">${s.code ? `<span class="dj-code">${esc(s.name)}</span>` : `<span class="dj-name">${esc(s.name)}</span>`}</span><span class="dj-code r1l-sz">${size(s.size)}</span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square r1l-ask" aria-label="把 ${esc(s.name)} 交给 Agent"><i class="pk-i pk-i--chat"></i></button></div>`
  : `<div class="pk-row r1l-r r1l-r--sys is-none"><i class="pk-i pk-i--file pk-i--12"></i><span class="r1l-sn"><span class="dj-code">${esc(s.name)}</span></span><span class="dj-code r1l-sz">—</span><span></span></div>`).join('');

const css = SHELL_CSS + cleanCss(R) + `
.r1l .r1l-grid{display:grid;grid-template-columns:minmax(0,1fr) 452px;gap:var(--space-8);height:100%}
.r1l .r1l-side{display:flex;flex-direction:column;gap:var(--space-8);min-height:0}
.r1l .r1l-dupes{height:100%;overflow:hidden}
.r1l .r1l-head-n{display:flex;align-items:baseline;gap:var(--space-3);margin-left:auto}
.r1l .r1l-head-n b{font:900 17px/17px var(--font-dots);color:var(--color-text)}
.r1l .pk-mod-head .dj-name{color:var(--color-text-3)}
.r1l .pk-mod-head .dj-code{color:var(--color-text-3)}
/* duplicate groups */
.r1l .r1l-dg{padding:var(--space-5) 0 var(--space-6);border-top:1px dotted var(--color-line-strong)}
.r1l .r1l-dg:first-of-type{border-top:0;padding-top:0}
.r1l .r1l-dh{display:flex;align-items:center;gap:var(--space-4);height:26px;padding:0 var(--space-4);color:var(--color-text-3)}
.r1l .r1l-dn{color:var(--color-text)}
.r1l .r1l-each{color:var(--color-text-2)}
.r1l .r1l-x{font:900 14px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-2)}
.r1l .r1l-free{color:var(--color-bad)}
.r1l .r1l-copy{display:grid;grid-template-columns:16px minmax(0,1fr) 84px 64px;column-gap:var(--space-6);align-items:center;width:100%;height:30px;padding:0 var(--space-4) 0 var(--space-10);margin:0;border:0;background:none;clip-path:var(--pk-clip2);text-align:left;font:inherit;color:inherit;cursor:pointer}
.r1l .r1l-copy .pk-check{margin-top:0}
.r1l .r1l-dir{color:var(--color-text-2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1l .r1l-copy[aria-checked="true"] .r1l-dir{color:var(--color-text)}
.r1l .r1l-t{color:var(--color-text-3);text-align:right}
.r1l .r1l-keep{display:flex;justify-content:flex-end}
.r1l .r1l-keep .pk-tag{height:17px;padding:0 5px;gap:3px;font-size:12px}
.r1l .r1l-copy.is-keep{cursor:not-allowed}
.r1l .r1l-copy.is-keep .pk-check{background:var(--color-line)}
.r1l .r1l-copy.is-keep .pk-check:before{background:var(--color-panel-2)}
/* side previews */
.r1l .r1l-side .pk-mod{padding-bottom:var(--space-6)}
.r1l .r1l-side .pk-mod-head{margin-bottom:var(--space-3)}
.r1l .r1l-r{grid-template-columns:12px minmax(0,1fr) 72px 56px;height:28px;cursor:default}
.r1l .r1l-r--2{grid-template-columns:12px minmax(0,1fr) 56px}
.r1l .r1l-r--sys{grid-template-columns:12px minmax(0,1fr) 56px 26px;height:32px}
.r1l .pk-row-name em{font-style:normal;color:var(--color-text-3)}
.r1l .r1l-sz{text-align:right;color:var(--color-text);white-space:nowrap}
.r1l .r1l-age{display:flex;align-items:center;justify-content:flex-end;gap:var(--space-2);color:var(--color-text-3);white-space:nowrap}
.r1l .r1l-age.is-old{color:var(--color-text)}
.r1l .r1l-age.is-old .pk-i{color:var(--color-text)}
.r1l .r1l-sn{min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1l .r1l-sn .dj-name{color:var(--color-text)}
.r1l .r1l-sn .dj-code{color:var(--color-text)}
.r1l .r1l-ask{justify-self:end}
.r1l .is-none .r1l-sn .dj-code,.r1l .is-none .r1l-sz{color:var(--color-text-3)}
.r1l .r1l-more{display:block;padding:var(--space-2) var(--space-4) 0 26px;color:var(--color-text-3)}
`;

const body = `${topBar({ tab: 'CLEAN', pending: 1 })}
<div class="dj-stage">
${rail('dupes')}
<div class="r1c-main"><div class="r1l-grid">
<section class="pk-mod r1l-dupes" aria-label="重复文件">
<p class="pk-mod-head"><span class="pk-mod-label">DUPES</span><span class="dj-name">重复文件</span><span class="r1l-head-n"><span class="dj-code">${DUPES.length} 组 · 多占</span><b>${size(dupWaste)}</b></span></p>
${DUPES.map(dupGroup).join('')}
</section>
<div class="r1l-side">
<section class="pk-mod" aria-label="大文件">
<p class="pk-mod-head"><span class="pk-mod-label">BIG</span><span class="dj-name">大文件</span><span class="pk-mod-note dj-code">${BIG.count} 个 · ${size(BIG.total)}</span>${expand('大文件')}</p>
<div class="pk-tree">${bigRows}</div>
</section>
<section class="pk-mod" aria-label="安装包和压缩包">
<p class="pk-mod-head"><span class="pk-mod-label">INSTALLERS</span><span class="dj-code">~\\Downloads</span><span class="pk-mod-note dj-code">${PACKS.count} 个 · ${size(PACKS.total)}</span>${expand('安装包和压缩包')}</p>
<div class="pk-tree">${packRows}</div>
</section>
<section class="pk-mod" aria-label="系统占用">
<p class="pk-mod-head"><span class="pk-mod-label">SYSTEM</span><span class="dj-name">系统占用</span><span class="pk-mod-note"></span>${expand('系统占用')}</p>
<div class="pk-tree">${sysRows}</div>
</section>
</div>
</div></div>
</div>
${strip({ left: `<i class="pk-i pk-i--file dj-sel-ico"></i><span class="r1c-sum"><span class="dj-size">${size(pickedSize)}</span><span class="dj-code">${picked.length} 个文件</span></span>
<span class="dj-acts"><button type="button" class="pk-btn pk-btn--danger pk-btn--sm"><i class="pk-i pk-i--trash"></i>RECYCLE</button></span>`, ask: { focus: false } })}`;

const title = '清理 · 大文件、重复、安装包';
export default { file: 'R1-Clean-Lists.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: R }) };
