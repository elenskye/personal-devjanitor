//! The CLEAN page's commands: one-click cleaning, SLIM, the lists, the duplicate search, and recycling what
//! was picked from them.

use crate::scan::{sandbox_drives, shown, ErrorEvent, Started, PROGRESS_EVERY};
use crate::state::{AppState, CleanCtx, Cleaning, DriveScan, ScanState, Shared};
use crate::{blocking, cmd_err, lock, owner_window, read, try_lock, write, CmdError, CmdResult};
use devjanitor_core::actions::{self, Place};
use devjanitor_core::clean::dupes::{self, DupeProgress, DupeResult};
use devjanitor_core::clean::inuse::{Snapshot, Watch};
use devjanitor_core::clean::leftovers::{self, Installed, Leftover};
use devjanitor_core::clean::lists::{self, ListResult, SystemItem};
use devjanitor_core::clean::run::{self, CleanProgress, DoneItem, SkipReason, SkippedItem};
use devjanitor_core::clean::{self, rules, slim, CleanItem, Scope};
use devjanitor_core::scan::engine::{self, ScanSummary};
use devjanitor_core::scan::helper::{self, HelperClient};
use devjanitor_core::scan::query::{self, filetime_ms};
use devjanitor_core::{Error, Mode, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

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
pub fn clean_rules(state: State<'_, AppState>) -> Vec<rules::CleanRule> {
    let agent: Vec<&'static rules::Rule> = read(&state.scan.ctx).agent.iter().map(|a| a.rule).collect();
    rules::list_with(&agent)
}

/// The drive's one-click items, in-use checked now.
#[tauri::command]
pub async fn clean_items(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<CleanItem>> {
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
pub(crate) struct InUse {
    id: String,
    in_use: Option<String>,
}

/// RECHECK: who holds the items now. Ids are looked up in what `clean_items` found, the drive asked for
/// last first; unknown ids are free.
#[tauri::command]
pub async fn clean_check(state: State<'_, AppState>, drive_id: String, ids: Vec<String>) -> CmdResult<Vec<InUse>> {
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
pub(crate) struct CleanReport {
    pub(crate) freed_bytes: u64,
    pub(crate) done: Vec<DoneItem>,
    pub(crate) skipped: Vec<SkippedItem>,
    pub(crate) free_before: u64,
    pub(crate) free_after: u64,
    pub(crate) summary: ScanSummary,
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
pub async fn clean_run(
    app: AppHandle,
    state: State<'_, AppState>,
    drive_id: String,
    ids: Vec<String>,
    scanned_at: i64,
) -> CmdResult<CleanReport> {
    let (paths, scan) = (state.paths_to_clean()?, state.scan.clone());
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
pub(crate) fn clean_drive(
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
    let mut watch = Watch::new(ctx.mode);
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
            run::execute(job, &place, watch.now(), &mut || scan.clean_stop.load(Ordering::SeqCst))
        };
        let pruned = {
            let mut s = write(&d);
            let pruned = run::prune(&mut s.tree, &place, job, &outcome);
            // Deleted for good: the volume holds that much less, until `cleaned` reads what it really holds.
            let s = &mut *s;
            engine::settle(&mut s.meta, &mut s.tree, None, pruned.freed);
            pruned
        };
        freed += pruned.freed;
        let (ok, skip) = run::report(job, &outcome, &pruned);
        done.extend(ok);
        skipped.extend(skip);
        removed.extend(pruned.removed);
    }
    progress(CleanProgress { done: total, total, freed_bytes: freed, at: None });
    let summary = scan.cleaned(paths, &d, &ctx, removed);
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
pub(crate) struct SlimReport {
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
pub async fn winsxs_slim(app: AppHandle, state: State<'_, AppState>) -> CmdResult<SlimReport> {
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
pub fn winsxs_slim_stop(state: State<'_, AppState>) {
    state.scan.slim.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn list_big(state: State<'_, AppState>, drive_id: String, limit: u32) -> CmdResult<ListResult> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::big(&s.tree, &s.labels, scope, &id, limit as usize)))
        .await
}

#[tauri::command]
pub async fn list_packs(state: State<'_, AppState>, drive_id: String, limit: u32) -> CmdResult<ListResult> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::packs(&s.tree, &s.labels, scope, &id, limit as usize)))
        .await
}

#[tauri::command]
pub async fn list_system(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<SystemItem>> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, _| Ok(lists::system(&s.tree, &s.labels, scope, &id))).await
}

/// LEFTOVERS: app folders nothing installed refers to (see `clean::leftovers`), largest first.
#[tauri::command]
pub async fn list_leftovers(state: State<'_, AppState>, drive_id: String) -> CmdResult<Vec<Leftover>> {
    let id = drive_id.clone();
    with_clean(&state, drive_id, move |s, scope, ctx| {
        Ok(leftovers::leftovers(&s.tree, &s.labels, scope, &Installed::now(ctx.mode), &id))
    })
    .await
}

/// Starts the duplicate search over the given drives (the profile's drive: the user folder only);
/// `{ started: false }` while one runs. Then `dupes://progress`, and `dupes://done` or `dupes://error`.
#[tauri::command]
pub async fn dupes_start(app: AppHandle, state: State<'_, AppState>, drive_ids: Vec<String>) -> CmdResult<Started> {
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
                    // a rescan may have finished while it ran
                    let r = still_there(&me, &paths, r);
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
pub fn dupes_cancel(state: State<'_, AppState>) {
    if state.scan.dupes.running.load(Ordering::SeqCst) {
        state.scan.dupes.cancel.store(true, Ordering::SeqCst);
    }
}

/// The copies the drives' scans of now still have, under the ids they have there (a rescan numbers anew);
/// a group left with one copy goes. A file changed since the search is no longer known to be a copy.
fn still_there(scan: &ScanState, paths: &Paths, mut r: DupeResult) -> DupeResult {
    let mut drives: HashMap<String, Option<Shared>> = HashMap::new();
    for g in &mut r.groups {
        g.copies.retain_mut(|c| {
            let d = drives.entry(c.drive_id.clone()).or_insert_with(|| scan.get(paths, &c.drive_id).ok().flatten());
            let Some(d) = d else { return false };
            let s = read(d);
            let Some(id) = c.path.get(3..).and_then(|rel| s.tree.find(rel)) else { return false };
            let n = s.tree.node(id);
            if n.is_dir || filetime_ms(n.modified) != c.modified || s.labels.private(id) {
                return false;
            }
            (c.node_id, c.lock) = (id, s.labels.lock(id));
            true
        });
    }
    r.groups.retain(|g| g.copies.len() > 1);
    r.files = r.groups.iter().map(|g| g.copies.len() as u64).sum();
    r.waste_bytes = r.groups.iter().map(|g| g.bytes * (g.copies.len() as u64 - 1)).sum();
    r
}

#[tauri::command]
pub async fn dupes_result(state: State<'_, AppState>) -> CmdResult<Option<DupeResult>> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || {
        let mut last = lock(&scan.dupes.result);
        *last = last.take().map(|r| still_there(&scan, &paths, r));
        Ok(last.clone())
    })
    .await
}

/// A checked row. `path` is what the row shows: ids belong to one scan, after another one the same id can be
/// something else.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Picked {
    drive_id: String,
    node_id: u32,
    path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ItemRef {
    drive_id: String,
    node_id: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkippedRef {
    drive_id: String,
    node_id: u32,
    reason: SkipReason,
    detail: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecycleManyResult {
    removed_bytes: u64,
    done: Vec<ItemRef>,
    skipped: Vec<SkippedRef>,
}

/// Why an item can't be recycled, as a skip.
pub(crate) fn skip_of(e: &Error) -> (SkipReason, Option<String>) {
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
fn recycle_items(scan: &Arc<ScanState>, paths: &Paths, items: Vec<Picked>, owner: Option<isize>) -> RecycleManyResult {
    let mut out = RecycleManyResult { removed_bytes: 0, done: Vec::new(), skipped: Vec::new() };
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<(ItemRef, Shared, (Place, String))> = Vec::new();
    for Picked { drive_id, node_id, path } in items {
        let it = ItemRef { drive_id, node_id };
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
            let rel = shown(&s, id, &path).map_err(|e| skip_of(&e))?;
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
pub async fn items_recycle(
    app: AppHandle,
    state: State<'_, AppState>,
    items: Vec<Picked>,
) -> CmdResult<RecycleManyResult> {
    let (paths, scan) = (state.paths_to_clean()?, state.scan.clone());
    let owner = owner_window(&app);
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _cleaning = cleaning;
        Ok(recycle_items(&scan, &paths, items, owner))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::locate;
    use crate::testutil::{sandbox_paths, scan};
    use devjanitor_core::settings::Settings;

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
        let p = |drive: &str, n: u32| {
            let s = read(&d);
            let path =
                if n < s.tree.len() as u32 { engine::full_path(s.letter, &s.tree.path(n)) } else { String::new() };
            Picked { drive_id: drive.into(), node_id: n, path }
        };
        // the id of another scan: something else has it now
        let was = Picked { path: r"C:\Users\me\Desktop\old.pdf".into(), ..p("C:", pdf) };
        let out = recycle_items(&state, &paths, vec![was], None);
        assert_eq!((out.done.len(), out.skipped[0].reason), (0, SkipReason::Gone));
        assert!(read(&d).tree.is_live(pdf));
        let items = vec![
            p("C:", pdf),
            p("C:", msi),
            p("C:", pdf),
            p("C:", notes),
            p("C:", node("Windows")),
            p("F:", 1),
            p("C:", u32::MAX),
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
        assert_eq!(still_there(&state, &paths, r.clone()), r);
        // a rescan numbers anew, and one copy is gone: the others are found again by path
        let gone = r.groups[0].copies[0].clone();
        let c = lock(&state.drives).get(&gone.drive_id).unwrap().clone();
        write(&c).tree.remove(gone.node_id).unwrap();
        let mut old = r.clone();
        old.groups.iter_mut().flat_map(|g| &mut g.copies).for_each(|c| c.node_id += 1);
        let now = still_there(&state, &paths, old);
        let copies = |r: &DupeResult| r.groups.iter().map(|g| g.copies.len()).sum::<usize>();
        let lost = if r.groups[0].copies.len() == 2 { 2 } else { 1 };
        assert_eq!((copies(&now), now.files as usize), (copies(&r) - lost, copies(&r) - lost));
        for c in now.groups.iter().flat_map(|g| &g.copies) {
            assert!(r.groups.iter().any(|g| g.copies.contains(c)) && *c != gone, "{c:?}");
        }
        let (drive, e) = run_dupes(&state, &paths, &["C:".into(), "F:".into()], &mut |_| {}).unwrap_err();
        assert_eq!((drive.as_deref(), e.code()), (Some("F:"), "notScanned"));
        state.dupes.cancel.store(true, Ordering::SeqCst);
        let (drive, e) = run_dupes(&state, &paths, &["C:".into()], &mut |_| {}).unwrap_err();
        assert_eq!((drive, e.code()), (None, "cancelled"));
    }
}
