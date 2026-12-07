// R1 · 磁盘 · 扫描出错：重扫 C: 到 61% 时扫描助手退出了（崩了 / 被杀软杀了，管道断开）。
// 上一次（3 天前）的图还在，褪色表示旧了；顶栏右端写它是几天前的。红边模块在扫描模块的老位置，一句话 + 技术细节 + RETRY。
// RETRY 带盾牌：助手没了，重起要再过一次 UAC。
import { board } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip } from '../lib/shell.mjs';
import { ROOT, count } from '../lib/data.mjs';

const AT = 0.61;
const blocks = (n, frac) => {
  const on = Math.floor(frac * n);
  return `<div class="pk-blocks pk-blocks--still r1e-dead" style="--pk-n:${n}" aria-hidden="true">${Array.from({ length: n }, (_, i) => `<i${i < on ? ' class="is-on"' : i === on ? ' class="r1e-stop"' : ''}></i>`).join('')}</div>`;
};

const css = SHELL_CSS + `
.r1e .r1e-old{filter:saturate(.25);opacity:.5}
.r1e .dj-legend-row{filter:saturate(.25);opacity:.5}
.r1e .dj-float>.pk-mod--err{--pk-edge:var(--color-bad-line)}
.r1e-mod{width:376px}
.r1e-top{display:flex;align-items:center;gap:var(--space-6);margin-bottom:var(--space-6)}
.r1e-top .pk-state{margin-right:auto}
.r1e-top b{font:900 var(--text-num)/1 var(--font-dots);color:var(--color-text-3)}
.r1e-dead i.is-on{background:var(--color-line-strong);box-shadow:none}
.r1e-dead i.r1e-stop{background:var(--color-bad);box-shadow:none}
.r1e-what{display:flex;align-items:center;gap:var(--space-4);margin:var(--space-8) 0 var(--space-5);color:var(--color-bad)}
.r1e-what .dj-name{color:var(--color-text)}
.r1e-log{margin:0;padding:var(--space-5) var(--space-6);background:var(--color-panel-2);clip-path:var(--pk-clip2);font:11px/18px var(--font-code);color:var(--color-text-2);white-space:pre}
.r1e-foot{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-7)}
.r1e-age{display:flex;align-items:center;gap:var(--space-3);color:var(--color-text-2);white-space:nowrap}
`;

const log = ['devjanitor.exe --scan-helper C:', 'exit 0xC0000005 · 00:01.5', 'pipe closed · C:\\Windows\\WinSxS'].join('\n');

const mod = `<div class="dj-float dj-float--tl"><section class="pk-mod pk-mod--err r1e-mod" aria-label="扫描出错">
<p class="pk-mod-head"><span class="pk-mod-label">SCAN</span><span class="pk-mod-note dj-code">C: · MFT</span></p>
<div class="r1e-top"><span class="pk-state pk-state--err">ERROR</span><b>${Math.round(AT * 100)}%</b></div>
${blocks(28, AT)}
<p class="r1e-what"><i class="pk-i pk-i--bang"></i><span class="dj-name">扫描助手中途退出了</span></p>
<pre class="r1e-log">${log}</pre>
<div class="r1e-foot">
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--file"></i>COPY</button>
<span class="dj-sp"></span>
<button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--shield"></i>RETRY</button>
</div>
</section></div>`;

const right = `<span class="r1e-age dj-code"><i class="pk-i pk-i--clock pk-i--12"></i>3 天前 · ${count(ROOT.files)}</span>`;

const body = `${topBar({ tab: 'DISK', pending: 1, right })}
${mapStage(undefined, { extraClass: 'r1e-old' })}
${mod}
${strip({ left: '', ask: { focus: false } })}`;

const title = '磁盘 · 扫描出错';
export default { file: 'R1-Disk-Error.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1e' }) };
