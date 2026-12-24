//! Folders left behind by removed apps, and the vendors' own leavings.

use super::*;

#[test]
fn leftovers_on_the_sandbox() {
    let mut c = Drive::new('C');
    let s = Settings::default();
    c.items(&s);
    let sc = c.scope(&s);
    let got = leftovers::leftovers(&c.tree, &c.labels, &sc, &Installed::sandbox(), "C:");
    let paths: Vec<(&str, bool)> = got.iter().map(|x| (x.path.as_str(), x.protected)).collect();
    assert!(paths.contains(&(r"C:\Users\me\AppData\Roaming\Slack", false)), "Slack is gone, its folder stays");
    assert!(got.iter().all(|x| x.bytes >= leftovers::MIN_BYTES && x.idle_days >= leftovers::IDLE_DAYS));
    assert!(got.iter().all(|x| !x.path.contains(r"\Code") && !x.path.contains("discord")), "installed apps");
    assert!(got.iter().all(|x| x.protected == x.path.starts_with(r"C:\Program Files")));
    let v = serde_json::to_value(&got[0]).unwrap();
    for k in ["name", "path", "bytes", "modified", "idleDays", "driveId", "nodeId", "protected"] {
        assert!(v.get(k).is_some(), "Leftover.{k}");
    }
}

/// Folders below the app places that nothing installed claims, by path, name, Start menu or rule;
/// the vendors' installers and snapshots are one-click items, off by default, and no BIG rows.
#[test]
fn leftovers_and_vendor_items_on_a_real_tree() {
    let t = TempDir::new("leftovers");
    let root = t.path().join("drive");
    let big = 21 << 20;
    let w = |rel: &str, n: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![1u8; n]).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 86_400);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
    };
    w("Users/me/AppData/Roaming/GoneApp/data.bin", big); // listed
    w("Users/me/AppData/Local/Wand/app/x.bin", big); // claimed: install path
    w("Users/me/AppData/Local/Tencent/QQ/x.bin", big); // claimed: publisher
    w("Users/me/AppData/Local/Shortcutty/x.bin", big); // claimed: Start menu
    w("Users/me/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Shortcutty.lnk", 10);
    w("Users/me/AppData/Local/pnpm-cache/x.bin", big); // claimed: a cleaning rule's place
    w("Users/me/AppData/Local/SmallGone/x.bin", 1000); // too small
    w("ProgramData/OldVendor/x.bin", big); // listed
    w("Program Files/OldSuite/x.bin", big); // listed, size only
    w("ProgramData/Dell/SARemediation/SystemRepair/Snapshots/1-Backup/x.dll", 4000);
    w("Users/Public/Documents/Downloaded Installations/{X}/Suite.msi", 4000);
    let fresh = root.join("Users/me/AppData/Roaming/FreshGone/data.bin");
    std::fs::create_dir_all(fresh.parent().unwrap()).unwrap();
    std::fs::write(&fresh, vec![1u8; big]).unwrap(); // changed today: not listed

    let tree = walk_tree(&root);
    let protect = Protect::base();
    let mut labels = Labels::compute(&tree, &protect);
    let env = env_in(0);
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    let installed = Installed::from_raw(
        &[r#""C:\Users\me\AppData\Local\Wand\Update.exe" --uninstall"#.into()],
        &["Tencent".into()],
    );
    let got = leftovers::leftovers(&tree, &labels, &scope, &installed, "C:");
    let paths: Vec<(&str, bool)> = got.iter().map(|x| (x.path.as_str(), x.protected)).collect();
    assert_eq!(
        paths,
        [
            (r"C:\Program Files\OldSuite", true),
            (r"C:\ProgramData\OldVendor", false),
            (r"C:\Users\me\AppData\Roaming\GoneApp", false),
        ]
    );
    assert!(got.iter().all(|x| x.idle_days >= 59));

    assert!(lists::system(&tree, &labels, &scope, "C:").is_empty());
    let vendor: Vec<(String, String, bool, bool)> = items(&tree, &scope, "C:", &found, &Snapshot::default())
        .into_iter()
        .map(|i| (i.rule, i.path, i.admin, i.default_on))
        .collect();
    for (rule, path) in [
        ("dell-snapshots", r"C:\ProgramData\Dell\SARemediation\SystemRepair\Snapshots"),
        ("vendor-installers", r"C:\Users\Public\Documents\Downloaded Installations"),
    ] {
        assert!(vendor.contains(&(rule.into(), path.into(), true, false)), "{rule}: {vendor:?}");
    }
    // BIG leaves out what one-click cleaning shows already, unless its rule is skipped
    let big = |skip: &[&str]| -> Vec<String> {
        let s = Settings {
            big_min_bytes: 1000,
            skip_rules: skip.iter().map(|s| (*s).into()).collect(),
            ..Settings::default()
        };
        let sc = Scope { settings: &s, ..scope };
        lists::big(&tree, &labels, &sc, "C:", 1000).rows.into_iter().map(|r| r.path).collect()
    };
    let all = big(&[]);
    assert!(all.iter().any(|p| p.ends_with(r"GoneApp\data.bin")), "{all:?}");
    assert!(!all.iter().any(|p| p.contains("Downloaded Installations") || p.contains("SARemediation")), "{all:?}");
    assert!(big(&["dell-snapshots"]).iter().any(|p| p.contains("SARemediation")));
}
