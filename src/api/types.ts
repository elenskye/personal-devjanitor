// The command contract, shared with the Rust side (src-tauri commands, snake_case; JSON camelCase). Keep verbatim.
// Phase 2: app / settings / drives / window. Phase 4: scan, map, tree, search, types, row actions. Phase 5: clean, lists, settings. Phase 6: env. Phase 7: agent. Phase 8: update.
export type Mode = 'real' | 'sandbox' | 'mock';
export interface AppInfo { version: string; mode: Mode; dataDir: string }
export type ThemePref = 'system' | 'dark' | 'light';
export interface Settings {
  theme: ThemePref;
  // Phase 5 (CLEAN)
  /** A project counts as idle after this many days without a change (outside its deps / build output). Default 30. */
  idleDays: number;
  /** Big-file list: at least this many bytes (default 500 MiB); files unchanged for `bigOldDays` (default 90) are marked. */
  bigMinBytes: number;
  bigOldDays: number;
  /** Clean rule ids (CleanRule.id) that never appear in one-click cleaning. */
  skipRules: string[];
  /** Privacy folders, full paths (`D:\Diary`): never looked into, never cleaned or listed, names never sent to the model. */
  privacy: string[];
  // Phase 7 (AGENT)
  /** The Agent's model: 'deepseek-flash' (default) | 'deepseek-v4-pro' | 'claude-sonnet-5-6' | 'claude-opus-5-6' | 'claude-haiku-5-5'. The Keys are never here (agent_key_*). */
  agentModel: string;
}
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
  | 'unsupported'  // not available here (e.g. real-mode actions off Windows)
  | 'noKey'        // agent_ask without a Key for the chosen model
  | 'busy';        // agent_ask while a turn runs, or a card action while that card runs

export type Source = 'mft' | 'walk';

/** File category: what the treemap colours by (order = legend order). */
export type Cat = 'sys' | 'app' | 'dev' | 'cache' | 'media' | 'doc' | 'pack' | 'other';
export const CATS: readonly Cat[] = ['sys', 'app', 'dev', 'cache', 'media', 'doc', 'pack', 'other'];

/** Where the DISK page is on a drive, in node ids (`sel` null: nothing, or no node). */
export interface ScanPlace { root: number; sel: number | null; expanded: number[] }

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
  /** Phase 5. 'auto' = in one-click cleaning; 'ask' = listed for you to decide (big file, installer, system item); null = neither. */
  clean: 'auto' | 'ask' | null;
  /** Phase 5. A privacy folder (or inside one): shown as one closed block, kids 0, never listed or cleaned. */
  private: boolean;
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
  /** Phase 5. Bytes below the root by cleanability: [auto, ask, none, lock] (the CLEAN legend). */
  cleans: number[];
}
export const MAP_DIR = 1;   // a folder
export const MAP_CUT = 2;   // a folder whose children were left out (drawn as one block)
export const MAP_LOCK = 4;  // protected
/** The part of a folder too small to draw item by item: one block, id = the folder's id, name ''. */
export const MAP_REST = 8;
/** Phase 5: one-click cleanable / for you to decide (cut and rest blocks: the larger share of their bytes). */
export const MAP_AUTO = 16;
export const MAP_ASK = 32;
/** Phase 5: a privacy folder, drawn closed. */
export const MAP_PRIVATE = 64;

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

// ---------------------------------------------------------------- Phase 5: clean

/** 'agent': rules the Agent added (RULE cards), one group of their own. */
export type CleanGroup = 'proj' | 'dl' | 'app' | 'sys' | 'agent';
export const CLEAN_GROUPS: readonly CleanGroup[] = ['proj', 'dl', 'app', 'sys', 'agent'];

/** One rule of the one-click list (the settings page lists them to switch off). */
export interface CleanRule {
  id: string;           // 'node_modules' | 'npm' | 'chrome' | 'user-temp' | 'windows-update' …
  group: CleanGroup;
  name: string;         // 'npm' · 'Chrome' · '用户 Temp' · 'Windows 更新缓存'
  /** Needs admin: cleaned by the elevated helper (one UAC prompt per app run). */
  admin: boolean;
}

/** One thing one-click cleaning would delete, found in the drive's latest scan. */
export interface CleanItem {
  /** Stable for the scan: `${rule}:${nodeId}`. */
  id: string;
  rule: string;
  group: CleanGroup;
  /** Rule name, or the project's folder name for proj items (`notes-sync`). */
  name: string;
  /** proj items: what is deleted inside the project (`target`, `node_modules`); else null. */
  item: string | null;
  driveId: string;
  nodeId: number;
  /** Full path. */
  path: string;
  bytes: number;
  /** proj items: days since anything in the project outside deps / build output changed; else null. */
  idleDays: number | null;
  /** Checked by default: download caches, project items idle ≥ settings.idleDays, and the rules that say so (docs/requirements.md「清理」). */
  defaultOn: boolean;
  /** Who holds it now (`node.exe`, `chrome.exe`); null = free. Checked again right before deleting. */
  inUse: string | null;
  admin: boolean;
  /** Why it is this big and what stops it (NVIDIA's shader cache from 10 GB on); else null. */
  note: string | null;
}

export type SkipReason = 'inUse' | 'protected' | 'private' | 'gone' | 'failed';
export interface CleanReport {
  freedBytes: number;
  done: { id: string; bytes: number }[];
  /** Not (or not fully) deleted; `detail` = program name for inUse, the error for failed. `bytes` = what stayed. */
  skipped: { id: string; reason: SkipReason; detail: string | null; bytes: number }[];
  /** The drive's free bytes before / after, as Windows reports them. */
  freeBefore: number;
  freeAfter: number;
  summary: ScanSummary;
}
/** `clean://progress` while clean_run works. */
export interface CleanProgress { done: number; total: number; freedBytes: number; at: string | null }

/** A file of the BIG / INSTALLERS lists. */
export interface ListRow extends Row { path: string; driveId: string; /** BIG: unchanged ≥ settings.bigOldDays. */ old: boolean }
export interface ListResult { total: number; totalBytes: number; rows: ListRow[] }

/** Size-only system items, handled by system commands through the Agent; WinSxS has SLIM. */
export interface SystemItem {
  kind: 'pagefile' | 'hiberfil' | 'swapfile' | 'winsxs' | 'restore' | 'windowsOld' | 'wsl' | 'docker';
  name: string;         // 'pagefile.sys' · '还原点' · 'WSL 虚拟磁盘'
  path: string;
  bytes: number;
  driveId: string;
  nodeId: number | null;
}

/** SLIM: DISM took the replaced versions out of WinSxS. What that freed shows in WinSxS's size at the next scan. */
export interface SlimReport { /** STOP was pressed; what was done stays done. */ stopped: boolean; tookMs: number }

/** LEFTOVERS: an app folder nothing installed refers to (≥ 20 MB, unchanged ≥ 30 days). */
export interface Leftover {
  name: string;
  path: string;
  bytes: number;
  /** Unix ms of the newest file inside. */
  modified: number;
  idleDays: number;
  driveId: string;
  nodeId: number;
  /** Below Program Files: size only, no button. */
  protected: boolean;
}

export interface DupeCopy { driveId: string; nodeId: number; path: string; modified: number; lock: boolean }
/** Files with identical content (size, head + tail, then the whole file). Copies oldest first. */
export interface DupeGroup { name: string; bytes: number; copies: DupeCopy[] }
export interface DupeResult { groups: DupeGroup[]; /** bytes of every copy but one */ wasteBytes: number; files: number }
/** `dupes://progress`: size = grouping by length; head = first / last 64 KiB; full = whole files. */
export interface DupeProgress { phase: 'size' | 'head' | 'full'; done: number; total: number; bytes: number }

export interface RecycleManyResult {
  removedBytes: number;
  done: { driveId: string; nodeId: number }[];
  skipped: { driveId: string; nodeId: number; reason: SkipReason; detail: string | null }[];
}

// scan_list() -> StoredScan[]                                   // drives with a stored scan
// scan_start(driveId) -> { started: boolean }                   // false while another scan runs
// scan_quiet() -> boolean                                       // an NTFS scan now asks nothing (the elevated helper is up)
// scan_cancel() -> void                                         // the running scan ends with scan://error code 'cancelled'
// scan_summary(driveId) -> ScanSummary | null                    // without loading its tree
// scan_carry(driveId, finishedAt, at: ScanPlace) -> ScanPlace | null   // right after a rescan: `at` (ids of the scan finished then) in ids of the new one, by path; root = nearest ancestor left, what is gone is dropped; null = that scan is no longer the replaced one
// scan_children(driveId, nodeId, sort, desc, offset, limit) -> Page<Row>
// scan_node(driveId, nodeId) -> NodeInfo
// scan_map(driveId, nodeId, maxBlocks) -> MapData
// scan_types(driveId, nodeId, cat | null, limit) -> TypeRow[]   // largest first
// scan_search(driveId, nodeId, query, limit) -> SearchResult    // nodeId = scope (0 = whole drive)
// item_show(driveId, nodeId) -> void                            // Explorer, the item selected
// item_recycle(driveId, nodeId) -> RecycleResult                // the tree drops the item and rolls sizes up
// events: scan://progress ScanProgress · scan://done ScanSummary · scan://error ScanFailure
//
// clean_rules() -> CleanRule[]
// clean_items(driveId) -> CleanItem[]                           // from the latest scan; settings.skipRules / privacy / protected left out
// clean_check(driveId, ids) -> { id: string; inUse: string | null }[]    // RECHECK
// clean_run(driveId, ids, scannedAt) -> CleanReport             // scannedAt: the finishedAt of the scan the ids come from (another one → error stale); deletes for good (not the Recycle Bin); in use / protected / private re-checked per item
// list_big(driveId, limit) -> ListResult                        // settings.bigMinBytes / bigOldDays
// list_packs(driveId, limit) -> ListResult                      // installers and archives under Downloads and Desktop
// list_system(driveId) -> SystemItem[]
// list_leftovers(driveId) -> Leftover[]                         // largest first; Program Files ones are protected
// winsxs_slim() -> SlimReport                                   // errors uacDenied / busy / failed (why, in words); scan the drive again afterwards
// winsxs_slim_stop() -> void
// dupes_start(driveIds) -> { started: boolean }                 // your user folder (minus AppData, deps, caches) + every other given drive, files ≥ 1 MiB
// dupes_cancel() -> void
// dupes_result() -> DupeResult | null                           // the last finished search (this session)
// items_recycle(items: { driveId, nodeId }[]) -> RecycleManyResult   // one Windows operation for all of them
// pick_folder() -> string | null                                // Windows folder picker (privacy folders)
// events: clean://progress CleanProgress · slim://progress { percent } · dupes://progress DupeProgress · dupes://done DupeResult · dupes://error ScanFailure

// ---------------------------------------------------------------- Phase 6: env

/** The ENV page's modules, in page order (UNKNOWN is EnvReport.unknown). */
export type EnvGroup = 'lang' | 'pkg' | 'build' | 'vm' | 'ai' | 'db' | 'tools';
export const ENV_GROUPS: readonly EnvGroup[] = ['lang', 'pkg', 'build', 'vm', 'ai', 'db', 'tools'];

/** Where a path is in a drive's latest scan (SHOW IN DISK); null when that drive has no scan or the scan lacks it. */
export interface EnvRef { driveId: string; nodeId: number }

/** One install of a tool (a version row). */
export interface EnvVersion {
  /** What the row says: '24.12.0' · 'stable 1.92.0' · 'Community 2026' · 'SDK 10.0.26100' · 'Ubuntu-24.04'. */
  label: string;
  /** The bare version when known ('24.12.0'); null = unknown. */
  version: string | null;
  path: string;
  /** Allocated bytes from the latest scan; null = its drive isn't scanned. */
  bytes: number | null;
  /** Who installed it: 'nvm' · 'scoop' · 'pyenv' · 'uv' · 'rustup' · 'Toolbox' · '安装包'; null = unknown. */
  by: string | null;
  /** The one used by default: first on PATH, else the tool's own setting (rustup default, nvm current…). */
  isDefault: boolean;
  /** Past its end of support (a table in the app) and not the default. */
  old: boolean;
  ref: EnvRef | null;
}
/** A tool's caches and data: the second segment of its bar. */
export interface EnvData { name: string; path: string; bytes: number | null; ref: EnvRef | null }
export interface EnvTool {
  id: string;            // 'node' · 'python' · 'vs' · 'docker' · 'ollama' …
  name: string;          // 'Node.js' · 'Visual Studio' · 'Docker Desktop'
  /** One thing to watch, short: '两个管理器' · '装了两套' · 'vhdx 只增不减'; null = nothing. */
  note: string | null;
  /** The default first, then newest first. */
  versions: EnvVersion[];
  /** Largest first. */
  data: EnvData[];
}
/** A big folder nobody recognised (handed to the Agent). */
export interface EnvUnknown { name: string; path: string; bytes: number; /** Unix ms, newest change inside. */ modified: number; ref: EnvRef }
export interface EnvReport {
  /** Fixed order (ENV_GROUPS), empty groups left out; only tools that are there. */
  groups: { id: EnvGroup; tools: EnvTool[] }[];
  /** Largest first; only from scanned drives. */
  unknown: EnvUnknown[];
  /** Drives with found paths but no scan yet ('C:'): sizes there are null. */
  unscanned: string[];
  tookMs: number;
}

// env_report() -> EnvReport          // reads small files and PATH only, runs nothing; sizes from the latest scans

export interface EnvApi {
  report(): Promise<EnvReport>;
}

// ---------------------------------------------------------------- APPS (1.0.3)

/** component = drivers, runtimes, Windows' own Store apps (the folded group at the bottom). */
export type AppKind = 'desktop' | 'game' | 'store' | 'component';
export interface AppRow {
  id: string;
  name: string;
  publisher: string | null;
  version: string | null;
  kind: AppKind;
  /** Its folder in the latest scans (a Store app: with its data), else what it says itself (`claimed`); null = unknown. */
  bytes: number | null;
  claimed: boolean;
  /** Unix ms it was last opened; null = no record. Shown here only, never sent to the Agent. */
  opened: number | null;
  path: string | null;
  ref: EnvRef | null;
  /** Its uninstaller is gone, or msiexec failed on it for good: only the entry can be cleared. */
  broken: boolean;
  /** msiexec's exit code, when that is why it is `broken`. */
  msiError: number | null;
}
export interface AppsReport { /** largest first */ apps: AppRow[]; /** drives with apps on them and no scan */ unscanned: string[] }

/** One app of the uninstall queue. open = its window is open; handed = another program does it (Steam); closing = gone, its
 *  window still open; left = not waited for (NEXT / STOP); denied = no admin rights given; unremoved = its Windows Installer
 *  failed (not a "no" of the owner's); skipped = STOP came first. */
export type AppAt = 'open' | 'handed' | 'closing' | 'done' | 'kept' | 'left' | 'denied' | 'failed' | 'unremoved' | 'skipped';
export interface AppStep { id: string; at: AppAt; /** failed, unremoved: why */ detail: string | null }

/** A folder an uninstalled app left behind (id = its path in lower case). `sure`: it is its own (checked by default); `saves`: a game's saves may be in it. */
export interface Residue { id: string; app: string; appName: string; path: string; bytes: number; modified: number; sure: boolean; saves: boolean }

// apps_list() -> AppsReport                          // registry + Store packages + Steam; runs nothing
// apps_uninstall(ids) -> { steps, residues }         // one after another, each with its own uninstaller; resolves after the last; errors busy
// apps_next(id) -> void                              // stop waiting for this one (its window stays), go on; not the running one: nothing
// apps_stop() -> void                                // the same, and nothing after it starts
// apps_recycle(ids) -> ResidueReport                 // residue ids; looked for again first; to the Recycle Bin, one Windows operation; inUse = an app installed since has it
// apps_forget(id) -> { backup, residues }            // a broken app's entry leaves the registry (backup = a .reg file)
//                                                    // msiError ones are known to this run of DevJanitor only
// events: apps://step AppStep

export interface ResidueReport { removedBytes: number; done: string[]; skipped: { id: string; reason: SkipReason; detail: string | null }[] }
export interface AppsApi {
  list(): Promise<AppsReport>;
  uninstall(ids: string[]): Promise<{ steps: AppStep[]; residues: Residue[] }>;
  next(id: string): Promise<void>;
  stop(): Promise<void>;
  recycle(ids: string[]): Promise<ResidueReport>;
  forget(id: string): Promise<{ backup: string; residues: Residue[] }>;
  onStep(cb: (s: AppStep) => void): Promise<() => void>;
}

// ---------------------------------------------------------------- Phase 7: agent

/** What a question is about: the chip in the prompt (the page's selection), sent to the model with the question. */
export interface AgentContext {
  /** The chip: 'NODE 18' · '.WDM' · 'DOWNLOADS'. */
  label: string;
  path: string | null;
  driveId: string | null;
  nodeId: number | null;
}

/** A read-only tool call, shown as a step: 看了扫描结果 / 看了 Downloads / 按名字找 … / 跑了 docker system df / 搜了网页 .wdm folder. */
export interface AgentStep {
  id: string;
  kind: 'scan' | 'folder' | 'find' | 'env' | 'clean' | 'command' | 'web';
  /** 'look at the scan' etc. in the page's words: '看了 Downloads'. Paths / commands in `code`. */
  title: string;
  code: string | null;
  /** One line of what it found: '安装包和压缩包 26.8 GB，最大的是 …'. */
  detail: string;
  state: 'running' | 'ok' | 'failed';
  ms: number;
}

/** The Agent's tally (its `tally` tool): the big number and what it is made of. */
export interface AgentTally {
  /** Freed for real once done (one-click cleaning, commands, …). */
  direct: number;
  /** Goes to the Recycle Bin: freed only after emptying it (shown apart, with the reminder). */
  bin: number;
  parts: { label: string; bytes: number; how: 'clean' | 'card' | 'bin' | 'command' | 'note'; note: string | null }[];
}

export type AgentErrorCode = 'network' | 'auth' | 'balance' | 'rate' | 'server' | 'bad' | 'rounds' | 'noKey';
/** A failed model call: 401 auth · 402 balance · 429 rate (retryAfterSec) · 5xx server · 400 bad · network · rounds (12 tool rounds used up). */
export interface AgentError { code: AgentErrorCode; status: number | null; message: string; detail: string | null; retryAfterSec: number | null }

/** A web page the answer cites as `[n]`. `url` is for showing (host, tooltip); opening goes by turn id + n. */
export interface WebSource { n: number; title: string; url: string }

/** One question and the Agent's answer. A card's result goes back to the model as a turn with `ask: null`, `fromCard` set. */
export interface AgentTurn {
  id: string;
  ask: string | null;
  context: AgentContext | null;
  fromCard: string | null;
  /** Unix ms when asked. */
  at: number;
  steps: AgentStep[];
  /** The reply, Markdown (paragraphs, lists, **bold**, `code`), streamed. */
  answer: string;
  sources: WebSource[];
  tally: AgentTally | null;
  cardIds: string[];
  state: 'running' | 'done' | 'failed' | 'stopped';
  error: AgentError | null;
  tookMs: number;
}

export type AgentCardKind = 'trash' | 'command' | 'move' | 'rule' | 'ask';
/** waiting: yours to click · confirm: protected items checked, asking once more · running · done · partial (some items failed) · failed · skipped (SKIP / LATER). */
export type AgentCardState = 'waiting' | 'confirm' | 'running' | 'done' | 'partial' | 'failed' | 'skipped';
interface CardBase { id: string; turnId: string; state: AgentCardState; at: number }

export interface TrashItem {
  id: string;
  path: string;
  driveId: string | null;
  nodeId: number | null;
  bytes: number;
  /** Why it can go: '系统镜像 · 2026-05-08 下的'. */
  why: string;
  /** Protected: what it is ('安装程序修复、卸载时要用'); unchecked by default, a second click to move it. */
  protectedWhy: string | null;
  checked: boolean;
  state: 'waiting' | 'moving' | 'done' | 'failed' | 'skipped';
  /** moving: '正在移 · 29,827 个文件'; failed: 'cache.db 正被 python.exe 用着'. */
  detail: string | null;
}
export interface TrashCard extends CardBase { kind: 'trash'; items: TrashItem[] }

export interface CommandCard extends CardBase {
  kind: 'command';
  /** One PowerShell command line. */
  command: string;
  /** What it does / deletes: '删停掉的容器、没在用的镜像、卷和构建缓存。'. */
  what: string;
  /** '12.3 GB · 在 Docker 的虚拟磁盘里'; null = not about space. */
  frees: string | null;
  /** '不能，卷里的数据回不来'; null = nothing to undo. */
  undo: string | null;
  risk: 'low' | 'medium' | 'high';
  /** Needs an administrator: RUN asks once more ('confirm'), then the elevated helper runs it. */
  admin: boolean;
  exitCode: number | null;
  /** The output's last part (≤ 8 KiB), streamed while running. */
  output: string;
  startedAt: number | null;
  tookMs: number | null;
}

/** A folder to another drive, or back where it was. */
export interface MoveCard extends CardBase {
  kind: 'move';
  /** Its own place ('C:\\Users\\me\\Projects\\x') and its place on the other drive ('D:\\Moved\\x'). */
  from: string;
  to: string;
  /** `from` in the scan. */
  nodeId: number | null;
  /** known: Windows' location follows · app: a junction stays (`link`) · folder: nothing stays. */
  what: 'known' | 'app' | 'folder';
  link: boolean;
  /** In Program Files: asks once more ('confirm'), the elevated helper moves it. */
  admin: boolean;
  files: number;
  bytes: number;
  why: string;
  /** The drives to pick from, most room first; empty on a way back. */
  drives: { id: string; label: string; free: number; to: string }[];
  /** to → from: what a click does now, or what was done last. */
  back: boolean;
  proposedBack: boolean;
  /** The app was closed in the middle: only RETRY. */
  resume: boolean;
  phase: 'copy' | 'check' | 'swap' | 'delete' | null;
  doneBytes: number;
  totalBytes: number;
  /** failed: why · done: what of the old copy couldn't be deleted. */
  detail: string | null;
}

export interface RuleCard extends CardBase {
  kind: 'rule';
  /** 'WebDriverManager 下的驱动'. */
  name: string;
  /** Where, a pattern under the user folder: '.wdm\*', 'Projects\*\.cache' (`*` = one folder). */
  pattern: string;
  /** How it comes back: '下次跑浏览器测试自己再下'. */
  rebuild: string;
  defaultOn: boolean;
  /** What it matches in the latest scans now. */
  matches: number;
  bytes: number;
  /** done: the added rule's id (UNDO removes it). */
  ruleId: string | null;
}

export interface AskCard extends CardBase {
  kind: 'ask';
  question: string;
  detail: string | null;
  options: { id: string; label: string; hint: string | null; isDefault: boolean }[];
  /** done: the option picked. */
  answer: string | null;
}

export type AgentCard = TrashCard | CommandCard | MoveCard | RuleCard | AskCard;

/** A rule the Agent added (RULE card ADD), listed in SET and as the 'agent' group of one-click cleaning. */
export interface AgentRule { id: string; name: string; pattern: string; rebuild: string; defaultOn: boolean; addedAt: number }

/** The instructions sent to the model. `fixed`: the parts always sent after it that editing can't change. */
export interface AgentSkill { text: string; isDefault: boolean; defaultText: string; fixed: string[] }

/** Whose API a model is (settings.agentModel: `claude-*` = anthropic). */
export type Provider = 'deepseek' | 'anthropic';
export type AgentKeys = Record<Provider, boolean>;

/** The one conversation (CLEAR deletes it). */
export interface AgentState {
  /** The chosen model's Key is there. */
  keySet: boolean;
  keys: AgentKeys;
  model: string;
  turns: AgentTurn[];
  cards: AgentCard[];
  /** A turn is running. */
  busy: boolean;
}

export type CardAction =
  | { act: 'approve'; items?: string[] }   // TRASH: the checked item ids (protected ones → state 'confirm' first) · COMMAND: run · MOVE: move · RULE: add · ASK: needs option
  | { act: 'confirm' }                     // in 'confirm': TRASH moves the protected ones too · admin COMMAND / MOVE runs
  | { act: 'back' }                        // in 'confirm': back to what it was
  | { act: 'answer'; option: string }      // ASK
  | { act: 'skip' }                        // SKIP / LATER
  | { act: 'retry' }                       // TRASH partial / COMMAND or MOVE failed
  | { act: 'stop' }                        // COMMAND running, MOVE until the new copy takes over
  | { act: 'drive'; drive: string }        // MOVE waiting / failed: to this drive
  | { act: 'moveBack' }                    // MOVE done: back where it was
  | { act: 'undo' };                       // RULE done

// agent_state() -> AgentState
// agent_ask(text, context | null) -> AgentTurn                 // errors noKey / busy; then agent://turn events
// agent_stop() -> void                                         // the running turn ends 'stopped'
// agent_retry(turnId) -> AgentTurn                             // a failed / stopped turn again (same ask)
// agent_new() -> AgentState                                    // CLEAR: the conversation is deleted; busy while a MOVE runs
// agent_card(cardId, action: CardAction) -> AgentCard          // then agent://card events; a finished card's result goes to the model (a turn with fromCard)
// agent_key_set(provider, key) -> void · agent_key_clear(provider) -> void   // Windows Credential Manager; never in app.db, logs or events
// agent_skill_get() -> AgentSkill · agent_skill_set(text | null) -> AgentSkill   // null = back to the default
// agent_rules() -> AgentRule[] · agent_rule_remove(id) -> AgentRule[]
// agent_source_open(turnId, n) -> void                         // source n of that turn's answer in the default browser
// open_bin() -> void                                           // the Recycle Bin in Explorer (TRASH done → BIN)
// events: agent://turn AgentTurn (whole turn, throttled) · agent://card AgentCard

export interface AgentApi {
  state(): Promise<AgentState>;
  ask(text: string, context: AgentContext | null): Promise<AgentTurn>;
  stop(): Promise<void>;
  retry(turnId: string): Promise<AgentTurn>;
  fresh(): Promise<AgentState>;
  card(cardId: string, action: CardAction): Promise<AgentCard>;
  keySet(provider: Provider, key: string): Promise<void>;
  keyClear(provider: Provider): Promise<void>;
  skillGet(): Promise<AgentSkill>;
  skillSet(text: string | null): Promise<AgentSkill>;
  rules(): Promise<AgentRule[]>;
  ruleRemove(id: string): Promise<AgentRule[]>;
  openSource(turnId: string, n: number): Promise<void>;
  openBin(): Promise<void>;
  onEvent(cb: (e: { kind: 'turn'; data: AgentTurn } | { kind: 'card'; data: AgentCard }) => void): Promise<() => void>;
}

// ---------------------------------------------------------------- Phase 8: update

/** Why this build never checks: a dev / sandbox build, or a build without the updater's public key (tauri.conf.json). */
export type UpdateOff = 'sandbox' | 'noKey';
/**
 * Where the self-update is. Real builds check GitHub Releases a few seconds after start; a newer version downloads
 * in the background (verified against the public key) and waits as `ready` until INSTALL. Times are Unix ms.
 */
export type UpdateStatus =
  | { state: 'off'; reason: UpdateOff }
  | { state: 'idle' }                                                              // before the first check
  | { state: 'checking' }
  | { state: 'latest'; checkedAt: number }
  | { state: 'downloading'; version: string; got: number; total: number | null; checkedAt: number }
  | { state: 'ready'; version: string; notes: string; date: number | null; checkedAt: number }
  | { state: 'installing'; version: string }                                       // the installer runs; the app exits and reopens
  | { state: 'error'; message: string; checkedAt: number };
export interface UpdateInfo {
  status: UpdateStatus;
  /** LATER pressed: the top bar's UPDATE mark hides until the next start (ABOUT still offers INSTALL). */
  dismissed: boolean;
}

// update_status() -> UpdateInfo
// update_check() -> UpdateInfo          // CHECK: checks now (and downloads a newer one); no-op while checking / downloading / installing / off
// update_install() -> void              // only from `ready`; errors busy (a scan, a clean or an Agent turn runs) / unsupported; the app then exits
// update_later() -> UpdateInfo          // dismissed = true
// events: update://status UpdateInfo   (every state change; downloading at most ~4 per second)

export interface UpdateApi {
  status(): Promise<UpdateInfo>;
  check(): Promise<UpdateInfo>;
  install(): Promise<void>;
  later(): Promise<UpdateInfo>;
  onStatus(cb: (u: UpdateInfo) => void): Promise<() => void>;
}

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
  quiet(): Promise<boolean>;
  summary(driveId: string): Promise<ScanSummary | null>;
  carry(driveId: string, finishedAt: number, at: ScanPlace): Promise<ScanPlace | null>;
  children(driveId: string, nodeId: number, sort: SortKey, desc: boolean, offset: number, limit: number): Promise<Page<Row>>;
  node(driveId: string, nodeId: number): Promise<NodeInfo>;
  map(driveId: string, nodeId: number, maxBlocks: number): Promise<MapData>;
  types(driveId: string, nodeId: number, cat: Cat | null, limit: number): Promise<TypeRow[]>;
  search(driveId: string, nodeId: number, query: SearchQuery, limit: number): Promise<SearchResult>;
  /** Subscribes to scan://*; returns the unsubscribe. */
  onEvent(cb: (e: ScanEvent) => void): Promise<() => void>;
}

export interface CleanApi {
  rules(): Promise<CleanRule[]>;
  items(driveId: string): Promise<CleanItem[]>;
  check(driveId: string, ids: string[]): Promise<{ id: string; inUse: string | null }[]>;
  run(driveId: string, ids: string[], scannedAt: number): Promise<CleanReport>;
  onProgress(cb: (p: CleanProgress) => void): Promise<() => void>;
  slim(): Promise<SlimReport>;
  slimStop(): Promise<void>;
  onSlim(cb: (p: { percent: number }) => void): Promise<() => void>;
}

export interface ListApi {
  big(driveId: string, limit: number): Promise<ListResult>;
  packs(driveId: string, limit: number): Promise<ListResult>;
  system(driveId: string): Promise<SystemItem[]>;
  leftovers(driveId: string): Promise<Leftover[]>;
  dupesStart(driveIds: string[]): Promise<{ started: boolean }>;
  dupesCancel(): Promise<void>;
  dupesResult(): Promise<DupeResult | null>;
  onDupes(cb: (e: { kind: 'progress'; data: DupeProgress } | { kind: 'done'; data: DupeResult } | { kind: 'error'; data: ScanFailure }) => void): Promise<() => void>;
}

export interface ItemApi {
  show(driveId: string, nodeId: number): Promise<void>;
  recycle(driveId: string, nodeId: number): Promise<RecycleResult>;
  recycleMany(items: { driveId: string; nodeId: number }[]): Promise<RecycleManyResult>;
  pickFolder(): Promise<string | null>;
}

/** Everything the UI may ask of the backend. The only implementations are ./tauri.ts and ./mock.ts. */
export interface Api {
  appInfo(): Promise<AppInfo>;
  settingsGet(): Promise<Settings>;
  settingsSet(patch: Partial<Settings>): Promise<Settings>;
  drivesList(): Promise<Drive[]>;
  scan: ScanApi;
  item: ItemApi;
  clean: CleanApi;
  list: ListApi;
  env: EnvApi;
  apps: AppsApi;
  agent: AgentApi;
  update: UpdateApi;
  win: WindowApi;
}
