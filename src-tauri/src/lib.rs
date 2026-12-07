//! The Tauri shell: resolves mode → data dir → `app.db` (→ the sandbox drive) at startup and exposes the
//! Phase 2 command contract (`src/api/types.ts`). All logic lives in `devjanitor-core`.

use devjanitor_core::rusqlite::Connection;
use devjanitor_core::{db, drives, sandbox, settings, Mode, Paths};
use serde::Serialize;
use std::sync::Mutex;
use tauri::State;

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

struct AppState {
    mode: Mode,
    data_dir: String,
    /// A startup failure (no data dir, db from a newer version…) is kept and returned by the commands
    /// that need the db, so the window still opens and can say what is wrong instead of vanishing.
    db: Result<Mutex<Connection>, CmdError>,
}

impl AppState {
    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> devjanitor_core::Result<T>) -> CmdResult<T> {
        let lock = self.db.as_ref().map_err(Clone::clone)?;
        let conn = lock
            .lock()
            .map_err(|_| CmdError { code: "internal".into(), message: "database lock poisoned".into() })?;
        Ok(f(&conn)?)
    }
}

fn startup() -> AppState {
    let mode = Mode::from_env(cfg!(debug_assertions));
    let paths = match Paths::resolve(mode) {
        Ok(p) => p,
        Err(e) => return AppState { mode, data_dir: String::new(), db: Err(e.into()) },
    };
    let data_dir = paths.data_dir().display().to_string();
    let db = paths.ensure().and_then(|()| db::open(&paths.db_file())).map(Mutex::new).map_err(CmdError::from);

    if mode == Mode::Sandbox {
        // Idempotent and fast (~1.5k small files on first run, a manifest read after). Not fatal: only
        // later phases (scan) read the fake drive.
        if let Some(root) = paths.sandbox_drive_root("C") {
            if let Err(e) = sandbox::materialise(&paths, &root, sandbox::DEFAULT_SCALE) {
                eprintln!("devjanitor: sandbox drive not built: {e}");
            }
        }
    }
    AppState { mode, data_dir, db }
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
    AppInfo {
        version: app.package_info().version.to_string(),
        mode: state.mode,
        data_dir: state.data_dir.clone(),
    }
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
    tauri::async_runtime::spawn_blocking(move || drives::list(mode))
        .await
        .map_err(|e| CmdError { code: "internal".into(), message: e.to_string() })
}

pub fn run() {
    tauri::Builder::default()
        .manage(startup())
        .invoke_handler(tauri::generate_handler![app_info, settings_get, settings_set, drives_list])
        .run(tauri::generate_context!())
        .expect("error while running DevJanitor");
}
