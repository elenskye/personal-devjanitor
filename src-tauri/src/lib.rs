//! The Tauri shell: resolves mode → data dir → `app.db` (→ the sandbox drive) at startup and exposes the
//! command contract (`src/api/types.ts`; the scan commands and `scan://*` events are Phase 3, the page
//! uses them from Phase 4). All logic lives in `devjanitor-core`.

use devjanitor_core::rusqlite::Connection;
use devjanitor_core::scan::engine::{self, ChildRow, ScanRequest, ScanSummary};
use devjanitor_core::scan::helper::HelperClient;
use devjanitor_core::scan::store::ScanMeta;
use devjanitor_core::scan::tree::Tree;
use devjanitor_core::scan::Progress;
use devjanitor_core::{db, drives, sandbox, settings, Mode, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/// Error as the page receives it (`invoke` rejects with this object).
#[derive(Debug, Clone, Serialize)]
pub struct CmdError {
    pub code: String,
    pub message: String,
}

impl From<devjanitor_core::Error> for CmdError {
    fn from(e: devjanitor_core::Error) -> Self {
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

/// A panicked holder leaves nothing half-written here (map entries and the helper slot are replaced whole).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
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
        self.paths.clone().ok_or_else(|| devjanitor_core::Error::NoDataDir.into())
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
        // Idempotent and fast (~1.5k small files on first run, a manifest read after). Not fatal: only
        // the scan reads the fake drive (and reports its own error if it's missing).
        if let Some(root) = paths.sandbox_drive_root("C") {
            if let Err(e) = sandbox::materialise(&paths, &root, sandbox::DEFAULT_SCALE) {
                eprintln!("devjanitor: sandbox drive not built: {e}");
            }
        }
    }
    AppState { mode, data_dir, paths: Some(paths), scan: Arc::default(), db }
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

// ---- scan ----

/// Scan state shared by the commands and the scan thread.
#[derive(Default)]
struct ScanState {
    /// One scan at a time.
    running: AtomicBool,
    /// Latest tree per drive id (in memory for `scan_children`).
    trees: Mutex<HashMap<String, Arc<Tree>>>,
    summaries: Mutex<HashMap<String, ScanSummary>>,
    /// The elevated helper, started on the first MFT scan and reused while the app runs.
    helper: Mutex<Option<HelperClient>>,
    /// scan.db writes, one at a time.
    save: Mutex<()>,
}

impl ScanState {
    /// Keeps a drive's result. `replace: false` (loaded from scan.db) never overwrites a newer scan.
    fn keep(&self, summary: ScanSummary, tree: Arc<Tree>, replace: bool) {
        let id = summary.drive_id.clone();
        let mut sums = lock(&self.summaries);
        if replace || !sums.contains_key(&id) {
            sums.insert(id.clone(), summary);
            lock(&self.trees).insert(id, tree);
        }
    }

    /// The drive's tree: memory, else scan.db (kept in memory from then on).
    fn tree(&self, paths: &Paths, drive_id: &str) -> CmdResult<Option<Arc<Tree>>> {
        if let Some(t) = lock(&self.trees).get(drive_id) {
            return Ok(Some(t.clone()));
        }
        let Some((meta, tree)) = engine::load(paths, drive_id)? else { return Ok(None) };
        let tree = Arc::new(tree);
        self.keep(ScanSummary::new(drive_id, meta.took_ms, &tree, meta.used_bytes, None), tree, false);
        Ok(lock(&self.trees).get(drive_id).cloned())
    }
}

/// Clears `running` when dropped, however the scan thread ends.
struct Busy(Arc<ScanState>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// `scan://progress` at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent<'a> {
    drive_id: &'a str,
    #[serde(flatten)]
    progress: Progress,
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
    let busy = Busy(scan.clone());
    std::thread::Builder::new()
        .name("scan".into())
        .spawn(move || {
            let save = run_scan(&app, &scan, &paths, drive, mode);
            drop(busy); // the next scan may start while this one is written to scan.db
            if let Some((meta, tree)) = save {
                let _one = lock(&scan.save);
                if let Err(e) = engine::save(&paths, &meta, &tree) {
                    eprintln!("devjanitor: scan of {} not saved: {e}", meta.drive);
                }
            }
        })
        .map_err(|e| cmd_err("internal", e.to_string()))?;
    Ok(Started { started: true })
}

/// The scan itself, on the scan thread. Returns what to save.
fn run_scan(
    app: &AppHandle,
    scan: &ScanState,
    paths: &Paths,
    drive: drives::Drive,
    mode: Mode,
) -> Option<(ScanMeta, Arc<Tree>)> {
    let drive_id = drive.id.clone();
    let req = ScanRequest {
        sandbox_root: paths.sandbox_drive_root(&drive.letter),
        // The fake drive's used bytes are logical; a gap against them would mean nothing.
        volume_used: (mode == Mode::Real).then_some(drive.used_bytes),
        drive,
        mode,
    };
    let mut last: Option<Instant> = None;
    let mut progress = |p: Progress| {
        if last.is_some_and(|t| t.elapsed() < PROGRESS_EVERY) {
            return;
        }
        last = Some(Instant::now());
        let _ = app.emit("scan://progress", ProgressEvent { drive_id: &drive_id, progress: p });
    };
    let result = engine::scan_drive(&req, &mut lock(&scan.helper), &mut progress);
    match result {
        Ok(outcome) => {
            let summary =
                ScanSummary::new(&drive_id, outcome.took_ms, &outcome.tree, outcome.used_bytes, outcome.fallback);
            let meta = engine::meta(&drive_id, &outcome);
            let tree = Arc::new(outcome.tree);
            scan.keep(summary.clone(), tree.clone(), true);
            let _ = app.emit("scan://done", summary);
            Some((meta, tree))
        }
        Err(e) => {
            let event = ErrorEvent { drive_id: &drive_id, code: e.code(), message: e.to_string() };
            let _ = app.emit("scan://error", event);
            None
        }
    }
}

/// The drive's latest scan (memory, else scan.db) in the `scan://done` shape; `null` if never scanned.
#[tauri::command]
async fn scan_summary(state: State<'_, AppState>, drive_id: String) -> CmdResult<Option<ScanSummary>> {
    if let Some(s) = lock(&state.scan.summaries).get(&drive_id) {
        return Ok(Some(s.clone()));
    }
    let (paths, scan) = (state.paths()?, state.scan.clone());
    tauri::async_runtime::spawn_blocking(move || {
        scan.tree(&paths, &drive_id)?;
        Ok(lock(&scan.summaries).get(&drive_id).cloned())
    })
    .await
    .map_err(join_err)?
}

/// Children of `node_id` (0 = the drive root) in the drive's latest scan, largest first; at most
/// `limit` (default 1000).
#[tauri::command]
async fn scan_children(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    limit: Option<u32>,
) -> CmdResult<Vec<ChildRow>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let tree =
            scan.tree(&paths, &drive_id)?.ok_or_else(|| cmd_err("notScanned", format!("{drive_id} not scanned")))?;
        Ok(engine::children(&tree, node_id, limit.unwrap_or(1000) as usize)?)
    })
    .await
    .map_err(join_err)?
}

pub fn run() {
    tauri::Builder::default()
        .manage(startup())
        .invoke_handler(tauri::generate_handler![
            app_info,
            settings_get,
            settings_set,
            drives_list,
            scan_start,
            scan_summary,
            scan_children
        ])
        .build(tauri::generate_context!())
        .expect("error while building DevJanitor")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Tell the helper to quit. Skipped while a scan holds it: the helper then exits by
                // itself when our end of the pipe closes with this process.
                if let Ok(mut helper) = app.state::<AppState>().scan.helper.try_lock() {
                    helper.take();
                }
            }
        });
}
