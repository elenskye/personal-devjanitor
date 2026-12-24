//! The APPS commands (`src/api/types.ts` "APPS"): the list, the uninstall queue (one uninstaller at a time, on
//! the blocking pool; `apps://step` events), leftovers, dead uninstall entries. The page names apps and
//! leftovers by id; everything else is looked up again here.

use super::{
    blocking, cmd_err, lock, owner_window, read, with_trees, AppState, Cleaning, CmdResult, ScanState, SkipReason,
};
use devjanitor_core::apps::residue::{self, Around, Residue};
use devjanitor_core::apps::run::{self, At, Ctl, End};
use devjanitor_core::apps::{self, App, AppsReport, How, Raw};
use devjanitor_core::env::Sys;
use devjanitor_core::{Error, Paths};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

/// What APPS keeps while the app runs.
#[derive(Default)]
pub struct AppsState {
    running: AtomicBool,
    ctl: Ctl,
    /// The app whose uninstaller is waited for: NEXT is meant for this one only.
    current: Mutex<Option<String>>,
    /// Apps uninstalled in this session, as they were listed: whose leftovers can be looked for.
    gone: Mutex<Vec<App>>,
    /// The leftovers the page was given, by id: whether each was sure.
    shown: Mutex<HashMap<String, bool>>,
    /// Apps msiexec failed on in this session, with its exit code (`run::mark_hopeless`).
    failed: Mutex<HashMap<String, u32>>,
}

impl AppsState {
    /// Quitting: the queue ends (the uninstaller that is open stays open).
    pub fn stop(&self) {
        self.ctl.stop.store(true, Ordering::SeqCst);
    }
}

/// Where one app of the queue is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    id: String,
    at: StepAt,
    /// `failed`, `unremoved`: why.
    detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum StepAt {
    Open,
    Handed,
    Closing,
    Done,
    Kept,
    Left,
    Denied,
    Failed,
    /// Its uninstaller ran and gave up (msiexec's exit code).
    Unremoved,
    /// STOP came first.
    Skipped,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    steps: Vec<Step>,
    residues: Vec<Residue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetReport {
    /// The `.reg` file that puts the entry back.
    backup: String,
    residues: Vec<Residue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResidueReport {
    removed_bytes: u64,
    done: Vec<String>,
    skipped: Vec<SkippedResidue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkippedResidue {
    id: String,
    reason: SkipReason,
    detail: Option<String>,
}

fn now(scan: &ScanState, paths: &Paths) -> CmdResult<(AppsReport, Sys)> {
    let sys = Sys::for_mode(paths.mode(), paths);
    let raw = Raw::read(paths, &sys);
    let mut report = with_trees(scan, paths, |drives| apps::report(&raw, &sys, drives))?;
    run::mark_hopeless(&mut report.apps, &lock(&scan.apps.failed), &sys);
    Ok((report, sys))
}

#[tauri::command]
pub async fn apps_list(state: State<'_, AppState>) -> CmdResult<AppsReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || Ok(now(&scan, &paths)?.0)).await
}

/// The queue's `running` flag, cleared however the work ends.
struct Queue(Arc<ScanState>);

impl Queue {
    fn start(scan: &Arc<ScanState>) -> CmdResult<Queue> {
        if scan.apps.running.swap(true, Ordering::SeqCst) {
            return Err(Error::Busy("an app is being uninstalled".into()).into());
        }
        scan.apps.ctl.next.store(false, Ordering::SeqCst);
        scan.apps.ctl.stop.store(false, Ordering::SeqCst);
        Ok(Queue(scan.clone()))
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        *lock(&self.0.apps.current) = None;
        self.0.apps.running.store(false, Ordering::SeqCst);
    }
}

/// Uninstalls the apps one after another, each with its own uninstaller; answers when the last one ended.
#[tauri::command]
pub async fn apps_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> CmdResult<UninstallReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let queue = Queue::start(&scan)?;
    let owner = owner_window(&app);
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _running = (queue, cleaning);
        let (report, sys) = now(&scan, &paths)?;
        let listed = report.apps;
        let mut steps = Vec::new();
        let mut gone = Vec::new();
        for id in ids {
            let tell = |at: StepAt, detail: Option<String>| {
                let s = Step { id: id.clone(), at, detail };
                let _ = app.emit("apps://step", s.clone());
                s
            };
            if scan.apps.ctl.stop.load(Ordering::SeqCst) {
                steps.push(tell(StepAt::Skipped, None));
                continue;
            }
            let Some(a) = listed.iter().find(|a| a.id == id) else {
                steps.push(tell(StepAt::Failed, Some("已经不在列表里了".into())));
                continue;
            };
            if a.broken {
                steps.push(tell(StepAt::Failed, Some("只能去掉这条记录了".into())));
                continue;
            }
            {
                let mut current = lock(&scan.apps.current);
                *current = Some(id.clone());
                scan.apps.ctl.next.store(false, Ordering::SeqCst);
            }
            let end = run::uninstall(&paths, a, owner, &scan.apps.ctl, &mut |at| {
                tell(
                    match at {
                        At::Open => StepAt::Open,
                        At::Handed => StepAt::Handed,
                        At::Closing => StepAt::Closing,
                    },
                    None,
                );
            });
            steps.push(match end {
                End::Done => {
                    gone.push(a.clone());
                    tell(StepAt::Done, None)
                }
                End::Kept => tell(StepAt::Kept, None),
                End::Left => tell(StepAt::Left, None),
                End::Denied => tell(StepAt::Denied, None),
                End::Failed(why) => tell(StepAt::Failed, Some(why)),
                End::Installer(code) => {
                    lock(&scan.apps.failed).insert(a.id.clone(), code);
                    tell(StepAt::Unremoved, Some(run::installer_said(a, code, &sys)))
                }
            });
        }
        // done after all while the others ran (NEXT, or an entry that went late)
        for s in steps.iter_mut().filter(|s| matches!(s.at, StepAt::Left | StepAt::Kept)) {
            let Some(a) = listed.iter().find(|a| a.id == s.id && !run::installed(&paths, a)) else { continue };
            gone.push(a.clone());
            s.at = StepAt::Done;
            let _ = app.emit("apps://step", s.clone());
        }
        let residues = after(&scan, &paths, gone);
        Ok(UninstallReport { steps, residues })
    })
    .await
}

/// These apps are gone: their folders that went leave the scans' trees; what stayed is the answer.
fn after(scan: &Arc<ScanState>, paths: &Paths, gone: Vec<App>) -> Vec<Residue> {
    if gone.is_empty() {
        return Vec::new();
    }
    let sys = Sys::for_mode(paths.mode(), paths);
    for a in &gone {
        let data = match &a.how {
            How::Package { family, .. } => apps::package_data(&sys, family),
            How::Entry { .. } => None,
        };
        for p in a.path.iter().cloned().chain(data) {
            if sys.local(&p).is_some_and(|l| !l.exists()) {
                drop_path(scan, paths, &p);
            }
        }
    }
    let found = search(scan, paths, &sys, &gone);
    let mut all = lock(&scan.apps.gone);
    all.retain(|a| !gone.iter().any(|g| g.id == a.id));
    all.extend(gone);
    lock(&scan.apps.shown).extend(found.iter().map(|r| (r.id.clone(), r.sure)));
    found
}

/// The apps' leftovers; a folder two of them share is listed once (checked if one of them is sure of it).
fn search(scan: &ScanState, paths: &Paths, sys: &Sys, gone: &[App]) -> Vec<Residue> {
    let others = apps::others(paths);
    let privacy = scan.ctx().settings.privacy;
    let around = Around { paths, sys, others: &others, privacy: &privacy };
    let mut by_path: HashMap<String, Residue> = HashMap::new();
    for r in gone.iter().flat_map(|a| residue::find(a, &around)) {
        let key = r.path.to_lowercase();
        if by_path.get(&key).is_none_or(|old| r.sure && !old.sure) {
            by_path.insert(key, r);
        }
    }
    let mut out: Vec<Residue> = by_path.into_values().collect();
    out.sort_by(|a, b| {
        (&a.app_name, &a.app, !a.sure, std::cmp::Reverse(a.bytes), &a.path).cmp(&(
            &b.app_name,
            &b.app,
            !b.sure,
            std::cmp::Reverse(b.bytes),
            &b.path,
        ))
    });
    out
}

/// Takes `path` out of its drive's scan, if it is in one. Returns the bytes it held there.
fn drop_path(scan: &Arc<ScanState>, paths: &Paths, path: &str) -> Option<u64> {
    let id = path.get(..2)?.to_uppercase();
    let d = scan.get(paths, &id).ok().flatten()?;
    let node = {
        let s = read(&d);
        s.tree.find(path.get(3..)?).filter(|&n| n != 0 && s.tree.is_live(n))
    }?;
    Some(scan.drop_node(paths, &d, node).0)
}

/// Don't wait for this app's uninstaller any longer (it stays open). Too late for it: nothing.
#[tauri::command]
pub fn apps_next(state: State<'_, AppState>, id: String) {
    let current = lock(&state.scan.apps.current);
    if current.as_ref() == Some(&id) {
        state.scan.apps.ctl.next.store(true, Ordering::SeqCst);
    }
}

/// The same, and nothing after it starts.
#[tauri::command]
pub fn apps_stop(state: State<'_, AppState>) {
    state.scan.apps.stop();
}

/// Moves leftovers (ids of an earlier answer) to the Recycle Bin: only what a new search still finds.
#[tauri::command]
pub async fn apps_recycle(app: AppHandle, state: State<'_, AppState>, ids: Vec<String>) -> CmdResult<ResidueReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let owner = owner_window(&app);
    let cleaning = Cleaning::start(&scan);
    blocking(move || {
        let _cleaning = cleaning;
        let sys = Sys::for_mode(paths.mode(), &paths);
        let mut out = ResidueReport { removed_bytes: 0, done: Vec::new(), skipped: Vec::new() };
        // installed again since: their folders are theirs
        let (back, gone): (Vec<App>, Vec<App>) =
            lock(&scan.apps.gone).clone().into_iter().partition(|a| run::installed(&paths, a));
        *lock(&scan.apps.gone) = gone.clone();
        let fresh = search(&scan, &paths, &sys, &gone);
        let kept = search(&scan, &paths, &sys, &back);
        let shown = lock(&scan.apps.shown).clone();
        let (ids, used): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| {
            let now = fresh.iter().find(|r| r.id == *id);
            // sure before, not now: something installed has its name by now
            let claimed = now.is_some_and(|r| shown.get(id) == Some(&true) && !r.sure);
            !claimed && !kept.iter().any(|r| r.id == *id)
        });
        out.skipped.extend(used.into_iter().map(|id| SkippedResidue { id, reason: SkipReason::InUse, detail: None }));
        let results = residue::recycle(&paths, &fresh, &ids, owner);
        for (id, r) in ids.into_iter().zip(results) {
            match r {
                Ok(()) => {
                    if let Some(r) = fresh.iter().find(|r| r.id == id) {
                        out.removed_bytes += r.bytes;
                        drop_path(&scan, &paths, &r.path);
                    }
                    out.done.push(id);
                }
                Err(e) => {
                    let (reason, detail) = super::skip_of(&e);
                    out.skipped.push(SkippedResidue { id, reason, detail });
                }
            }
        }
        Ok(out)
    })
    .await
}

/// Takes a dead entry (its uninstaller is gone) out of Windows' list, with a `.reg` backup.
#[tauri::command]
pub async fn apps_forget(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<ForgetReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    let queue = Queue::start(&scan)?;
    let owner = owner_window(&app);
    blocking(move || {
        let _running = queue;
        let a = now(&scan, &paths)?.0.apps.into_iter().find(|a| a.id == id).ok_or_else(|| Error::Gone(id.clone()))?;
        let stop = AtomicBool::new(false);
        let file = run::forget(&paths, &a, &mut |script| {
            let mut said = Vec::new();
            let end = scan.run_admin(owner, script, &stop, &mut |b| said.extend_from_slice(b))?;
            if end.code == Some(0) {
                return Ok(());
            }
            let said = devjanitor_core::agent::proc::text(&said);
            Err(Error::Helper(format!("the entry was not removed: {}", said.trim())))
        })?;
        lock(&scan.apps.failed).remove(&a.id);
        let residues = after(&scan, &paths, vec![a]);
        Ok(ForgetReport { backup: file.display().to_string(), residues })
    })
    .await
    .map_err(|e| if e.code == "gone" { cmd_err("gone", "the entry is no longer there") } else { e })
}
