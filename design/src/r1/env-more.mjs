// R1 · 环境 · 往下滚：板块多了一屏放不下，舞台往下滚（顶上一行合计不动）。选中 Ollama 的模型文件夹（缓存和数据那段）。
import { board } from '../lib/board.mjs';
import { W, H, topBar, strip } from '../lib/shell.mjs';
import { ENV_CSS, envStage, envSel, GROUPS } from './env.mjs';

const sel = GROUPS.find((g) => g.id === 'ai').tools[0].c[0];
const title = '环境 · 往下滚';
const body = `${topBar({ tab: 'ENV', pending: 1 })}
${envStage(sel.path, { scroll: 420 })}
${strip({ left: envSel(sel.path, sel.size), ask: { ctx: 'MODELS', focus: false } })}`;

export default { file: 'R1-Env-More.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: ENV_CSS, body, rootClass: 'r1v' }) };
