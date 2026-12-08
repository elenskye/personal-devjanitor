// The command contract, shared with the Rust side (src-tauri commands, snake_case; JSON camelCase). Keep verbatim.
// Phase 2: app / settings / drives / window. Phase 4: scan, map, tree, search, types, row actions.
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

// ---------------------------------------------------------------- Phase 4: scan

/** A command failure: `invoke` rejects with this object. */
export interface CmdError { code: ErrorCode | string; message: string }
/** Codes the page branches on. */
export type ErrorCode =
  | 'io' | 'db' | 'refused' | 'ntfs' | 'helper' | 'uacDenied' | 'noDataDir' | 'dbTooNew'
  | 'notScanned'   // no scan of that drive (memory or scan.db)
  | 'cancelled'    // the scan was stopped (scan://error), or the owner cancelled Windows' "delete permanently?" (item_recycle)
  | 'protected'    // item_recycle on a protected place
  | 'gone'         // the item is no longer on disk (item_show / item_recycle); the tree drops it
  | 'unsupported'; // not available here (e.g. real-mode actions off Windows)

export type Source = 'mft' | 'walk';

/** File category: what the treemap colours by (order = legend order). */
export type Cat = 'sys' | 'app' | 'dev' | 'cache' | 'media' | 'doc' | 'pack' | 'other';
export const CATS: readonly Cat[] = ['sys', 'app', 'dev', 'cache', 'media', 'doc', 'pack', 'other'];

/** A finished scan (`scan://done`, scan_summary). Bytes are allocated bytes unless named otherwise. */
export interface ScanSummary {
  driveId: string;
  source: Source;
  tookMs: number;
  /** Unix ms when the scan finished. */
  finishedAt: number;
  nodes: number;
  files: number;
  dirs: number;
  allocBytes: number;
  /** The volume's used bytes as Windows reports them (total − free); null when unknown. */
  volumeUsed: number | null;
  /** MFT: what NTFS holds back beyond the clusters files use. */
  reservedBytes: number | null;
  /** Used bytes the tree can't account for: drawn as its own hatched block / row「差额」. */
  gapBytes: number;
  /** The MFT was planned but the walk ran: why (`uacDenied`, `helper`, `ntfs`…); null otherwise. */
  fallback: string | null;
  /** Walk: folders that could not be listed — count, and the first few paths (full, `C:\…`). */
  deniedCount: number;
  denied: string[];
}

/** A stored scan, cheap to list at startup (no tree loaded). */
export interface StoredScan { driveId: string; source: Source; finishedAt: number; tookMs: number; nodes: number }

/** `scan://progress`, at most every 100 ms. */
export interface ScanProgress {
  driveId: string;
  /** read = reading the drive; build = building the tree (no counts move). */
  phase: 'read' | 'build';
  entries: number;
  /** Allocated bytes seen so far. Progress = bytes / volumeUsed (both readers; MFT may also give done / total). */
  bytes: number;
  done: number;
  total: number;
  /** Walk: a folder being listed now (full path); null for the MFT. */
  at: string | null;
  /** Optional, not sent by Rust yet (the mock does; R1-Disk-Slow lists them while the walk runs). Walk only: folders that could not be
   *  listed so far — count, and the first few full paths. Optional: the page shows no list when they are missing. */
  deniedCount?: number;
  denied?: string[];
}
export interface ScanFailure { driveId: string; code: ErrorCode | string; message: string }

export type ScanEvent =
  | { kind: 'progress'; data: ScanProgress }
  | { kind: 'done'; data: ScanSummary }
  | { kind: 'error'; data: ScanFailure };

export type SortKey = 'alloc' | 'len' | 'name' | 'files' | 'modified';

/** One file or folder of the latest scan. Ids are stable for the session; they change after a rescan. */
export interface Row {
  id: number;
  name: string;
  isDir: boolean;
  /** Length (files) / sum of lengths (folders). */
  len: number;
  /** Allocated bytes: what the map and % use by default. */
  alloc: number;
  /** Files / folders below (a file: files = 1). */
  files: number;
  dirs: number;
  /** Children count (0 for files and empty folders). */
  kids: number;
  /** Unix ms; 0 = unknown. */
  modified: number;
  cat: Cat;
  /** Protected place (docs/requirements.md「安全」): no RECYCLE, never cleaned. */
  lock: boolean;
  /** A further name of a hard-linked file: sizes 0 (counted at another name). */
  linkDup: boolean;
}

export interface Page<T> { total: number; rows: T[] }

export interface NodeInfo {
  row: Row;
  /** Full path, `C:\Users\me`; the root is `C:\`. */
  path: string;
  /** Ids from the root (0) down to this node, both included. */
  chain: number[];
}

/**
 * The treemap of one folder, pruned to what can be drawn: parents before children, children largest first.
 * Parallel arrays, index 0 = the folder itself (parent -1).
 */
export interface MapData {
  root: number;
  ids: number[];
  /** Index into these arrays (not an id); -1 for index 0. */
  parent: number[];
  alloc: number[];
  /** MAP_* bits. */
  flags: number[];
  /** Index into CATS: the file's category; a cut folder / rest block: its largest category by bytes. */
  cat: number[];
  names: string[];
  /** Bytes per category (index into CATS) below the root: the legend. */
  cats: number[];
}
export const MAP_DIR = 1;   // a folder
export const MAP_CUT = 2;   // a folder whose children were left out (drawn as one block)
export const MAP_LOCK = 4;  // protected
/** The part of a folder too small to draw item by item: one block, id = the folder's id, name ''. */
export const MAP_REST = 8;

export interface TypeRow { ext: string /* '.iso'; '' = no extension */; cat: Cat; bytes: number; files: number }

/** Everything optional; all given parts must match. Files only unless `dirs`. */
export interface SearchQuery {
  /** Name contains (case-insensitive); `*` and `?` are wildcards. */
  text?: string;
  /** '.iso' — any of them. */
  exts?: string[];
  cat?: Cat;
  minBytes?: number;
  maxBytes?: number;
  /** Not modified for more than / within this many days. */
  olderDays?: number;
  newerDays?: number;
  dirs?: boolean;
}
export interface SearchRow extends Row { parentPath: string /* `C:\Users\me\Downloads` */ }
export interface SearchResult {
  total: number;
  /** Allocated bytes of all hits (not just the rows returned). */
  totalBytes: number;
  /** The largest hits, at most `limit`. */
  rows: SearchRow[];
  /** Every hit and every folder above one (ids), capped at 200 000: the map lights the blocks in this set. */
  lit: number[];
}

export interface RecycleResult { removedBytes: number; summary: ScanSummary }

// scan_list() -> StoredScan[]                                   // drives with a stored scan
// scan_start(driveId) -> { started: boolean }                   // false while another scan runs
// scan_cancel() -> void                                         // the running scan ends with scan://error code 'cancelled'
// scan_summary(driveId) -> ScanSummary | null
// scan_children(driveId, nodeId, sort, desc, offset, limit) -> Page<Row>
// scan_node(driveId, nodeId) -> NodeInfo
// scan_map(driveId, nodeId, maxBlocks) -> MapData
// scan_types(driveId, nodeId, cat | null, limit) -> TypeRow[]   // largest first
// scan_search(driveId, nodeId, query, limit) -> SearchResult    // nodeId = scope (0 = whole drive)
// item_show(driveId, nodeId) -> void                            // Explorer, the item selected
// item_recycle(driveId, nodeId) -> RecycleResult                // the tree drops the item and rolls sizes up
// events: scan://progress ScanProgress · scan://done ScanSummary · scan://error ScanFailure

/** The window the app draws itself in (no system title bar). No-ops in mock. */
export interface WindowApi {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMaximized(): Promise<boolean>;
  /** Calls `cb` after every resize (maximise / restore / snap change the state); returns the unsubscribe. */
  onResized(cb: () => void): Promise<() => void>;
}

export interface ScanApi {
  list(): Promise<StoredScan[]>;
  start(driveId: string): Promise<{ started: boolean }>;
  cancel(): Promise<void>;
  summary(driveId: string): Promise<ScanSummary | null>;
  children(driveId: string, nodeId: number, sort: SortKey, desc: boolean, offset: number, limit: number): Promise<Page<Row>>;
  node(driveId: string, nodeId: number): Promise<NodeInfo>;
  map(driveId: string, nodeId: number, maxBlocks: number): Promise<MapData>;
  types(driveId: string, nodeId: number, cat: Cat | null, limit: number): Promise<TypeRow[]>;
  search(driveId: string, nodeId: number, query: SearchQuery, limit: number): Promise<SearchResult>;
  /** Subscribes to scan://*; returns the unsubscribe. */
  onEvent(cb: (e: ScanEvent) => void): Promise<() => void>;
}

export interface ItemApi {
  show(driveId: string, nodeId: number): Promise<void>;
  recycle(driveId: string, nodeId: number): Promise<RecycleResult>;
}

/** Everything the UI may ask of the backend. The only implementations are ./tauri.ts and ./mock.ts. */
export interface Api {
  appInfo(): Promise<AppInfo>;
  settingsGet(): Promise<Settings>;
  settingsSet(patch: Partial<Settings>): Promise<Settings>;
  drivesList(): Promise<Drive[]>;
  scan: ScanApi;
  item: ItemApi;
  win: WindowApi;
}
