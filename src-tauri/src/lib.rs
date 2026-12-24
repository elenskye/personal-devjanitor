//! The Tauri shell: resolves mode → data dir → `app.db` (→ the sandbox drives) at startup and exposes the
//! command contract (`src/api/types.ts`). All logic lives in `devjanitor-core`; this file holds the
//! per-drive scan state and moves heavy work off the async workers.

use devjanitor_core::actions::{self, Place};
use devjanitor_core::agent::provider::Provider;
use devjanitor_core::agent::run::Options as AgentOptions;
use devjanitor_core::agent::{
    self, Agent, AgentCard, AgentContext, AgentRule, AgentSkill, AgentState, AgentTurn, CardAction,
};
use devjanitor_core::clean::dupes::{self, DupeProgress, DupeResult};
use devjanitor_core::clean::inuse::Snapshot;
use devjanitor_core::clean::leftovers::{self, Installed, Leftover};
use devjanitor_core::clean::lists::{self, ListResult, SystemItem};
use devjanitor_core::clean::run::{self, CleanProgress, DoneItem, SkipReason, SkippedItem};
use devjanitor_core::clean::{self, rules, slim, AgentClean, CleanItem, Env, Found, Scope};
use devjanitor_core::env::{self, EnvReport};
use devjanitor_core::protect::Protect;
use devjanitor_core::relocate::{self, Fail, Moved, Order, Progress as MoveProgress};
use devjanitor_core::rusqlite::Connection;
use devjanitor_core::scan::engine::{self, Phase, ScanRequest, ScanSummary, Tick};
use devjanitor_core::scan::helper::{self, HelperClient};
use devjanitor_core::scan::labels::{Cat, Labels};
use devjanitor_core::scan::query::{self, MapData, NodeInfo, Page, Row, SearchQuery, SearchResult, SortKey, TypeRow};
use devjanitor_core::scan::store::{ScanMeta, StoredScan};
use devjanitor_core::scan::tree::Tree;
use devjanitor_core::scan::Progress;
use devjanitor_core::settings::Settings;
use devjanitor_core::{db, drives, sandbox, settings, Error, Mode, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

mod apps;
mod carry;
mod update;
mod window;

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

/// `None` while someone else holds it.
fn try_lock<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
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
    window: window::MainWindow,
    /// The Agent (its own connection to app.db); a startup failure is kept like `db`'s.
    agent: Result<Agent, CmdError>,
    /// The app, once it runs (`setup`): Agent events and the owner window.
    handle: Arc<OnceLock<AppHandle>>,
}

impl AppState {
    fn agent(&self) -> CmdResult<Agent> {
        self.agent.clone()
    }

    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> devjanitor_core::Result<T>) -> CmdResult<T> {
        let lock = self.db.as_ref().map_err(Clone::clone)?;
        let conn =
            lock.lock().map_err(|_| CmdError { code: "internal".into(), message: "database lock poisoned".into() })?;
        Ok(f(&conn)?)
    }

    fn paths(&self) -> CmdResult<Paths> {
        self.paths.clone().ok_or_else(|| Error::NoDataDir.into())
    }

    /// What quitting now would cut short (update_install waits for none): a scan, a clean or recycle, the
    /// duplicate search, an Agent turn or a running card.
    fn busy(&self) -> Option<&'static str> {
        let scan = &self.scan;
        if scan.running.load(Ordering::SeqCst) {
            Some("a scan is running")
        } else if scan.cleaning.load(Ordering::SeqCst) > 0 {
            Some("a clean is running")
        } else if scan.dupes.running.load(Ordering::SeqCst) {
            Some("the duplicate search is running")
        } else if self.agent.as_ref().is_ok_and(|a| !a.idle()) {
            Some("the Agent is working")
        } else {
            None
        }
    }

    /// Before the process ends (RunEvent::Exit, or the updater's installer taking over): how the window was
    /// is stored, a running scan and duplicate search stop, the Agent stops, the helper is told to quit. The helper is skipped
    /// while a scan holds it: it then exits by itself when our end of the pipe closes with this process.
    fn shutdown(&self) {
        window::save(self);
        let scan = &self.scan;
        scan.cancel.store(true, Ordering::SeqCst);
        scan.clean_stop.store(true, Ordering::SeqCst);
        scan.dupes.cancel.store(true, Ordering::SeqCst);
        scan.slim.cancel.store(true, Ordering::SeqCst);
        scan.apps.stop();
        if let Ok(a) = &self.agent {
            a.stop();
        }
        if let Ok(mut helper) = scan.helper.try_lock() {
            helper.take();
        };
    }
}

fn startup() -> AppState {
    let mode = Mode::from_env(cfg!(debug_assertions));
    let paths = match Paths::resolve(mode) {
        Ok(p) => p,
        Err(e) => {
            let err: CmdError = e.into();
            return AppState {
                mode,
                data_dir: String::new(),
                paths: None,
                scan: Arc::default(),
                db: Err(err.clone()),
                window: Default::default(),
                agent: Err(err),
                handle: Arc::default(),
            };
        }
    };
    let data_dir = paths.data_dir().display().to_string();
    let db = paths.ensure().and_then(|()| db::open(&paths.db_file())).map(Mutex::new).map_err(CmdError::from);
    let stored = db.as_ref().ok().and_then(|c| settings::get(&lock(c)).ok()).unwrap_or_default();
    let scan = Arc::new(ScanState { ctx: RwLock::new(CleanCtx::new(mode, stored)), ..ScanState::default() });

    if mode == Mode::Sandbox {
        // Idempotent and fast (a few thousand small files on first run, manifest reads after). Not fatal:
        // only the scan reads the fake drives (and reports its own error if one is missing).
        if let Err(e) = sandbox::materialise_all(&paths, sandbox::DEFAULT_SCALE) {
            eprintln!("devjanitor: sandbox drives not built: {e}");
        }
    }
    let handle: Arc<OnceLock<AppHandle>> = Arc::default();
    let agent = match &db {
        Err(e) => Err(e.clone()),
        Ok(_) => {
            let world = Arc::new(ShellWorld { mode, paths: paths.clone(), scan: scan.clone(), handle: handle.clone() });
            let sink = Arc::new(ShellSink(handle.clone()));
            db::open(&paths.db_file())
                .and_then(|conn| Agent::new(world, sink, conn, agent::key::system_store(), AgentOptions::app(mode)))
                .map_err(CmdError::from)
        }
    };
    AppState { mode, data_dir, paths: Some(paths), scan, db, window: Default::default(), agent, handle }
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

/// Stores the patch; privacy folders, skipped rules and the big-file size re-mark the loaded drives.
#[tauri::command]
async fn settings_set(state: State<'_, AppState>, patch: settings::SettingsPatch) -> CmdResult<settings::Settings> {
    let new = state.with_db(|c| settings::patch(c, patch))?;
    let scan = state.scan.clone();
    let out = new.clone();
    blocking(move || {
        scan.set_settings(new);
        Ok(())
    })
    .await?;
    Ok(out)
}

#[tauri::command]
async fn drives_list(state: State<'_, AppState>) -> CmdResult<Vec<drives::Drive>> {
    let mode = state.mode;
    let paths = state.paths.clone();
    // Win32 volume queries can stall on a sleeping USB drive: keep them off the async workers.
    tauri::async_runtime::spawn_blocking(move || match (mode, paths) {
        (Mode::Sandbox, Some(p)) => sandbox_drives(&p),
        _ => drives::list(mode),
    })
    .await
    .map_err(join_err)
}

/// The sandbox's drives with their used bytes now (what cleaning and recycling took off the fake drives).
fn sandbox_drives(paths: &Paths) -> Vec<drives::Drive> {
    let mut list = drives::sandbox();
    for d in &mut list {
        let root = paths.sandbox_drive_root(&d.letter);
        if let Some(used) = root.and_then(|r| sandbox::used_now(&r).ok().flatten()) {
            d.used_bytes = used;
        }
    }
    list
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
    fn new(paths: &Paths, meta: ScanMeta, tree: Tree, ctx: &CleanCtx) -> devjanitor_core::Result<DriveScan> {
        let letter = engine::drive_letter(&meta.drive)?;
        let protect = Protect::for_drive(paths, &meta.drive);
        let labels = Labels::compute(&tree, &protect);
        let mut s = DriveScan { letter, meta, tree, labels, protect };
        s.mark(ctx);
        Ok(s)
    }

    /// Privacy and clean marks for the settings; what the rules find now.
    fn mark(&mut self, ctx: &CleanCtx) -> Vec<Found> {
        let scope = ctx.scope(self.letter);
        clean::mark(&self.tree, &mut self.labels, &scope)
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
    /// Per drive, the scan a new one has just replaced (see [`carry`]).
    replaced: Mutex<HashMap<String, Shared>>,
    /// scan.db loads, one at a time (two commands asking for the same drive load it once).
    load: Mutex<()>,
    /// The elevated helper: started (UAC) the first time a scan, an admin item or an admin command needs
    /// it, reused while the app runs. Held for as long as it works.
    helper: Mutex<Option<HelperClient>>,
    /// scan.db writes, one at a time.
    save: Mutex<()>,
    /// Settings and environment the clean rules, lists and marks use.
    ctx: RwLock<CleanCtx>,
    /// Windows Installer's records, read at most every 30 s.
    msi: Mutex<Option<(Instant, MsiKnown)>>,
    /// What `clean_items` found per drive (for `clean_check`).
    found: Mutex<HashMap<String, Vec<Found>>>,
    dupes: DupeState,
    /// Cleans, recycles and SLIM running now (see [`Cleaning`]).
    cleaning: AtomicUsize,
    /// Stops one-click cleaning between two files (set on the way out, cleared when a clean starts).
    clean_stop: AtomicBool,
    slim: SlimState,
    apps: apps::AppsState,
}

type MsiKnown = Option<Arc<std::collections::HashSet<String>>>;

/// What CLEAN reads besides a drive's scan.
#[derive(Clone)]
struct CleanCtx {
    mode: Mode,
    settings: Settings,
    env: Env,
    /// The Agent's rules (group 'agent').
    agent: Vec<AgentClean>,
}

impl CleanCtx {
    fn new(mode: Mode, settings: Settings) -> CleanCtx {
        CleanCtx { mode, settings, env: Env::for_mode(mode), agent: Vec::new() }
    }

    fn scope(&self, letter: char) -> Scope<'_> {
        Scope { letter, env: &self.env, settings: &self.settings, agent: &self.agent }
    }
}

impl Default for CleanCtx {
    fn default() -> Self {
        CleanCtx::new(Mode::Sandbox, Settings::default())
    }
}

/// The duplicate search: one at a time, on its own thread.
#[derive(Default)]
struct DupeState {
    running: AtomicBool,
    cancel: AtomicBool,
    /// The last finished search of this session.
    result: Mutex<Option<DupeResult>>,
}

/// SLIM (DISM on WinSxS): one at a time.
#[derive(Default)]
struct SlimState {
    running: AtomicBool,
    cancel: AtomicBool,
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
        let scan = Arc::new(RwLock::new(DriveScan::new(paths, meta, tree, &self.ctx())?));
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
        self.persist_removed(paths, meta, vec![(id, r.nodes)]);
        (r.alloc, summary)
    }

    /// Records removed subtrees (id, nodes) in scan.db in the background.
    fn persist_removed(self: &Arc<Self>, paths: &Paths, meta: ScanMeta, removed: Vec<(u32, u64)>) {
        if removed.is_empty() {
            return;
        }
        let (me, paths) = (self.clone(), paths.clone());
        let persist = move || {
            let _one = lock(&me.save);
            // `false`: the scan isn't in scan.db yet; its full save, still to come, carries the removal.
            if let Err(e) = engine::mark_removed_many(&paths, &meta, &removed) {
                eprintln!("devjanitor: removal in {} not saved: {e}", meta.drive);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("scan-db".into()).spawn(persist) {
            eprintln!("devjanitor: removal not saved: {e}");
        }
    }

    /// Whether the elevated helper is there already: an NTFS scan now asks nothing.
    fn helper_up(&self) -> bool {
        helper::is_elevated()
            || match try_lock(&self.helper) {
                Some(slot) => slot.as_ref().is_some_and(|h| !h.is_broken()),
                None => true, // at work
            }
    }

    /// Runs a PowerShell line as administrator: in the helper (started through UAC when it isn't up), or right
    /// here when the app itself is elevated. Waits while a scan holds the helper; `stop` still works.
    fn run_admin(
        &self,
        owner: Option<isize>,
        script: &str,
        stop: &AtomicBool,
        on: &mut dyn FnMut(&[u8]),
    ) -> devjanitor_core::Result<devjanitor_core::agent::proc::Outcome> {
        if helper::is_elevated() {
            return helper::run_here(script, stop, on, &mut || {})
                .map_err(|e| Error::Helper(format!("powershell: {e}")));
        }
        self.with_helper(owner, stop, |h| h.run(script, stop, on))
    }

    /// Moves a program's folder as administrator, as [`run_admin`](Self::run_admin) runs a line.
    fn move_admin(
        &self,
        owner: Option<isize>,
        order: &Order,
        stop: &AtomicBool,
        on: &mut dyn FnMut(MoveProgress),
    ) -> devjanitor_core::Result<Moved> {
        if helper::is_elevated() {
            return relocate::admin_here(order, stop, on).map_err(|e| match e {
                Fail::Stopped => Error::Cancelled,
                Fail::Failed(why) => Error::Refused(why),
            });
        }
        self.with_helper(owner, stop, |h| h.relocate(order, stop, on))
    }

    /// `f` with the helper once it is free.
    fn with_helper<T>(
        &self,
        owner: Option<isize>,
        stop: &AtomicBool,
        f: impl FnOnce(&mut HelperClient) -> devjanitor_core::Result<T>,
    ) -> devjanitor_core::Result<T> {
        loop {
            if let Some(mut slot) = try_lock(&self.helper) {
                let h = HelperClient::ensure(&mut slot, owner)?;
                // STOP while Windows was asking
                if stop.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                return f(h);
            }
            if stop.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The settings and environment now (real mode: ages count from this moment).
    fn ctx(&self) -> CleanCtx {
        let mut c = read(&self.ctx).clone();
        if c.mode == Mode::Real {
            c.env.now_ms = engine::now_ms();
            c.env.msi = self.msi_known();
        }
        c
    }

    fn msi_known(&self) -> MsiKnown {
        let mut c = lock(&self.msi);
        if let Some((_, known)) = c.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(30)) {
            return known.clone();
        }
        let known = clean::msi_known(Mode::Real);
        *c = Some((Instant::now(), known.clone()));
        known
    }

    /// The Agent's rules changed: one-click cleaning and the marks follow.
    fn set_agent_rules(&self, rules: Vec<AgentClean>) {
        write(&self.ctx).agent = rules;
        lock(&self.found).clear();
        let ctx = self.ctx();
        let loaded: Vec<Shared> = lock(&self.drives).values().cloned().collect();
        for d in loaded {
            write(&d).mark(&ctx);
        }
    }

    /// Drives with a scan: in memory or in scan.db.
    fn scanned(&self, paths: &Paths) -> Vec<String> {
        let mut ids: Vec<String> =
            engine::list(paths).map(|l| l.into_iter().map(|s| s.drive_id).collect()).unwrap_or_default();
        ids.extend(lock(&self.drives).keys().cloned());
        ids.sort();
        ids.dedup();
        ids
    }

    /// New settings; re-marks the loaded drives when what the marks depend on changed.
    fn set_settings(&self, new: Settings) {
        let old = std::mem::replace(&mut write(&self.ctx).settings, new.clone());
        lock(&self.found).clear();
        let same =
            old.privacy == new.privacy && old.skip_rules == new.skip_rules && old.big_min_bytes == new.big_min_bytes;
        if same {
            return;
        }
        let ctx = self.ctx();
        let loaded: Vec<Shared> = lock(&self.drives).values().cloned().collect();
        for d in loaded {
            write(&d).mark(&ctx);
        }
    }
}

/// Clears `running` when dropped, however the scan thread ends.
struct Busy(Arc<ScanState>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// Counts a clean or recycle as running while alive (moved into its blocking closure, so it lasts as long as
/// the disk work, even if the command's future is dropped).
struct Cleaning(Arc<ScanState>);

impl Cleaning {
    fn start(scan: &Arc<ScanState>) -> Cleaning {
        scan.cleaning.fetch_add(1, Ordering::SeqCst);
        Cleaning(scan.clone())
    }
}

impl Drop for Cleaning {
    fn drop(&mut self) {
        self.0.cleaning.fetch_sub(1, Ordering::SeqCst);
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
                carry::forget(&scan, &d);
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
    // an admin command may hold the helper: cancel still works while waiting for it
    let scanned = loop {
        if let Some(mut slot) = try_lock(&scan.helper) {
            break engine::scan_drive(&req, &mut slot, &scan.cancel, &mut tick);
        }
        if scan.cancel.load(Ordering::SeqCst) {
            break Err(Error::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let result = scanned.and_then(|out| {
        let s = DriveScan::new(paths, out.meta, out.tree, &scan.ctx())?;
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
            lock(&scan.found).remove(&drive_id);
            carry::replace(scan, drive_id, shared.clone());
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
    if s.labels.private(id) {
        return Err(Error::Refused(format!("{} is a privacy folder", s.tree.path(id))));
    }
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
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _cleaning = cleaning;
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

// ---- clean ----

/// Read-locks the drive's scan and runs `f` with this moment's settings, on the blocking pool.
async fn with_clean<T: Send + 'static>(
    state: &AppState,
    drive_id: String,
    f: impl FnOnce(&DriveScan, &Scope, &CleanCtx) -> devjanitor_core::Result<T> + Send + 'static,
) -> CmdResult<T> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let d = scan.need(&paths, &drive_id)?;
        let ctx = scan.ctx();
        let s = read(&d);
        Ok(f(&s, &ctx.scope(s.letter), &ctx)?)
    })
    .await
}

#[tauri::command]
fn clean_rules(state: State<'_, AppState>) -> Vec<rules::CleanRule> {
    let agent: Vec<&'static rules::Rule> = read(&state.scan.ctx).agent.iter().map(|a| a.rule).collect();
    rules::list_with(&agent)
}

/// The drive's one-click items, in-use checked now.
#[tauri::command]
async fn clean_items(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<CleanItem>> {
    let scan = state.scan.clone();
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, ctx| {
        let found = clean::find(&s.tree, &s.labels, scope);
        let items = clean::items(&s.tree, scope, &id, &found, &Snapshot::take(ctx.mode));
        lock(&scan.found).insert(id, found);
        Ok(items)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InUse {
    id: String,
    in_use: Option<String>,
}

/// RECHECK: who holds the items now. Ids are looked up in what `clean_items` found, the drive asked for
/// last first; unknown ids are free.
#[tauri::command]
async fn clean_check(state: State<'_, AppState>, drive_id: String, ids: Vec<String>) -> CmdResult<Vec<InUse>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let ctx = scan.ctx();
        let snap = Snapshot::take(ctx.mode);
        let found = lock(&scan.found).get(&drive_id).cloned().unwrap_or_default();
        let d = scan.need(&paths, &drive_id)?;
        let s = read(&d);
        let scope = ctx.scope(s.letter);
        let who = |id: &str| found.iter().find(|f| f.id() == id).and_then(|f| run::check(&s.tree, &scope, f, &snap));
        Ok(ids.into_iter().map(|id| InUse { in_use: who(&id), id }).collect())
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanReport {
    freed_bytes: u64,
    done: Vec<DoneItem>,
    skipped: Vec<SkippedItem>,
    free_before: u64,
    free_after: u64,
    summary: ScanSummary,
}

/// The drive's free bytes: Windows' (real), else its total minus what the tree holds (sandbox).
fn free_now(mode: Mode, paths: &Paths, drive_id: &str, letter: char) -> Option<u64> {
    match mode {
        Mode::Real => run::free_bytes(letter),
        _ => sandbox_drives(paths).into_iter().find(|d| d.id == drive_id).map(|d| d.total_bytes - d.used_bytes),
    }
}

/// Deletes the items for good, one by one: re-checked (in use, protected, private, still there), deleted
/// without holding the drive's lock, then dropped from the tree. `clean://progress` before each item.
#[tauri::command]
async fn clean_run(
    app: AppHandle,
    state: State<'_, AppState>,
    drive_id: String,
    ids: Vec<String>,
    scanned_at: i64,
) -> CmdResult<CleanReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let cleaning = Cleaning::start(&scan);
    scan.clean_stop.store(false, Ordering::SeqCst);
    let owner = owner_window(&app);
    blocking(move || {
        let _cleaning = cleaning;
        clean_drive(&scan, &paths, &drive_id, &ids, scanned_at, owner, &mut |p| {
            let _ = app.emit("clean://progress", p);
        })
    })
    .await
}

/// `clean_run`'s work; `progress` gets `clean://progress`. `scanned_at`: the scan `ids` come from; in a newer one
/// they may name something else.
fn clean_drive(
    scan: &Arc<ScanState>,
    paths: &Paths,
    drive_id: &str,
    ids: &[String],
    scanned_at: i64,
    owner: Option<isize>,
    progress: &mut dyn FnMut(CleanProgress),
) -> CmdResult<CleanReport> {
    let d = scan.need(paths, drive_id)?;
    let ctx = scan.ctx();
    let (jobs, mut skipped, place, letter) = {
        let s = read(&d);
        if s.meta.finished_at != scanned_at {
            return Err(cmd_err("stale", "这块盘刚重扫过，看一眼新的列表再清"));
        }
        let scope = ctx.scope(s.letter);
        let found = clean::find(&s.tree, &s.labels, &scope);
        let (jobs, skipped) = run::plan(&s.tree, &s.labels, &s.protect, &scope, &found, ids);
        let place = Place::new(paths, s.letter)?;
        (jobs, skipped, place, s.letter)
    };
    let free_before = free_now(ctx.mode, paths, drive_id, letter).unwrap_or(0);
    let snap = Snapshot::take(ctx.mode);
    let total = jobs.len() as u64;
    let (mut freed, mut done, mut removed) = (0u64, Vec::new(), Vec::new());
    // why admin items can't be cleaned now (UAC refused …): asked once, not per item
    let mut no_admin: Option<String> = None;
    for (i, job) in jobs.iter().enumerate() {
        progress(CleanProgress { done: i as u64, total, freed_bytes: freed, at: Some(job.path.clone()) });
        let outcome = if job.rule.admin && ctx.mode == Mode::Real {
            let r = match no_admin.take() {
                Some(why) => Err(why),
                None => admin_clean(scan, owner, letter, job),
            };
            match r {
                Ok(o) => o,
                Err(why) => {
                    no_admin = Some(why.clone());
                    skipped.push(SkippedItem {
                        id: job.id.clone(),
                        reason: SkipReason::Failed,
                        detail: Some(why),
                        bytes: job.bytes,
                    });
                    continue;
                }
            }
        } else {
            run::execute(job, &place, &snap, &mut || scan.clean_stop.load(Ordering::SeqCst))
        };
        let pruned = {
            let mut s = write(&d);
            let pruned = run::prune(&mut s.tree, &place, job, &outcome);
            // Deleted for good: the volume holds that much less (the gap must not grow by it).
            s.tree.freed(pruned.freed);
            s.meta.used_bytes = s.meta.used_bytes.map(|u| u.saturating_sub(pruned.freed));
            pruned
        };
        freed += pruned.freed;
        let (ok, skip) = run::report(job, &outcome, &pruned);
        done.extend(ok);
        skipped.extend(skip);
        removed.extend(pruned.removed);
    }
    progress(CleanProgress { done: total, total, freed_bytes: freed, at: None });
    let (summary, meta, volume_used) = {
        let s = read(&d);
        (s.summary(), s.meta.clone(), s.tree.volume_used)
    };
    if freed > 0 {
        if let Err(e) = engine::set_volume(paths, &meta, volume_used) {
            eprintln!("devjanitor: volume figures of {} not saved: {e}", meta.drive);
        }
    }
    scan.persist_removed(paths, meta, removed);
    lock(&scan.found).remove(drive_id);
    let free_after = free_now(ctx.mode, paths, drive_id, letter).unwrap_or(free_before + freed);
    Ok(CleanReport { freed_bytes: freed, done, skipped, free_before, free_after, summary })
}

/// One admin item of a real drive, cleaned by the helper (or right here when the app itself runs as
/// administrator). `Err`: why not, in words for the report.
fn admin_clean(
    scan: &ScanState,
    owner: Option<isize>,
    letter: char,
    job: &run::Job,
) -> std::result::Result<run::Outcome, String> {
    let targets: Vec<String> = job.targets.iter().map(|(_, rel)| rel.clone()).collect();
    let stop = &scan.clean_stop;
    let r = if helper::is_elevated() {
        run::admin_here(letter, job.rule.id, &targets, &mut || stop.load(Ordering::SeqCst))
    } else {
        loop {
            match try_lock(&scan.helper) {
                // a scan is over in seconds; a command may take any time
                None if scan.running.load(Ordering::SeqCst) => std::thread::sleep(Duration::from_millis(50)),
                None => return Err("管理员助手正在跑别的，等它跑完再清".into()),
                Some(mut slot) => {
                    break HelperClient::ensure(&mut slot, owner)
                        .and_then(|h| h.clean(letter, job.rule.id, &targets, stop))
                }
            }
        }
    };
    r.map_err(|e| match e {
        Error::UacDenied => "没给管理员权限（Windows 的窗口里要点「是」）".into(),
        e => format!("管理员助手没清成：{e}"),
    })
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SlimReport {
    /// STOP was pressed: what it had done by then stays done.
    stopped: bool,
    took_ms: u64,
}

#[derive(Clone, Copy, Serialize)]
struct SlimProgress {
    percent: f64,
}

/// Clears `slim.running` when dropped.
struct Slimming(Arc<ScanState>);

impl Drop for Slimming {
    fn drop(&mut self) {
        self.0.slim.running.store(false, Ordering::SeqCst);
    }
}

/// SLIM: DISM takes the replaced versions out of WinSxS (see `clean::slim`); `slim://progress` on the way. The
/// page scans the drive again afterwards.
#[tauri::command]
async fn winsxs_slim(app: AppHandle, state: State<'_, AppState>) -> CmdResult<SlimReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    if scan.slim.running.swap(true, Ordering::SeqCst) {
        return Err(cmd_err("busy", "已经在瘦身了"));
    }
    let slimming = Slimming(scan.clone());
    scan.slim.cancel.store(false, Ordering::SeqCst);
    let cleaning = Cleaning::start(&scan);
    let owner = owner_window(&app);
    blocking(move || {
        let _running = (slimming, cleaning);
        slim_store(&scan, &paths, owner, &mut |percent| {
            let _ = app.emit("slim://progress", SlimProgress { percent });
        })
    })
    .await
}

/// `winsxs_slim`'s work.
fn slim_store(
    scan: &Arc<ScanState>,
    paths: &Paths,
    owner: Option<isize>,
    progress: &mut dyn FnMut(f64),
) -> CmdResult<SlimReport> {
    let ctx = scan.ctx();
    let letter = ctx.env.system.ok_or_else(|| cmd_err("unsupported", "找不到 Windows 在哪块盘"))?;
    let drive_id = format!("{letter}:");
    let start = Instant::now();
    let stopped = if ctx.mode == Mode::Real {
        let mut out = slim::Output::default();
        let r = scan.run_admin(owner, slim::SCRIPT, &scan.slim.cancel, &mut |b| {
            if let Some(p) = out.push(b) {
                progress(p);
            }
        });
        match r {
            Ok(o) => out.end(o).map_err(|why| cmd_err("failed", why))?,
            Err(Error::Cancelled) => true,
            Err(Error::UacDenied) => return Err(cmd_err("uacDenied", "没给管理员权限（Windows 的窗口里要点「是」）")),
            Err(e) => return Err(e.into()),
        }
    } else {
        slim_sandbox(scan, paths, &drive_id, progress)?
    };
    Ok(SlimReport { stopped, took_ms: start.elapsed().as_millis() as u64 })
}

/// The fake drive's SLIM: every third entry of its WinSxS goes, over a few seconds. Returns whether it was stopped.
fn slim_sandbox(scan: &ScanState, paths: &Paths, drive_id: &str, progress: &mut dyn FnMut(f64)) -> CmdResult<bool> {
    let d = scan.need(paths, drive_id)?;
    let (place, rels) = {
        let s = read(&d);
        let store = s.tree.find(r"Windows\WinSxS").ok_or_else(|| cmd_err("gone", "WinSxS"))?;
        let rels: Vec<String> = s.tree.children(store).iter().step_by(3).map(|&c| s.tree.path(c)).collect();
        (Place::new(paths, s.letter)?, rels)
    };
    for (i, rel) in rels.iter().enumerate() {
        if scan.slim.cancel.load(Ordering::SeqCst) {
            return Ok(true);
        }
        if let Ok(p) = place.path_of(rel) {
            run::delete_entry(&p).map_err(|e| Error::io(&p, e))?;
        }
        progress((i + 1) as f64 * 100.0 / rels.len() as f64);
        std::thread::sleep(Duration::from_millis(3000 / rels.len() as u64));
    }
    Ok(false)
}

/// Stops SLIM; nothing to do when it isn't running.
#[tauri::command]
fn winsxs_slim_stop(state: State<'_, AppState>) {
    state.scan.slim.cancel.store(true, Ordering::SeqCst);
}

/// Whether a scan of an NTFS drive now starts without a question from Windows (the helper is up).
#[tauri::command]
fn scan_quiet(state: State<'_, AppState>) -> bool {
    state.mode != Mode::Real || state.scan.helper_up()
}

#[tauri::command]
async fn list_big(state: State<'_, AppState>, drive_id: String, limit: u32) -> CmdResult<ListResult> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::big(&s.tree, &s.labels, scope, &id, limit as usize)))
        .await
}

#[tauri::command]
async fn list_packs(state: State<'_, AppState>, drive_id: String, limit: u32) -> CmdResult<ListResult> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::packs(&s.tree, &s.labels, scope, &id, limit as usize)))
        .await
}

#[tauri::command]
async fn list_system(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<SystemItem>> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::system(&s.tree, &s.labels, scope, &id))).await
}

/// LEFTOVERS: app folders nothing installed refers to (see `clean::leftovers`), largest first.
#[tauri::command]
async fn list_leftovers(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<Leftover>> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, ctx| {
        Ok(leftovers::leftovers(&s.tree, &s.labels, scope, &Installed::now(ctx.mode), &id))
    })
    .await
}

/// Starts the duplicate search over the given drives (the profile's drive: the user folder only);
/// `{ started: false }` while one runs. Then `dupes://progress`, and `dupes://done` or `dupes://error`.
#[tauri::command]
async fn dupes_start(app: AppHandle, state: State<'_, AppState>, drive_ids: Vec<String>) -> CmdResult<Started> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    if scan.dupes.running.swap(true, Ordering::SeqCst) {
        return Ok(Started { started: false });
    }
    scan.dupes.cancel.store(false, Ordering::SeqCst);
    let me = scan.clone();
    std::thread::Builder::new()
        .name("dupes".into())
        .spawn(move || {
            let first = drive_ids.first().cloned().unwrap_or_default();
            let mut last: Option<Instant> = None;
            let mut progress = |p: DupeProgress| {
                if p.done < p.total && last.is_some_and(|l| l.elapsed() < PROGRESS_EVERY) {
                    return;
                }
                last = Some(Instant::now());
                let _ = app.emit("dupes://progress", p);
            };
            match run_dupes(&me, &paths, &drive_ids, &mut progress) {
                Ok(r) => {
                    *lock(&me.dupes.result) = Some(r.clone());
                    let _ = app.emit("dupes://done", r);
                }
                Err((drive, e)) => {
                    let drive = drive.unwrap_or(first);
                    let _ = app
                        .emit("dupes://error", ErrorEvent { drive_id: &drive, code: e.code(), message: e.to_string() });
                }
            }
            me.dupes.running.store(false, Ordering::SeqCst);
        })
        .map_err(|e| {
            scan.dupes.running.store(false, Ordering::SeqCst);
            cmd_err("internal", e.to_string())
        })?;
    Ok(Started { started: true })
}

/// The search, on its thread. Errors carry the drive they belong to, if one.
fn run_dupes(
    scan: &ScanState,
    paths: &Paths,
    drive_ids: &[String],
    progress: &mut dyn FnMut(DupeProgress),
) -> Result<DupeResult, (Option<String>, Error)> {
    let ctx = scan.ctx();
    let mut cands = Vec::new();
    for id in drive_ids {
        let fail = |e: CmdError| (Some(id.clone()), Error::Refused(e.message));
        let d = scan.get(paths, id).map_err(fail)?.ok_or_else(|| (Some(id.clone()), Error::NotScanned(id.clone())))?;
        let s = read(&d);
        let scope = ctx.scope(s.letter);
        let place = Place::new(paths, s.letter).map_err(|e| (Some(id.clone()), e))?;
        let found = clean::find(&s.tree, &s.labels, &scope);
        let user_only = scope.profile().is_some();
        cands.extend(dupes::candidates(&s.tree, &s.labels, &scope, &place, id, &found, user_only));
    }
    dupes::search(cands, &scan.dupes.cancel, progress).map_err(|e| (None, e))
}

#[tauri::command]
fn dupes_cancel(state: State<'_, AppState>) {
    if state.scan.dupes.running.load(Ordering::SeqCst) {
        state.scan.dupes.cancel.store(true, Ordering::SeqCst);
    }
}

#[tauri::command]
fn dupes_result(state: State<'_, AppState>) -> Option<DupeResult> {
    lock(&state.scan.dupes.result).clone()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemRef {
    drive_id: String,
    node_id: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkippedRef {
    drive_id: String,
    node_id: u32,
    reason: SkipReason,
    detail: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecycleManyResult {
    removed_bytes: u64,
    done: Vec<ItemRef>,
    skipped: Vec<SkippedRef>,
}

/// Why an item can't be recycled, as a skip.
fn skip_of(e: &Error) -> (SkipReason, Option<String>) {
    match e {
        Error::Protected(_) => (SkipReason::Protected, None),
        Error::Gone(_) | Error::NotScanned(_) => (SkipReason::Gone, None),
        // an id the tree doesn't know
        Error::Refused(_) => (SkipReason::Gone, None),
        Error::Cancelled => (SkipReason::Failed, Some("cancelled".into())),
        e => (SkipReason::Failed, Some(e.to_string())),
    }
}

/// Moves the items to the Recycle Bin in one Windows operation (sandbox: its own bin), checked one by one
/// like item_recycle; recycled and missing items leave the trees.
fn recycle_items(scan: &Arc<ScanState>, paths: &Paths, items: Vec<ItemRef>, owner: Option<isize>) -> RecycleManyResult {
    let mut out = RecycleManyResult { removed_bytes: 0, done: Vec::new(), skipped: Vec::new() };
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<(ItemRef, Shared, (Place, String))> = Vec::new();
    for it in items {
        if !seen.insert(it.clone()) {
            continue;
        }
        let checked = (|| {
            let d = scan.need(paths, &it.drive_id).map_err(|_| (SkipReason::Gone, None))?;
            let s = read(&d);
            let id = it.node_id;
            if query::check(&s.tree, id).is_ok() && (s.labels.private(id) || s.labels.holds_private(id)) {
                return Err((SkipReason::Private, None));
            }
            let rel = actions::recyclable(&s.tree, &s.labels, &s.protect, id).map_err(|e| skip_of(&e))?;
            let place = Place::new(paths, s.letter).map_err(|e| skip_of(&e))?;
            drop(s);
            Ok((d, (place, rel)))
        })();
        match checked {
            Ok((d, job)) => todo.push((it, d, job)),
            Err((reason, detail)) => {
                out.skipped.push(SkippedRef { drive_id: it.drive_id, node_id: it.node_id, reason, detail });
            }
        }
    }
    let jobs: Vec<(Place, String)> = todo.iter().map(|(_, _, j)| j.clone()).collect();
    let results = actions::recycle_many(&jobs, owner);
    for ((it, d, _), r) in todo.into_iter().zip(results) {
        match r {
            Ok(()) => {
                out.removed_bytes += scan.drop_node(paths, &d, it.node_id).0;
                out.done.push(it);
            }
            Err(e) => {
                if matches!(e, Error::Gone(_)) {
                    scan.drop_node(paths, &d, it.node_id);
                }
                let (reason, detail) = skip_of(&e);
                out.skipped.push(SkippedRef { drive_id: it.drive_id, node_id: it.node_id, reason, detail });
            }
        }
    }
    out
}

#[tauri::command]
async fn items_recycle(
    app: AppHandle,
    state: State<'_, AppState>,
    items: Vec<ItemRef>,
) -> CmdResult<RecycleManyResult> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let owner = owner_window(&app);
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _cleaning = cleaning;
        Ok(recycle_items(&scan, &paths, items, owner))
    })
    .await
}

// ---- env ----

/// ENV: installed tools and unrecognised big folders, sized from every drive's latest scan (loaded from
/// scan.db when needed).
#[tauri::command]
async fn env_report(state: State<'_, AppState>) -> CmdResult<EnvReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || env_now(&scan, &paths)).await
}

/// `f` with every scanned drive's tree.
fn with_trees<T>(scan: &ScanState, paths: &Paths, f: impl FnOnce(&[env::DriveTree]) -> T) -> CmdResult<T> {
    engine::list(paths)?;
    let ids = scan.scanned(paths);
    let mut shared = Vec::new();
    for id in &ids {
        if let Some(d) = scan.get(paths, id)? {
            shared.push(d);
        }
    }
    let guards: Vec<RwLockReadGuard<DriveScan>> = shared.iter().map(|d| read(d)).collect();
    let drives: Vec<env::DriveTree> = guards
        .iter()
        .map(|s| env::DriveTree { drive_id: &s.meta.drive, letter: s.letter, tree: &s.tree, labels: &s.labels })
        .collect();
    Ok(f(&drives))
}

fn env_now(scan: &ScanState, paths: &Paths) -> CmdResult<EnvReport> {
    let ctx = scan.ctx();
    let sys = env::Sys::for_mode(ctx.mode, paths);
    with_trees(scan, paths, |drives| env::report(&sys, drives, &ctx.env, &ctx.settings))
}

/// The Windows folder picker; the folder as the app names it (sandbox: a fake drive's folder → `C:\…`).
#[tauri::command]
async fn pick_folder(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let paths = state.paths()?;
    let owner = owner_window(&app);
    blocking(move || Ok(actions::pick_folder(owner)?.map(|p| actions::logical_folder(&paths, &p)))).await
}

// ---- agent ----

/// What the Agent reads and changes: the scan state above.
struct ShellWorld {
    mode: Mode,
    paths: Paths,
    scan: Arc<ScanState>,
    handle: Arc<OnceLock<AppHandle>>,
}

impl agent::World for ShellWorld {
    fn mode(&self) -> Mode {
        self.mode
    }

    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn settings(&self) -> Settings {
        read(&self.scan.ctx).settings.clone()
    }

    fn clean_env(&self) -> Env {
        self.scan.ctx().env
    }

    fn drives(&self) -> Vec<drives::Drive> {
        match self.mode {
            Mode::Sandbox => sandbox_drives(&self.paths),
            Mode::Real => drives::list(self.mode),
        }
    }

    fn scanned(&self) -> Vec<String> {
        self.scan.scanned(&self.paths)
    }

    fn view(&self, drive_id: &str, f: &mut dyn FnMut(&agent::ScanView)) -> bool {
        let Ok(Some(d)) = self.scan.get(&self.paths, drive_id) else { return false };
        let s = read(&d);
        f(&agent::ScanView {
            drive_id: &s.meta.drive,
            letter: s.letter,
            tree: &s.tree,
            labels: &s.labels,
            protect: &s.protect,
        });
        true
    }

    fn prune(&self, drive_id: &str, rel: &str) -> u64 {
        let Ok(Some(d)) = self.scan.get(&self.paths, drive_id) else { return 0 };
        let id = {
            let s = read(&d);
            s.tree.find(rel).filter(|&n| n != 0 && s.tree.is_live(n))
        };
        id.map_or(0, |id| self.scan.drop_node(&self.paths, &d, id).0)
    }

    fn env_report(&self) -> Option<EnvReport> {
        env_now(&self.scan, &self.paths).ok()
    }

    fn owner_window(&self) -> Option<isize> {
        self.handle.get().and_then(owner_window)
    }

    fn run_admin(
        &self,
        script: &str,
        stop: &AtomicBool,
        on: &mut dyn FnMut(&[u8]),
    ) -> devjanitor_core::Result<devjanitor_core::agent::proc::Outcome> {
        self.scan.run_admin(self.owner_window(), script, stop, on)
    }

    fn move_admin(
        &self,
        order: &Order,
        stop: &AtomicBool,
        on: &mut dyn FnMut(MoveProgress),
    ) -> devjanitor_core::Result<Moved> {
        self.scan.move_admin(self.owner_window(), order, stop, on)
    }

    fn rules_changed(&self, rules: &[AgentClean]) {
        self.scan.set_agent_rules(rules.to_vec());
    }
}

/// `agent://turn` and `agent://card`.
struct ShellSink(Arc<OnceLock<AppHandle>>);

impl agent::Sink for ShellSink {
    fn turn(&self, turn: &AgentTurn) {
        if let Some(app) = self.0.get() {
            let _ = app.emit("agent://turn", turn);
        }
    }

    fn card(&self, card: &AgentCard) {
        if let Some(app) = self.0.get() {
            let _ = app.emit("agent://card", card);
        }
    }
}

#[tauri::command]
async fn agent_state(state: State<'_, AppState>) -> CmdResult<AgentState> {
    let a = state.agent()?;
    blocking(move || Ok(a.state())).await
}

/// Errors: noKey (the chosen model has none), busy (a turn runs); then `agent://turn`.
#[tauri::command]
async fn agent_ask(state: State<'_, AppState>, text: String, context: Option<AgentContext>) -> CmdResult<AgentTurn> {
    let a = state.agent()?;
    blocking(move || Ok(a.ask(&text, context)?)).await
}

#[tauri::command]
async fn agent_stop(state: State<'_, AppState>) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || {
        a.stop();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn agent_retry(state: State<'_, AppState>, turn_id: String) -> CmdResult<AgentTurn> {
    let a = state.agent()?;
    blocking(move || Ok(a.retry(&turn_id)?)).await
}

#[tauri::command]
async fn agent_new(state: State<'_, AppState>) -> CmdResult<AgentState> {
    let a = state.agent()?;
    blocking(move || Ok(a.fresh()?)).await
}

#[tauri::command]
async fn agent_card(state: State<'_, AppState>, card_id: String, action: CardAction) -> CmdResult<AgentCard> {
    let a = state.agent()?;
    blocking(move || Ok(a.card(&card_id, action)?)).await
}

/// A provider's Key goes to Windows Credential Manager only (never app.db, logs, events or errors).
#[tauri::command]
async fn agent_key_set(state: State<'_, AppState>, provider: Provider, key: String) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.key_set_text(provider, &key)?)).await
}

#[tauri::command]
async fn agent_key_clear(state: State<'_, AppState>, provider: Provider) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.key_clear(provider)?)).await
}

#[tauri::command]
async fn agent_skill_get(state: State<'_, AppState>) -> CmdResult<AgentSkill> {
    let a = state.agent()?;
    blocking(move || Ok(a.skill_get()?)).await
}

#[tauri::command]
async fn agent_skill_set(state: State<'_, AppState>, text: Option<String>) -> CmdResult<AgentSkill> {
    let a = state.agent()?;
    blocking(move || Ok(a.skill_set(text.as_deref())?)).await
}

#[tauri::command]
async fn agent_rules(state: State<'_, AppState>) -> CmdResult<Vec<AgentRule>> {
    Ok(state.agent()?.rules())
}

#[tauri::command]
async fn agent_rule_remove(state: State<'_, AppState>, id: String) -> CmdResult<Vec<AgentRule>> {
    let a = state.agent()?;
    blocking(move || Ok(a.rule_remove(&id)?)).await
}

/// Source `n` of a turn's answer in the default browser (the address is the stored turn's, http(s) only).
#[tauri::command]
async fn agent_source_open(state: State<'_, AppState>, turn_id: String, n: u32) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.source_open(&turn_id, n)?)).await
}

/// The Recycle Bin in Explorer (sandbox: its own folder).
#[tauri::command]
async fn open_bin(state: State<'_, AppState>) -> CmdResult<()> {
    let paths = state.paths()?;
    blocking(move || Ok(actions::open_bin(&paths)?)).await
}

pub fn run() {
    #[cfg(debug_assertions)]
    use tauri_plugin_single_instance as _;
    let builder = tauri::Builder::default();
    // Release only: a dev build (sandbox) may run beside the installed app. Registered first, as the plugin asks.
    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }));
    let state = startup();
    let mut context = tauri::generate_context!();
    window::prepare(&state, context.config_mut());
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .on_window_event(window::on_event)
        .setup(|app| {
            let state = app.state::<AppState>();
            let _ = state.handle.set(app.handle().clone());
            window::show(app.handle());
            update::setup(app.handle(), state.mode);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            settings_get,
            settings_set,
            drives_list,
            scan_list,
            scan_start,
            scan_cancel,
            scan_summary,
            carry::scan_carry,
            scan_children,
            scan_node,
            scan_map,
            scan_types,
            scan_search,
            item_show,
            item_recycle,
            clean_rules,
            clean_items,
            clean_check,
            clean_run,
            list_big,
            list_packs,
            list_system,
            list_leftovers,
            winsxs_slim,
            winsxs_slim_stop,
            scan_quiet,
            dupes_start,
            dupes_cancel,
            dupes_result,
            items_recycle,
            env_report,
            apps::apps_list,
            apps::apps_uninstall,
            apps::apps_next,
            apps::apps_stop,
            apps::apps_recycle,
            apps::apps_forget,
            pick_folder,
            agent_state,
            agent_ask,
            agent_stop,
            agent_retry,
            agent_new,
            agent_card,
            agent_key_set,
            agent_key_clear,
            agent_skill_get,
            agent_skill_set,
            agent_rules,
            agent_rule_remove,
            agent_source_open,
            open_bin,
            update::update_status,
            update::update_check,
            update::update_install,
            update::update_later
        ])
        .build(context)
        .expect("error while building DevJanitor")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<AppState>().shutdown();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) struct Tmp(PathBuf);

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn sandbox_paths(tag: &str) -> (Tmp, Paths) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("dj-shell-{tag}-{}-{nanos}", std::process::id()));
        let paths = Paths::at(&dir, Mode::Sandbox);
        paths.ensure().unwrap();
        sandbox::materialise_all(&paths, sandbox::DEFAULT_SCALE).unwrap();
        (Tmp(dir), paths)
    }

    pub(crate) fn scan(paths: &Paths, id: &str) -> Shared {
        let drive = drives::sandbox().into_iter().find(|d| d.id == id).unwrap();
        let req = ScanRequest {
            sandbox_root: paths.sandbox_drive_root(&drive.letter),
            volume_used: None,
            drive,
            mode: Mode::Sandbox,
            owner_window: None,
        };
        let out = engine::scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
        Arc::new(RwLock::new(DriveScan::new(paths, out.meta, out.tree, &CleanCtx::default()).unwrap()))
    }

    #[test]
    fn env_report_uses_every_stored_scan() {
        let (_tmp, paths) = sandbox_paths("env");
        let state = ScanState::default();
        let r = env_now(&state, &paths).unwrap();
        assert_eq!(r.unscanned, vec!["C:".to_string()], "nothing scanned: no sizes");
        let d = scan(&paths, "C:");
        lock(&state.drives).insert("C:".into(), d.clone());
        state.save(&paths, &d);

        // a fresh state loads C: from scan.db
        let fresh = ScanState::default();
        let r = env_now(&fresh, &paths).unwrap();
        assert!(r.unscanned.is_empty());
        let node = r.groups[0].tools.iter().find(|t| t.id == "node").unwrap();
        assert!(node.versions.iter().all(|v| v.bytes.is_some_and(|b| b > 0)));
        assert_eq!(r.unknown.len(), 1);
        assert!(lock(&fresh.drives).contains_key("C:"));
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

    fn with_drives(paths: &Paths, ids: &[&str]) -> Arc<ScanState> {
        let state = Arc::new(ScanState::default());
        for id in ids {
            let d = scan(paths, id);
            lock(&state.drives).insert((*id).into(), d.clone());
            state.save(paths, &d);
        }
        state
    }

    fn item_id(state: &ScanState, path: &str) -> String {
        let d = lock(&state.drives).get("C:").unwrap().clone();
        let s = read(&d);
        let ctx = state.ctx();
        let found = clean::find(&s.tree, &s.labels, &ctx.scope('C'));
        let items = clean::items(&s.tree, &ctx.scope('C'), "C:", &found, &Snapshot::default());
        items.into_iter().find(|i| i.path == path).unwrap().id
    }

    #[test]
    fn clean_run_reports_prunes_and_persists() {
        let (_tmp, paths) = sandbox_paths("clean");
        let state = with_drives(&paths, &["C:"]);
        let target = item_id(&state, r"C:\Users\me\Projects\notes-sync\target");
        let busy = item_id(&state, r"C:\Users\me\Projects\weather-cli\node_modules");
        let before = read(lock(&state.drives).get("C:").unwrap()).summary();
        let used = |p: &Paths| sandbox_drives(p).into_iter().find(|d| d.id == "C:").unwrap().used_bytes;
        let used_before = used(&paths);
        let mut ticks = Vec::new();
        let ids = [target.clone(), busy.clone()];
        let e = clean_drive(&state, &paths, "C:", &ids, before.finished_at - 1, None, &mut |_| {}).unwrap_err();
        assert_eq!(e.code, "stale", "ids of another scan");
        let r = clean_drive(&state, &paths, "C:", &ids, before.finished_at, None, &mut |p| ticks.push(p)).unwrap();
        assert_eq!(r.done.len(), 1);
        assert_eq!(r.done[0].id, target);
        assert!((r.freed_bytes as f64 / (1u64 << 30) as f64 - 19.8).abs() < 0.01);
        assert_eq!((r.skipped[0].id.as_str(), r.skipped[0].reason), (busy.as_str(), SkipReason::InUse));
        // free bytes come from what is on the fake drive (manifest sizes): within rounding of the scan's
        let near = |a: u64, b: u64| a.abs_diff(b) < b / 100;
        assert!(near(r.free_after - r.free_before, r.freed_bytes), "{r:?}");
        assert!(near(used_before - used(&paths), r.freed_bytes), "drives_list sees the freed bytes");
        assert!(r.free_before > 0);
        assert_eq!(r.summary.alloc_bytes, before.alloc_bytes - r.freed_bytes);
        assert_eq!(ticks.len(), 3, "one per item and the last");
        assert!(!paths.sandbox_drive_root("C").unwrap().join("Users/me/Projects/notes-sync/target").exists());

        let v = serde_json::to_value(&r).unwrap();
        let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["done", "freeAfter", "freeBefore", "freedBytes", "skipped", "summary"]);
        assert_eq!(v["skipped"][0]["reason"], "inUse");
        assert_eq!(v["skipped"][0]["detail"], "node.exe");
        assert_eq!(serde_json::to_value(&ticks[0]).unwrap().as_object().unwrap().len(), 4);

        // the removal reaches scan.db
        let t = Instant::now();
        while engine::list(&paths).unwrap()[0].nodes != r.summary.nodes {
            assert!(t.elapsed() < Duration::from_secs(10), "removal not saved");
            std::thread::sleep(Duration::from_millis(20));
        }
        let fresh = ScanState::default();
        assert_eq!(read(&fresh.need(&paths, "C:").unwrap()).summary().alloc_bytes, r.summary.alloc_bytes);
    }

    #[test]
    fn slim_frees_part_of_the_fake_store() {
        let (_t, paths) = sandbox_paths("slim");
        let state = with_drives(&paths, &["C:"]);
        let mut seen = Vec::new();
        let r = slim_store(&state, &paths, None, &mut |p| seen.push(p)).unwrap();
        assert!(!r.stopped, "{r:?}");
        assert!(seen.windows(2).all(|w| w[0] < w[1]) && seen.last() == Some(&100.0));
        // a scan afterwards sees it
        let size = |d: &Shared| {
            let s = read(d);
            s.tree.node(s.tree.find(r"Windows\WinSxS").unwrap()).alloc
        };
        let before = size(&state.need(&paths, "C:").unwrap());
        assert!(before - size(&scan(&paths, "C:")) > 1 << 30);
        state.slim.cancel.store(true, Ordering::SeqCst);
        assert!(slim_store(&state, &paths, None, &mut |_| {}).unwrap().stopped);
        assert!(!state.helper_up() || helper::is_elevated());
    }

    #[test]
    fn settings_remark_and_recycle_many() {
        let (_tmp, paths) = sandbox_paths("many");
        let state = with_drives(&paths, &["C:"]);
        let d = lock(&state.drives).get("C:").unwrap().clone();
        let node = |rel: &str| read(&d).tree.find(rel).unwrap();
        let notes = node(r"Users\me\Projects\notes-sync");
        assert!(!read(&d).labels.private(notes));
        state
            .set_settings(Settings { privacy: vec![r"C:\Users\me\Projects\notes-sync".into()], ..Settings::default() });
        assert!(read(&d).labels.private(notes));
        assert!(read(&d).labels.holds_private(node(r"Users\me\Projects")));

        let pdf = node(r"Users\me\Desktop\论文终稿.pdf");
        let msi = node(r"Users\me\Desktop\node-v24.11.0-x64.msi");
        let r = |drive: &str, n: u32| ItemRef { drive_id: drive.into(), node_id: n };
        let items = vec![
            r("C:", pdf),
            r("C:", msi),
            r("C:", pdf),
            r("C:", notes),
            r("C:", node("Windows")),
            r("F:", 1),
            r("C:", u32::MAX),
        ];
        let out = recycle_items(&state, &paths, items, None);
        assert_eq!(out.done, [r("C:", pdf), r("C:", msi)]);
        let reasons: Vec<(u32, SkipReason)> = out.skipped.iter().map(|s| (s.node_id, s.reason)).collect();
        assert_eq!(
            reasons,
            [
                (notes, SkipReason::Private),
                (node("Windows"), SkipReason::Protected),
                (1, SkipReason::Gone),
                (u32::MAX, SkipReason::Gone)
            ]
        );
        assert!(out.removed_bytes > 0);
        assert!(!read(&d).tree.is_live(pdf));
        let v = serde_json::to_value(&out).unwrap();
        assert_eq!(v["done"][0], serde_json::json!({"driveId": "C:", "nodeId": pdf}));
        assert_eq!(
            v["skipped"][0],
            serde_json::json!({"driveId": "C:", "nodeId": notes, "reason": "private", "detail": null})
        );
        assert_eq!(v["removedBytes"].as_u64(), Some(out.removed_bytes));

        // the privacy folder is closed to item_show too
        let s = read(&d);
        assert_eq!(CmdError::from(locate(&paths, &s, notes).unwrap_err()).code, "refused");
    }

    #[test]
    fn dupes_over_drives() {
        let (_tmp, paths) = sandbox_paths("dupes");
        let state = with_drives(&paths, &["C:", "D:"]);
        let mut phases = Vec::new();
        let r = run_dupes(&state, &paths, &["C:".into(), "D:".into()], &mut |p| phases.push(p.phase)).unwrap();
        assert_eq!(r.groups.len(), 5);
        assert_eq!(r.files, 14);
        assert!(!phases.is_empty());
        let (drive, e) = run_dupes(&state, &paths, &["C:".into(), "F:".into()], &mut |_| {}).unwrap_err();
        assert_eq!((drive.as_deref(), e.code()), (Some("F:"), "notScanned"));
        state.dupes.cancel.store(true, Ordering::SeqCst);
        let (drive, e) = run_dupes(&state, &paths, &["C:".into()], &mut |_| {}).unwrap_err();
        assert_eq!((drive, e.code()), (None, "cancelled"));
    }

    #[test]
    fn clean_ctx_counts_from_now_in_real_mode() {
        let ctx = CleanCtx::new(Mode::Sandbox, Settings::default());
        assert_eq!(ctx.env.now_ms, sandbox::today_ms());
        let state =
            ScanState { ctx: RwLock::new(CleanCtx::new(Mode::Real, Settings::default())), ..ScanState::default() };
        assert!(state.ctx().env.now_ms >= engine::now_ms() - 1000);
    }
}
