//! The main window opens maximised when it was so when last seen (`settings::window_maximised` in app.db; no
//! page setting). Followed on every resize and stored at once, and again before the process ends
//! (`AppState::shutdown`), so a killed app or a log-off keeps it too.
//!
//! Unmaximised it has the size of tauri.conf.json, or what the screen has room for: the action bar at its bottom
//! must not end up behind the taskbar ([`fit`]).

use crate::state::AppState;
use devjanitor_core::settings;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, WebviewWindow, WindowEvent};

/// Logical px kept free on each side of a window that had to be made smaller.
const MARGIN: f64 = 12.0;

/// The main window as last seen; a minimised one keeps what it was.
#[derive(Default)]
pub(crate) struct MainWindow {
    maximised: AtomicBool,
    /// Up on screen: what a resize says before that is only [`size`] at work.
    shown: AtomicBool,
}

impl MainWindow {
    /// What a resize says; true when it changed.
    fn seen(&self, minimised: bool, maximised: bool) -> bool {
        !minimised && self.maximised.swap(maximised, Ordering::SeqCst) != maximised
    }
}

/// Before the window is made: how it was, and it starts hidden, or its configured size would show for a moment.
/// [`show`] brings it up. Without a db it is not maximised.
pub(crate) fn prepare(state: &AppState, config: &mut tauri::Config) {
    state.window.seen(false, state.with_db(settings::window_maximised).unwrap_or(false));
    for w in config.app.windows.iter_mut().filter(|w| w.label == "main") {
        w.visible = false;
    }
}

/// From `setup`, always: sizes the window [`prepare`] hid and shows it, whatever fails on the way.
pub(crate) fn show(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else { return };
    let maximised = app.state::<AppState>().window.maximised.load(Ordering::SeqCst);
    if let Err(e) = size(app, &w) {
        eprintln!("devjanitor: window not fitted to the screen: {e}");
    }
    // the size set above is what unmaximising goes back to
    if maximised {
        let _ = w.maximize();
    }
    let _ = w.show();
    let _ = w.set_focus();
    app.state::<AppState>().window.shown.store(true, Ordering::SeqCst);
}

fn size(app: &AppHandle, w: &WebviewWindow) -> tauri::Result<()> {
    let Some(conf) = app.config().app.windows.iter().find(|c| c.label == "main") else { return Ok(()) };
    let Some(monitor) = w.current_monitor()?.or(w.primary_monitor()?) else { return Ok(()) };
    let (outer, inner) = (w.outer_size()?, w.inner_size()?);
    let frame = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
    let min = (conf.min_width.unwrap_or(0.0), conf.min_height.unwrap_or(0.0));
    let f = fit(monitor.work_area(), monitor.scale_factor(), frame, (conf.width, conf.height), min);
    w.set_min_size(Some(f.min))?;
    w.set_size(f.size)?;
    w.set_position(f.at)
}

#[derive(Debug, PartialEq)]
struct Fit {
    /// Without the frame, like `size`.
    min: PhysicalSize<u32>,
    size: PhysicalSize<u32>,
    /// Of the frame.
    at: PhysicalPosition<i32>,
}

/// The window in the middle of the monitor's `work` area (without the taskbar, physical px), with its `want`ed
/// and `min`imum size in logical px. Where that is too large for the screen it takes the room there is, less
/// [`MARGIN`]; the minimum gives way too.
fn fit(work: &PhysicalRect<i32, u32>, scale: f64, frame: (u32, u32), want: (f64, f64), min: (f64, f64)) -> Fit {
    // (minimum, size, offset in the work area) along one axis
    let axis = |room: u32, frame: u32, want: f64, min: f64| {
        let px = |logical: f64| (logical * scale).round() as u32;
        let inner = room.saturating_sub(frame);
        let size = if px(want) <= inner { px(want) } else { inner.saturating_sub(px(2.0 * MARGIN)) };
        (px(min).min(size), size, (room.saturating_sub(size + frame) / 2) as i32)
    };
    let (min_w, w, x) = axis(work.size.width, frame.0, want.0, min.0);
    let (min_h, h, y) = axis(work.size.height, frame.1, want.1, min.1);
    Fit {
        min: PhysicalSize::new(min_w, min_h),
        size: PhysicalSize::new(w, h),
        at: PhysicalPosition::new(work.position.x + x, work.position.y + y),
    }
}

pub(crate) fn on_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() != "main" || !matches!(event, WindowEvent::Resized(_)) {
        return;
    }
    let state = window.state::<AppState>();
    if !state.window.shown.load(Ordering::SeqCst) {
        return;
    }
    let (Ok(minimised), Ok(maximised)) = (window.is_minimized(), window.is_maximized()) else { return };
    if state.window.seen(minimised, maximised) {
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
    fn the_window_fits_the_work_area() {
        let conf = config();
        let c = &conf.app.windows[0];
        let (want, min) = ((c.width, c.height), (c.min_width.unwrap(), c.min_height.unwrap()));
        let work = |x, y, w, h| PhysicalRect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(w, h) };
        let screens = [
            (work(0, 0, 1920, 1020), 1.25),
            (work(0, 0, 1920, 1008), 1.5),
            (work(0, 48, 1920, 1032), 1.0),
            (work(-2560, 0, 2560, 1392), 1.0),
            (work(1920, 200, 3840, 2064), 2.0),
            (work(0, 0, 1366, 728), 1.0),
            (work(0, 0, 1024, 560), 1.0),
        ];
        for (area, scale) in screens {
            let f = fit(&area, scale, (2, 2), want, min);
            let (x, y) = (f.at.x - area.position.x, f.at.y - area.position.y);
            assert!(x >= 0 && y >= 0, "{area:?} {f:?}");
            assert!(x as u32 + f.size.width + 2 <= area.size.width, "{area:?} {f:?}");
            assert!(y as u32 + f.size.height + 2 <= area.size.height, "{area:?} {f:?}");
            assert!(f.min.width <= f.size.width && f.min.height <= f.size.height, "{f:?}");
        }
        // room enough: the configured size, in the middle
        let f = fit(&work(-2560, 0, 2560, 1392), 1.0, (0, 0), want, min);
        assert_eq!((f.size, f.at), (PhysicalSize::new(1440, 900), PhysicalPosition::new(-2000, 246)));
        // 125 %: only the height gives way
        let f = fit(&work(0, 0, 1920, 1020), 1.25, (2, 0), want, min);
        assert_eq!((f.size, f.at), (PhysicalSize::new(1800, 990), PhysicalPosition::new(59, 15)));
        // the configured minimum itself fits these
        for (w, h) in [(1536.0, 816.0), (1280.0, 672.0)] {
            assert!(min.0 <= w && min.1 <= h, "{min:?} in {w}x{h}");
        }
    }

    fn config() -> tauri::Config {
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json parses")
    }

    #[test]
    fn how_it_was_comes_back_and_no_db_is_fine() {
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
            assert!(!c.app.windows[0].visible, "shown by `show`");
            s.window.maximised.load(Ordering::SeqCst)
        };
        let conn = devjanitor_core::db::open_in_memory().unwrap();
        let s = state(Ok(std::sync::Mutex::new(conn)));
        assert!(!look(&s), "first start");
        s.window.seen(false, true);
        save(&s);
        s.window.seen(false, false); // as after a restart
        assert!(look(&s));
        s.window.seen(false, false);
        save(&s);
        s.window.seen(false, true);
        assert!(!look(&s));
        let broken = state(Err(crate::cmd_err("dbTooNew", "")));
        save(&broken);
        assert!(!look(&broken), "no db: the window still opens");
    }
}
