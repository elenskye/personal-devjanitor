// The Phase 2 command contract, shared with the Rust side (src-tauri commands, snake_case; JSON camelCase). Keep verbatim.
export type Mode = 'real' | 'sandbox' | 'mock';
export interface AppInfo { version: string; mode: Mode; dataDir: string }
export type ThemePref = 'system' | 'dark' | 'light';
export interface Settings { theme: ThemePref }            // grows in later phases
export interface Drive {
  id: string;            // stable id, e.g. "C:"
  letter: string;        // "C:"
  label: string;         // "Windows"
  fs: string;            // "NTFS" | "exFAT" | …
  totalBytes: number;
  usedBytes: number;
  removable: boolean;
  fast: boolean;         // the MFT path can be used (NTFS, local fixed drive)
}
// app_info() -> AppInfo
// settings_get() -> Settings
// settings_set(patch: Partial<Settings>) -> Settings      // returns the stored settings after the patch
// drives_list() -> Drive[]

/** The window the app draws itself in (no system title bar). No-ops in mock. */
export interface WindowApi {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMaximized(): Promise<boolean>;
  /** Calls `cb` after every resize (maximise / restore / snap change the state); returns the unsubscribe. */
  onResized(cb: () => void): Promise<() => void>;
}

/** Everything the UI may ask of the backend. The only implementations are ./tauri.ts and ./mock.ts. */
export interface Api {
  appInfo(): Promise<AppInfo>;
  settingsGet(): Promise<Settings>;
  settingsSet(patch: Partial<Settings>): Promise<Settings>;
  drivesList(): Promise<Drive[]>;
  win: WindowApi;
}
