// Real backend: thin wrappers over the Rust commands. The only file (with @tauri-apps/api/window and /event) that talks to Tauri.
// Command names and argument names: the comment block in ./types.ts (Tauri maps camelCase args to the snake_case Rust params).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type {
  AgentCard, AgentRule, AgentSkill, AgentState, AgentTurn,
  Api, AppInfo, AppStep, AppsReport, CleanItem, CleanProgress, CleanReport, CleanRule, Drive, DupeProgress, DupeResult, EnvReport, Leftover, ListApi, ListResult, MapData, NodeInfo, Page,
  RecycleManyResult, RecycleResult, Residue, ResidueReport, Row, ScanEvent, ScanFailure, ScanPlace, ScanProgress, ScanSummary, SearchResult, Settings, SlimReport, StoredScan, SystemItem, TypeRow, UpdateInfo,
} from './types';

// Window calls need capabilities on the Rust side: core:window:allow-minimize, -toggle-maximize, -close, -is-maximized,
// -start-dragging and -internal-toggle-maximize (the last two for data-tauri-drag-region). Events need core:event:default.
const win = () => getCurrentWindow();

async function onEvent(cb: (e: ScanEvent) => void): Promise<() => void> {
  const offs = await Promise.all([
    listen<ScanProgress>('scan://progress', (e) => cb({ kind: 'progress', data: e.payload })),
    listen<ScanSummary>('scan://done', (e) => cb({ kind: 'done', data: e.payload })),
    listen<ScanFailure>('scan://error', (e) => cb({ kind: 'error', data: e.payload })),
  ]);
  return () => offs.forEach((off) => off());
}

type DupesEvent = Parameters<Parameters<ListApi['onDupes']>[0]>[0];
async function onDupes(cb: (e: DupesEvent) => void): Promise<() => void> {
  const offs = await Promise.all([
    listen<DupeProgress>('dupes://progress', (e) => cb({ kind: 'progress', data: e.payload })),
    listen<DupeResult>('dupes://done', (e) => cb({ kind: 'done', data: e.payload })),
    listen<ScanFailure>('dupes://error', (e) => cb({ kind: 'error', data: e.payload })),
  ]);
  return () => offs.forEach((off) => off());
}

export const tauriApi: Api = {
  appInfo: () => invoke<AppInfo>('app_info'),
  settingsGet: () => invoke<Settings>('settings_get'),
  settingsSet: (patch) => invoke<Settings>('settings_set', { patch }),
  drivesList: () => invoke<Drive[]>('drives_list'),
  scan: {
    list: () => invoke<StoredScan[]>('scan_list'),
    start: (driveId) => invoke<{ started: boolean }>('scan_start', { driveId }),
    cancel: () => invoke<void>('scan_cancel'),
    quiet: () => invoke<boolean>('scan_quiet'),
    summary: (driveId) => invoke<ScanSummary | null>('scan_summary', { driveId }),
    carry: (driveId, finishedAt, at) => invoke<ScanPlace | null>('scan_carry', { driveId, finishedAt, at }),
    children: (driveId, nodeId, sort, desc, offset, limit) => invoke<Page<Row>>('scan_children', { driveId, nodeId, sort, desc, offset, limit }),
    node: (driveId, nodeId) => invoke<NodeInfo>('scan_node', { driveId, nodeId }),
    map: (driveId, nodeId, maxBlocks) => invoke<MapData>('scan_map', { driveId, nodeId, maxBlocks }),
    types: (driveId, nodeId, cat, limit) => invoke<TypeRow[]>('scan_types', { driveId, nodeId, cat, limit }),
    search: (driveId, nodeId, query, limit) => invoke<SearchResult>('scan_search', { driveId, nodeId, query, limit }),
    onEvent,
  },
  item: {
    show: (driveId, nodeId) => invoke<void>('item_show', { driveId, nodeId }),
    recycle: (driveId, nodeId, path) => invoke<RecycleResult>('item_recycle', { driveId, nodeId, path }),
    recycleMany: (items) => invoke<RecycleManyResult>('items_recycle', { items }),
    pickFolder: () => invoke<string | null>('pick_folder'),
  },
  clean: {
    rules: () => invoke<CleanRule[]>('clean_rules'),
    items: (driveId) => invoke<CleanItem[]>('clean_items', { driveId }),
    check: (driveId, ids) => invoke<{ id: string; inUse: string | null }[]>('clean_check', { driveId, ids }),
    run: (driveId, ids, scannedAt) => invoke<CleanReport>('clean_run', { driveId, ids, scannedAt }),
    onProgress: async (cb) => listen<CleanProgress>('clean://progress', (e) => cb(e.payload)),
    slim: () => invoke<SlimReport>('winsxs_slim'),
    slimStop: () => invoke<void>('winsxs_slim_stop'),
    onSlim: async (cb) => listen<{ percent: number }>('slim://progress', (e) => cb(e.payload)),
  },
  list: {
    big: (driveId, limit) => invoke<ListResult>('list_big', { driveId, limit }),
    packs: (driveId, limit) => invoke<ListResult>('list_packs', { driveId, limit }),
    system: (driveId) => invoke<SystemItem[]>('list_system', { driveId }),
    leftovers: (driveId) => invoke<Leftover[]>('list_leftovers', { driveId }),
    dupesStart: (driveIds) => invoke<{ started: boolean }>('dupes_start', { driveIds }),
    dupesCancel: () => invoke<void>('dupes_cancel'),
    dupesResult: () => invoke<DupeResult | null>('dupes_result'),
    onDupes,
  },
  env: { report: () => invoke<EnvReport>('env_report') },
  apps: {
    list: () => invoke<AppsReport>('apps_list'),
    uninstall: (ids) => invoke<{ steps: AppStep[]; residues: Residue[] }>('apps_uninstall', { ids }),
    next: (id) => invoke<void>('apps_next', { id }),
    stop: () => invoke<void>('apps_stop'),
    recycle: (ids) => invoke<ResidueReport>('apps_recycle', { ids }),
    forget: (id) => invoke<{ backup: string; residues: Residue[] }>('apps_forget', { id }),
    onStep: async (cb) => listen<AppStep>('apps://step', (e) => cb(e.payload)),
  },
  agent: {
    state: () => invoke<AgentState>('agent_state'),
    ask: (text, context) => invoke<AgentTurn>('agent_ask', { text, context }),
    stop: () => invoke<void>('agent_stop'),
    retry: (turnId) => invoke<AgentTurn>('agent_retry', { turnId }),
    fresh: () => invoke<AgentState>('agent_new'),
    card: (cardId, action) => invoke<AgentCard>('agent_card', { cardId, action }),
    keySet: (provider, key) => invoke<void>('agent_key_set', { provider, key }),
    keyClear: (provider) => invoke<void>('agent_key_clear', { provider }),
    skillGet: () => invoke<AgentSkill>('agent_skill_get'),
    skillSet: (text) => invoke<AgentSkill>('agent_skill_set', { text }),
    rules: () => invoke<AgentRule[]>('agent_rules'),
    ruleRemove: (id) => invoke<AgentRule[]>('agent_rule_remove', { id }),
    openSource: (turnId, n) => invoke<void>('agent_source_open', { turnId, n }),
    openBin: () => invoke<void>('open_bin'),
    onEvent: async (cb) => {
      const offs = await Promise.all([
        listen<AgentTurn>('agent://turn', (e) => cb({ kind: 'turn', data: e.payload })),
        listen<AgentCard>('agent://card', (e) => cb({ kind: 'card', data: e.payload })),
      ]);
      return () => offs.forEach((off) => off());
    },
  },
  update: {
    status: () => invoke<UpdateInfo>('update_status'),
    check: () => invoke<UpdateInfo>('update_check'),
    install: () => invoke<void>('update_install'),
    later: () => invoke<UpdateInfo>('update_later'),
    onStatus: async (cb) => listen<UpdateInfo>('update://status', (e) => cb(e.payload)),
  },
  win: {
    minimize: () => win().minimize(),
    toggleMaximize: () => win().toggleMaximize(),
    close: () => win().close(),
    isMaximized: () => win().isMaximized(),
    onResized: (cb) => win().onResized(() => cb()),
  },
};
