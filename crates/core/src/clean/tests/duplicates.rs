//! The duplicate search.

use super::*;

/// Exactly the planted groups; the same-size v2 archive is no copy of v3.
#[test]
fn dupes_find_the_planted_groups() {
    let c = Drive::new('C');
    let s = Settings::default();
    let sc = c.scope(&s);
    let found = find(&c.tree, &c.labels, &sc);
    for user_only in [true, false] {
        let cands = dupes::candidates(&c.tree, &c.labels, &sc, &c.place(), "C:", &found, user_only);
        let v2 = cands.iter().find(|x| x.name == "ml-dataset-v2.zip").expect("the decoy is a candidate");
        let v3 = cands.iter().find(|x| x.name == "ml-dataset-v3.zip").unwrap();
        assert_eq!(v2.len, v3.len, "same size, different bytes");
        let mut phases = Vec::new();
        let r = dupes::search(cands, &AtomicBool::new(false), &mut |p| phases.push(p.phase)).unwrap();
        let got: Vec<(&str, usize)> = r.groups.iter().map(|g| (g.name.as_str(), g.copies.len())).collect();
        assert_eq!(
            got,
            [
                ("ml-dataset-v3.zip", 3),
                ("GX010231.MP4", 2),
                ("2026 相册导出.zip", 2),
                ("论文终稿.pdf", 3),
                ("node-v24.11.0-x64.msi", 4),
            ]
        );
        assert_eq!(r.files, 14);
        let waste: u64 = r.groups.iter().map(|g| g.bytes * (g.copies.len() as u64 - 1)).sum();
        assert_eq!(r.waste_bytes, waste);
        for g in &r.groups {
            assert!(g.copies.windows(2).all(|w| w[0].modified <= w[1].modified), "oldest first");
            assert!(g.copies.iter().all(|x| x.path.ends_with(&g.name) && x.drive_id == "C:"));
        }
        let backup = r.groups[0].copies.iter().find(|x| x.path.contains("备份")).unwrap();
        assert_eq!(backup.path, r"C:\Users\me\Documents\备份\ml-dataset-v3.zip");
        assert_eq!(phases.first(), Some(&dupes::DupePhase::Size));
        assert_eq!(phases.last(), Some(&dupes::DupePhase::Full));
    }
    let v = serde_json::to_value(dupes::DupeResult::default()).unwrap();
    assert_eq!(v, serde_json::json!({"groups": [], "wasteBytes": 0, "files": 0}));
}

/// Files equal in size, head and tail but not in the middle are no duplicates; a cancel stops the search.
#[test]
fn dupes_compare_whole_files() {
    let t = TempDir::new("dupes-mid");
    let n = 3 << 20;
    let base: Vec<u8> = crate::sandbox::content("dupes", n);
    let mut mid = base.clone();
    mid[n / 2] ^= 1;
    let mut cands = Vec::new();
    for (i, bytes) in [&base, &base, &mid, &base].into_iter().enumerate() {
        let p = t.path().join(format!("f{i}.bin"));
        std::fs::write(&p, bytes).unwrap();
        cands.push(dupes::Candidate {
            drive_id: "C:".into(),
            node: i as NodeId + 1,
            name: format!("f{i}.bin"),
            path: format!(r"C:\f{i}.bin"),
            disk: p,
            len: n as u64,
            alloc: n as u64,
            modified: 10 - i as i64,
            lock: false,
        });
    }
    let r = dupes::search(cands.clone(), &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(r.groups.len(), 1);
    let ids: Vec<NodeId> = r.groups[0].copies.iter().map(|c| c.node_id).collect();
    assert_eq!(ids, [4, 2, 1], "oldest first");
    assert_eq!((r.files, r.waste_bytes), (3, 2 * n as u64));
    assert_eq!(dupes::search(cands, &AtomicBool::new(true), &mut |_| {}).unwrap_err().code(), "cancelled");
}
