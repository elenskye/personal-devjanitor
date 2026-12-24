//! The big files, packs and system lists.

use super::*;

#[test]
fn lists_on_the_sandbox() {
    let mut c = Drive::new('C');
    let s = Settings::default();
    c.items(&s);
    let sc = c.scope(&s);
    let big = lists::big(&c.tree, &c.labels, &sc, "C:", 5);
    assert_eq!(big.rows.len(), 5);
    assert!(big.total > 5 && big.total_bytes >= big.rows.iter().map(|r| r.row.alloc).sum::<u64>());
    assert!(big.rows.windows(2).all(|w| w[0].row.alloc >= w[1].row.alloc));
    let all = lists::big(&c.tree, &c.labels, &sc, "C:", 100_000);
    assert!(all.rows.iter().all(|r| r.row.alloc >= s.big_min_bytes && !r.row.is_dir));
    assert!(
        all.rows.iter().all(|r| !r.path.ends_with("pagefile.sys") && !r.path.ends_with(".vhdx")),
        "system items apart"
    );
    let iso = all.rows.iter().find(|r| r.path.ends_with("ubuntu-26.04-desktop-amd64.iso")).unwrap();
    assert!(iso.old, "2026-05-08 is more than 90 days before 2026-12-07");
    assert_eq!(iso.drive_id, "C:");
    let v = serde_json::to_value(iso).unwrap();
    for k in ["id", "name", "alloc", "clean", "private", "path", "driveId", "old"] {
        assert!(v.get(k).is_some(), "ListRow.{k}");
    }

    let packs = lists::packs(&c.tree, &c.labels, &sc, "C:", 100);
    assert_eq!(packs.total, 29);
    assert_eq!(packs.rows[0].path, r"C:\Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso");
    assert!(packs
        .rows
        .iter()
        .all(|r| r.path.starts_with(r"C:\Users\me\Downloads\") || r.path.starts_with(r"C:\Users\me\Desktop\")));
    let msi = packs.rows.iter().find(|r| r.path == r"C:\Users\me\Desktop\node-v24.11.0-x64.msi").unwrap();
    assert!(!msi.old);

    let sys: Vec<(lists::SystemKind, String)> =
        lists::system(&c.tree, &c.labels, &sc, "C:").into_iter().map(|x| (x.kind, x.path)).collect();
    use lists::SystemKind as K;
    assert_eq!(
        sys,
        [
            (K::Docker, r"C:\Users\me\AppData\Local\Docker\wsl\data\ext4.vhdx".into()),
            (K::Pagefile, r"C:\pagefile.sys".into()),
            (K::Hiberfil, r"C:\hiberfil.sys".into()),
            (K::Winsxs, r"C:\Windows\WinSxS".into()),
            (K::Restore, r"C:\System Volume Information".into()),
            (K::Wsl, r"C:\Users\me\AppData\Local\Packages\Ubuntu\ext4.vhdx".into()),
            (K::Swapfile, r"C:\swapfile.sys".into()),
        ]
    );
    let v = serde_json::to_value(lists::system(&c.tree, &c.labels, &sc, "C:")).unwrap();
    assert_eq!(v[0]["kind"], "docker");
    assert!(v[0]["nodeId"].is_u64() && v[0]["driveId"] == "C:");

    // a smaller threshold lists more
    let s2 = Settings { big_min_bytes: 100 << 20, ..Settings::default() };
    assert!(lists::big(&c.tree, &c.labels, &c.scope(&s2), "C:", 1).total > all.total);
}
