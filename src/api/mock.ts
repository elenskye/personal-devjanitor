// Browser-only backend (?mock, or any page outside Tauri): no Rust. Drives are the design's invented ones;
// settings live in localStorage so a reload keeps them.
import type { Api, AppInfo, Drive, ItemApi, ScanApi, Settings } from './types';

const GiB = 1024 ** 3;
const gib = (n: number) => Math.round(n * GiB);

export const MOCK_DRIVES: readonly Drive[] = [
  { id: 'C:', letter: 'C:', label: 'Windows', fs: 'NTFS', totalBytes: gib(476), usedBytes: gib(397.9), removable: false, fast: true },
  { id: 'D:', letter: 'D:', label: 'Data', fs: 'NTFS', totalBytes: gib(931), usedBytes: gib(318), removable: false, fast: true },
  { id: 'E:', letter: 'E:', label: 'USB', fs: 'exFAT', totalBytes: gib(119), usedBytes: gib(23.4), removable: true, fast: false },
];

export const MOCK_SETTINGS_KEY = 'dj.mock.settings';
const DEFAULTS: Settings = { theme: 'system' };

function load(): Settings {
  try {
    const raw = localStorage.getItem(MOCK_SETTINGS_KEY);
    if (raw) return { ...DEFAULTS, ...(JSON.parse(raw) as Partial<Settings>) };
  } catch { /* corrupt or unavailable storage: fall back to defaults */ }
  return { ...DEFAULTS };
}

const noop = async () => {};

// Scans, the map, the tree: ./mock/backend, imported on first use so the fake drive stays out of the main bundle.
type Backend = import('./mock/backend').MockBackend;
let backend: Promise<Backend> | null = null;
const be = () => (backend ??= import('./mock/backend').then((m) => m.mockBackend()));

const scan: ScanApi = {
  list: () => be().then((b) => b.list()),
  start: (id) => be().then((b) => b.start(id)),
  cancel: () => be().then((b) => b.cancel()),
  summary: (id) => be().then((b) => b.summary(id)),
  children: (id, n, sort, desc, offset, limit) => be().then((b) => b.children(id, n, sort, desc, offset, limit)),
  node: (id, n) => be().then((b) => b.node(id, n)),
  map: (id, n, max) => be().then((b) => b.map(id, n, max)),
  types: (id, n, cat, limit) => be().then((b) => b.types(id, n, cat, limit)),
  search: (id, n, q, limit) => be().then((b) => b.search(id, n, q, limit)),
  onEvent: (cb) => be().then((b) => b.onEvent(cb)),
};
const item: ItemApi = {
  show: (id, n) => be().then((b) => b.show(id, n)),
  recycle: (id, n) => be().then((b) => b.recycle(id, n)),
};

export const mockApi: Api = {
  appInfo: async (): Promise<AppInfo> => ({ version: __APP_VERSION__, mode: 'mock', dataDir: 'C:\\Users\\me\\AppData\\Local\\DevJanitor' }),
  settingsGet: async () => load(),
  settingsSet: async (patch) => {
    const next = { ...load(), ...patch };
    try { localStorage.setItem(MOCK_SETTINGS_KEY, JSON.stringify(next)); } catch { /* keep in memory only */ }
    return next;
  },
  drivesList: async () => MOCK_DRIVES.map((d) => ({ ...d })),
  scan,
  item,
  win: { minimize: noop, toggleMaximize: noop, close: noop, isMaximized: async () => false, onResized: async () => () => {} },
};
