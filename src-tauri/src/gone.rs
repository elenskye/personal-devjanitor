//! What leaves a drive's folders after its scan (recycled, cleaned, uninstalled, moved): out of the tree, its
//! bytes to the Recycle Bin if that is where it went, the volume figures re-read, all of it into scan.db.

use crate::state::{CleanCtx, ScanState, Shared};
use crate::{lock, read, write};
use devjanitor_core::actions::{self, Place};
use devjanitor_core::clean::run;
use devjanitor_core::mode::Mode;
use devjanitor_core::paths::Paths;
use devjanitor_core::sandbox;
use devjanitor_core::scan::engine::{self, ScanSummary};
use std::sync::Arc;

/// The drive's used bytes now, as `drives_list` gives them.
pub(crate) fn used_now(mode: Mode, paths: &Paths, letter: char) -> Option<u64> {
    match mode {
        Mode::Real => run::used_bytes(letter),
        Mode::Sandbox => sandbox::used_now(&paths.sandbox_drive_root(&letter.to_string())?).ok().flatten(),
    }
}

impl ScanState {
    /// Drops `id` from the drive's tree (recycled, or found missing on disk) and records it in scan.db in
    /// the background. Returns the bytes it held and the summary after.
    pub(crate) fn drop_node(self: &Arc<Self>, paths: &Paths, scan: &Shared, id: u32) -> (u64, ScanSummary) {
        let (letter, rel) = {
            let s = read(scan);
            // an id the tree doesn't have: `remove` below says so
            let rel = if (id as usize) < s.tree.len() { s.tree.path(id) } else { String::new() };
            (s.letter, rel)
        };
        let binned = Place::new(paths, letter).is_ok_and(|p| actions::went_to_bin(&p, &rel));
        let used = used_now(paths.mode(), paths, letter);
        let mut s = write(scan);
        let Some(r) = s.tree.remove(id) else { return (0, s.summary()) };
        if binned {
            s.tree.add_binned(&(&r).into());
        }
        let s = &mut *s;
        engine::settle(&mut s.meta, &mut s.tree, used, if binned { 0 } else { r.alloc });
        self.record(paths, scan, vec![(id, r.nodes)]);
        (r.alloc, s.summary())
    }

    /// [`ScanState::drop_node`] for the item at `rel`, if the drive's scan has it. Returns the bytes it held there.
    pub(crate) fn drop_rel(self: &Arc<Self>, paths: &Paths, drive_id: &str, rel: &str) -> Option<u64> {
        let found = self.get(paths, drive_id).ok().flatten().and_then(|d| {
            let node = {
                let s = read(&d);
                s.tree.find(rel).filter(|&n| n != 0 && s.tree.is_live(n))
            }?;
            Some((d, node))
        });
        let Some((d, node)) = found else {
            // the scan never had it: asked for nothing, so a later item of that name isn't taken for it
            if let Some(p) = engine::drive_letter(drive_id).ok().and_then(|l| Place::new(paths, l).ok()) {
                actions::went_to_bin(&p, rel);
            }
            return None;
        };
        Some(self.drop_node(paths, &d, node).0)
    }

    /// After a clean: the drive's figures as Windows has them now, and `removed` (id, nodes) into scan.db.
    pub(crate) fn cleaned(
        self: &Arc<Self>,
        paths: &Paths,
        scan: &Shared,
        ctx: &CleanCtx,
        removed: Vec<(u32, u64)>,
    ) -> ScanSummary {
        let letter = read(scan).letter;
        let used = used_now(ctx.mode, paths, letter);
        let mut s = write(scan);
        let s = &mut *s;
        engine::settle(&mut s.meta, &mut s.tree, used, 0);
        self.record(paths, scan, removed);
        s.summary()
    }

    /// Writes the drive's figures and the newly removed subtrees (id, nodes) to scan.db in the background.
    fn record(self: &Arc<Self>, paths: &Paths, scan: &Shared, removed: Vec<(u32, u64)>) {
        let (me, paths, scan) = (self.clone(), paths.clone(), scan.clone());
        let persist = move || {
            let _one = lock(&me.save);
            // As they are by now: of two of these the later one must not write older figures.
            let s = read(&scan);
            // `false`: the scan isn't in scan.db yet; its full save, still to come, carries the changes.
            if let Err(e) = engine::record(&paths, &s.meta, &s.tree, removed) {
                eprintln!("devjanitor: changes on {} not saved: {e}", s.meta.drive);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("scan-db".into()).spawn(persist) {
            eprintln!("devjanitor: changes not saved: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::clean_drive;
    use crate::scan::sandbox_drives;
    use crate::testutil::{sandbox_paths, scan};
    use devjanitor_core::clean;
    use std::time::{Duration, Instant};

    /// Total and gap must add up to the drive's used bytes; the sandbox's files are its sizes scaled down, so
    /// both are off by a rounding.
    fn close(a: u64, b: u64) {
        assert!(a.abs_diff(b) < 32 << 20, "{a} and {b}");
    }

    #[test]
    fn the_gap_stays_through_recycling_emptying_and_a_rescan() {
        let (_tmp, paths) = sandbox_paths("gap");
        let state = Arc::new(ScanState::default());
        let d = scan(&paths, "C:");
        // room for a gap that can shrink too
        write(&d).tree.volume_used = Some(sandbox_drives(&paths)[0].used_bytes);
        lock(&state.drives).insert("C:".into(), d.clone());
        state.save(&paths, &d);
        let used = || sandbox_drives(&paths)[0].used_bytes;
        let whole = |s: &ScanSummary| s.alloc_bytes + s.gap_bytes;
        let first = read(&d).summary();
        close(whole(&first), used());
        let place = Place::new(&paths, 'C').unwrap();
        let bin = || {
            let s = read(&d);
            s.tree.node(s.tree.find("$Recycle.Bin").unwrap()).alloc
        };
        let bin_before = bin();

        // recycled: still on the drive
        let rel = r"Users\me\Projects\notes-sync\target";
        place.recycle(rel, None).unwrap();
        let moved = state.drop_rel(&paths, "C:", rel).unwrap();
        assert!(moved > 1 << 30);
        let s = read(&d).summary();
        assert_eq!((s.alloc_bytes, bin()), (first.alloc_bytes, bin_before + moved));
        close(s.gap_bytes, first.gap_bytes);
        assert_eq!(used(), sandbox_drives(&paths)[0].used_bytes);
        assert_eq!(state.drop_rel(&paths, "C:", rel), None, "once");

        // gone without us (or moved to another drive): it takes its space along
        let rel = r"Users\me\Projects\weather-cli";
        std::fs::remove_dir_all(paths.sandbox_drive_root("C").unwrap().join(rel.replace('\\', "/"))).unwrap();
        let gone = state.drop_rel(&paths, "C:", rel).unwrap();
        let s = read(&d).summary();
        assert_eq!((s.alloc_bytes, bin()), (first.alloc_bytes - gone, bin_before + moved));
        close(s.gap_bytes, first.gap_bytes);
        close(whole(&s), used());

        // a new scan sees the sandbox's bin as well
        let again = scan(&paths, "C:");
        close(read(&again).summary().alloc_bytes, s.alloc_bytes);
        close(read(&again).summary().gap_bytes, s.gap_bytes);

        // emptied: really free
        let id = {
            let s = read(&d);
            let ctx = state.ctx();
            clean::find(&s.tree, &s.labels, &ctx.scope('C')).iter().find(|f| f.rule.id == "recycle-bin").unwrap().id()
        };
        let before = used();
        let r = clean_drive(&state, &paths, "C:", &[id], s.finished_at, None, &mut |_| {}).unwrap();
        assert_eq!((r.done.len(), r.freed_bytes), (1, bin_before + moved), "{r:?}");
        close(before - used(), r.freed_bytes);
        close(r.summary.gap_bytes, first.gap_bytes);
        close(whole(&r.summary), used());
        assert_eq!(read(&d).tree.binned(), Default::default());

        // and all of it is in scan.db
        let t = Instant::now();
        loop {
            let (meta, tree) = engine::load(&paths, "C:").unwrap().unwrap();
            let s = ScanSummary::new(&meta, &tree);
            if (s.alloc_bytes, s.gap_bytes) == (r.summary.alloc_bytes, r.summary.gap_bytes) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "not saved: {s:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn recycle_rolls_up_and_survives_a_reload() {
        let (_tmp, paths) = sandbox_paths("recycle");
        let state = Arc::new(ScanState::default());
        let d = scan(&paths, "C:");
        lock(&state.drives).insert("C:".into(), d.clone());
        state.save(&paths, &d);

        // The largest recyclable file.
        let (id, rel, alloc, before) = {
            let s = read(&d);
            let id = s
                .tree
                .ids()
                .filter(|&i| !s.tree.node(i).is_dir)
                .filter(|&i| actions::recyclable(&s.tree, &s.labels, &s.protect, i).is_ok())
                .max_by_key(|&i| s.tree.node(i).alloc)
                .unwrap();
            (id, s.tree.path(id), s.tree.node(id).alloc, s.summary())
        };
        assert!(alloc > 0);
        Place::new(&paths, 'C').unwrap().recycle(&rel, None).unwrap();
        let (removed, after) = state.drop_node(&paths, &d, id);
        assert_eq!(removed, alloc);
        // still on the drive, in its Recycle Bin: total and gap stay
        assert_eq!((after.alloc_bytes, after.gap_bytes), (before.alloc_bytes, before.gap_bytes));
        assert_eq!(after.files, before.files);
        assert_eq!(after.nodes, before.nodes - 1);

        // The removal reaches scan.db in the background.
        let t = Instant::now();
        while engine::list(&paths).unwrap()[0].nodes != after.nodes {
            assert!(t.elapsed() < Duration::from_secs(10), "removal not saved");
            std::thread::sleep(Duration::from_millis(20));
        }
        let fresh = ScanState::default();
        let loaded = fresh.need(&paths, "C:").unwrap();
        let s = read(&loaded);
        assert!(!s.tree.is_live(id));
        assert_eq!(s.summary(), after);
        // the same without the tree
        let cold = ScanState::default();
        assert_eq!(cold.summary(&paths, "C:").unwrap(), Some(after));
        assert_eq!(cold.summary(&paths, "D:").unwrap(), None);
        assert!(lock(&cold.drives).is_empty());
        assert!(s.labels.lock(0), "labels computed on load");
    }
}
