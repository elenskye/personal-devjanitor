// R1 · 磁盘 · 第一次打开：还没扫过。台面上只有几块盘的电平表，勾哪块扫哪块，一个 SCAN。
// The drives' used / total come from the OS (GetDiskFreeSpaceEx) before any scan, so the meters are honest here.
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { DISK, USED, size } from '../lib/data.mjs';

// D: / E: are invented here (data.mjs only knows C:). E: is a removable exFAT stick: no MFT, so the slow walk.
const DRIVES = [
  { l: 'C:', name: DISK.label, fs: DISK.fs, total: DISK.total, used: USED, on: true },
  { l: 'D:', name: 'Data', fs: 'NTFS', total: 931, used: 318, on: false },
  { l: 'E:', name: 'USB', fs: 'exFAT', total: 119, used: 23.4, on: false, usb: true },
];
const N = 40; // blocks per meter

const css = SHELL_CSS + `
.r1f-wrap{position:absolute;left:50%;top:50%;width:920px;transform:translate(-50%,-56%)}
.r1f-mod{padding:var(--space-7) var(--space-10) var(--space-9)}
.r1f-drv{display:grid;grid-template-columns:16px 64px 132px minmax(0,1fr) 150px;align-items:center;column-gap:var(--space-8);width:100%;padding:var(--space-8) var(--space-6);margin:0;border:0;background:none;clip-path:var(--pk-clip2);text-align:left;font:inherit;color:var(--color-text);cursor:pointer}
.r1f-drv+.r1f-drv{border-top:1px dotted var(--color-line-strong)}
.r1f-drv .pk-check{margin:0}
.r1f-l{font:900 var(--text-num)/1 var(--font-dots);letter-spacing:.04em;color:var(--color-text-3)}
.r1f-drv[aria-checked="true"] .r1f-l{color:var(--color-text)}
.r1f-id{display:flex;flex-direction:column;gap:var(--space-2);min-width:0}
.r1f-id .dj-name{color:var(--color-text-2)}
.r1f-tags{display:flex;gap:var(--space-2)}
.r1f-tags .pk-tag{gap:var(--space-2)}
.r1f-m{display:grid;grid-template-columns:repeat(${N},minmax(0,1fr));gap:3px}
.r1f-m i{display:block;height:26px;background:var(--color-block-off)}
.r1f-m i.is-on{background:var(--color-line-strong)}
.r1f-drv[aria-checked="true"] .r1f-m i.is-on{background:var(--color-cyan-block);box-shadow:var(--shadow-glow-block)}
.r1f-num{display:flex;align-items:baseline;justify-content:flex-end;gap:var(--space-3);white-space:nowrap}
.r1f-num b{font:900 var(--text-count)/1 var(--font-dots);color:var(--color-text-2)}
.r1f-drv[aria-checked="true"] .r1f-num b{color:var(--color-text)}
.r1f-num span{color:var(--color-text-3)}
.r1f-foot{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-9);padding:0 var(--space-6)}
.r1f-hint{display:flex;align-items:center;gap:var(--space-3);font-size:var(--text-small);line-height:18px;color:var(--color-text-3)}
`;

const meter = (d) => {
  const on = Math.round((d.used / d.total) * N);
  return `<span class="r1f-m" aria-hidden="true">${Array.from({ length: N }, (_, i) => `<i${i < on ? ' class="is-on"' : ''}></i>`).join('')}</span>`;
};

const row = (d) => `<button type="button" class="r1f-drv" role="checkbox" aria-checked="${d.on}" aria-label="${d.l} ${esc(d.name)}，已用 ${size(d.used)}，共 ${size(d.total)}">
<span class="pk-check"><i class="pk-i pk-i--check pk-i--12"></i></span>
<span class="r1f-l">${d.l}</span>
<span class="r1f-id"><span class="dj-name">${esc(d.name)}</span><span class="r1f-tags"><em class="pk-tag">${d.fs.toUpperCase()}</em>${d.usb ? '<em class="pk-tag"><i class="pk-i pk-i--clock pk-i--12"></i>SLOW</em>' : ''}</span></span>
${meter(d)}
<span class="r1f-num"><b>${size(d.used)}</b><span class="dj-code">/ ${size(d.total)}</span></span>
</button>`;

const body = `${topBar({ tab: 'DISK', pending: 0, drives: false, right: '' })}
<div class="dj-stage">
<div class="r1f-wrap">
<section class="pk-mod r1f-mod" aria-label="选盘">
<p class="pk-mod-head"><span class="pk-mod-label">DRIVES</span></p>
<div role="group" aria-label="要扫的盘">${DRIVES.map(row).join('')}</div>
<div class="r1f-foot">
<span class="r1f-hint"><i class="pk-i pk-i--shield pk-i--12"></i>Windows 会问一次管理员权限</span>
<span class="dj-sp"></span>
<button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--shield"></i>SCAN</button>
</div>
</section>
</div>
</div>
${strip({ left: '', ask: { focus: false } })}`;

const title = '磁盘 · 第一次打开';
export default { file: 'R1-Disk-First.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1f' }) };
