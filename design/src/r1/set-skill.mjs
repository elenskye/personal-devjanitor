// R1 · 设置 · 改发给 Agent 的说明（SKILL），改了两行还没存；同时右下角浮出「新版本已下好」——更新在任何一页都这样出现。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, STAGE_H, topBar, strip } from '../lib/shell.mjs';

// [text, state]: '' same as default · 'mod' changed · 'add' new line; caret = the line being typed in
const LINES = [
  ['---', ''],
  ['name: devjanitor', ''],
  ['description: 帮我看清 C 盘被什么占了，提议能清的。', ''],
  ['---', ''],
  ['', ''],
  ['# 你是谁', ''],
  ['你是 DevJanitor 里的 Agent。只能提议，我点了才执行。', ''],
  ['', ''],
  ['# 怎么查', ''],
  ['1. 先看扫描结果里最大的几个文件夹，再往里看。', ''],
  ['2. 认不出来的文件夹，用 dir 看一层，再说它是什么。', ''],
  ['3. 只凭名字、路径、大小、时间下结论，不猜文件内容。', ''],
  ['', ''],
  ['# 怎么提议', ''],
  ['- 一张卡片一件事，写清能腾出多少、删了会怎样。', ''],
  ['- 项目的依赖和构建产物：很久没动的才提。', ''],
  ['- 下载文件夹里的安装包：先问我还要不要。', 'mod'],
  ['- Docker、WSL 的虚拟磁盘：给命令卡片，不直接删。', ''],
  ['- 同一类东西常出现，提议加一条一键清理的规则。', ''],
  ['', ''],
  ['# 说话', ''],
  ['中文，短句。大小写成 6.1 GB 这样。', ''],
  ['先给结论，再给依据', 'add', true],
];

const css = SHELL_CSS + `
.r1u .dj-stage{display:grid;grid-template-columns:minmax(0,1fr) 352px;gap:16px;padding:16px;align-items:start}
.r1u-ed{display:flex;flex-direction:column;height:${STAGE_H - 32}px}
.r1u-ed .pk-mod-head .dj-code{color:var(--color-text-2)}
.r1u-text{flex:1;min-height:0;margin:0 -4px;padding:10px 0;background:var(--color-panel-2);clip-path:var(--pk-clip2);overflow:hidden}
.r1u-ln{display:grid;grid-template-columns:4px 40px minmax(0,1fr);align-items:center;height:22px;font:11px/22px var(--font-code);color:var(--color-text)}
.r1u-ln i{font-style:normal;text-align:right;padding-right:14px;color:var(--color-text-3)}
.r1u-ln--mod:before,.r1u-ln--add:before{content:"";display:block;height:22px;background:var(--color-ok)}
.r1u-ln:not(.r1u-ln--mod):not(.r1u-ln--add):before{content:""}
.r1u-ln--h{color:var(--color-cyan-text)}
.r1u-ln .pk-caret{display:inline-block;vertical-align:middle;margin-left:1px}
.r1u-foot{display:flex;align-items:center;gap:8px;margin-top:14px}
.r1u-fix .pk-mod-head{margin-bottom:8px}
.r1u-fix ul{margin:0;padding:0;list-style:none}
.r1u-fix li{display:flex;align-items:center;gap:8px;min-height:30px;border-top:1px dotted var(--color-line-strong);color:var(--color-text-2)}
.r1u-fix li:first-child{border-top:0}
.r1u-fix li .pk-i{color:var(--color-text-3)}
.r1u-hint{margin:10px 0 0;color:var(--color-text-3)}
/* update notice: floats bottom-right on any page */
.r1u-up{position:absolute;right:8px;bottom:64px;z-index:6;padding:4px;background:var(--color-page);clip-path:var(--pk-clip)}
.r1u-up>.pk-mod{--pk-edge:var(--color-line-strong);width:352px}
.r1u-up-v{display:flex;align-items:baseline;gap:10px;margin:2px 0 4px}
.r1u-up-v b{font:900 26px/26px var(--font-dots);color:var(--color-text)}
.r1u-up-v .dj-code{color:var(--color-text-3)}
.r1u-up-foot{display:flex;align-items:center;gap:8px;margin-top:12px}
`;

const lines = LINES.map(([t, st, caret], i) => `<div class="r1u-ln${st ? ` r1u-ln--${st}` : ''}${t.startsWith('#') || t === '---' ? ' r1u-ln--h' : ''}"><i>${i + 1}</i><span>${esc(t)}${caret ? '<i class="pk-caret"></i>' : ''}</span></div>`).join('\n');

const editor = `<section class="pk-mod r1u-ed" aria-label="发给 Agent 的说明">
<p class="pk-mod-head"><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="回到设置"><i class="pk-i pk-i--undo pk-i--12"></i></button><span class="pk-mod-label">SKILL</span><span class="dj-code">SKILL.md</span><em class="pk-tag pk-tag--ok">EDITED</em><span class="pk-mod-note">和默认的差 2 行</span></p>
<div class="r1u-text" role="textbox" aria-multiline="true" aria-label="SKILL.md">
${lines}
</div>
<div class="r1u-foot">
<button type="button" class="pk-btn pk-btn--danger"><i class="pk-i pk-i--undo"></i>RESET</button>
<span class="t-small" style="color:var(--color-text-3)">换回默认，你改的不留</span>
<span class="dj-sp"></span>
<button type="button" class="pk-btn pk-btn--ghost">CANCEL</button>
<button type="button" class="pk-btn pk-btn--primary"><i class="pk-i pk-i--check"></i>SAVE</button>
</div>
</section>`;

const fixed = `<section class="pk-mod pk-mod--sunk r1u-fix" aria-label="程序自己带的">
<p class="pk-mod-head"><span class="pk-mod-label">FIXED</span><span class="pk-mod-note">改不了</span></p>
<ul>
<li><i class="pk-i pk-i--lock pk-i--12"></i><span class="dj-name">工具和三种卡片</span></li>
<li><i class="pk-i pk-i--lock pk-i--12"></i><span class="dj-name">受保护的地方</span></li>
<li><i class="pk-i pk-i--lock pk-i--12"></i><span class="dj-name">隐私文件夹</span></li>
<li><i class="pk-i pk-i--lock pk-i--12"></i><span class="dj-name">只读命令清单</span></li>
</ul>
<p class="r1u-hint t-small">这几样每次都接在说明后面发，说明里写了相反的也不算</p>
</section>`;

const update = `<div class="r1u-up"><section class="pk-mod" aria-label="新版本">
<p class="pk-mod-head"><span class="pk-mod-label">UPDATE</span><span class="pk-mod-note">已下好</span></p>
<div class="r1u-up-v"><b>1.0.1</b><span class="dj-code">现在 1.0.0</span><span class="dj-sp"></span><a class="dj-code" href="#release" style="color:var(--color-cyan-text)">改了什么</a></div>
<div class="r1u-up-foot"><button type="button" class="pk-btn pk-btn--ghost">LATER</button><span class="dj-sp"></span><button type="button" class="pk-btn"><i class="pk-i pk-i--play"></i>RESTART</button></div>
</section></div>`;

const body = `${topBar({ tab: 'SET', pending: 1 })}
<div class="dj-stage">
${editor}
<div>${fixed}</div>
</div>
${update}
${strip({ left: '<i class="pk-i pk-i--pen dj-sel-ico"></i><span class="dj-code dj-path"><b>SKILL.md</b></span><span class="t-small" style="color:var(--color-text-3)">存了以后，下一问起用新的</span>', ask: { focus: false } })}`;

const title = '设置 · Agent 的说明和更新';
export default { file: 'R1-Set-Skill.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1u' }) };
