// Browser-only backend (?mock, or any page outside Tauri): no Rust. Drives are the design's invented ones;
// settings live in localStorage so a reload keeps them.
import type { AgentApi, Api, AppInfo, AppsApi, CleanApi, Drive, EnvApi, ItemApi, ListApi, ScanApi, Settings } from './types';
import { GiB } from '../lib/size';
import { createMockUpdate } from './mock/update';

const gib = (n: number) => Math.round(n * GiB);

export const MOCK_DRIVES: readonly Drive[] = [
  { id: 'C:', letter: 'C:', label: 'Windows', fs: 'NTFS', totalBytes: gib(476), usedBytes: gib(397.9), removable: false, fast: true },
  { id: 'D:', letter: 'D:', label: 'Data', fs: 'NTFS', totalBytes: gib(931), usedBytes: gib(318), removable: false, fast: true },
  { id: 'E:', letter: 'E:', label: 'USB', fs: 'exFAT', totalBytes: gib(119), usedBytes: gib(23.4), removable: true, fast: false },
];

export const MOCK_SETTINGS_KEY = 'dj.mock.settings';
/** The Rust defaults, plus the design's three privacy folders (R1-Set) so the closed blocks show on the fake drives. */
export const MOCK_DEFAULTS: Settings = {
  theme: 'system', agentModel: 'deepseek-flash', idleDays: 30, bigMinBytes: 500 * 1024 ** 2, bigOldDays: 90, skipRules: [],
  privacy: ['C:\\Users\\me\\Documents\\私人', 'C:\\Users\\me\\Pictures\\家里', 'D:\\报税'],
};

function load(): Settings {
  try {
    const raw = localStorage.getItem(MOCK_SETTINGS_KEY);
    if (raw) return { ...MOCK_DEFAULTS, ...(JSON.parse(raw) as Partial<Settings>) };
  } catch { /* corrupt or unavailable storage: fall back to defaults */ }
  return { ...MOCK_DEFAULTS };
}
/** The stored mock settings, synchronously (the mock backend decides privacy and cleanability with them). */
export const mockSettings = load;

const noop = async () => {};

// Scans, the map, the tree: ./mock/backend, imported on first use so the fake drive stays out of the main bundle.
// No promise cache: the module is cached by the loader, and mockBackend() follows resetMockBackend() in tests.
const be = () => import('./mock/backend').then((m) => m.mockBackend());

const scan: ScanApi = {
  list: () => be().then((b) => b.list()),
  start: (id) => be().then((b) => b.start(id)),
  cancel: () => be().then((b) => b.cancel()),
  quiet: async () => true,
  summary: (id) => be().then((b) => b.summary(id)),
  carry: (id, finishedAt, at) => be().then((b) => b.carry(id, finishedAt, at)),
  children: (id, n, sort, desc, offset, limit) => be().then((b) => b.children(id, n, sort, desc, offset, limit)),
  node: (id, n) => be().then((b) => b.node(id, n)),
  map: (id, n, max) => be().then((b) => b.map(id, n, max)),
  types: (id, n, cat, limit) => be().then((b) => b.types(id, n, cat, limit)),
  search: (id, n, q, limit) => be().then((b) => b.search(id, n, q, limit)),
  onEvent: (cb) => be().then((b) => b.onEvent(cb)),
};
const item: ItemApi = {
  show: (id, n) => be().then((b) => b.show(id, n)),
  recycle: (id, n, path) => be().then((b) => b.recycle(id, n, path)),
  recycleMany: (items) => be().then((b) => b.recycleMany(items)),
  pickFolder: () => be().then((b) => b.pickFolder()),
};
const clean: CleanApi = {
  rules: () => be().then((b) => b.clean.rules()),
  items: (id) => be().then((b) => b.clean.items(id)),
  check: (id, ids) => be().then((b) => b.clean.check(id, ids)),
  run: (id, ids) => be().then((b) => b.clean.run(id, ids)),
  onProgress: (cb) => be().then((b) => b.clean.onProgress(cb)),
  slim: () => be().then((b) => b.clean.slim()),
  slimStop: () => be().then((b) => b.clean.slimStop()),
  onSlim: (cb) => be().then((b) => b.clean.onSlim(cb)),
};
const list: ListApi = {
  big: (id, limit) => be().then((b) => b.clean.big(id, limit)),
  packs: (id, limit) => be().then((b) => b.clean.packs(id, limit)),
  system: (id) => be().then((b) => b.clean.system(id)),
  leftovers: (id) => be().then((b) => b.clean.leftovers(id)),
  dupesStart: (ids) => be().then((b) => b.clean.dupesStart(ids)),
  dupesCancel: () => be().then((b) => b.clean.dupesCancel()),
  dupesResult: () => be().then((b) => b.clean.dupesResult()),
  onDupes: (cb) => be().then((b) => b.clean.onDupes(cb)),
};

const env: EnvApi = {
  report: async () => {
    const [b, m] = await Promise.all([be(), import('./mock/env')]);
    const scanned = new Set((await b.list()).map((x) => x.driveId));
    return m.mockEnvReport({ scanned, tree: (id) => b.tree(id) });
  },
};

// APPS: ./mock/apps over the same trees
const ap = () => Promise.all([import('./mock/apps'), be()]).then(([m, b]) => m.mockApps(b));
const apps: AppsApi = {
  list: () => ap().then((a) => a.list()),
  uninstall: (ids) => ap().then((a) => a.uninstall(ids)),
  next: (id) => ap().then((a) => a.next(id)),
  stop: () => ap().then((a) => a.stop()),
  recycle: (ids) => ap().then((a) => a.recycle(ids)),
  forget: (id) => ap().then((a) => a.forget(id)),
  onStep: (cb) => ap().then((a) => a.onStep(cb)),
};

// The scripted Agent (./mock/agent) over the same backend; loaded on first use like the backend itself.
const ag = () => Promise.all([import('./mock/agent'), be()]).then(([m, b]) => m.mockAgent(b));
const agent: AgentApi = {
  state: () => ag().then((a) => a.state()),
  ask: (text, ctx) => ag().then((a) => a.ask(text, ctx)),
  stop: () => ag().then((a) => a.stop()),
  retry: (id) => ag().then((a) => a.retry(id)),
  fresh: () => ag().then((a) => a.fresh()),
  card: (id, action) => ag().then((a) => a.card(id, action)),
  keySet: (p, key) => ag().then((a) => a.keySet(p, key)),
  keyClear: (p) => ag().then((a) => a.keyClear(p)),
  skillGet: () => ag().then((a) => a.skillGet()),
  skillSet: (text) => ag().then((a) => a.skillSet(text)),
  rules: () => ag().then((a) => a.rules()),
  ruleRemove: (id) => ag().then((a) => a.ruleRemove(id)),
  openSource: (id, n) => ag().then((a) => a.openSource(id, n)),
  openBin: async () => {},
  onEvent: (cb) => ag().then((a) => a.onEvent(cb)),
};

const update = createMockUpdate(typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('update'));

export const mockApi: Api = {
  appInfo: async (): Promise<AppInfo> => ({ version: __APP_VERSION__, mode: 'mock', dataDir: 'C:\\Users\\me\\AppData\\Local\\com.elenskye.devjanitor' }),
  settingsGet: async () => load(),
  settingsSet: async (patch) => {
    const next = { ...load(), ...patch };
    try { localStorage.setItem(MOCK_SETTINGS_KEY, JSON.stringify(next)); } catch { /* keep in memory only */ }
    return next;
  },
  drivesList: () => be().then((b) => b.drives()),
  scan,
  item,
  clean,
  list,
  env,
  apps,
  agent,
  update,
  win: { minimize: noop, toggleMaximize: noop, close: noop, isMaximized: async () => false, onResized: async () => () => {} },
};
