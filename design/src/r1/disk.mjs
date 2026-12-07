// R1 · 磁盘：扫完了，选中 notes-sync\target，文件树开着，Agent 有一张卡等你。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, treePanel, agentPanel } from '../lib/shell.mjs';
import { size, find, sum } from '../lib/data.mjs';

const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';
const sel = find('Users', 'me', 'Projects', 'notes-sync', 'target');
const iso = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
const old = find('Users', 'me', 'Projects', 'old-experiments');
const auto = sum((n) => n.clean === 'auto');

const css = SHELL_CSS + `
.r1d-ask{display:flex;align-items:center;gap:var(--space-4);color:var(--color-text-3);margin-bottom:var(--space-4)}
.r1d-ask .pk-prompt{margin:0}
.r1d-ask .dj-name{color:var(--color-text-2)}
.r1d-ans{display:flex;align-items:baseline;gap:var(--space-4);margin-bottom:var(--space-3)}
.r1d-ans b{font:900 26px/26px var(--font-dots);color:var(--color-text)}
.r1d-ans span{color:var(--color-text-2)}
.r1d-body{font-size:12.5px;line-height:19px;color:var(--color-text-2);margin:0}
.r1d-body code{font:11px/18px var(--font-code);color:var(--color-text)}
.r1d-card{margin-top:var(--space-7);padding-top:var(--space-7);border-top:1px dotted var(--color-line-strong)}
.r1d-card-head{display:flex;align-items:center;gap:var(--space-5);margin-bottom:var(--space-4)}
.r1d-ico{display:flex;align-items:center;justify-content:center;width:26px;height:26px;flex:none;clip-path:var(--pk-clip2);background:var(--color-warn-soft);color:var(--color-warn)}
.r1d-card-head .dj-name{flex:1}
.r1d-card-head b{font:900 17px/17px var(--font-dots);color:var(--color-text)}
.r1d-card .pk-row{grid-template-columns:12px minmax(0,1fr) auto;cursor:default}
.r1d-card .pk-row-name em{font-style:normal;color:var(--color-text-3)}
.r1d-card .pk-row>.dj-code{color:var(--color-text-2)}
.r1d-foot{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-6)}
`;

const agent = agentPanel({ wait: true, note: '等你', body: `
<p class="r1d-ask"><span class="pk-prompt">›</span><span class="dj-name">C 盘还能腾出多少</span></p>
<p class="r1d-ans"><b>${size(auto)}</b><span class="dj-name">一键能清</span></p>
<p class="r1d-body">大头是 <code>notes-sync\\target</code>。这两样像是用不上了：</p>
<div class="r1d-card">
<div class="r1d-card-head"><span class="r1d-ico"><i class="pk-i pk-i--trash"></i></span><span class="dj-name">移到回收站</span><b>${size(iso.size + old.size)}</b></div>
<div class="pk-tree">
<div class="pk-row"><i class="pk-i pk-i--file pk-i--12"></i><span class="pk-row-name"><em>Downloads\\</em>${esc(iso.name)}</span><span class="dj-code">${size(iso.size)}</span></div>
<div class="pk-row"><i class="pk-i pk-i--folder pk-i--12"></i><span class="pk-row-name"><em>Projects\\</em>${esc(old.name)}</span><span class="dj-code">${size(old.size)}</span></div>
</div>
<div class="r1d-foot"><button type="button" class="pk-btn pk-btn--ghost">SKIP</button><span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--check"></i>APPROVE</button></div>
</div>` });

const body = `${topBar({ tab: 'DISK', pending: 1 })}
${mapStage(undefined, { selected: [SEL] })}
${treePanel({ expanded: ['C:\\Users', 'C:\\Users\\me', 'C:\\Users\\me\\Projects', 'C:\\Users\\me\\Projects\\notes-sync'], selected: SEL })}
${agent}
${strip({ left: selection(sel, SEL), ask: { ctx: 'TARGET' } })}`;

const title = '磁盘 · 扫完，选中一个文件夹';
export default { file: 'R1-Disk.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1d' }) };
