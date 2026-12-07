// Real backend: thin wrappers over the Rust commands. The only file (with @tauri-apps/api/window below) that talks to Tauri.
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { Api, AppInfo, Drive, Settings } from './types';

// Window calls need capabilities on the Rust side: core:window:allow-minimize, -toggle-maximize, -close, -is-maximized,
// -start-dragging and -internal-toggle-maximize (the last two for data-tauri-drag-region).
const win = () => getCurrentWindow();

export const tauriApi: Api = {
  appInfo: () => invoke<AppInfo>('app_info'),
  settingsGet: () => invoke<Settings>('settings_get'),
  settingsSet: (patch) => invoke<Settings>('settings_set', { patch }),
  drivesList: () => invoke<Drive[]>('drives_list'),
  win: {
    minimize: () => win().minimize(),
    toggleMaximize: () => win().toggleMaximize(),
    close: () => win().close(),
    isMaximized: () => win().isMaximized(),
    onResized: (cb) => win().onResized(() => cb()),
  },
};
