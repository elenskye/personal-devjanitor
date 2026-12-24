//! What the commands share: the app's state (db, window, Agent), each drive's latest scan and the elevated
//! helper, the settings the clean rules read.

use crate::{apps, lock, read, try_lock, window, write, CmdError, CmdResult};
use devjanitor_core::agent::Agent;
use devjanitor_core::clean::dupes::DupeResult;
use devjanitor_core::clean::{self, AgentClean, Env, Found, Scope};
use devjanitor_core::protect::Protect;
use devjanitor_core::relocate::{self, Fail, Moved, Order, Progress as MoveProgress};
use devjanitor_core::rusqlite::Connection;
use devjanitor_core::scan::engine::{self, ScanSummary};
use devjanitor_core::scan::helper::{self, HelperClient};
use devjanitor_core::scan::labels::Labels;
use devjanitor_core::scan::store::{ScanMeta, StoredScan};
use devjanitor_core::scan::tree::Tree;
use devjanitor_core::settings::Settings;
use devjanitor_core::{now_ms, Error, Mode, Paths};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tauri::AppHandle;

pub(crate) struct AppState {
    pub(crate) mode: Mode,
    pub(crate) data_dir: String,
    /// `None` when there is no data dir (the scan commands then fail with `noDataDir`).
    pub(crate) paths: Option<Paths>,
    pub(crate) scan: Arc<ScanState>,
    /// A startup failure (no data dir, db from a newer version…) is kept and returned by the commands
    /// that need the db, so the window still opens and can say what is wrong instead of vanishing.
    pub(crate) db: Result<Mutex<Connection>, CmdError>,
    pub(crate) window: window::MainWindow,
    /// The Agent (its own connection to app.db); a startup failure is kept like `db`'s.
    pub(crate) agent: Result<Agent, CmdError>,
    /// The app, once it runs (`setup`): Agent events and the owner window.
    pub(crate) handle: Arc<OnceLock<AppHandle>>,
}

impl AppState {
    pub(crate) fn agent(&self) -> CmdResult<Agent> {
        self.agent.clone()
    }

    pub(crate) fn with_db<T>(&self, f: impl FnOnce(&Connection) -> devjanitor_core::Result<T>) -> CmdResult<T> {
        let lock = self.db.as_ref().map_err(Clone::clone)?;
        let conn =
            lock.lock().map_err(|_| CmdError { code: "internal".into(), message: "database lock poisoned".into() })?;
        Ok(f(&conn)?)
    }

    /// Where to delete: only once the settings are known (privacy folders, rules turned off).
    pub(crate) fn paths_to_clean(&self) -> CmdResult<Paths> {
        self.db.as_ref().map_err(Clone::clone)?;
        self.paths()
    }

    pub(crate) fn paths(&self) -> CmdResult<Paths> {
        self.paths.clone().ok_or_else(|| Error::NoDataDir.into())
    }

    /// What quitting now would cut short (update_install waits for none): a scan, a clean or recycle, the
    /// duplicate search, an Agent turn or a running card.
    pub(crate) fn busy(&self) -> Option<&'static str> {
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
    pub(crate) fn shutdown(&self) {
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

/// One drive's latest scan, as the queries need it.
pub(crate) struct DriveScan {
    pub(crate) letter: char,
    pub(crate) meta: ScanMeta,
    pub(crate) tree: Tree,
    pub(crate) labels: Labels,
    pub(crate) protect: Protect,
}

impl DriveScan {
    pub(crate) fn new(paths: &Paths, meta: ScanMeta, tree: Tree, ctx: &CleanCtx) -> devjanitor_core::Result<DriveScan> {
        let letter = engine::drive_letter(&meta.drive)?;
        let protect = Protect::for_drive(paths, &meta.drive);
        let labels = Labels::compute(&tree, &protect);
        let mut s = DriveScan { letter, meta, tree, labels, protect };
        s.mark(ctx);
        Ok(s)
    }

    /// Privacy and clean marks for the settings; what the rules find now.
    pub(crate) fn mark(&mut self, ctx: &CleanCtx) -> Vec<Found> {
        let scope = ctx.scope(self.letter);
        clean::mark(&self.tree, &mut self.labels, &scope)
    }

    pub(crate) fn summary(&self) -> ScanSummary {
        ScanSummary::new(&self.meta, &self.tree)
    }

    pub(crate) fn stored(&self) -> StoredScan {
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
pub(crate) type Shared = Arc<RwLock<DriveScan>>;

/// Scan state shared by the commands and the scan thread.
#[derive(Default)]
pub(crate) struct ScanState {
    /// One scan at a time.
    pub(crate) running: AtomicBool,
    /// Set by `scan_cancel`, cleared when a scan starts.
    pub(crate) cancel: AtomicBool,
    /// Latest scan per drive id (from a scan, else loaded from scan.db on first use).
    pub(crate) drives: Mutex<HashMap<String, Shared>>,
    /// Per drive, the scan a new one has just replaced (see [`carry`]).
    pub(crate) replaced: Mutex<HashMap<String, Shared>>,
    /// Per drive, its load from scan.db (two commands asking for the same drive load it once; another drive
    /// doesn't wait for it).
    pub(crate) load: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The elevated helper: started (UAC) the first time a scan, an admin item or an admin command needs
    /// it, reused while the app runs. Held for as long as it works.
    pub(crate) helper: Mutex<Option<HelperClient>>,
    /// scan.db writes, one at a time.
    pub(crate) save: Mutex<()>,
    /// Settings and environment the clean rules, lists and marks use.
    pub(crate) ctx: RwLock<CleanCtx>,
    /// Windows Installer's records, read at most every 30 s.
    pub(crate) msi: Mutex<Option<(Instant, MsiKnown)>>,
    /// What `clean_items` found per drive (for `clean_check`).
    pub(crate) found: Mutex<HashMap<String, Vec<Found>>>,
    pub(crate) dupes: DupeState,
    /// Cleans, recycles and SLIM running now (see [`Cleaning`]).
    pub(crate) cleaning: AtomicUsize,
    /// Stops one-click cleaning between two files (set on the way out, cleared when a clean starts).
    pub(crate) clean_stop: AtomicBool,
    pub(crate) slim: SlimState,
    pub(crate) apps: apps::AppsState,
}

pub(crate) type MsiKnown = Option<Arc<std::collections::HashSet<String>>>;

/// What CLEAN reads besides a drive's scan.
#[derive(Clone)]
pub(crate) struct CleanCtx {
    pub(crate) mode: Mode,
    pub(crate) settings: Settings,
    pub(crate) env: Env,
    /// The Agent's rules (group 'agent').
    pub(crate) agent: Vec<AgentClean>,
}

impl CleanCtx {
    pub(crate) fn new(mode: Mode, settings: Settings) -> CleanCtx {
        CleanCtx { mode, settings, env: Env::for_mode(mode), agent: Vec::new() }
    }

    pub(crate) fn scope(&self, letter: char) -> Scope<'_> {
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
pub(crate) struct DupeState {
    pub(crate) running: AtomicBool,
    pub(crate) cancel: AtomicBool,
    /// The last finished search of this session.
    pub(crate) result: Mutex<Option<DupeResult>>,
}

/// SLIM (DISM on WinSxS): one at a time.
#[derive(Default)]
pub(crate) struct SlimState {
    pub(crate) running: AtomicBool,
    pub(crate) cancel: AtomicBool,
}

impl ScanState {
    /// The drive's latest scan: memory, else scan.db (kept in memory from then on); `None` if never scanned.
    pub(crate) fn get(&self, paths: &Paths, drive_id: &str) -> CmdResult<Option<Shared>> {
        if let Some(d) = lock(&self.drives).get(drive_id) {
            return Ok(Some(d.clone()));
        }
        let load = lock(&self.load).entry(drive_id.to_owned()).or_default().clone();
        let _one = lock(&load);
        if let Some(d) = lock(&self.drives).get(drive_id) {
            return Ok(Some(d.clone()));
        }
        let Some((meta, tree)) = engine::load(paths, drive_id)? else { return Ok(None) };
        let scan = Arc::new(RwLock::new(DriveScan::new(paths, meta, tree, &self.ctx())?));
        // A scan that finished meanwhile wins over the stored one.
        Ok(Some(lock(&self.drives).entry(drive_id.to_owned()).or_insert(scan).clone()))
    }

    /// Its summary, from a few rows of scan.db while nothing has loaded its tree yet.
    pub(crate) fn summary(&self, paths: &Paths, drive_id: &str) -> CmdResult<Option<ScanSummary>> {
        let loaded = lock(&self.drives).get(drive_id).cloned();
        Ok(match loaded {
            Some(d) => Some(read(&d).summary()),
            None => engine::summary(paths, drive_id)?,
        })
    }

    pub(crate) fn need(&self, paths: &Paths, drive_id: &str) -> CmdResult<Shared> {
        self.get(paths, drive_id)?.ok_or_else(|| Error::NotScanned(drive_id.to_owned()).into())
    }

    /// Whether `scan` is still the drive's latest.
    pub(crate) fn is_current(&self, drive_id: &str, scan: &Shared) -> bool {
        lock(&self.drives).get(drive_id).is_some_and(|d| Arc::ptr_eq(d, scan))
    }

    /// Writes the drive's scan to scan.db, unless a newer scan replaced it (that one saves itself).
    pub(crate) fn save(&self, paths: &Paths, scan: &Shared) {
        let _one = lock(&self.save);
        let s = read(scan);
        if !self.is_current(&s.meta.drive, scan) {
            return;
        }
        if let Err(e) = engine::save(paths, &s.meta, &s.tree) {
            eprintln!("devjanitor: scan of {} not saved: {e}", s.meta.drive);
        }
    }

    /// Whether the elevated helper is there already: an NTFS scan now asks nothing.
    pub(crate) fn helper_up(&self) -> bool {
        helper::is_elevated()
            || match try_lock(&self.helper) {
                Some(slot) => slot.as_ref().is_some_and(|h| !h.is_broken()),
                None => true, // at work
            }
    }

    /// Runs a PowerShell line as administrator: in the helper (started through UAC when it isn't up), or right
    /// here when the app itself is elevated. Waits while a scan holds the helper; `stop` still works.
    pub(crate) fn run_admin(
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
    pub(crate) fn move_admin(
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
    pub(crate) fn ctx(&self) -> CleanCtx {
        let mut c = read(&self.ctx).clone();
        if c.mode == Mode::Real {
            c.env.now_ms = now_ms();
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
    pub(crate) fn set_agent_rules(&self, rules: Vec<AgentClean>) {
        write(&self.ctx).agent = rules;
        lock(&self.found).clear();
        let ctx = self.ctx();
        let loaded: Vec<Shared> = lock(&self.drives).values().cloned().collect();
        for d in loaded {
            write(&d).mark(&ctx);
        }
    }

    /// Drives with a scan: in memory or in scan.db.
    pub(crate) fn scanned(&self, paths: &Paths) -> Vec<String> {
        let mut ids: Vec<String> =
            engine::list(paths).map(|l| l.into_iter().map(|s| s.drive_id).collect()).unwrap_or_default();
        ids.extend(lock(&self.drives).keys().cloned());
        ids.sort();
        ids.dedup();
        ids
    }

    /// New settings; re-marks the loaded drives when what the marks depend on changed.
    pub(crate) fn set_settings(&self, new: Settings) {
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
pub(crate) struct Busy(pub(crate) Arc<ScanState>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// Counts a clean or recycle as running while alive (moved into its blocking closure, so it lasts as long as
/// the disk work, even if the command's future is dropped).
pub(crate) struct Cleaning(Arc<ScanState>);

impl Cleaning {
    pub(crate) fn start(scan: &Arc<ScanState>) -> Cleaning {
        scan.cleaning.fetch_add(1, Ordering::SeqCst);
        Cleaning(scan.clone())
    }
}

impl Drop for Cleaning {
    fn drop(&mut self) {
        self.0.cleaning.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{sandbox_paths, scan};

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
    fn clean_ctx_counts_from_now_in_real_mode() {
        let ctx = CleanCtx::new(Mode::Sandbox, Settings::default());
        assert_eq!(ctx.env.now_ms, devjanitor_core::sandbox::today_ms());
        let state =
            ScanState { ctx: RwLock::new(CleanCtx::new(Mode::Real, Settings::default())), ..ScanState::default() };
        assert!(state.ctx().env.now_ms >= now_ms() - 1000);
    }
}
