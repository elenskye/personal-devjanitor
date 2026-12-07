// R1 · 环境 · 问 Agent：选中认不出来的 ~\.wdm，点了 ASK。Agent 浮在环境页上，只读地查了三步，答它是什么；
// 没提议什么，所以没有卡片、不是琥珀边，AGENT 页签上还是那 1 张等你的卡（磁盘页那张）。
import { board, esc } from '../lib/board.mjs';
import { W, H, topBar, strip, agentPanel } from '../lib/shell.mjs';
import { ENV_CSS, envStage, envSel, UNKNOWN as U } from './env.mjs';

const css = ENV_CSS + `
.r1q-ask{display:flex;align-items:center;gap:var(--space-4);margin:0 0 var(--space-6);color:var(--color-text-3)}
.r1q-ask .pk-prompt{margin:0}
.r1q-ask .dj-name{color:var(--color-text-2)}
.r1q-ask .pk-chip{pointer-events:none}
.r1q .pk-step-desc code,.r1q-ans code{font:11px/18px var(--font-code);color:var(--color-text)}
.r1q-steps{margin:0 0 var(--space-7);padding:0 0 var(--space-7);list-style:none;border-bottom:1px dotted var(--color-line-strong)}
.r1q-cmd{display:block;margin-top:2px;font:11px/18px var(--font-code);color:var(--color-text-2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1q-cmd:before{content:"> ";color:var(--color-text-3)}
.r1q-what{display:flex;align-items:baseline;gap:var(--space-4);margin:0 0 var(--space-3)}
.r1q-what b{font:400 18px/24px var(--font-name);color:var(--color-text)}
.r1q-ans{font-size:12.5px;line-height:19px;color:var(--color-text-2);margin:0}
.r1q-ans+.r1q-ans{margin-top:var(--space-3)}
`;

const steps = [
  ['看了 .wdm', '0.2s', '<code>drivers\\chromedriver\\win64</code> 下 23 个版本文件夹，114 到 142'],
  ['跑了只读命令', '0.6s', `<span class="r1q-cmd">dir /s ${esc(U.path)}</span>712 MB，最新一份 2026-03-11`],
  ['按名字找 webdriver_manager', '1.1s', '在 <code>ml-playground\\.venv</code> 里'],
];

const agent = agentPanel({ note: '完成', body: `
<p class="r1q-ask"><span class="pk-prompt">›</span><span class="pk-chip pk-chip--sm is-on"><i class="pk-i pk-i--folder pk-i--12"></i>.WDM</span><span class="dj-name">这是什么</span></p>
<ol class="r1q-steps">${steps.map(([name, t, desc]) => `<li class="pk-step pk-step--ok"><span class="pk-step-node"><i class="pk-i pk-i--check pk-i--12"></i></span><div><p class="pk-step-head"><b class="pk-step-name">${esc(name)}</b><span class="pk-step-time">${t}</span></p><p class="pk-step-desc">${desc}</p></div></li>`).join('')}</ol>
<p class="r1q-what"><b>ChromeDriver 的下载缓存</b></p>
<p class="r1q-ans">Python 包 webdriver-manager 每换一版 Chrome 就下一份驱动，旧的不删。</p>
<p class="r1q-ans">删了不影响 ml-playground，下次运行再下最新的一份。</p>` });

const title = '环境 · 问 Agent 一个认不出来的文件夹';
const body = `${topBar({ tab: 'ENV', pending: 1 })}
${envStage(U.path)}
${agent}
${strip({ left: envSel(U.path, U.size), ask: { ctx: '.WDM' } })}`;

export default { file: 'R1-Env-Ask.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1q' }) };
