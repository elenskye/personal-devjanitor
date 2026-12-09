// R1 · Agent：整页对话。问「C 盘还能腾出多少」→ 只读的几步 → 带数字的回答（直接腾出的和进回收站的分开报）→ 一张等你点的移到回收站卡片。
// The conversation is the stage; the strip prompt stays the one input. Right: the map pointing at what the cards touch,
// and every card of this conversation. Card markup comes from agent-cards.mjs (same parts as the specimen sheet).
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';
import { tm } from '../lib/dj.mjs';
import { ROOT, USED, size, sum, find } from '../lib/data.mjs';
import { CARD_CSS, ISO, OLD, trashWaiting, trashDone } from './agent-cards.mjs';

const auto = sum((n) => n.clean === 'auto');
const packs = sum((n) => n.cat === 'pack', find('Users', 'me', 'Downloads'));
const DOCKER = 12.3; // what `docker system df` says is reclaimable inside ext4.vhdx (invented, not in data.mjs)
const PEND = [ISO.path, OLD.path];
const months = (ymd) => { const [y, m] = ymd.split('-').map(Number); return (2026 - y) * 12 + (12 - m); };

const CONV_W = 760, SIDE_X = 30 + CONV_W + 32, SIDE_W = W - SIDE_X - 30, MAP_W = SIDE_W - 36, MAP_H = 540;

export const AGENT_CSS = SHELL_CSS + CARD_CSS + `
.r1a-conv{position:absolute;left:30px;top:22px;width:${CONV_W}px;display:flex;flex-direction:column;gap:var(--space-8)}
.r1a-side{position:absolute;left:${SIDE_X}px;top:22px;width:${SIDE_W}px;display:flex;flex-direction:column;gap:var(--space-10)}
.r1a-me{display:flex;align-items:center;gap:var(--space-4);margin:0;padding:var(--space-4) var(--space-7);clip-path:var(--pk-clip2);background:var(--color-panel)}
.r1a-me .pk-prompt{margin:0}
.r1a-me .dj-name{flex:1;color:var(--color-text)}
.r1a-at{color:var(--color-text-3)}
.r1a-turn .pk-mod-head{margin-bottom:var(--space-5)}
.r1a-steps{margin:0 0 var(--space-6);padding:0 0 var(--space-6);list-style:none;border-bottom:1px dotted var(--color-line-strong)}
.r1a-steps .pk-step{padding:2px 0}
.r1a-steps .pk-step-head{gap:var(--space-5)}
.r1a-steps .pk-step-desc{color:var(--color-text-3)}
.r1a-steps code{font:11px/18px var(--font-code);color:var(--color-text)}
.r1a-big{display:flex;align-items:baseline;gap:var(--space-5);margin:0 0 var(--space-5)}
.r1a-big b{font:900 26px/26px var(--font-dots);letter-spacing:.04em;color:var(--color-text)}
.r1a-big span{color:var(--color-text-2)}
.r1a-bin{display:flex;align-items:center;gap:var(--space-3);margin:0 0 var(--space-6);font-size:12px;line-height:18px;color:var(--color-text-3)}
.r1a-bin b{font:900 13px/13px var(--font-dots);letter-spacing:.04em;color:var(--color-text-2)}
.r1a-parts{display:grid;grid-template-columns:minmax(0,1fr) 96px 168px;align-items:center;margin:0}
.r1a-parts>*{min-height:32px;display:flex;align-items:center;border-top:1px dotted var(--color-line-strong)}
.r1a-parts .dj-name{gap:var(--space-4);color:var(--color-text)}
.r1a-parts .dj-sw{display:inline-block}
.r1a-parts b{justify-content:flex-end;padding-right:var(--space-8);font:900 14px/14px var(--font-dots);letter-spacing:.04em;color:var(--color-text);white-space:nowrap}
.r1a-parts .r1a-note{gap:var(--space-3);font-size:12px;color:var(--color-text-3);white-space:nowrap}
.r1a-parts .r1a-note .pk-i{width:12px;height:12px}
.r1a-lock{background:repeating-linear-gradient(135deg,var(--dj-hatch) 0 1px,transparent 1px 4px),var(--dj-clean-lock);box-shadow:inset 0 0 0 1px var(--color-line-strong)}
.r1a-map .dj-tm [data-pend]{outline:2px solid var(--color-warn);outline-offset:-2px;z-index:3}
.r1a-key{display:flex;align-items:center;gap:var(--space-8);margin-top:var(--space-5);font-size:12px;line-height:18px;color:var(--color-text-2);white-space:nowrap}
.r1a-key span{display:flex;align-items:center;gap:var(--space-3)}
.r1a-key .dj-sw{width:10px;height:10px}
.r1a-pendsw{box-shadow:inset 0 0 0 2px var(--color-warn)}
.r1a-cards .pk-tree{gap:2px}
.r1a-cards .pk-row{grid-template-columns:12px minmax(0,1fr) auto auto;gap:var(--space-5);height:28px;cursor:pointer}
.r1a-cards .pk-row .dj-name{color:var(--color-text);overflow:hidden;white-space:nowrap}
.r1a-cards .pk-row .dj-code{color:var(--color-text-2)}
.r1a-meta{display:flex;align-items:center;gap:var(--space-8);min-width:0}
.r1a-meta .pk-who{font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-2)}
.r1a-priv{display:flex;align-items:center;gap:var(--space-3);font-size:12px;line-height:18px;color:var(--color-text-3);white-space:nowrap}
.r1a-priv .pk-i{width:12px;height:12px}
`;

const sw = (bg, cls = '') => `<i class="dj-sw${cls ? ' ' + cls : ''}" style="${bg}" aria-hidden="true"></i>`;

/** The strip's left part on AGENT: who answers, what it may see, a new conversation. */
export const agentMeta = (who = '<i class="pk-dot pk-dot--api"></i>DEEPSEEK') => `<span class="r1a-meta"><span class="pk-who">${who}</span>
<span class="r1a-priv"><i class="pk-i pk-i--shield"></i>只发名字、路径、大小、时间</span>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--plus"></i>NEW</button></span>`;

/** The map module: whole C: coloured by what can be cleaned, the card's items outlined amber. */
export const mapModule = ({ pend = PEND, note = `卡片碰到的 ${PEND.length} 项`, key = '卡片里的' } = {}) => `<section class="pk-mod r1a-map" aria-label="卡片碰到的地方">
<p class="pk-mod-head"><span class="pk-mod-label">MAP</span><span class="pk-mod-note">${note}</span></p>
${tm(ROOT, MAP_W, MAP_H, { look: 'clean', head: 0, attrs: (n) => (pend.includes(n.path) ? ' data-pend=""' : '') })}
<p class="r1a-key"><span>${sw('background:var(--dj-clean-auto)')}一键能清</span><span>${sw('background:var(--dj-clean-ask)')}要你定</span><span>${sw('', 'r1a-lock')}受保护</span><span>${sw('', 'r1a-pendsw')}${key}</span></p>
</section>`;

/** The list of this conversation's cards. rows: [{ icon, name, n, size, tag }] */
export const cardsModule = (rows) => `<section class="pk-mod r1a-cards" aria-label="这个对话的卡片">
<p class="pk-mod-head"><span class="pk-mod-label">CARDS</span><span class="pk-mod-note"></span><span class="pk-mod-count">${rows.length}</span></p>
<div class="pk-tree">${rows.map((r) => `<button type="button" class="pk-row"><i class="pk-i pk-i--${r.icon} pk-i--12"></i><span class="dj-name">${r.name}</span><span class="dj-code">${r.n} · ${r.size}</span>${r.tag}</button>`).join('')}</div>
</section>`;

export const question = (q, at) => `<p class="r1a-me"><span class="pk-prompt">›</span><span class="dj-name">${esc(q)}</span><span class="r1a-at dj-code">${at}</span></p>`;

const step = (name, time, desc) => `<li class="pk-step pk-step--ok"><span class="pk-step-node"><i class="pk-i pk-i--check pk-i--12"></i></span><div><p class="pk-step-head"><b class="pk-step-name">${name}</b><span class="pk-step-time">${time}</span></p><p class="pk-step-desc">${desc}</p></div></li>`;

const direct = auto + DOCKER, bin = ISO.size + OLD.size; // the two are reported apart (owner's decision): bin space is freed only when the Recycle Bin is emptied
const turn = `<section class="pk-mod r1a-turn" aria-label="Agent 的回答">
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span><span class="pk-mod-note dj-code">4 步 · 0:09</span></p>
<ol class="r1a-steps">
${step('看了扫描结果', '0:01', `C: 已用 ${size(USED)}，一键能清 ${size(auto)}`)}
${step('看了 <code>Downloads</code>', '0:02', `安装包和压缩包 ${size(packs)}，最大的是 <code>${esc(ISO.name)}</code>`)}
${step('看了 <code>Projects\\old-experiments</code>', '0:02', `${months(OLD.modified)} 个月没动，里面没有 .git`)}
${step('跑了 <code>docker system df</code>', '0:04', `镜像和构建缓存里约 ${size(DOCKER)} 能回收`)}
</ol>
<p class="r1a-big"><span class="dj-name">约</span><b>${size(direct)}</b><span class="dj-name">能直接腾出</span></p>
<p class="r1a-bin"><i class="pk-i pk-i--trash pk-i--12"></i>另有 <b>${size(bin)}</b> 移进回收站，清空后才腾出<span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--out pk-i--12"></i>BIN</button></p>
<div class="r1a-parts">
<span class="dj-name">${sw('background:var(--dj-clean-auto)')}缓存和构建产物</span><b>${size(auto)}</b><span><a class="pk-btn pk-btn--ghost pk-btn--sm" href="#clean"><i class="pk-i pk-i--out"></i>CLEAN</a></span>
<span class="dj-name">${sw('background:var(--dj-clean-ask)', 'r1a-pendsw')}两样像是用不上了</span><b>${size(bin)}</b><span class="r1a-note"><i class="pk-i pk-i--triD"></i>下面的卡片 · 回收站</span>
<span class="dj-name">${sw('background:var(--dj-clean-ask)')}Docker 的虚拟磁盘里</span><b>${size(DOCKER)}</b><span class="r1a-note">要跑命令，说一声</span>
</div>
</section>`;

const body = `${topBar({ tab: 'AGENT', pending: 1 })}
<div class="dj-stage">
<div class="r1a-conv">
${question('C 盘还能腾出多少', '14:02')}
${turn}
${trashWaiting('')}
</div>
<div class="r1a-side">
${mapModule()}
${cardsModule([{ icon: 'trash', name: '移到回收站', n: '2 项', size: size(ISO.size + OLD.size), tag: '<em class="pk-tag pk-tag--wait">WAIT</em>' }])}
</div>
</div>
${strip({ left: agentMeta(), ask: {} })}`;

export { trashDone };
const title = 'Agent · 对话';
export default { file: 'R1-Agent.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: AGENT_CSS, body, rootClass: 'r1a' }) };
