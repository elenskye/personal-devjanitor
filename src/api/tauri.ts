// Real backend: thin wrappers over the Rust commands. The only file (with @tauri-apps/api/window and /event) that talks to Tauri.
// Command names and argument names: the comment block in ./types.ts (Tauri maps camelCase args to the snake_case Rust params).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { Api, AppInfo, Drive, MapData, NodeInfo, Page, RecycleResult, Row, ScanEvent, ScanFailure, ScanProgress, ScanSummary, SearchResult, Settings, StoredScan, TypeRow } from './types';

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

export const tauriApi: Api = {
  appInfo: () => invoke<AppInfo>('app_info'),
  settingsGet: () => invoke<Settings>('settings_get'),
  settingsSet: (patch) => invoke<Settings>('settings_set', { patch }),
  drivesList: () => invoke<Drive[]>('drives_list'),
  scan: {
    list: () => invoke<StoredScan[]>('scan_list'),
    start: (driveId) => invoke<{ started: boolean }>('scan_start', { driveId }),
    cancel: () => invoke<void>('scan_cancel'),
    summary: (driveId) => invoke<ScanSummary | null>('scan_summary', { driveId }),
    children: (driveId, nodeId, sort, desc, offset, limit) => invoke<Page<Row>>('scan_children', { driveId, nodeId, sort, desc, offset, limit }),
    node: (driveId, nodeId) => invoke<NodeInfo>('scan_node', { driveId, nodeId }),
    map: (driveId, nodeId, maxBlocks) => invoke<MapData>('scan_map', { driveId, nodeId, maxBlocks }),
    types: (driveId, nodeId, cat, limit) => invoke<TypeRow[]>('scan_types', { driveId, nodeId, cat, limit }),
    search: (driveId, nodeId, query, limit) => invoke<SearchResult>('scan_search', { driveId, nodeId, query, limit }),
    onEvent,
  },
  item: {
    show: (driveId, nodeId) => invoke<void>('item_show', { driveId, nodeId }),
    recycle: (driveId, nodeId) => invoke<RecycleResult>('item_recycle', { driveId, nodeId }),
  },
  win: {
    minimize: () => win().minimize(),
    toggleMaximize: () => win().toggleMaximize(),
    close: () => win().close(),
    isMaximized: () => win().isMaximized(),
    onResized: (cb) => win().onResized(() => cb()),
  },
};
