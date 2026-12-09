// R1 · 环境 · C: 还没扫过：工具照样认出来（版本、位置、默认），大小写「—」、条是空的；认不出来的文件夹要扫过才有，这一块不出。
// 顶上一行提示先扫，SCAN C: 跳到磁盘页开始扫。没选中什么，底条左边空着。
import { board } from '../lib/board.mjs';
import { W, H, topBar, strip } from '../lib/shell.mjs';
import { ENV_CSS, envStage } from './env.mjs';

const title = '环境 · C: 还没扫过';
const body = `${topBar({ tab: 'ENV', drives: false, right: '' })}
${envStage('', { none: true })}
${strip({ ask: { focus: false } })}`;

export default { file: 'R1-Env-None.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: ENV_CSS, body, rootClass: 'r1v' }) };
