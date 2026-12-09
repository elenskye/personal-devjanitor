// R1 · 清理 · 清完了：腾出多少、跳过了什么（在用 / 受保护 / 失败）、C: 前后；下面四类已经按新的情况排好，能接着清。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { size, USED, FREE, DISK } from '../lib/data.mjs';
import { rail, cleanCss, groupHead, itemRow, GROUPS, gsum } from './clean.mjs';

const R = 'r1o';
const MB = (v) => v / 1024;
const [proj, dlg, app, sys] = GROUPS;
const pick = (g, ...names) => g.items.filter((i) => names.includes(i.item ?? i.name));

// the run: the defaults + 用户 Temp, which the owner ticked too
const ran = [...dlg.items, ...pick(proj, 'target', '.venv'), ...pick(sys, '用户 Temp')];
const venv = pick(proj, '.venv')[0];
const SKIP = [
  { tag: 'use', what: 'ml-playground\\.venv', why: 'python.exe', size: venv.size },
  { tag: 'lock', what: 'Temp\\DevJanitor', why: '受保护', size: MB(38) },
  { tag: 'fail', what: 'npm-cache\\_cacache · 3 个文件', why: '拒绝访问', size: MB(12) },
];
const ranSize = ran.reduce((a, i) => a + i.size, 0);
const skipSize = SKIP.reduce((a, s) => a + s.size, 0);
const freed = ranSize - skipSize;
const usedAfter = USED - freed, freeAfter = FREE + freed;

// what one-click lists now (ready for the next run): defaults checked again
// a group with something checked opens; the others stay shut
const npm = pick(dlg, 'npm')[0];
const NEXT = [
  { g: proj, items: proj.items.filter((i) => i.item !== 'target') },
  { g: dlg, items: [{ ...npm, size: MB(12), on: true }] },
  { g: app, items: app.items },
  { g: sys, items: sys.items.filter((i) => i.name !== '用户 Temp') },
].map((n) => ({ ...n, on: n.items.filter((i) => i.on).reduce((a, i) => a + i.size, 0), total: n.items.reduce((a, i) => a + i.size, 0) }));
const nextOn = NEXT.reduce((a, n) => a + n.on, 0);
const nextAll = NEXT.reduce((a, n) => a + n.total, 0);

// C: as blocks, before and after
const N = 48, per = DISK.total / N;
const blocks = (used, gone = 0) => {
  const u = Math.round(used / per), g = Math.round(gone / per);
  return `<span class="r1o-blk" aria-hidden="true">${Array.from({ length: N }, (_, i) => `<i${i < u ? ' class="is-used"' : i < u + g ? ' class="is-gone"' : ''}></i>`).join('')}</span>`;
};

const TAG = {
  use: '<em class="pk-tag">IN USE</em>',
  lock: '<em class="pk-tag"><i class="pk-i pk-i--lock pk-i--12"></i>LOCK</em>',
  fail: '<em class="pk-tag r1o-fail">FAIL</em>',
};
const skipRows = SKIP.map((s) => `<div class="pk-row r1o-skip">${TAG[s.tag]}<span class="pk-row-name">${esc(s.what)}</span><span class="r1o-why${s.tag === 'lock' ? ' dj-name' : ' dj-code'}">${esc(s.why)}</span><span class="dj-code r1o-sz">${size(s.size)}</span></div>`).join('');

// top bar: C: after the run
const meterOn = Math.round((usedAfter / DISK.total) * 12);
const top = topBar({ tab: 'CLEAN', pending: 1 })
  .replace(/(aria-label="C: 已用 )[^"]*"/, `$1${size(usedAfter)}，剩 ${size(freeAfter)}"`)
  .replace(/<span class="dj-meter" aria-hidden="true">.*?<\/span>/, `<span class="dj-meter" aria-hidden="true">${Array.from({ length: 12 }, (_, i) => `<i${i < meterOn ? ' class="is-on"' : ''}></i>`).join('')}</span>`)
  .replace(`<span class="dj-code">${size(FREE)}</span>`, `<span class="dj-code">${size(freeAfter)}</span>`);

const css = SHELL_CSS + cleanCss(R) + `
.r1o .r1o-res{padding:var(--space-7) var(--space-10) var(--space-9)}
.r1o .r1o-res .pk-mod-head{margin-bottom:var(--space-8)}
.r1o .r1o-top{display:grid;grid-template-columns:380px minmax(0,1fr);gap:var(--space-12);align-items:center;padding-bottom:var(--space-10);border-bottom:1px dotted var(--color-line-strong)}
.r1o .r1o-freed{display:flex;align-items:baseline;gap:var(--space-6)}
.r1o .r1o-freed .pk-readout{font-size:54px;line-height:54px;white-space:nowrap}
.r1o .r1o-freed .dj-name{color:var(--color-text-2);font-size:18px;line-height:24px}
.r1o .r1o-disk{display:grid;grid-template-columns:64px minmax(0,1fr) 96px;column-gap:var(--space-8);row-gap:var(--space-5);align-items:center}
.r1o .r1o-disk b{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-3)}
.r1o .r1o-disk .r1o-free{font:900 17px/17px var(--font-dots);color:var(--color-text-2);text-align:right;white-space:nowrap}
.r1o .r1o-disk .r1o-free.is-after{color:var(--color-text)}
.r1o .r1o-blk{display:grid;grid-template-columns:repeat(${N},minmax(0,1fr));gap:2px}
.r1o .r1o-blk i{display:block;height:14px;background:var(--color-block-off)}
.r1o .r1o-blk i.is-used{background:var(--color-line-strong)}
.r1o .r1o-blk i.is-gone{background:var(--color-ok)}
.r1o .r1o-disk .r1o-leg{grid-column:2;display:flex;gap:var(--space-8);color:var(--color-text-3)}
.r1o .r1o-leg span{display:inline-flex;align-items:center;gap:var(--space-3)}
.r1o .r1o-leg i{display:inline-block;width:10px;height:10px}
.r1o .r1o-skips{padding-top:var(--space-8)}
.r1o .r1o-skips-h{display:flex;align-items:baseline;gap:var(--space-4);margin-bottom:var(--space-3)}
.r1o .r1o-skips-h b{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-2)}
.r1o .r1o-skips-h .dj-code{color:var(--color-text-3)}
.r1o .r1o-skip{grid-template-columns:64px 320px minmax(0,1fr) 64px;gap:var(--space-6);height:28px;cursor:default}
.r1o .r1o-skip .pk-tag{justify-self:start;gap:3px}
.r1o .r1o-why{color:var(--color-text-3)}
.r1o .r1o-sz{text-align:right;color:var(--color-text-2)}
.r1o .r1o-fail{background:var(--color-bad-soft);color:var(--color-bad);box-shadow:inset 0 0 0 1px var(--color-bad-line)}
.r1o .r1o-next{display:grid;grid-template-columns:1fr 1fr;gap:var(--space-8);margin-top:var(--space-8);align-items:start}
.r1o .r1o-col{display:flex;flex-direction:column;gap:var(--space-8)}
.r1o .r1o-next .is-shut{padding-bottom:var(--space-7)}
.r1o .r1o-next .is-shut .r1c-ghead{margin-bottom:0}
`;

const result = `<section class="pk-mod r1o-res" aria-label="清理结果">
<p class="pk-mod-head"><span class="pk-mod-label">DONE</span><span class="pk-mod-note dj-code">14:32 · 41 s</span></p>
<div class="r1o-top">
<p class="r1o-freed"><span class="pk-readout pk-readout--done">${size(freed)}</span><span class="dj-name">腾出</span></p>
<div class="r1o-disk" aria-label="C: 可用 ${size(FREE)} 到 ${size(freeAfter)}">
<b>BEFORE</b>${blocks(USED)}<span class="r1o-free">${size(FREE)}</span>
<b>AFTER</b>${blocks(usedAfter, freed)}<span class="r1o-free is-after">${size(freeAfter)}</span>
<span class="r1o-leg t-small"><span><i style="background:var(--color-line-strong)"></i>已用</span><span><i style="background:var(--color-ok)"></i>腾出</span><span><i style="background:var(--color-block-off)"></i>可用</span></span>
</div>
</div>
<div class="r1o-skips">
<p class="r1o-skips-h"><b>SKIPPED</b><span class="dj-code">${SKIP.length} 项 · ${size(skipSize)}</span></p>
<div class="pk-tree">${skipRows}</div>
</div>
</section>`;

const gmod = (n) => `<section class="pk-mod${n.on ? '' : ' is-shut'}" aria-label="${esc(n.g.name)}">${groupHead(n.g, n.on, n.total, { open: n.on > 0 })}${n.on ? `<div class="r1c-rows">${n.items.map(itemRow).join('')}</div>` : ''}</section>`;
const next = `<div class="r1o-next"><div class="r1o-col">${gmod(NEXT[0])}</div><div class="r1o-col">${gmod(NEXT[1])}${gmod(NEXT[2])}${gmod(NEXT[3])}</div></div>`;

const body = `${top}
<div class="dj-stage">
${rail('one', { auto: nextAll })}
<div class="r1c-main">
${result}
${next}
</div>
</div>
${strip({ left: `<span class="r1c-sum"><span class="dj-size">${size(nextOn)}</span><span class="dj-code">2 项 / ${size(nextAll)}</span></span>
<span class="r1c-hard"><i class="pk-i pk-i--bang pk-i--12"></i>直接删</span>
<button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--trash"></i>CLEAN</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm" title="在用的关掉以后，再查一次"><i class="pk-i pk-i--undo pk-i--12"></i>RECHECK</button>`, ask: { focus: false } })}`;

const title = '清理 · 清完了';
export default { file: 'R1-Clean-Done.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: R }) };
