//! The DISK page's commands: the drives, scanning one (on its own thread, with progress events), the queries
//! over its tree, and what a row can do.

use crate::state::{AppState, Busy, Cleaning, DriveScan, ScanState, Shared};
use crate::{blocking, carry, cmd_err, join_err, lock, owner_window, read, try_lock, CmdResult};
use devjanitor_core::actions::{self, Place};
use devjanitor_core::scan::engine::{self, Phase, ScanRequest, ScanSummary, Tick};
use devjanitor_core::scan::labels::Cat;
use devjanitor_core::scan::query::{self, MapData, NodeInfo, Page, Row, SearchQuery, SearchResult, SortKey, TypeRow};
use devjanitor_core::scan::store::StoredScan;
use devjanitor_core::scan::Progress;
use devjanitor_core::{drives, now_ms, sandbox, Error, Mode, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub async fn drives_list(state: State<'_, AppState>) -> CmdResult<Vec<drives::Drive>> {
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
pub(crate) fn sandbox_drives(paths: &Paths) -> Vec<drives::Drive> {
    let mut list = drives::sandbox();
    for d in &mut list {
        let root = paths.sandbox_drive_root(&d.letter);
        if let Some(used) = root.and_then(|r| sandbox::used_now(&r).ok().flatten()) {
            d.used_bytes = used;
        }
    }
    list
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

/// `scan://progress` at most this often (the build phase's one event always goes out).
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(100);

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
pub(crate) struct ErrorEvent<'a> {
    pub(crate) drive_id: &'a str,
    pub(crate) code: &'a str,
    pub(crate) message: String,
}

#[derive(Serialize)]
pub(crate) struct Started {
    pub(crate) started: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecycleResult {
    removed_bytes: u64,
    summary: ScanSummary,
}

/// Drives with a stored scan (scan.db, no trees loaded), and the ones scanned in this session.
#[tauri::command]
pub async fn scan_list(state: State<'_, AppState>) -> CmdResult<Vec<StoredScan>> {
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
pub async fn scan_start(app: AppHandle, state: State<'_, AppState>, drive_id: String) -> CmdResult<Started> {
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
pub fn scan_cancel(state: State<'_, AppState>) {
    if state.scan.running.load(Ordering::SeqCst) {
        state.scan.cancel.store(true, Ordering::SeqCst);
    }
}

/// The drive's latest scan (memory, else scan.db) in the `scan://done` shape; `null` if never scanned.
#[tauri::command]
pub async fn scan_summary(state: State<'_, AppState>, drive_id: String) -> CmdResult<Option<ScanSummary>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || scan.summary(&paths, &drive_id)).await
}

/// Whether a scan of an NTFS drive now starts without a question from Windows (the helper is up).
#[tauri::command]
pub fn scan_quiet(state: State<'_, AppState>) -> bool {
    state.mode != Mode::Real || state.scan.helper_up()
}

#[tauri::command]
pub async fn scan_children(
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
pub async fn scan_node(state: State<'_, AppState>, drive_id: String, node_id: u32) -> CmdResult<NodeInfo> {
    with_scan(&state, drive_id, move |s| query::node(&s.tree, &s.labels, s.letter, node_id)).await
}

#[tauri::command]
pub async fn scan_map(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    max_blocks: u32,
) -> CmdResult<MapData> {
    let max = (max_blocks as usize).min(MAX_BLOCKS);
    with_scan(&state, drive_id, move |s| query::map(&s.tree, &s.labels, node_id, max)).await
}

#[tauri::command]
pub async fn scan_types(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    cat: Option<Cat>,
    limit: u32,
) -> CmdResult<Vec<TypeRow>> {
    with_scan(&state, drive_id, move |s| query::types(&s.tree, &s.labels, node_id, cat, limit as usize)).await
}

#[tauri::command]
pub async fn scan_search(
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    query: SearchQuery,
    limit: u32,
) -> CmdResult<SearchResult> {
    with_scan(&state, drive_id, move |s| {
        query::search(&s.tree, &s.labels, s.letter, node_id, &query, limit as usize, now_ms())
    })
    .await
}

/// The item's path relative to the drive root, and where the drive's items are on disk.
pub(crate) fn locate(paths: &Paths, s: &DriveScan, id: u32) -> devjanitor_core::Result<(String, Place)> {
    query::check(&s.tree, id)?;
    if s.labels.private(id) {
        return Err(Error::Refused(format!("{} is a privacy folder", s.tree.path(id))));
    }
    Ok((s.tree.path(id), Place::new(paths, s.letter)?))
}

/// Opens Explorer with the item selected. Missing on disk → `gone` (and the tree drops it).
#[tauri::command]
pub async fn item_show(state: State<'_, AppState>, drive_id: String, node_id: u32) -> CmdResult<()> {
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

/// [`actions::recyclable`], and the item is the one the page showed: ids belong to one scan, after another
/// one the same id can be something else.
pub(crate) fn shown(s: &DriveScan, id: u32, path: &str) -> devjanitor_core::Result<String> {
    let rel = actions::recyclable(&s.tree, &s.labels, &s.protect, id)?;
    if engine::full_path(s.letter, &rel) != path {
        return Err(Error::Refused(format!("{path} is not in this scan any more")));
    }
    Ok(rel)
}

/// Moves the item to the Recycle Bin (sandbox: its own) and drops it from the tree, sizes rolled up.
/// Protected → `protected`; missing on disk → `gone` (dropped as well); the owner said no → `cancelled`.
#[tauri::command]
pub async fn item_recycle(
    app: AppHandle,
    state: State<'_, AppState>,
    drive_id: String,
    node_id: u32,
    path: String,
) -> CmdResult<RecycleResult> {
    let (paths, scan) = (state.paths_to_clean()?, state.scan.clone());
    let owner = owner_window(&app);
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _cleaning = cleaning;
        let d = scan.need(&paths, &drive_id)?;
        // Checked under the read lock, then released: the disk work can wait on Windows' prompts.
        let (rel, place) = {
            let s = read(&d);
            let rel = shown(&s, node_id, &path)?;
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

/// The Recycle Bin in Explorer (sandbox: its own folder).
#[tauri::command]
pub async fn open_bin(state: State<'_, AppState>) -> CmdResult<()> {
    let paths = state.paths()?;
    blocking(move || Ok(actions::open_bin(&paths)?)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{sandbox_paths, scan};
    use crate::CmdError;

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
    fn progress_event_shape() {
        let p = Progress { entries: 3, bytes: 4, done: 1, total: 2 };
        let e = ProgressEvent { drive_id: "C:", phase: Phase::Build, progress: p, at: None };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"driveId":"C:","phase":"build","entries":3,"bytes":4,"done":1,"total":2,"at":null}"#
        );
    }
}
