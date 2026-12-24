//! The Tauri shell: resolves mode → data dir → `app.db` (→ the sandbox drives) at startup and exposes the
//! command contract (`src/api/types.ts`). All logic lives in `devjanitor-core`; the modules here hold the
//! per-drive scan state and move heavy work off the async workers.

use crate::agent::{ShellSink, ShellWorld};
use crate::state::{AppState, CleanCtx, ScanState};
use devjanitor_core::actions;
use devjanitor_core::agent::run::Options as AgentOptions;
use devjanitor_core::agent::Agent;
use devjanitor_core::{db, sandbox, settings, Error, Mode, Paths};
use serde::Serialize;
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
};
use tauri::{AppHandle, Manager, State};

mod agent;
mod apps;
mod carry;
mod clean;
mod env;
mod gone;
mod scan;
mod state;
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
    // a db whose settings can't be read is as good as none: which folders are private isn't known
    let opened = paths.ensure().and_then(|()| db::open(&paths.db_file())).and_then(|c| Ok((settings::get(&c)?, c)));
    let (stored, db) = match opened {
        Ok((s, c)) => (s, Ok(Mutex::new(c))),
        Err(e) => (Default::default(), Err(CmdError::from(e))),
    };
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
                .and_then(|conn| {
                    Agent::new(world, sink, conn, devjanitor_core::agent::key::system_store(), AgentOptions::app(mode))
                })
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
pub(crate) struct AppInfo {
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

/// The Windows folder picker; the folder as the app names it (sandbox: a fake drive's folder → `C:\…`).
#[tauri::command]
async fn pick_folder(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Option<String>> {
    let paths = state.paths()?;
    let owner = owner_window(&app);
    blocking(move || Ok(actions::pick_folder(owner)?.map(|p| actions::logical_folder(&paths, &p)))).await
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
            scan::drives_list,
            scan::scan_list,
            scan::scan_start,
            scan::scan_cancel,
            scan::scan_summary,
            carry::scan_carry,
            scan::scan_children,
            scan::scan_node,
            scan::scan_map,
            scan::scan_types,
            scan::scan_search,
            scan::item_show,
            scan::item_recycle,
            clean::clean_rules,
            clean::clean_items,
            clean::clean_check,
            clean::clean_run,
            clean::list_big,
            clean::list_packs,
            clean::list_system,
            clean::list_leftovers,
            clean::winsxs_slim,
            clean::winsxs_slim_stop,
            scan::scan_quiet,
            clean::dupes_start,
            clean::dupes_cancel,
            clean::dupes_result,
            clean::items_recycle,
            env::env_report,
            apps::apps_list,
            apps::apps_uninstall,
            apps::apps_next,
            apps::apps_stop,
            apps::apps_recycle,
            apps::apps_forget,
            pick_folder,
            agent::agent_state,
            agent::agent_ask,
            agent::agent_stop,
            agent::agent_retry,
            agent::agent_new,
            agent::agent_card,
            agent::agent_key_set,
            agent::agent_key_clear,
            agent::agent_skill_get,
            agent::agent_skill_set,
            agent::agent_rules,
            agent::agent_rule_remove,
            agent::agent_source_open,
            scan::open_bin,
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

/// What the modules' tests share: a sandbox of their own and its scans.
#[cfg(test)]
mod testutil {
    use crate::state::{CleanCtx, DriveScan, Shared};
    use devjanitor_core::scan::engine::{self, ScanRequest};
    use devjanitor_core::{drives, sandbox, Mode, Paths};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, RwLock};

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
}
