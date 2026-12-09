// R1 · 设置 · 更新已下好：顶栏出现 UPDATE 1.0.1 小标，ABOUT 里是说明、INSTALL、LATER。其余块和 R1-Set 一样（从 set.mjs 取）。
import { board } from '../lib/board.mjs';
import { W, H, topBar, strip } from '../lib/shell.mjs';
import { css as setCss, agent, look, clean, privacy, rules } from './set.mjs';

const css = setCss + `
.r1t-notes{margin:10px 0 0;padding:8px 10px;background:var(--color-panel-2);color:var(--color-text-2);font-family:var(--font-body);white-space:pre-wrap}
.dj-update{flex:none}
`;

const NOTES = ['清理页：重复文件按修改时间排序', '修了扫描取消后进度条不归零', 'Agent 的提议卡片更紧凑'];
const about = `<section class="pk-mod" aria-label="关于">
<p class="pk-mod-head"><span class="pk-mod-label">ABOUT</span></p>
<div class="r1t-ver"><b>1.0.0</b><span class="dj-code">Windows x64</span></div>
<div class="r1t-line" style="margin-top:12px"><span class="t-small"><b>1.0.1</b> 已下好</span><span class="dj-code r1t-date">2026-12-08</span></div>
<pre class="r1t-notes t-small" tabindex="0" aria-label="更新说明">${NOTES.join('\n')}</pre>
<div class="r1t-line" style="margin-top:12px"><button type="button" class="pk-btn pk-btn--primary pk-btn--sm">INSTALL</button><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm">LATER</button></div>
<p class="r1t-hint t-small" style="margin-top:8px">装完 App 会自己重开</p>
<p class="r1t-hint t-small" style="margin-top:10px">更新来自 GitHub Release，打开 App 时自己查</p>
</section>`;

const mark = '<button type="button" class="pk-chip pk-chip--sm is-on dj-update" aria-label="有新版本 1.0.1，去设置">UPDATE <span class="dj-code">1.0.1</span></button>';
const body = `${topBar({ tab: 'SET', pending: 1, right: mark })}
<div class="dj-stage">
<div class="r1t-col">${agent}${look}</div>
<div class="r1t-col">${clean}</div>
<div class="r1t-col">${privacy}${rules}${about}</div>
</div>
${strip({ left: '', ask: { focus: false } })}`;

const title = '设置 · 更新已下好';
export default { file: 'R1-Set-Update.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1t' }) };
