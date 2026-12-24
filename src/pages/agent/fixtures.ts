// Test fixtures: plain turns and cards.
import type { AgentTurn, CommandCard, MoveCard, RuleCard, TrashCard, TrashItem } from '../../api/types';

export const turn = (o: Partial<AgentTurn> = {}): AgentTurn => ({
  id: 't1', ask: 'q', context: null, fromCard: null, at: 1, steps: [], answer: '', sources: [], tally: null, cardIds: [], state: 'running', error: null, tookMs: 0, ...o,
});
export const cmd = (o: Partial<CommandCard> = {}): CommandCard => ({
  id: 'c1', turnId: 't1', kind: 'command', state: 'waiting', at: 1, command: 'docker system prune', what: 'w', frees: null, undo: null, risk: 'low', admin: false,
  exitCode: null, output: '', startedAt: null, tookMs: null, ...o,
});


export const item = (o: Partial<TrashItem> = {}): TrashItem => ({
  id: 'C:1', path: 'C:\\Users\\me\\Downloads\\ubuntu.iso', driveId: 'C:', nodeId: 1, bytes: 6.1 * 1024 ** 3, why: '系统镜像', protectedWhy: null, checked: true, state: 'waiting', detail: null, ...o,
});
export const trash = (o: Partial<TrashCard> = {}): TrashCard => ({
  id: 'c1', turnId: 't1', kind: 'trash', state: 'waiting', at: 1,
  items: [item(), item({ id: 'C:2', path: 'C:\\Users\\me\\Projects\\old-experiments', nodeId: 2, bytes: 4.5 * 1024 ** 3, why: '4 个月没动' }), item({ id: 'C:3', path: 'C:\\ProgramData\\Package Cache', nodeId: 3, bytes: 4.4 * 1024 ** 3, protectedWhy: '安装程序修复、卸载时要用', checked: false })],
  ...o,
});
export const move = (o: Partial<MoveCard> = {}): MoveCard => ({
  id: 'c1', turnId: 't1', kind: 'move', state: 'waiting', at: 1, from: 'C:\\Users\\me\\Projects\\old', to: 'D:\\Moved\\old', nodeId: 2, what: 'folder', link: false, admin: false,
  files: 12, bytes: 4 * 1024 ** 3, why: '很久没动', drives: [{ id: 'D:', label: 'Data', free: 600 * 1024 ** 3, to: 'D:\\Moved\\old' }, { id: 'F:', label: '', free: 90 * 1024 ** 3, to: 'F:\\Moved\\old' }],
  back: false, proposedBack: false, resume: false, phase: null, doneBytes: 0, totalBytes: 0, detail: null, ...o,
});
export const rule = (o: Partial<RuleCard> = {}): RuleCard => ({
  id: 'c1', turnId: 't1', kind: 'rule', state: 'waiting', at: 1, name: 'Turborepo 的缓存', pattern: 'Projects\\*\\.turbo', rebuild: '下次 turbo build 自己生成', defaultOn: false, matches: 3, bytes: 1.2 * 1024 ** 3, ruleId: null, ...o,
});
