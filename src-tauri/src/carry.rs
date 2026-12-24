//! After a rescan the DISK page stays where it was. Its node ids belong to the scan that was replaced, so that
//! tree is kept until the page has had time to ask (`core::scan::carry` moves the ids by path).

use crate::state::{AppState, ScanState, Shared};
use crate::{blocking, lock, read, CmdResult};
use devjanitor_core::scan::carry::{self, Place};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tauri::State;

/// The page asks right after `scan://done`; the replaced tree goes this long after the new scan was saved.
const KEEP: Duration = Duration::from_secs(20);

/// `new` becomes the drive's latest scan; the one before stays for [`scan_carry`].
pub(crate) fn replace(scan: &ScanState, drive_id: String, new: Shared) {
    // held over both, so nobody sees the new scan without the old one
    let mut replaced = lock(&scan.replaced);
    match lock(&scan.drives).insert(drive_id.clone(), new) {
        Some(old) => replaced.insert(drive_id, old),
        None => replaced.remove(&drive_id),
    };
}

/// At the end of the scan thread of `new`: waits, then lets go of the scan it replaced.
pub(crate) fn forget(scan: &ScanState, new: &Shared) {
    let drive_id = read(new).meta.drive.clone();
    if !lock(&scan.replaced).contains_key(&drive_id) {
        return;
    }
    std::thread::sleep(KEEP);
    let mut replaced = lock(&scan.replaced);
    // a newer scan has its own thread for this
    if scan.is_current(&drive_id, new) {
        replaced.remove(&drive_id);
    }
}

/// `at` is in ids of the scan that finished at `finished_at`; the same place in the drive's latest scan, or
/// `None` when that scan is no longer the one just replaced (the page then starts at the drive).
fn carried(scan: &ScanState, drive_id: &str, finished_at: i64, at: &Place) -> Option<Place> {
    let (old, new): (Shared, Shared) = {
        let replaced: &HashMap<String, Shared> = &lock(&scan.replaced);
        (replaced.get(drive_id)?.clone(), lock(&scan.drives).get(drive_id)?.clone())
    };
    let (old, new) = (read(&old), read(&new));
    (old.meta.finished_at == finished_at).then(|| carry::carry(&old.tree, &new.tree, &new.labels, at))
}

#[tauri::command]
pub async fn scan_carry(
    state: State<'_, AppState>,
    drive_id: String,
    finished_at: i64,
    at: Place,
) -> CmdResult<Option<Place>> {
    let scan: Arc<ScanState> = state.scan.clone();
    blocking(move || Ok(carried(&scan, &drive_id, finished_at, &at))).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{sandbox_paths, scan};
    use crate::write;

    #[test]
    fn the_replaced_scan_answers_for_its_ids() {
        let (_tmp, paths) = sandbox_paths("carry");
        let state = ScanState::default();
        let (old, new, third) = (scan(&paths, "C:"), scan(&paths, "C:"), scan(&paths, "C:"));
        for (at, s) in [&old, &new, &third].into_iter().enumerate() {
            write(s).meta.finished_at = at as i64;
        }
        let me = read(&old).tree.find(r"Users\me").unwrap();
        let gone = read(&new).tree.find(r"Users\me\Downloads").unwrap();
        write(&new).tree.remove(gone);
        let at = Place { root: read(&old).tree.find(r"Users\me\Downloads").unwrap(), sel: Some(me), expanded: vec![] };

        replace(&state, "C:".into(), old.clone());
        assert_eq!(carried(&state, "C:", 0, &at), None, "first scan: nothing was replaced");
        replace(&state, "C:".into(), new.clone());
        let there = read(&new).tree.find(r"Users\me").unwrap();
        assert_eq!(carried(&state, "C:", 0, &at), Some(Place { root: there, sel: Some(there), expanded: vec![] }));
        assert_eq!(carried(&state, "C:", 7, &at), None, "ids of another scan");
        assert_eq!(carried(&state, "D:", 0, &at), None);
        replace(&state, "C:".into(), third);
        assert_eq!(carried(&state, "C:", 0, &at), None, "two scans ago");
        assert!(carried(&state, "C:", 1, &Place::default()).is_some());
    }
}
