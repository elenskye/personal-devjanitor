// R1 · 设置：一页放下全部设置，按意思分五块（AGENT · LOOK · CLEAN · PRIVACY · ABOUT）。没有选中的东西，底栏左边空着。
import { board, esc } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, strip } from '../lib/shell.mjs';

export const css = SHELL_CSS + `
.r1t .dj-stage{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.2fr) minmax(0,1fr);gap:16px;padding:16px;align-items:start}
.r1t-col{display:flex;flex-direction:column;gap:16px;min-width:0}
.r1t .pk-mod-head{margin-bottom:4px}
.r1t-row{display:grid;grid-template-columns:104px minmax(0,1fr);gap:12px;align-items:start;padding:12px 0;border-top:1px dotted var(--color-line-strong)}
.r1t-row:first-of-type{border-top:0}
.r1t-row>.dj-name{color:var(--color-text-2);padding-top:5px}
.r1t-ctl{display:flex;flex-direction:column;gap:8px;min-width:0}
.r1t-line{display:flex;align-items:center;gap:8px;min-width:0}
.r1t-hint{display:flex;align-items:center;gap:6px;margin:0;color:var(--color-text-3)}
.r1t-hint .pk-i{flex:none}
.r1t-ok{white-space:nowrap;display:flex;align-items:center;gap:6px;color:var(--color-ok)}
.r1t-key .pk-field{width:100%}
.r1t-model{color:var(--color-text-3)}
.r1t-sw{display:flex;flex-direction:column;gap:10px;padding:2px 0}
.r1t-cat{display:flex;flex-direction:column;gap:2px}
.r1t-cat .dj-code{padding-left:44px;color:var(--color-text-3);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r1t-cath{display:flex;align-items:center;gap:8px}
.r1t-cath .pk-switch{flex:1;min-width:0}
.r1t-more{flex:none;width:26px;padding:0;justify-content:center}
.r1t-days .pk-field.r1t-wide{width:96px}
.r1t-days{display:flex;align-items:center;gap:8px}
.r1t-days .pk-field{flex:none;width:76px}
.r1t-days .pk-field-value{font:900 17px/17px var(--font-dots);letter-spacing:0}
.r1t-list{display:flex;flex-direction:column}
.r1t-item{display:grid;grid-template-columns:16px minmax(0,1fr) auto 26px;gap:8px;align-items:center;min-height:30px;padding:4px 0 4px 2px;border-top:1px dotted var(--color-line-strong)}
.r1t-item:first-child{border-top:0}
.r1t-item>.pk-i{color:var(--color-text-3)}
.r1t-item .dj-code{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0;color:var(--color-text)}
.r1t-item .dj-code em{font-style:normal;color:var(--color-text-3)}
.r1t-item .r1t-two{display:flex;flex-direction:column;min-width:0}
.r1t-item .r1t-two .dj-name{color:var(--color-text)}
.r1t-date{color:var(--color-text-3)}
.r1t-add{margin-top:8px}
.r1t-opts{display:flex;flex-direction:column;gap:2px;margin:0 -10px}
.r1t-ver{display:flex;align-items:baseline;gap:12px}
.r1t-ver b{font:900 26px/26px var(--font-dots);color:var(--color-text)}
.r1t-ver .dj-code{color:var(--color-text-3)}
`;

const row = (name, ctl) => `<div class="r1t-row"><span class="dj-name">${name}</span><div class="r1t-ctl">${ctl}</div></div>`;
const x = (what) => `<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm pk-btn--square" aria-label="移除 ${esc(what)}"><i class="pk-i pk-i--x pk-i--12"></i></button>`;
const sw = (on, name) => `<button type="button" class="pk-switch" role="switch" aria-checked="${on}"><span class="pk-switch-track"><i></i></span>${name}</button>`;

export const agent = `<section class="pk-mod" aria-label="Agent">
<p class="pk-mod-head"><span class="pk-mod-label">AGENT</span><span class="pk-mod-note">DeepSeek</span></p>
${row('DeepSeek Key', `<div class="r1t-line"><span class="r1t-ok t-small"><i class="pk-i pk-i--check pk-i--12"></i>已配</span><span class="dj-code">sk-••••••••</span><span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--x pk-i--12"></i>CLEAR</button></div>
<p class="r1t-hint t-small"><i class="pk-i pk-i--lock pk-i--12"></i>存进 Windows 凭据管理器，不进数据库和日志</p>`)}
${row('模型', `<div class="r1t-opts" role="radiogroup" aria-label="DeepSeek 模型">
<button type="button" class="pk-opt" role="radio" aria-checked="true"><span class="pk-radio"></span><span><b class="pk-opt-name">deepseek-flash <em class="pk-tag pk-tag--rec">DEFAULT</em></b><span class="pk-opt-desc">快、便宜</span></span><span class="pk-opt-key"></span></button>
<button type="button" class="pk-opt" role="radio" aria-checked="false"><span class="pk-radio"></span><span><b class="pk-opt-name">deepseek-v4-pro</b><span class="pk-opt-desc">更强，更贵</span></span><span class="pk-opt-key"></span></button>
</div>`)}
${row('说明', `<div class="r1t-line"><i class="pk-i pk-i--pen pk-i--12"></i><span class="dj-code">SKILL.md</span><em class="pk-tag pk-tag--rec">DEFAULT</em><span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--pen pk-i--12"></i>EDIT</button></div>
<p class="r1t-hint t-small"><i class="pk-i pk-i--shield pk-i--12"></i>发给 Agent 的说明，能改；受保护的地方、隐私文件夹这些固定的改不了</p>`)}
</section>`;

export const look = `<section class="pk-mod" aria-label="外观">
<p class="pk-mod-head"><span class="pk-mod-label">LOOK</span></p>
<div class="r1t-opts" role="radiogroup" aria-label="深色、浅色">
<button type="button" class="pk-opt" role="radio" aria-checked="true"><span class="pk-radio"></span><span><b class="pk-opt-name">跟随系统 <em class="pk-tag pk-tag--rec">DEFAULT</em></b></span><span class="pk-opt-key"></span></button>
<button type="button" class="pk-opt" role="radio" aria-checked="false"><span class="pk-radio"></span><span><b class="pk-opt-name">深色</b></span><span class="pk-opt-key"></span></button>
<button type="button" class="pk-opt" role="radio" aria-checked="false"><span class="pk-radio"></span><span><b class="pk-opt-name">浅色</b></span><span class="pk-opt-key"></span></button>
</div>
</section>`;

const RULES = [
  ['WebDriverManager 下的驱动', 'C:\\Users\\me\\', '.wdm\\*', '12-03'],
  ['测试缓存', 'C:\\Users\\me\\Projects\\', '*\\.pytest_cache', '12-05'],
];
const CATS = [
  ['项目依赖和构建产物', 'node_modules · .venv · __pycache__ · target · dist · .next · …'],
  ['下载缓存', 'npm · pnpm · Yarn · Bun · pip · uv · Poetry · Gradle · cargo · NuGet · …'],
  ['App 缓存', 'Edge · Chrome · Firefox · VS Code · Cursor · JetBrains · Slack · …'],
  ['系统', '用户 Temp · 崩溃转储 · 缩略图缓存 · 回收站 · 系统 Temp · Windows 更新缓存'],
];
const more = '<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm r1t-more" aria-expanded="false" aria-label="逐项开关" title="逐项开关"><i class="pk-i pk-i--triR pk-i--12"></i></button>';
export const clean = `<section class="pk-mod" aria-label="一键清理">
<p class="pk-mod-head"><span class="pk-mod-label">CLEAN</span><span class="pk-mod-note">一键清理</span></p>
${row('清哪几类', `<div class="r1t-sw">
${CATS.map(([n, ex]) => `<div class="r1t-cat"><div class="r1t-cath">${sw(true, n)}${more}</div><span class="dj-code">${esc(ex)}</span></div>`).join('\n')}
</div>
<p class="r1t-hint t-small"><i class="pk-i pk-i--shield pk-i--12"></i>要管理员权限的几项只列大小，交给 Windows</p>
<p class="r1t-hint t-small"><i class="pk-i pk-i--bang pk-i--12"></i>回收站清了就找不回</p>`)}
${row('很久没动', `<div class="r1t-days"><label class="pk-field"><span class="pk-prompt">›</span><span class="pk-field-value">30</span></label><span class="dj-name">天</span></div>
<p class="r1t-hint t-small">超过这么久的项目，依赖和构建产物默认勾上</p>`)}
${row('大文件', `<div class="r1t-days"><span class="dj-name">≥</span><label class="pk-field r1t-wide"><span class="pk-prompt">›</span><span class="pk-field-value">500</span></label><span class="dj-name">MB</span></div>
<div class="r1t-days"><label class="pk-field"><span class="pk-prompt">›</span><span class="pk-field-value">90</span></label><span class="dj-name">天没改过的标出来</span></div>`)}
</section>`;

const PRIV = ['C:\\Users\\me\\Documents\\', '私人', 'C:\\Users\\me\\Pictures\\', '家里', 'D:\\', '报税'];
export const privacy = `<section class="pk-mod" aria-label="隐私文件夹">
<p class="pk-mod-head"><span class="pk-mod-label">PRIVACY</span><span class="pk-mod-note">3 个文件夹</span></p>
<div class="r1t-list">${[0, 2, 4].map((i) => `<div class="r1t-item"><i class="pk-i pk-i--lock pk-i--12"></i><span class="dj-code"><em>${esc(PRIV[i])}</em>${esc(PRIV[i + 1])}</span><span></span>${x(PRIV[i] + PRIV[i + 1])}</div>`).join('')}</div>
<div class="r1t-line r1t-add"><button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--plus pk-i--12"></i>ADD</button><span class="dj-sp"></span></div>
<p class="r1t-hint t-small" style="margin-top:10px"><i class="pk-i pk-i--shield pk-i--12"></i>不进去看、不清理，名字也不发给模型</p>
</section>`;

export const rules = `<section class="pk-mod" aria-label="Agent 加的规则">
<p class="pk-mod-head"><span class="pk-mod-label">RULES</span><span class="pk-mod-note">Agent 加的 ${RULES.length} 条</span></p>
<div class="r1t-list">${RULES.map(([n, pre, p, d]) => `<div class="r1t-item"><i class="pk-i pk-i--folder pk-i--12"></i><span class="r1t-two"><span class="dj-name">${esc(n)}</span><span class="dj-code"><em>${esc(pre)}</em>${esc(p)}</span></span><span class="dj-code r1t-date">${d}</span>${x(n)}</div>`).join('')}</div>
<p class="r1t-hint t-small" style="margin-top:10px"><i class="pk-i pk-i--shield pk-i--12"></i>在一键清理里单独一类，查的是同一份受保护名单</p>
</section>`;

const about = `<section class="pk-mod" aria-label="关于和更新">
<p class="pk-mod-head"><span class="pk-mod-label">ABOUT</span></p>
<div class="r1t-ver"><b>1.0.0</b><span class="dj-code">Windows 11 x64</span></div>
<div class="r1t-line" style="margin-top:12px"><span class="r1t-ok t-small"><i class="pk-i pk-i--check pk-i--12"></i>已是最新</span><span class="dj-code r1t-date">今天 09:12 查过</span><span class="dj-sp"></span><button type="button" class="pk-btn pk-btn--sm"><i class="pk-i pk-i--globe pk-i--12"></i>CHECK</button></div>
<p class="r1t-hint t-small" style="margin-top:10px">更新来自 GitHub Release，打开 App 时自己查</p>
</section>`;

const body = `${topBar({ tab: 'SET', pending: 1 })}
<div class="dj-stage">
<div class="r1t-col">${agent}${look}</div>
<div class="r1t-col">${clean}</div>
<div class="r1t-col">${privacy}${rules}${about}</div>
</div>
${strip({ left: '', ask: { focus: false } })}`;

const title = '设置';
export default { file: 'R1-Set.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1t' }) };
