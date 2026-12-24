// Browser-only updater (?mock). `?update=latest|checking|downloading|ready|installing|error|noKey|sandbox` picks a still state
// for screenshots; without it the flow is idle → checking (~1 s) → latest, and CHECK repeats checking → latest.
import { MiB } from '../../lib/size';
import type { UpdateApi, UpdateInfo, UpdateStatus } from '../types';

export const MOCK_UPDATE_NOTES = '清理页：重复文件按修改时间排序\n修了扫描取消后进度条不归零\nAgent 的提议卡片更紧凑';

export function mockUpdateStart(param: string | null, now = Date.now()): UpdateStatus | null {
  const checkedAt = now - 60_000;
  switch (param) {
    case 'latest': return { state: 'latest', checkedAt };
    case 'checking': return { state: 'checking' };
    case 'downloading': return { state: 'downloading', version: '1.0.1', got: 38 * MiB, total: 102 * MiB, checkedAt };
    case 'ready': return { state: 'ready', version: '1.0.1', notes: MOCK_UPDATE_NOTES, date: now - 86_400_000, checkedAt };
    case 'installing': return { state: 'installing', version: '1.0.1' };
    case 'error': return { state: 'error', message: '连不上 github.com（超时）', checkedAt };
    case 'noKey': return { state: 'off', reason: 'noKey' };
    case 'sandbox': return { state: 'off', reason: 'sandbox' };
    default: return null;
  }
}

export function createMockUpdate(param: string | null, checkMs = 1000): UpdateApi {
  const still = mockUpdateStart(param);
  let info: UpdateInfo = { status: still ?? { state: 'idle' }, dismissed: false };
  let started = false;
  const subs = new Set<(u: UpdateInfo) => void>();
  const set = (patch: Partial<UpdateInfo>) => { info = { ...info, ...patch }; subs.forEach((cb) => cb(info)); return info; };
  const runCheck = () => {
    set({ status: { state: 'checking' } });
    setTimeout(() => { if (info.status.state === 'checking') set({ status: { state: 'latest', checkedAt: Date.now() } }); }, checkMs);
  };
  return {
    status: async () => {
      if (!started && !still) { started = true; setTimeout(runCheck, 300); }
      return info;
    },
    check: async () => {
      const s = info.status.state;
      if (s === 'latest' || s === 'error' || s === 'idle') runCheck();
      return info;
    },
    install: async () => {
      if (info.status.state === 'ready') set({ status: { state: 'installing', version: info.status.version } });
    },
    later: async () => set({ dismissed: true }),
    onStatus: async (cb) => { subs.add(cb); return () => { subs.delete(cb); }; },
  };
}
