//! The main window opens maximised when it was so when last seen (`settings::window_maximised` in app.db; no
//! page setting). Followed on every resize and stored at once, and again before the process ends
//! (`AppState::shutdown`), so a killed app or a log-off keeps it too. Unmaximised, the window has the size of
//! tauri.conf.json.

use super::AppState;
use devjanitor_core::settings;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, WindowEvent};

/// The main window as last seen; a minimised one keeps what it was.
#[derive(Default)]
pub(crate) struct MainWindow {
    maximised: AtomicBool,
}

impl MainWindow {
    /// What a resize says; true when it changed.
    fn seen(&self, minimised: bool, maximised: bool) -> bool {
        !minimised && self.maximised.swap(maximised, Ordering::SeqCst) != maximised
    }
}

/// Before the window is made: a maximised one starts hidden, or it would show at its normal size for a moment
/// (tao shows it, then maximises it); [`show`] brings it up. Without a db the window opens as configured.
pub(crate) fn prepare(state: &AppState, config: &mut tauri::Config) {
    if !state.with_db(settings::window_maximised).unwrap_or(false) {
        return;
    }
    state.window.seen(false, true);
    for w in config.app.windows.iter_mut().filter(|w| w.label == "main") {
        w.maximized = true;
        w.visible = false;
    }
}

/// From `setup`: the window [`prepare`] hid.
pub(crate) fn show(app: &AppHandle) {
    if !app.state::<AppState>().window.maximised.load(Ordering::SeqCst) {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.maximize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub(crate) fn on_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() != "main" || !matches!(event, WindowEvent::Resized(_)) {
        return;
    }
    let (Ok(minimised), Ok(maximised)) = (window.is_minimized(), window.is_maximized()) else { return };
    if window.state::<AppState>().window.seen(minimised, maximised) {
        let app = window.app_handle().clone();
        // off the UI thread; reads the state when it runs, so the last one to run stores the latest
        tauri::async_runtime::spawn_blocking(move || save(&app.state::<AppState>()));
    }
}

/// Not worth telling anyone when it fails: the next start opens at the normal size.
pub(crate) fn save(state: &AppState) {
    let _ = state.with_db(|c| settings::set_window_maximised(c, state.window.maximised.load(Ordering::SeqCst)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimising_keeps_what_it_was() {
        let w = MainWindow::default();
        assert!(!w.seen(false, false), "opened at its normal size: nothing to store");
        assert!(w.seen(false, true));
        assert!(!w.seen(true, false), "minimised");
        assert!(w.maximised.load(Ordering::SeqCst));
        assert!(!w.seen(false, true), "back from the taskbar");
        assert!(w.seen(false, false));
    }

    #[test]
    fn a_maximised_window_starts_hidden() {
        let config = || -> tauri::Config {
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json parses")
        };
        let state = |db| AppState {
            mode: devjanitor_core::Mode::Sandbox,
            data_dir: String::new(),
            paths: None,
            scan: Default::default(),
            db,
            window: MainWindow::default(),
            agent: Err(crate::cmd_err("internal", "")),
            handle: Default::default(),
        };
        let look = |s: &AppState| {
            let mut c = config();
            prepare(s, &mut c);
            (c.app.windows[0].maximized, c.app.windows[0].visible)
        };
        let conn = devjanitor_core::db::open_in_memory().unwrap();
        let s = state(Ok(std::sync::Mutex::new(conn)));
        assert_eq!(look(&s), (false, true), "first start");
        s.window.seen(false, true);
        save(&s);
        assert_eq!(look(&s), (true, false));
        s.window.seen(false, false);
        save(&s);
        assert_eq!(look(&s), (false, true));
        let broken = state(Err(crate::cmd_err("dbTooNew", "")));
        save(&broken);
        assert_eq!(look(&broken), (false, true), "no db: the window still opens");
    }
}
