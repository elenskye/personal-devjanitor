// R1 · Agent：还没配 Key / 出错。Two moments, each a whole window, stacked:
//   1 · the AGENT page before a DeepSeek key is set (the one thing to do: SET KEY);
//   2 · a DeepSeek call failing mid-conversation (network down): red only on the failed turn, RETRY;
//   then the same failed turn for the other causes (401 / 402 / 429), at the conversation width.
import { board, esc } from '../lib/board.mjs';
import { W, H, topBar, strip } from '../lib/shell.mjs';
import { size, find } from '../lib/data.mjs';
import { card, SP } from './agent-cards.mjs';
import { AGENT_CSS, agentMeta, mapModule, cardsModule, question, trashDone } from './agent.mjs';
import { ISO, OLD } from './agent-cards.mjs';

const VHDX = find('Users', 'me', 'AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx');
const CAP = 40, GAP = 28, CONV_W = 760;
const Y1 = CAP, Y2 = Y1 + H + GAP + CAP, Y3 = Y2 + H + GAP + CAP, VAR_H = 120, BH = Y3 + VAR_H + 30;

const css = AGENT_CSS + `
.r1y-cap{position:absolute;left:30px;display:flex;align-items:center;gap:var(--space-6);height:${CAP}px;margin:0;font:900 14px/16px var(--font-dots);letter-spacing:.08em;color:var(--color-text-2)}
.r1y-cap span{font:12px/18px var(--font-body);letter-spacing:0;color:var(--color-text-3)}
.r1y-win{position:absolute;left:0;width:${W}px;height:${H}px;overflow:hidden;box-shadow:inset 0 0 0 1px var(--color-line-strong)}
.r1y-key{position:absolute;left:50%;top:50%;width:440px;transform:translate(-50%,-60%)}
.r1y-key .r1g-title{font-size:18px;line-height:24px}
.r1y-key .r1g-hint{color:var(--color-text-2)}
.r1y-off{flex:none;width:392px;margin-left:auto}
.r1y-off .dj-ph{flex:1;font-size:13px;color:var(--color-text-3);white-space:nowrap}
.r1y-off .pk-i{width:12px;height:12px;color:var(--color-text-3)}
.r1y-fail .pk-mod-head{margin-bottom:var(--space-5)}
.r1y-fail .r1a-steps{border-bottom:0;margin-bottom:0;padding-bottom:0}
.r1y-why{display:flex;align-items:center;gap:var(--space-4);margin-top:var(--space-5);padding-top:var(--space-5);border-top:1px dotted var(--color-line-strong)}
.r1y-why .dj-name{flex:1;color:var(--color-text)}
.r1y-why code{font:11px/18px var(--font-code);color:var(--color-text-3)}
.r1y-vars{position:absolute;left:30px;top:${Y3}px;width:${W - 60}px;display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:var(--space-12)}
.r1y-vars .r1g-card{width:auto}
`;

// ---------- 1 · no key yet ----------
const offPrompt = `<label class="pk-field is-off r1y-off"><span class="pk-prompt">›</span><span class="dj-ph">先配 Key</span><i class="pk-i pk-i--lock"></i></label>`;
const win1 = `<div class="r1y-win" style="top:${Y1}px">
${topBar({ tab: 'AGENT' })}
<div class="dj-stage">
${card({
  w: 0, state: 'wait', icon: 'lock', title: '还没配 DeepSeek 的 Key', label: '还没配 Key',
  body: `<p class="r1g-hint"><i class="pk-i pk-i--shield"></i>只发名字、路径、大小、时间</p>`,
  foot: `<span class="r1g-hint"><i class="pk-i pk-i--lock"></i>存进凭据管理器</span>${SP}<a class="pk-btn pk-btn--primary" href="#set"><i class="pk-i pk-i--gear"></i>SET KEY</a>`,
}).replace('class="pk-mod pk-mod--wait r1g-card"', 'class="pk-mod pk-mod--wait r1g-card r1y-key"')}
</div>
<footer class="dj-strip"><span class="r1a-meta"><span class="pk-who"><i class="pk-dot"></i>DEEPSEEK</span></span>${offPrompt}</footer>
</div>`;

// ---------- 2 · a call fails mid-conversation ----------
const fail = ({ title, code, what, act, raw = '' }) => card({
  w: 0, state: 'bad', icon: 'x', title, right: `<span class="r1g-exit r1g-exit--bad">${code}</span>`,
  body: what ? `<p class="r1g-what" style="margin-top:0">${what}</p>` : '',
  foot: `${raw ? `<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--triR"></i>DETAILS</button>` : ''}${SP}${act}`,
});

const RETRY = '<button type="button" class="pk-btn pk-btn--danger"><i class="pk-i pk-i--play"></i>RETRY</button>';
const turn = `<section class="pk-mod pk-mod--err r1y-fail" aria-label="没答完的一问">
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span><span class="pk-mod-note dj-code">1 步 · 0:31</span></p>
<ol class="r1a-steps">
<li class="pk-step pk-step--ok"><span class="pk-step-node"><i class="pk-i pk-i--check pk-i--12"></i></span><div><p class="pk-step-head"><b class="pk-step-name">看了 <code>AppData\\Local\\Docker</code></b><span class="pk-step-time">0:01</span></p><p class="pk-step-desc"><code>ext4.vhdx</code> ${size(VHDX.size)}</p></div></li>
<li class="pk-step pk-step--fail"><span class="pk-step-node"><i class="pk-i pk-i--x pk-i--12"></i></span><div><p class="pk-step-head"><b class="pk-step-name">连不上 DeepSeek</b><span class="pk-step-time">0:30</span></p><p class="pk-step-desc">网络断了，问题和上面这步都留着</p></div></li>
</ol>
<div class="r1y-why"><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--triR"></i>DETAILS</button><span class="dj-sp"></span>${RETRY}</div>
</section>`;

const win2 = `<div class="r1y-win" style="top:${Y2}px">
${topBar({ tab: 'AGENT' })}
<div class="dj-stage">
<div class="r1a-conv">
${trashDone('')}
${question('Docker 的虚拟磁盘能压缩吗', '14:09')}
${turn}
</div>
<div class="r1a-side">
${mapModule({ pend: [VHDX.path], note: '说到的 1 项', key: '说到的' })}
${cardsModule([{ icon: 'trash', name: '移到回收站', n: '2 项', size: size(ISO.size + OLD.size), tag: '<em class="pk-tag pk-tag--ok">DONE</em>' }])}
</div>
</div>
${strip({ left: agentMeta(), ask: {} })}
</div>`;

// ---------- the other causes, same place in the conversation ----------
const vars = `<div class="r1y-vars">
${fail({ title: 'Key 不对或过期了', code: '401', what: '', act: '<a class="pk-btn pk-btn--danger" href="#set"><i class="pk-i pk-i--gear"></i>SET KEY</a>', raw: true })}
${fail({ title: 'DeepSeek 账户余额不够', code: '402', what: '', act: RETRY, raw: true })}
${fail({ title: '请求太多，等一会儿', code: '429', what: '', act: '<span class="r1g-hint"><i class="pk-i pk-i--clock"></i>0:20</span>' + RETRY.replace('pk-btn pk-btn--danger"', 'pk-btn" disabled=""'), raw: true })}
</div>`;

const body = `<p class="r1y-cap" style="top:0">1 · NO KEY<span>还没配 Key 时的 AGENT 页</span></p>
${win1}
<p class="r1y-cap" style="top:${Y2 - CAP}px">2 · API ERROR<span>问到一半，DeepSeek 连不上</span></p>
${win2}
<p class="r1y-cap" style="top:${Y3 - CAP}px">2 · OTHER CAUSES<span>同一处，换成别的原因</span></p>
${vars}`;

const title = 'Agent · 还没配 Key / 出错';
export default { file: 'R1-Agent-NoKey.dc.html', title, w: W, h: BH, html: board({ title, w: W, h: BH, css, body, rootClass: 'r1y' }) };
