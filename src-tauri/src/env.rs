//! The ENV command; APPS and the Agent read the same trees through [`with_trees`].

use crate::state::{AppState, DriveScan, ScanState};
use crate::{blocking, read, CmdResult};
use devjanitor_core::env::{self, EnvReport};
use devjanitor_core::scan::engine;
use devjanitor_core::Paths;
use std::sync::RwLockReadGuard;
use tauri::State;

/// ENV: installed tools and unrecognised big folders, sized from every drive's latest scan (loaded from
/// scan.db when needed).
#[tauri::command]
pub async fn env_report(state: State<'_, AppState>) -> CmdResult<EnvReport> {
    let (paths, scan) = (state.paths()?, state.scan.clone());
    blocking(move || env_now(&scan, &paths)).await
}

/// `f` with every scanned drive's tree.
pub(crate) fn with_trees<T>(scan: &ScanState, paths: &Paths, f: impl FnOnce(&[env::DriveTree]) -> T) -> CmdResult<T> {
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

pub(crate) fn env_now(scan: &ScanState, paths: &Paths) -> CmdResult<EnvReport> {
    let ctx = scan.ctx();
    let sys = env::Sys::for_mode(ctx.mode, paths);
    with_trees(scan, paths, |drives| env::report(&sys, drives, &ctx.env, &ctx.settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use crate::testutil::{sandbox_paths, scan};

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
}
