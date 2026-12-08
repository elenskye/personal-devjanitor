// R1 · 磁盘 · 加宽：文件树头上的 WIDE 点开，面板加宽到 600 px，多出 FILES 和 MODIFIED 两列；SIZE 列用 ON DISK（占用空间）或 LENGTH（文件长度）。
import { board } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, treePanel, panelTab } from '../lib/shell.mjs';
import { find } from '../lib/data.mjs';

const SEL = 'C:\\Users\\me\\Projects\\notes-sync\\target';
const sel = find('Users', 'me', 'Projects', 'notes-sync', 'target');
const body = `${topBar({ tab: 'DISK', pending: 1 })}
${mapStage(undefined, { look: 'cat', selected: [SEL] })}
${treePanel({ expanded: ['C:\\Users', 'C:\\Users\\me', 'C:\\Users\\me\\Projects', 'C:\\Users\\me\\Projects\\notes-sync'], selected: SEL, wide: true })}
${panelTab({ corner: 'tr', label: 'AGENT', aria: '展开 Agent', pending: 1 })}
${strip({ left: selection(sel, SEL), ask: { ctx: 'TARGET', focus: false } })}`;

const title = '磁盘 · 加宽文件树';
export default { file: 'R1-Disk-Wide.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css: SHELL_CSS, body, rootClass: 'r1w' }) };
