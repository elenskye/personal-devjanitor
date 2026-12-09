//! Self-update (`src/api/types.ts` "Phase 8: update"). The updater plugin reads its endpoints and public key
//! from tauri.conf.json (`plugins.updater`; CI's test build points them at a local server). A real build with a
//! key checks once a few seconds after start; a newer release downloads in the background, verified against the
//! key, and waits in memory as `ready` until INSTALL hands over to the NSIS installer, which exits this process
//! and reopens the new version. Nothing is kept on disk: the next start checks (and asks) again.

use super::{cmd_err, lock, AppState, CmdResult};
use devjanitor_core::Mode;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const EVENT: &str = "update://status";
/// The first check waits this long after start (the window and the scan list come first).
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(3);
/// Whole request: the endpoint's latest.json.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Whole request: the installer (~10 MB), generous for a slow line; a stalled download still ends.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// `downloading` events at most this often (≤ 4 per second).
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Why this build never checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateOff {
    /// Dev build / tests.
    Sandbox,
    /// `plugins.updater.pubkey` is empty: nothing could be verified.
    NoKey,
}

/// `UpdateStatus` of the contract; times are Unix ms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UpdateStatus {
    Off { reason: UpdateOff },
    Idle,
    Checking,
    Latest { checked_at: i64 },
    Downloading { version: String, got: u64, total: Option<u64>, checked_at: i64 },
    Ready { version: String, notes: String, date: Option<i64>, checked_at: i64 },
    Installing { version: String },
    Error { message: String, checked_at: i64 },
}

impl UpdateStatus {
    /// CHECK starts a check only from these. Off, checking, downloading and installing: nothing to do.
    /// Ready: also nothing — the verified download waits for INSTALL, and a release published since is
    /// found at the next start; re-checking would only risk losing the one in hand.
    fn can_check(&self) -> bool {
        matches!(self, UpdateStatus::Idle | UpdateStatus::Latest { .. } | UpdateStatus::Error { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    status: UpdateStatus,
    /// LATER pressed (this run only).
    dismissed: bool,
}

/// The managed update state; every change goes out as `update://status`.
pub struct Updates(Mutex<Inner>);

struct Inner {
    status: UpdateStatus,
    dismissed: bool,
    /// The verified download behind `ready`.
    ready: Option<Ready>,
}

struct Ready {
    update: Update,
    bytes: Vec<u8>,
}

impl Inner {
    fn info(&self) -> UpdateInfo {
        UpdateInfo { status: self.status.clone(), dismissed: self.dismissed }
    }
}

/// Where a build starts: sandbox never checks, nor a build without the updater's public key.
fn initial(mode: Mode, updater_config: Option<&serde_json::Value>) -> UpdateStatus {
    let has_key = updater_config
        .and_then(|c| c.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|k| !k.trim().is_empty());
    match mode {
        Mode::Sandbox => UpdateStatus::Off { reason: UpdateOff::Sandbox },
        Mode::Real if !has_key => UpdateStatus::Off { reason: UpdateOff::NoKey },
        Mode::Real => UpdateStatus::Idle,
    }
}

/// Lets through one event per `every` (the first one counts from `last`).
struct Throttle {
    every: Duration,
    last: Instant,
}

impl Throttle {
    fn due(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.last) < self.every {
            return false;
        }
        self.last = now;
        true
    }
}

fn now_ms() -> i64 {
    devjanitor_core::scan::engine::now_ms()
}

/// Changes the state and emits the whole info (under the lock, so events go out in order).
fn change<T>(app: &AppHandle, f: impl FnOnce(&mut Inner) -> T) -> T {
    let updates = app.state::<Updates>();
    let mut inner = lock(&updates.0);
    let out = f(&mut inner);
    let _ = app.emit(EVENT, inner.info());
    out
}

/// From `setup`: manages the state and, when the build checks, checks once after [`FIRST_CHECK_AFTER`].
pub(crate) fn setup(app: &AppHandle, mode: Mode) {
    let status = initial(mode, app.config().plugins.0.get("updater"));
    let checks = status == UpdateStatus::Idle;
    app.manage(Updates(Mutex::new(Inner { status, dismissed: false, ready: None })));
    if checks {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(FIRST_CHECK_AFTER)).await;
            start_check(&app);
        });
    }
}

/// `checking` and a check in the background, when the state allows one; the info now either way.
fn start_check(app: &AppHandle) -> UpdateInfo {
    let updates = app.state::<Updates>();
    let mut inner = lock(&updates.0);
    if !inner.status.can_check() {
        return inner.info();
    }
    inner.status = UpdateStatus::Checking;
    let info = inner.info();
    let _ = app.emit(EVENT, info.clone());
    drop(inner);
    let app = app.clone();
    tauri::async_runtime::spawn(async move { check(app).await });
    info
}

/// checking → latest | downloading → ready | error.
async fn check(app: AppHandle) {
    let found = find(&app).await;
    let checked_at = now_ms();
    let mut update = match found {
        Err(message) => return change(&app, |i| i.status = UpdateStatus::Error { message, checked_at }),
        Ok(None) => return change(&app, |i| i.status = UpdateStatus::Latest { checked_at }),
        Ok(Some(u)) => u,
    };
    let version = update.version.clone();
    let downloading = |got, total| UpdateStatus::Downloading { version: version.clone(), got, total, checked_at };
    change(&app, |i| i.status = downloading(0, None));
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut got = 0u64;
    let mut throttle = Throttle { every: PROGRESS_EVERY, last: Instant::now() };
    let on_chunk = |chunk: usize, total: Option<u64>| {
        got += chunk as u64;
        if throttle.due(Instant::now()) {
            change(&app, |i| i.status = downloading(got, total));
        }
    };
    // `download` returns the bytes only once they match the signature and the configured key.
    match update.download(on_chunk, || {}).await {
        Ok(bytes) => change(&app, |i| {
            i.status = UpdateStatus::Ready {
                version: version.clone(),
                notes: update.body.clone().unwrap_or_default(),
                date: update.date.map(|d| (d.unix_timestamp_nanos() / 1_000_000) as i64),
                checked_at,
            };
            i.ready = Some(Ready { update, bytes });
        }),
        Err(e) => change(&app, |i| i.status = UpdateStatus::Error { message: e.to_string(), checked_at: now_ms() }),
    }
}

/// The plugin's check against the configured endpoints: a newer release, or none.
async fn find(app: &AppHandle) -> Result<Option<Update>, String> {
    let me = app.clone();
    let updater = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        // Windows: runs once the installer is unpacked, right before it starts and this process exits
        // (`std::process::exit`, so RunEvent::Exit never comes): the same cleanup as a normal quit.
        .on_before_exit(move || {
            me.state::<AppState>().shutdown();
            me.cleanup_before_exit();
        })
        .build()
        .map_err(|e| e.to_string())?;
    updater.check().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_status(updates: State<'_, Updates>) -> UpdateInfo {
    lock(&updates.0).info()
}

/// CHECK: see [`UpdateStatus::can_check`] for when it does nothing.
#[tauri::command]
pub fn update_check(app: AppHandle) -> UpdateInfo {
    start_check(&app)
}

/// INSTALL: only from `ready`, on Windows, with nothing running that quitting would cut short. Starts the
/// installer and exits; returns only when the installer could not start (`ready` again, to retry).
#[tauri::command]
pub async fn update_install(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let (ready, before) = {
        let updates = app.state::<Updates>();
        let mut inner = lock(&updates.0);
        let UpdateStatus::Ready { version, .. } = &inner.status else {
            return Err(cmd_err("unsupported", "no downloaded update to install"));
        };
        let version = version.clone();
        if !cfg!(windows) {
            return Err(cmd_err("unsupported", "updates install on Windows only"));
        }
        if let Some(what) = state.busy() {
            return Err(cmd_err("busy", format!("{what}; install when it is done")));
        }
        let Some(ready) = inner.ready.take() else {
            return Err(cmd_err("unsupported", "no downloaded update to install"));
        };
        let before = std::mem::replace(&mut inner.status, UpdateStatus::Installing { version });
        let _ = app.emit(EVENT, inner.info());
        (ready, before)
    };
    // Unpacks the installer, runs the cleanup (on_before_exit), starts it and exits the process.
    let joined = tauri::async_runtime::spawn_blocking(move || {
        let r = ready.update.install(&ready.bytes);
        (ready, r)
    })
    .await;
    // Still here: the installer did not start. The cleanup may already have run (a scan or Agent turn
    // started meanwhile was stopped); the app goes on and INSTALL can be tried again.
    match joined {
        Ok((ready, r)) => {
            let message = match r {
                Ok(()) => "the installer did not take over".to_string(),
                Err(e) => format!("the installer did not start: {e}"),
            };
            change(&app, |i| {
                i.status = before;
                i.ready = Some(ready);
            });
            Err(cmd_err("io", message))
        }
        Err(e) => {
            let message = format!("the installer did not start: {e}");
            change(&app, |i| i.status = UpdateStatus::Error { message: message.clone(), checked_at: now_ms() });
            Err(cmd_err("internal", message))
        }
    }
}

/// LATER: the UPDATE mark hides until the next start.
#[tauri::command]
pub fn update_later(app: AppHandle) -> UpdateInfo {
    change(&app, |i| {
        i.dismissed = true;
        i.info()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shape(status: UpdateStatus) -> serde_json::Value {
        serde_json::to_value(UpdateInfo { status, dismissed: false }).unwrap()
    }

    #[test]
    fn status_shapes_match_the_contract() {
        let s = |v: serde_json::Value| json!({ "status": v, "dismissed": false });
        assert_eq!(
            shape(UpdateStatus::Off { reason: UpdateOff::Sandbox }),
            s(json!({"state": "off", "reason": "sandbox"}))
        );
        assert_eq!(
            shape(UpdateStatus::Off { reason: UpdateOff::NoKey }),
            s(json!({"state": "off", "reason": "noKey"}))
        );
        assert_eq!(shape(UpdateStatus::Idle), s(json!({"state": "idle"})));
        assert_eq!(shape(UpdateStatus::Checking), s(json!({"state": "checking"})));
        assert_eq!(shape(UpdateStatus::Latest { checked_at: 5 }), s(json!({"state": "latest", "checkedAt": 5})));
        assert_eq!(
            shape(UpdateStatus::Downloading { version: "1.0.1".into(), got: 10, total: None, checked_at: 5 }),
            s(json!({"state": "downloading", "version": "1.0.1", "got": 10, "total": null, "checkedAt": 5}))
        );
        assert_eq!(
            shape(UpdateStatus::Ready { version: "1.0.1".into(), notes: String::new(), date: Some(7), checked_at: 5 }),
            s(json!({"state": "ready", "version": "1.0.1", "notes": "", "date": 7, "checkedAt": 5}))
        );
        assert_eq!(
            shape(UpdateStatus::Installing { version: "1.0.1".into() }),
            s(json!({"state": "installing", "version": "1.0.1"}))
        );
        assert_eq!(
            shape(UpdateStatus::Error { message: "x".into(), checked_at: 5 }),
            s(json!({"state": "error", "message": "x", "checkedAt": 5}))
        );
    }

    #[test]
    fn only_a_real_build_with_a_key_checks() {
        let key = json!({"pubkey": "dW50cnVzdGVk"});
        assert_eq!(initial(Mode::Sandbox, Some(&key)), UpdateStatus::Off { reason: UpdateOff::Sandbox });
        for no_key in [json!({"pubkey": ""}), json!({"pubkey": "  "}), json!({})] {
            assert_eq!(initial(Mode::Real, Some(&no_key)), UpdateStatus::Off { reason: UpdateOff::NoKey });
        }
        assert_eq!(initial(Mode::Real, None), UpdateStatus::Off { reason: UpdateOff::NoKey });
        assert_eq!(initial(Mode::Real, Some(&key)), UpdateStatus::Idle);

        let checks: Vec<bool> = [
            UpdateStatus::Off { reason: UpdateOff::NoKey },
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::Latest { checked_at: 0 },
            UpdateStatus::Downloading { version: "1".into(), got: 0, total: None, checked_at: 0 },
            UpdateStatus::Ready { version: "1".into(), notes: String::new(), date: None, checked_at: 0 },
            UpdateStatus::Installing { version: "1".into() },
            UpdateStatus::Error { message: String::new(), checked_at: 0 },
        ]
        .iter()
        .map(UpdateStatus::can_check)
        .collect();
        assert_eq!(checks, [false, true, false, true, false, false, false, true]);
    }

    #[test]
    fn shipped_config_is_one_the_plugin_takes() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        let parsed: tauri_plugin_updater::Config = serde_json::from_value(updater.clone()).unwrap();
        assert!(parsed.endpoints.iter().all(|u| u.scheme() == "https"));
        assert!(!parsed.dangerous_insecure_transport_protocol);
        assert!(conf["bundle"].get("createUpdaterArtifacts").is_none(), "CI passes it with --config");
    }

    #[test]
    fn progress_is_throttled() {
        let t0 = Instant::now();
        let mut t = Throttle { every: PROGRESS_EVERY, last: t0 };
        let at = |ms| t0 + Duration::from_millis(ms);
        let due: Vec<bool> = [0, 100, 249, 250, 400, 499, 500, 760].into_iter().map(|ms| t.due(at(ms))).collect();
        assert_eq!(due, [false, false, false, true, false, false, true, true]);
    }
}
