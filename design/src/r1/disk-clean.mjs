// R1 · 磁盘 · 按能不能清上色：同一次扫描，树图切到 CLEAN，两块板都收起来看整张图；选中 Docker 的 WSL 虚拟磁盘（要你定，不给删，交给 Agent）。
import { board } from '../lib/board.mjs';
import { W, H, SHELL_CSS, topBar, mapStage, strip, selection, panelTab } from '../lib/shell.mjs';
import { find } from '../lib/data.mjs';

const SEL = 'C:\\Users\\me\\AppData\\Local\\Docker\\wsl\\data\\ext4.vhdx';
const sel = find('Users', 'me', 'AppData', 'Local', 'Docker', 'wsl', 'data', 'ext4.vhdx');

const css = SHELL_CSS + `
.r1c .dj-acts .r1c-agent{margin-left:var(--space-3)}
`;

// WSL / Docker virtual disks get no delete button (requirements: system commands, handed to the Agent as a card).
const left = `${selection(sel, SEL, { acts: false })}
<span class="dj-acts">
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--out"></i>SHOW</button>
<button type="button" class="pk-btn pk-btn--ghost pk-btn--sm"><i class="pk-i pk-i--file"></i>COPY PATH</button>
<button type="button" class="pk-btn pk-btn--sm r1c-agent"><i class="pk-i pk-i--chat"></i>ASK AGENT</button>
</span>`;

const body = `${topBar({ tab: 'DISK', pending: 1 })}
${mapStage(undefined, { look: 'clean', selected: [SEL] })}
${panelTab({ corner: 'tl', label: 'TREE', aria: '展开文件树' })}
${panelTab({ corner: 'tr', label: 'AGENT', aria: '展开 Agent', pending: 1 })}
${strip({ left, ask: { ctx: 'EXT4.VHDX', focus: false } })}`;

const title = '磁盘 · 按能不能清上色';
export default { file: 'R1-Disk-Clean.dc.html', title, w: W, h: H, html: board({ title, w: W, h: H, css, body, rootClass: 'r1c' }) };
