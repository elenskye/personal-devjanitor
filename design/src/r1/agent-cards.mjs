// R1 · Agent 的卡片：三种要我点的卡片（移到回收站、跑一条会改东西的命令、给一键清理加一条规则）和 ASK，每种的各个状态。
// A specimen sheet, not a window. Each card is drawn at the floating Agent panel's content width (348 = 384 − 2 × 18);
// on the AGENT page the same card fills the conversation column (see agent.mjs).
// The card parts (CARD_CSS, card helpers) are exported so agent.mjs / agent-nokey.mjs draw the very same cards.
import { board, esc } from '../lib/board.mjs';
import { SHELL_CSS } from '../lib/shell.mjs';
import { size, find } from '../lib/data.mjs';

export const ISO = find('Users', 'me', 'Downloads', 'ubuntu-26.04-desktop-amd64.iso');
export const OLD = find('Users', 'me', 'Projects', 'old-experiments');
const PKG = find('ProgramData', 'Package Cache');
const MLDATA = find('Users', 'me', 'Projects', 'ml-playground', 'data');
const VHDX = find('Users', 'me', 'AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx');
const months = (ymd) => { const [y, m] = ymd.split('-').map(Number); return (2026 - y) * 12 + (12 - m); };

// ---------- card parts (prefix r1g-, shared with the AGENT boards) ----------
export const CARD_CSS = `
.r1g-card{padding:14px 18px 14px}
.r1g-head{display:flex;align-items:center;gap:var(--space-5);margin-bottom:var(--space-5)}
.r1g-ico{display:flex;align-items:center;justify-content:center;width:26px;height:26px;flex:none;clip-path:var(--pk-clip2);background:var(--color-raised);color:var(--color-text-2)}
.r1g-ico--wait{background:var(--color-warn-soft);color:var(--color-warn)}
.r1g-ico--run{background:var(--color-cyan-soft);color:var(--color-cyan-text)}
.r1g-ico--ok{background:var(--color-ok-soft);color:var(--color-ok)}
.r1g-ico--bad{background:var(--color-bad-soft);color:var(--color-bad)}
.r1g-title{flex:1;min-width:0;font:400 12px/18px var(--font-name);color:var(--color-text);white-space:nowrap}
.r1g-sum{font:900 17px/17px var(--font-dots);letter-spacing:.04em;color:var(--color-text);white-space:nowrap}
.r1g-time{font:900 14px/14px var(--font-dots);color:var(--color-cyan-text);text-shadow:var(--shadow-glow-dot)}
.r1g-head .pk-state{font-size:14px}
.r1g-items{display:flex;flex-direction:column}
.r1g-item{display:grid;grid-template-columns:16px minmax(0,1fr) auto;gap:var(--space-6);align-items:start;width:100%;padding:var(--space-4) 0;margin:0;border:0;background:none;text-align:left;font:inherit;color:var(--color-text)}
.r1g-item+.r1g-item{border-top:1px dotted var(--color-line-strong)}
.r1g-item.pk-opt{clip-path:none;padding:var(--space-4) 0}
.r1g-item.pk-opt[aria-checked="true"],.r1g-item.pk-opt:active{background:none}
.r1g-item>.pk-i{margin-top:3px;width:16px;height:16px}
.r1g-item>.pk-twinkle{margin:4px 0 0 3px}
.r1g-item .pk-check{margin-top:1px}
.r1g-path{display:block;font:11px/18px var(--font-code);color:var(--color-text);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1g-path em{font-style:normal;color:var(--color-text-3)}
.r1g-why{display:flex;align-items:center;gap:var(--space-3);font-size:12px;line-height:18px;color:var(--color-text-3);white-space:nowrap}
.r1g-why .pk-tag{height:18px;padding:0 5px;gap:3px;font:400 12px/18px var(--font-name);letter-spacing:0;color:var(--color-text-2)}
.r1g-why .pk-tag .pk-i{width:12px;height:12px}
.r1g-why--ok{color:var(--color-ok)}
.r1g-why--bad{color:var(--color-bad)}
.r1g-why--run{color:var(--color-cyan-text)}
.r1g-size{font:11px/18px var(--font-code);color:var(--color-text-2);white-space:nowrap}
.r1g-item.is-off .r1g-size,.r1g-item.is-off .r1g-path{color:var(--color-text-3)}
.r1g-foot{display:flex;align-items:center;gap:var(--space-3);margin-top:var(--space-5);padding-top:var(--space-5);border-top:1px dotted var(--color-line-strong)}
.r1g-foot .dj-sp{flex:1}
.r1g-tot{font:11px/18px var(--font-code);color:var(--color-text-2);white-space:nowrap}
.r1g-hint{display:flex;align-items:center;gap:var(--space-3);font-size:12px;line-height:18px;color:var(--color-text-3);white-space:nowrap}
.r1g-hint .pk-i{width:12px;height:12px;flex:none}
.r1g-q{font:400 12px/18px var(--font-name);color:var(--color-warn);white-space:nowrap}
.r1g-code{margin:0;padding:var(--space-4) var(--space-5);clip-path:var(--pk-clip2);background:var(--color-panel-2);font:11px/18px var(--font-code);color:var(--color-text);white-space:pre-wrap;word-break:break-all}
.r1g-code b{font-weight:400;color:var(--color-cyan-text);margin-right:var(--space-3)}
.r1g-out{margin:var(--space-3) 0 0;padding:var(--space-4) var(--space-5);background:var(--color-panel-2);font:11px/18px var(--font-code);color:var(--color-text-3);white-space:pre;overflow:hidden}
.r1g-out span{display:block;overflow:hidden;text-overflow:ellipsis}
.r1g-out .is-last{color:var(--color-text)}
.r1g-out .is-bad{color:var(--color-bad);white-space:pre-wrap;word-break:break-all}
.r1g-what{margin:var(--space-4) 0 0;font-size:12.5px;line-height:19px;color:var(--color-text-2)}
.r1g-kv{display:grid;grid-template-columns:44px minmax(0,1fr);gap:var(--space-1) var(--space-5);margin:var(--space-4) 0 0;font-size:12.5px;line-height:19px}
.r1g-kv dt{font:400 12px/19px var(--font-name);color:var(--color-text-3)}
.r1g-kv dd{margin:0;min-width:0;color:var(--color-text)}
.r1g-kv dd code{font:11px/19px var(--font-code)}
.r1g-kv dd b{font:900 14px/19px var(--font-dots);letter-spacing:.04em}
.r1g-rule{font:400 12px/18px var(--font-name);color:var(--color-text)}
.r1g-exit{font:900 14px/14px var(--font-dots);letter-spacing:.06em;white-space:nowrap}
.r1g-exit--ok{color:var(--color-ok)}
.r1g-exit--bad{color:var(--color-bad)}
.r1g-tagx{gap:4px}
.r1g-tagx .pk-i{width:12px;height:12px}
`;

const edge = '<span class="pk-card-edge" aria-hidden="true"><i></i><i></i><i></i><i></i></span>';
const MOD = { wait: ' pk-mod--wait', run: ' pk-mod--run', bad: ' pk-mod--err', ok: '', off: '' };

/** One card: a Peck module whose edge says its state; `w` = outer width (px) or '' to fill. */
export function card({ state = 'wait', icon, title, right = '', body, foot = '', w = 384, label = '' }) {
  return `<section class="pk-mod${MOD[state]} r1g-card"${w ? ` style="width:${w}px"` : ''} aria-label="${esc(label || title)}">
${state === 'wait' ? edge : ''}
<p class="r1g-head"><span class="r1g-ico r1g-ico--${state === 'off' ? 'none' : state}"><i class="pk-i pk-i--${icon}"></i></span><span class="r1g-title">${title}</span>${right}</p>
${body}
${foot ? `<div class="r1g-foot">${foot}</div>` : ''}
</section>`;
}

const split = (p) => { const i = p.lastIndexOf('\\') + 1; return `<em>${esc(p.slice(0, i))}</em>${esc(p.slice(i))}`; };
const short = (n) => n.path.replace('C:\\Users\\me\\', '');
const LOCK = '<em class="pk-tag"><i class="pk-i pk-i--lock"></i>受保护</em>';

/** A row of the trash card. mark: 'on' | 'off' (checkbox) · 'ok' | 'bad' | 'run' | 'todo' (after APPROVE). */
export function item(n, { mark = 'on', why = '', lock = false } = {}) {
  const path = `<span class="r1g-path">${split(n.path.startsWith('C:\\Users\\me\\') ? short(n) : n.path)}</span>`;
  const whyCls = { ok: ' r1g-why--ok', bad: ' r1g-why--bad', run: ' r1g-why--run' }[mark] ?? '';
  const line = `<span class="r1g-why${whyCls}">${lock ? LOCK : ''}${why}</span>`;
  const mid = `<span style="min-width:0">${path}${line}</span><span class="r1g-size">${size(n.size)}</span>`;
  if (mark === 'on' || mark === 'off') {
    return `<button type="button" class="pk-opt r1g-item${mark === 'off' ? ' is-off' : ''}" role="checkbox" aria-checked="${mark === 'on'}"><span class="pk-check"><i class="pk-i pk-i--check pk-i--12"></i></span>${mid}</button>`;
  }
  const node = { ok: '<i class="pk-i pk-i--check" style="color:var(--color-ok)"></i>', bad: '<i class="pk-i pk-i--x" style="color:var(--color-bad)"></i>', run: '<span class="pk-twinkle" aria-hidden="true">' + '<i></i>'.repeat(9) + '</span>', todo: '<i class="pk-i pk-i--clock" style="color:var(--color-text-3)"></i>' }[mark];
  return `<div class="r1g-item">${node}${mid}</div>`;
}

const btn = (label, { kind = '', icon = '', sm = false } = {}) => `<button type="button" class="pk-btn${kind ? ' pk-btn--' + kind : ''}${sm ? ' pk-btn--sm' : ''}">${icon ? `<i class="pk-i pk-i--${icon}"></i>` : ''}${label}</button>`;
export const SP = '<span class="dj-sp"></span>';
const tot = (s) => `<span class="r1g-tot">${s}</span>`;
const hint = (icon, s) => `<span class="r1g-hint"><i class="pk-i pk-i--${icon}"></i>${s}</span>`;

const WHY_ISO = `系统镜像 · ${ISO.modified} 下的`;
const WHY_OLD = `${months(OLD.modified)} 个月没动 · 没有 .git`;

/** 移到回收站, waiting: the one the whole story uses (iso + old-experiments). */
export const trashWaiting = (w = 384) => card({
  w, state: 'wait', icon: 'trash', title: '移到回收站', right: `<span class="r1g-sum">${size(ISO.size + OLD.size)}</span>`,
  body: `<div class="r1g-items">${item(ISO, { why: WHY_ISO })}${item(OLD, { why: WHY_OLD })}</div>`,
  foot: `${tot('2 项')}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('APPROVE', { kind: 'primary', icon: 'check' })}`,
});

/** 移到回收站, done (as it reads in a conversation after APPROVE). */
export const trashDone = (w = 384) => card({
  w, state: 'ok', icon: 'trash', title: '移到回收站', right: '<span class="pk-state pk-state--done">DONE</span>',
  body: `<div class="r1g-items">${item(ISO, { mark: 'ok', why: '已移到回收站' })}${item(OLD, { mark: 'ok', why: '已移到回收站' })}</div>`,
  foot: `${hint('undo', '回收站里能还原 · 清空后才腾出')}${SP}${btn('BIN', { kind: 'ghost', icon: 'out', sm: true })}`,
});

const CMD = 'docker system prune --all --volumes --force';
const ADMIN_CMD = `Optimize-VHD -Path "${VHDX.path}" -Mode Full`;

/** 跑一条命令, waiting. */
export const cmdWaiting = (w = 384) => card({
  w, state: 'wait', icon: 'term', title: '跑一条命令', right: '<em class="pk-tag pk-tag--high">HIGH</em>',
  body: `<pre class="r1g-code"><b>›</b>${esc(CMD)}</pre>
<p class="r1g-what">删停掉的容器、没在用的镜像、卷和构建缓存。</p>
<dl class="r1g-kv"><dt>腾出</dt><dd><b>12.3 GB</b> · 在 Docker 的虚拟磁盘里</dd><dt>恢复</dt><dd>不能，卷里的数据回不来</dd></dl>`,
  foot: `${btn('COPY', { kind: 'ghost', icon: 'file', sm: true })}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('RUN', { kind: 'primary', icon: 'play' })}`,
});

const OUT_RUN = ['Deleted Images:', 'untagged: node:20-bookworm', 'deleted: sha256:7d1e0c4a9b62f1…', 'untagged: python:3.12-slim', 'deleted: sha256:a03f88e2c51d97…'];
const OUT_DONE = ['deleted: sha256:5be14c09d7a3e8…', 'Deleted build cache objects: 214', 'Total reclaimed space: 12.31GB'];
const out = (lines, last = true) => `<div class="r1g-out">${lines.map((l, i) => `<span${last && i === lines.length - 1 ? ' class="is-last"' : ''}>${esc(l)}</span>`).join('')}</div>`;

// ---------- the sheet ----------
const W = 1760, COL = 384, GAP = 40, X0 = (W - (COL * 4 + GAP * 3)) / 2;

const spec = (label, html) => `<div class="r1g-spec"><p class="r1g-label">${label}</p>${html}</div>`;

const trash = [
  spec('TRASH · WAITING', trashWaiting()),
  spec('TRASH · PROTECTED', card({
    state: 'wait', icon: 'trash', title: '移到回收站', right: `<span class="r1g-sum">${size(ISO.size + OLD.size)}</span>`,
    body: `<div class="r1g-items">${item(ISO, { why: WHY_ISO })}${item(OLD, { why: WHY_OLD })}${item(PKG, { mark: 'off', lock: true, why: '安装程序修复、卸载时要用' })}</div>`,
    foot: `${tot(`2 / 3 项`)}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('APPROVE', { kind: 'primary', icon: 'check' })}`,
  })),
  spec('TRASH · PROTECTED · CONFIRM', card({
    state: 'wait', icon: 'trash', title: '移到回收站', right: `<span class="r1g-sum">${size(ISO.size + OLD.size + PKG.size)}</span>`,
    body: `<div class="r1g-items">${item(ISO, { why: WHY_ISO })}${item(OLD, { why: WHY_OLD })}${item(PKG, { lock: true, why: '安装程序修复、卸载时要用' })}</div>`,
    foot: `<i class="pk-i pk-i--lock" style="color:var(--color-warn)"></i><span class="r1g-q">受保护的也移走？</span>${SP}${btn('BACK', { kind: 'ghost' })}${btn('MOVE 3', { kind: 'fill', icon: 'trash' })}`,
  })),
  spec('TRASH · MOVING', card({
    state: 'run', icon: 'trash', title: '移到回收站', right: '<span class="pk-state">RUN</span>',
    body: `<div class="r1g-items">${item(ISO, { mark: 'ok', why: '已移到回收站' })}${item(OLD, { mark: 'run', why: `正在移 · ${OLD.files.toLocaleString('en-US')} 个文件` })}</div>`,
  })),
  spec('TRASH · DONE', trashDone()),
  spec('TRASH · PARTLY FAILED', card({
    state: 'bad', icon: 'trash', title: '移到回收站', right: '<span class="pk-state pk-state--err">1/2</span>',
    body: `<div class="r1g-items">${item(ISO, { mark: 'ok', why: '已移到回收站' })}${item(OLD, { mark: 'bad', why: 'cache.db 正被 python.exe 用着' })}</div>`,
    foot: `${hint('undo', '回收站里能还原')}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('RETRY', { icon: 'play' })}`,
  })),
];

const cmd = [
  spec('COMMAND · WAITING', cmdWaiting()),
  spec('COMMAND · ADMIN ONLY', card({
    state: 'wait', icon: 'shield', title: '跑一条命令', right: '<em class="pk-tag r1g-tagx"><i class="pk-i pk-i--shield"></i>ADMIN</em>',
    body: `<pre class="r1g-code"><b>›</b>${esc(ADMIN_CMD)}</pre>
<p class="r1g-what">压缩 Docker 的虚拟磁盘，把空出来的还给 C 盘。先退出 Docker。</p>
<dl class="r1g-kv"><dt>腾出</dt><dd><b>12.3 GB</b></dd></dl>`,
    foot: `${hint('shield', '贴进管理员 PowerShell')}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('COPY', { kind: 'primary', icon: 'file' })}`,
  })),
  spec('COMMAND · RUNNING', card({
    state: 'run', icon: 'term', title: '跑一条命令', right: '<span class="r1g-time">0:14</span><span class="pk-state">RUN</span>',
    body: `<pre class="r1g-code"><b>›</b>${esc(CMD)}</pre>${out(OUT_RUN)}`,
    foot: `${hint('clock', '60 秒没输出就停')}${SP}${btn('STOP', { icon: 'stop' })}`,
  })),
  spec('COMMAND · DONE', card({
    state: 'ok', icon: 'term', title: '跑一条命令', right: '<span class="r1g-exit r1g-exit--ok">EXIT 0</span>',
    body: `<pre class="r1g-code"><b>›</b>${esc(CMD)}</pre>${out(OUT_DONE)}
<p class="r1g-what">空间还在虚拟磁盘里，压缩后才还给 C 盘。</p>`,
    foot: `${hint('clock', '0:41')}${SP}${btn('COPY', { kind: 'ghost', icon: 'file', sm: true })}`,
  })),
  spec('COMMAND · FAILED', card({
    state: 'bad', icon: 'term', title: '跑一条命令', right: '<span class="r1g-exit r1g-exit--bad">EXIT 1</span>',
    body: `<pre class="r1g-code"><b>›</b>${esc(CMD)}</pre><div class="r1g-out"><span class="is-bad">error during connect: open //./pipe/dockerDesktopLinuxEngine: The system cannot find the file specified.</span></div>
<p class="r1g-what">Docker 没在运行。</p>`,
    foot: `${btn('COPY', { kind: 'ghost', icon: 'file', sm: true })}${SP}${btn('SKIP', { kind: 'ghost' })}${btn('RETRY', { icon: 'play' })}`,
  })),
];

const RULE_KV = `<p class="r1g-rule">Turborepo 的缓存</p>
<dl class="r1g-kv"><dt>匹配</dt><dd><code>Projects\\*\\.turbo</code></dd><dt>重建</dt><dd>下次 turbo build 自己生成</dd><dt>默认</dt><dd>不勾</dd>`;
const rule = [
  spec('RULE · WAITING', card({
    state: 'wait', icon: 'plus', title: '加进一键清理', right: '<span class="r1g-sum">1.2 GB</span>',
    body: `${RULE_KV}<dt>今天</dt><dd>3 处 · <b>1.2 GB</b></dd></dl>`,
    foot: `${SP}${btn('SKIP', { kind: 'ghost' })}${btn('ADD', { kind: 'primary', icon: 'plus' })}`,
  })),
  spec('RULE · ADDED', card({
    state: 'ok', icon: 'plus', title: '加进一键清理', right: '<span class="pk-state pk-state--done">DONE</span>',
    body: `${RULE_KV}</dl>`,
    foot: `${hint('check', 'CLEAN 里单独一类')}${SP}${btn('UNDO', { kind: 'ghost', icon: 'undo', sm: true })}`,
  })),
];

const ask = [spec('ASK', `<section class="pk-mod pk-mod--wait pk-ask" style="width:${COL}px" aria-label="Agent 问你">${edge}<p class="pk-mod-head"><span class="pk-mod-label">ASK</span><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span><span class="pk-mod-count" style="margin-left:auto">1/1</span></p>
<p class="pk-ask-q">ml-playground\\data 能重新下吗</p>
<p class="pk-ask-d">${size(MLDATA.size)}，我只看得到文件名，分不清是下载的还是你做的。</p>
<div class="pk-ask-opts">
<button type="button" class="pk-opt" role="radio" aria-checked="true"><span class="pk-radio"></span><span><b class="pk-opt-name">留着 <em class="pk-tag pk-tag--rec">DEFAULT</em></b><span class="pk-opt-desc">以后不再提它</span></span><span class="pk-opt-key">1</span></button>
<button type="button" class="pk-opt" role="radio" aria-checked="false"><span class="pk-radio"></span><span><b class="pk-opt-name">能重新下</b><span class="pk-opt-desc">出一张移到回收站的卡片</span></span><span class="pk-opt-key">2</span></button>
<button type="button" class="pk-opt" role="radio" aria-checked="false"><span class="pk-radio"></span><span><b class="pk-opt-name">我自己看看</b><span class="pk-opt-desc">在资源管理器里打开</span></span><span class="pk-opt-key">3</span></button>
</div>
<div class="pk-ask-foot"><button type="button" class="pk-btn pk-btn--ghost">LATER</button><span class="pk-sp"></span><button type="button" class="pk-btn pk-btn--primary">SUBMIT</button></div></section>`)];

const cols = [
  trash.slice(0, 3),
  [...trash.slice(3), ...ask],
  cmd.slice(0, 3),
  [...cmd.slice(3), ...rule],
];

const H = 1240;
const css = SHELL_CSS + CARD_CSS + `
.r1g-sheet{position:absolute;left:${X0}px;top:36px;right:${X0}px}
.r1g-top{display:flex;align-items:baseline;gap:var(--space-10);margin:0 0 var(--space-12)}
.r1g-top h1{margin:0;font:900 26px/26px var(--font-dots);letter-spacing:.08em;color:var(--color-text)}
.r1g-top p{margin:0;font-size:12.5px;line-height:19px;color:var(--color-text-2)}
.r1g-top .pk-who{margin-left:auto;font:900 13px/16px var(--font-dots);letter-spacing:.06em;color:var(--color-text-2)}
.r1g-cols{display:grid;grid-template-columns:repeat(4,${COL}px);gap:${GAP}px;align-items:start}
.r1g-col{display:flex;flex-direction:column;gap:var(--space-12)}
.r1g-label{margin:0 0 var(--space-4);font:900 13px/16px var(--font-dots);letter-spacing:.08em;color:var(--color-text-3)}
`;

const body = `<div class="r1g-sheet">
<div class="r1g-top"><h1>AGENT CARDS</h1><p>每张是不同的时刻，各自最多一个青色主按钮；只有等你的卡片描琥珀边。宽 384，和浮着的 Agent 板一样。</p><span class="pk-who"><i class="pk-dot pk-dot--api"></i>DEEPSEEK</span></div>
<div class="r1g-cols">${cols.map((c) => `<div class="r1g-col">${c.join('')}</div>`).join('')}</div>
</div>`;

const title = 'Agent · 三种卡片和它们的状态';
export default { file: 'R1-Agent-Cards.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1g' }) };
