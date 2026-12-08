//! The Tauri shell: resolves mode → data dir → `app.db` (→ the sandbox drives) at startup and exposes the
//! command contract (`src/api/types.ts`). All logic lives in `devjanitor-core`; this file holds the
//! per-drive scan state and moves heavy work off the async workers.

use devjanitor_core::actions::{self, Place};
use devjanitor_core::protect::Protect;
use devjanitor_core::rusqlite::Connection;
use devjanitor_core::scan::engine::{self, Phase, ScanRequest, ScanSummary, Tick};
use devjanitor_core::scan::helper::HelperClient;
use devjanitor_core::scan::labels::{Cat, Labels};
use devjanitor_core::scan::query::{self, MapData, NodeInfo, Page, Row, SearchQuery, SearchResult, SortKey, TypeRow};
use devjanitor_core::scan::store::{ScanMeta, StoredScan};
use devjanitor_core::scan::tree::Tree;
use devjanitor_core::scan::Progress;
use devjanitor_core::{db, drives, sandbox, settings, Error, Mode, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/// Error as the page receives it (`invoke` rejects with this object).
#[derive(Debug, Clone, Serialize)]
pub struct CmdError {
    pub code: String,
    pub message: String,
}

impl From<Error> for CmdError {
    fn from(e: Error) -> Self {
        CmdError { code: e.code().into(), message: e.to_string() }
    }
}

type CmdResult<T> = Result<T, CmdError>;

fn cmd_err(code: &str, message: impl Into<String>) -> CmdError {
    CmdError { code: code.into(), message: message.into() }
}

fn join_err(e: tauri::Error) -> CmdError {
    cmd_err("internal", e.to_string())
}

// A panicked holder leaves nothing half-written that matters here: map entries and the helper slot are
// replaced whole, and a tree is only changed by `Tree::remove`, which can't panic midway.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T>(m: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    m.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(m: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    m.write().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` on the blocking pool.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> CmdResult<T> + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(join_err)?
}

struct AppState {
    mode: Mode,
    data_dir: String,
    /// `None` when there is no data dir (the scan commands then fail with `noDataDir`).
    paths: Option<Paths>,
    scan: Arc<ScanState>,
    /// A startup failure (no data dir, db from a newer version…) is kept and returned by the commands
    /// that need the db, so the window still opens and can say what is wrong instead of vanishing.
    db: Result<Mutex<Connection>, CmdError>,
}

impl AppState {
    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> devjanitor_core::Result<T>) -> CmdResult<T> {
        let lock = self.db.as_ref().map_err(Clone::clone)?;
        let conn =
            lock.lock().map_err(|_| CmdError { code: "internal".into(), message: "database lock poisoned".into() })?;
        Ok(f(&conn)?)
    }

    fn paths(&self) -> CmdResult<Paths> {
        self.paths.clone().ok_or_else(|| Error::NoDataDir.into())
    }
}

fn startup() -> AppState {
    let mode = Mode::from_env(cfg!(debug_assertions));
    let paths = match Paths::resolve(mode) {
        Ok(p) => p,
        Err(e) => {
            return AppState { mode, data_dir: String::new(), paths: None, scan: Arc::default(), db: Err(e.into()) }
        }
    };
    let data_dir = paths.data_dir().display().to_string();
    let db = paths.ensure().and_then(|()| db::open(&paths.db_file())).map(Mutex::new).map_err(CmdError::from);

    if mode == Mode::Sandbox {
        // Idempotent and fast (a few thousand small files on first run, manifest reads after). Not fatal:
        // only the scan reads the fake drives (and reports its own error if one is missing).
        if let Err(e) = sandbox::materialise_all(&paths, sandbox::DEFAULT_SCALE) {
            eprintln!("devjanitor: sandbox drives not built: {e}");
        }
    }
    AppState { mode, data_dir, paths: Some(paths), scan: Arc::default(), db }
}

/// The main window's HWND: owner of Windows' own prompts (UAC for the helper, the Recycle Bin's).
fn owner_window(app: &AppHandle) -> Option<isize> {
    #[cfg(windows)]
    {
        app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        None
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    mode: Mode,
    data_dir: String,
}

#[tauri::command]
fn app_info(app: tauri::AppHandle, state: State<'_, AppState>) -> AppInfo {
    AppInfo { version: app.package_info().version.to_string(), mode: state.mode, data_dir: state.data_dir.clone() }
}

// async: sync commands run on the main (UI) thread; these touch the disk.

#[tauri::command]
async fn settings_get(state: State<'_, AppState>) -> CmdResult<settings::Settings> {
    state.with_db(settings::get)
}

#[tauri::command]
async fn settings_set(state: State<'_, AppState>, patch: settings::SettingsPatch) -> CmdResult<settings::Settings> {
    state.with_db(|c| settings::patch(c, patch))
}

#[tauri::command]
async fn drives_list(state: State<'_, AppState>) -> CmdResult<Vec<drives::Drive>> {
    let mode = state.mode;
    // Win32 volume queries can stall on a sleeping USB drive: keep them off the async workers.
    tauri::async_runtime::spawn_blocking(move || drives::list(mode)).await.map_err(join_err)
}

// ---- scan state ----

/// One drive's latest scan, as the queries need it.
struct DriveScan {
    letter: char,
    meta: ScanMeta,
    tree: Tree,
    labels: Labels,
    protect: Protect,
}

impl DriveScan {
    fn new(paths: &Paths, meta: ScanMeta, tree: Tree) -> devjanitor_core::Result<DriveScan> {
        let letter = engine::drive_letter(&meta.drive)?;
        let protect = Protect::for_drive(paths, &meta.drive);
        let labels = Labels::compute(&tree, &protect);
        Ok(DriveScan { letter, meta, tree, labels, protect })
    }

    fn summary(&self) -> ScanSummary {
        ScanSummary::new(&self.meta, &self.tree)
    }

    fn stored(&self) -> StoredScan {
        StoredScan {
            drive_id: self.meta.drive.clone(),
            source: self.tree.source,
            finished_at: self.meta.finished_at,
            took_ms: self.meta.took_ms,
            nodes: self.tree.live_len() as u64,
        }
    }
}

/// Queries read-lock one drive; a recycle write-locks only that drive, briefly (after the disk work).
type Shared = Arc<RwLock<DriveScan>>;

/// Scan state shared by the commands and the scan thread.
#[derive(Default)]
struct ScanState {
    /// One scan at a time.
    running: AtomicBool,
    /// Set by `scan_cancel`, cleared when a scan starts.
    cancel: AtomicBool,
    /// Latest scan per drive id (from a scan, else loaded from scan.db on first use).
    drives: Mutex<HashMap<String, Shared>>,
    /// scan.db loads, one at a time (two commands asking for the same drive load it once).
    load: Mutex<()>,
    /// The elevated helper, started on the first MFT scan and reused while the app runs.
    helper: Mutex<Option<HelperClient>>,
    /// scan.db writes, one at a time.
    save: Mutex<()>,
}

impl ScanState {
    /// The drive's latest scan: memory, else scan.db (kept in memory from then on); `None` if never scanned.
    fn get(&self, paths: &Paths, drive_id: &str) -> CmdResult<Option<Shared>> {
        if let Some(d) = lock(&self.drives).get(drive_id) {
            return Ok(Some(d.clone()));
        }
        let _one = lock(&self.load);
        if let Some(d) = lock(&self.drives).get(drive_id) {
            return Ok(Some(d.clone()));
        }
        let Some((meta, tree)) = engine::load(paths, drive_id)? else { return Ok(None) };
        let scan = Arc::new(RwLock::new(DriveScan::new(paths, meta, tree)?));
        // A scan that finished meanwhile wins over the stored one.
        Ok(Some(lock(&self.drives).entry(drive_id.to_owned()).or_insert(scan).clone()))
    }

    fn need(&self, paths: &Paths, drive_id: &str) -> CmdResult<Shared> {
        self.get(paths, drive_id)?.ok_or_else(|| Error::NotScanned(drive_id.to_owned()).into())
    }

    /// Whether `scan` is still the drive's latest.
    fn is_current(&self, drive_id: &str, scan: &Shared) -> bool {
        lock(&self.drives).get(drive_id).is_some_and(|d| Arc::ptr_eq(d, scan))
    }

    /// Writes the drive's scan to scan.db, unless a newer scan replaced it (that one saves itself).
    fn save(&self, paths: &Paths, scan: &Shared) {
        let _one = lock(&self.save);
        let s = read(scan);
        if !self.is_current(&s.meta.drive, scan) {
            return;
        }
        if let Err(e) = engine::save(paths, &s.meta, &s.tree) {
            eprintln!("devjanitor: scan of {} not saved: {e}", s.meta.drive);
        }
    }

    /// Drops `id` from the drive's tree (recycled, or found missing on disk) and records it in scan.db in
    /// the background. Returns the bytes it held and the summary after.
    fn drop_node(self: &Arc<Self>, paths: &Paths, scan: &Shared, id: u32) -> (u64, ScanSummary) {
        let mut s = write(scan);
        let removed = s.tree.remove(id);
        let summary = s.summary();
        let meta = s.meta.clone();
        drop(s);
        let Some(r) = removed else { return (0, summary) };
        let (me, paths) = (self.clone(), paths.clone());
        let persist = move || {
            let _one = lock(&me.save);
            // `false`: the scan isn't in scan.db yet; its full save, still to come, carries the removal.
            if let Err(e) = engine::mark_removed(&paths, &meta, id, r.nodes) {
                eprintln!("devjanitor: removal in {} not saved: {e}", meta.drive);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("scan-db".into()).spawn(persist) {
            eprintln!("devjanitor: removal not saved: {e}");
        }
        (r.alloc, summary)
    }
}

/// Clears `running` when dropped, however the scan thread ends.
struct Busy(Arc<ScanState>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// Read-locks the drive's scan (loading it if needed) and runs `f` on the blocking pool.
async fn with_scan<T: Send + 'static>(
    state: &AppState,
    drive_id: String,
    f: impl FnOnce(&DriveScan) -> devjanitor_core::Result<T> + Send + 'static,
) -> CmdResult<T> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let d = scan.need(&paths, &drive_id)?;
        let s = read(&d);
        Ok(f(&s)?)
    })
    .await
}

// ---- scan commands ----

/// `scan://progress` at most this often (the build phase's one event always goes out).
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// The most blocks one `scan_map` returns, whatever the page asks.
const MAX_BLOCKS: usize = 100_000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent<'a> {
    drive_id: &'a str,
    phase: Phase,
    #[serde(flatten)]
    progress: Progress,
    at: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorEvent<'a> {
    drive_id: &'a str,
    code: &'a str,
    message: String,
}

#[derive(Serialize)]
struct Started {
    started: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecycleResult {
    removed_bytes: u64,
    summary: ScanSummary,
}

/// Drives with a stored scan (scan.db, no trees loaded), and the ones scanned in this session.
#[tauri::command]
async fn scan_list(state: State<'_, AppState>) -> CmdResult<Vec<StoredScan>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let mut all: HashMap<String, StoredScan> =
            engine::list(&paths)?.into_iter().map(|s| (s.drive_id.clone(), s)).collect();
        let mem: Vec<Shared> = lock(&scan.drives).values().cloned().collect();
        for d in mem {
            let s = read(&d).stored();
            all.insert(s.drive_id.clone(), s);
        }
        let mut out: Vec<StoredScan> = all.into_values().collect();
        out.sort_by(|a, b| a.drive_id.cmp(&b.drive_id));
        Ok(out)
    })
    .await
}

/// Starts scanning `drive_id` in the background; `{ started: false }` while another scan runs.
/// Results arrive as `scan://progress`, then `scan://done` (a [`ScanSummary`]) or `scan://error`.
#[tauri::command]
async fn scan_start(app: AppHandle, state: State<'_, AppState>, drive_id: String) -> CmdResult<Started> {
    let paths = state.paths()?;
    let mode = state.mode;
    let drive = tauri::async_runtime::spawn_blocking(move || drives::list(mode))
        .await
        .map_err(join_err)?
        .into_iter()
        .find(|d| d.id == drive_id)
        .ok_or_else(|| cmd_err("refused", format!("unknown drive {drive_id}")))?;
    let scan = state.scan.clone();
    if scan.running.swap(true, Ordering::SeqCst) {
        return Ok(Started { started: false });
    }
    scan.cancel.store(false, Ordering::SeqCst);
    let busy = Busy(scan.clone());
    let owner = owner_window(&app);
    std::thread::Builder::new()
        .name("scan".into())
        .spawn(move || {
            let done = run_scan(&app, &scan, &paths, drive, mode, owner);
            drop(busy); // the next scan may start while this one is written to scan.db
            if let Some(d) = done {
                scan.save(&paths, &d);
            }
        })
        .map_err(|e| {
            state.scan.running.store(false, Ordering::SeqCst);
            cmd_err("internal", e.to_string())
        })?;
    Ok(Started { started: true })
}

/// The scan itself, on the scan thread. Returns the new scan (already the drive's latest) to save.
fn run_scan(
    app: &AppHandle,
    scan: &ScanState,
    paths: &Paths,
    drive: drives::Drive,
    mode: Mode,
    owner: Option<isize>,
) -> Option<Shared> {
    let drive_id = drive.id.clone();
    let req = ScanRequest {
        sandbox_root: paths.sandbox_drive_root(&drive.letter),
        // Sandbox: the engine takes the fake drive's used bytes from its manifest.
        volume_used: (mode == Mode::Real).then_some(drive.used_bytes),
        drive,
        mode,
        owner_window: owner,
    };
    let mut last: Option<Instant> = None;
    let mut tick = |t: Tick| {
        if t.phase == Phase::Read {
            if last.is_some_and(|l| l.elapsed() < PROGRESS_EVERY) {
                return;
            }
            last = Some(Instant::now());
        }
        let event = ProgressEvent { drive_id: &drive_id, phase: t.phase, progress: t.progress, at: t.at };
        let _ = app.emit("scan://progress", event);
    };
    let result = engine::scan_drive(&req, &mut lock(&scan.helper), &scan.cancel, &mut tick).and_then(|out| {
        let s = DriveScan::new(paths, out.meta, out.tree)?;
        // A cancel during the build still cancels: nothing kept, the previous scan stays.
        if scan.cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        Ok(s)
    });
    match result {
        Ok(s) => {
            let summary = s.summary();
            let shared = Arc::new(RwLock::new(s));
            lock(&scan.drives).insert(drive_id, shared.clone());
            let _ = app.emit("scan://done", summary);
            Some(shared)
        }
        Err(e) => {
            let event = ErrorEvent { drive_id: &drive_id, code: e.code(), message: e.to_string() };
            let _ = app.emit("scan://error", event);
            None
        }
    }
}

/// Stops the running scan (it ends with `scan://error` `cancelled`); nothing to do when none runs.
#[tauri::command]
fn scan_cancel(state: State<'_, AppState>) {
    if state.scan.running.load(Ordering::SeqCst) {
        state.scan.cancel.store(true, Ordering::SeqCst);
    }
}

/// The drive's latest scan (memory, else scan.db) in the `scan://done` shape; `null` if never scanned.
#[tauri::command]
async fn scan_summary(state: State<'_, AppState>, drive_id: String) -> CmdResult<Option<ScanSummary>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || Ok(scan.get(&paths, &drive_id)?.map(|d| read(&d).summary()))).await
}

#[tauri::command]
async fn scan_children(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    sort: SortKey,
    desc: bool,
    offset: u32,
    limit: u32,
) -> CmdResult<Page<Row>> {
    with_scan(&state, drive_id, move |s| {
        query::children(&s.tree, &s.labels, node_id, sort, desc, offset as usize, limit as usize)
    })
    .await
}

#[tauri::command]
async fn scan_node(state: State<'_, AppState>, drive_id: String, node_id: u32) -> CmdResult<NodeInfo> {
    with_scan(&state, drive_id, move |s| query::node(&s.tree, &s.labels, s.letter, node_id)).await
}

#[tauri::command]
async fn scan_map(state: State<'_, AppState>, drive_id: String, node_id: u32, max_blocks: u32) -> CmdResult<MapData> {
    let max = (max_blocks as usize).min(MAX_BLOCKS);
    with_scan(&state, drive_id, move |s| query::map(&s.tree, &s.labels, node_id, max)).await
}

#[tauri::command]
async fn scan_types(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    cat: Option<Cat>,
    limit: u32,
) -> CmdResult<Vec<TypeRow>> {
    with_scan(&state, drive_id, move |s| query::types(&s.tree, &s.labels, node_id, cat, limit as usize)).await
}

#[tauri::command]
async fn scan_search(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    query: SearchQuery,
    limit: u32,
) -> CmdResult<SearchResult> {
    with_scan(&state, drive_id, move |s| {
        query::search(&s.tree, &s.labels, s.letter, node_id, &query, limit as usize, engine::now_ms())
    })
    .await
}

// ---- row actions ----

/// The item's path relative to the drive root, and where the drive's items are on disk.
fn locate(paths: &Paths, s: &DriveScan, id: u32) -> devjanitor_core::Result<(String, Place)> {
    query::check(&s.tree, id)?;
    Ok((s.tree.path(id), Place::new(paths, s.letter)?))
}

/// Opens Explorer with the item selected. Missing on disk → `gone` (and the tree drops it).
#[tauri::command]
async fn item_show(state: State<'_, AppState>, drive_id: String, node_id: u32) -> CmdResult<()> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let d = scan.need(&paths, &drive_id)?;
        let (rel, place) = locate(&paths, &read(&d), node_id)?;
        match place.show(&rel) {
            Err(e @ Error::Gone(_)) => {
                scan.drop_node(&paths, &d, node_id);
                Err(e.into())
            }
            r => Ok(r?),
        }
    })
    .await
}

/// Moves the item to the Recycle Bin (sandbox: its own) and drops it from the tree, sizes rolled up.
/// Protected → `protected`; missing on disk → `gone` (dropped as well); the owner said no → `cancelled`.
#[tauri::command]
async fn item_recycle(
    app: AppHandle,
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
) -> CmdResult<RecycleResult> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let owner = owner_window(&app);
    blocking(move || {
        let d = scan.need(&paths, &drive_id)?;
        // Checked under the read lock, then released: the disk work can wait on Windows' prompts.
        let (rel, place) = {
            let s = read(&d);
            let rel = actions::recyclable(&s.tree, &s.labels, &s.protect, node_id)?;
            (rel, Place::new(&paths, s.letter)?)
        };
        match place.recycle(&rel, owner) {
            Ok(()) => {
                let (removed_bytes, summary) = scan.drop_node(&paths, &d, node_id);
                Ok(RecycleResult { removed_bytes, summary })
            }
            Err(e @ Error::Gone(_)) => {
                scan.drop_node(&paths, &d, node_id);
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        }
    })
    .await
}

pub fn run() {
    tauri::Builder::default()
        .manage(startup())
        .invoke_handler(tauri::generate_handler![
            app_info,
            settings_get,
            settings_set,
            drives_list,
            scan_list,
            scan_start,
            scan_cancel,
            scan_summary,
            scan_children,
            scan_node,
            scan_map,
            scan_types,
            scan_search,
            item_show,
            item_recycle
        ])
        .build(tauri::generate_context!())
        .expect("error while building DevJanitor")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<AppState>();
                let scan = &state.scan;
                // A running scan stops; tell the helper to quit. Skipped while a scan holds it: the
                // helper then exits by itself when our end of the pipe closes with this process.
                scan.cancel.store(true, Ordering::SeqCst);
                if let Ok(mut helper) = scan.helper.try_lock() {
                    helper.take();
                };
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Tmp(PathBuf);

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sandbox_paths(tag: &str) -> (Tmp, Paths) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("dj-shell-{tag}-{}-{nanos}", std::process::id()));
        let paths = Paths::at(&dir, Mode::Sandbox);
        paths.ensure().unwrap();
        sandbox::materialise_all(&paths, sandbox::DEFAULT_SCALE).unwrap();
        (Tmp(dir), paths)
    }

    fn scan(paths: &Paths, id: &str) -> Shared {
        let drive = drives::sandbox().into_iter().find(|d| d.id == id).unwrap();
        let req = ScanRequest {
            sandbox_root: paths.sandbox_drive_root(&drive.letter),
            volume_used: None,
            drive,
            mode: Mode::Sandbox,
            owner_window: None,
        };
        let out = engine::scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
        Arc::new(RwLock::new(DriveScan::new(paths, out.meta, out.tree).unwrap()))
    }

    #[test]
    fn recycle_rolls_up_and_survives_a_reload() {
        let (_tmp, paths) = sandbox_paths("recycle");
        let state = Arc::new(ScanState::default());
        let d = scan(&paths, "C:");
        lock(&state.drives).insert("C:".into(), d.clone());
        state.save(&paths, &d);

        // The largest recyclable file.
        let (id, rel, alloc, before) = {
            let s = read(&d);
            let id = s
                .tree
                .ids()
                .filter(|&i| !s.tree.node(i).is_dir)
                .filter(|&i| actions::recyclable(&s.tree, &s.labels, &s.protect, i).is_ok())
                .max_by_key(|&i| s.tree.node(i).alloc)
                .unwrap();
            (id, s.tree.path(id), s.tree.node(id).alloc, s.summary())
        };
        assert!(alloc > 0);
        Place::new(&paths, 'C').unwrap().recycle(&rel, None).unwrap();
        let (removed, after) = state.drop_node(&paths, &d, id);
        assert_eq!(removed, alloc);
        assert_eq!(after.alloc_bytes, before.alloc_bytes - alloc);
        assert_eq!(after.files, before.files - 1);
        assert_eq!(after.nodes, before.nodes - 1);

        // The removal reaches scan.db in the background.
        let t = Instant::now();
        while engine::list(&paths).unwrap()[0].nodes != after.nodes {
            assert!(t.elapsed() < Duration::from_secs(10), "removal not saved");
            std::thread::sleep(Duration::from_millis(20));
        }
        let fresh = ScanState::default();
        let loaded = fresh.need(&paths, "C:").unwrap();
        let s = read(&loaded);
        assert!(!s.tree.is_live(id));
        assert_eq!(s.summary().alloc_bytes, after.alloc_bytes);
        assert!(s.labels.lock(0), "labels computed on load");
    }

    #[test]
    fn protected_and_unknown_items_are_refused() {
        let (_tmp, paths) = sandbox_paths("refuse");
        let d = scan(&paths, "C:");
        let s = read(&d);
        let windows = s.tree.children(0).iter().copied().find(|&i| s.tree.name(i) == "Windows").unwrap();
        let e = actions::recyclable(&s.tree, &s.labels, &s.protect, windows).unwrap_err();
        assert_eq!(CmdError::from(e).code, "protected");
        let e = query::node(&s.tree, &s.labels, s.letter, u32::MAX).unwrap_err();
        assert_eq!(CmdError::from(e).code, "refused");
        assert_eq!(CmdError::from(Error::NotScanned("D:".into())).code, "notScanned");
    }

    #[test]
    fn a_stale_scan_is_not_saved_over_a_newer_one() {
        let (_tmp, paths) = sandbox_paths("stale");
        let state = ScanState::default();
        let old = scan(&paths, "E:");
        let new = scan(&paths, "E:");
        lock(&state.drives).insert("E:".into(), new.clone());
        state.save(&paths, &old);
        assert!(engine::list(&paths).unwrap().is_empty());
        state.save(&paths, &new);
        assert_eq!(engine::list(&paths).unwrap()[0].finished_at, read(&new).meta.finished_at);
    }

    #[test]
    fn progress_event_shape() {
        let p = Progress { entries: 3, bytes: 4, done: 1, total: 2 };
        let e = ProgressEvent { drive_id: "C:", phase: Phase::Build, progress: p, at: None };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"driveId":"C:","phase":"build","entries":3,"bytes":4,"done":1,"total":2,"at":null}"#
        );
    }
}
