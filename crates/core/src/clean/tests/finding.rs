//! What the rules find and mark on a scan (age rules also look again when cleaning), and the variables they
//! read.

use super::*;

/// (rule, item path, GiB, idle days, default on, in use)
type Want = (&'static str, String, f64, Option<u32>, bool, Option<&'static str>);

/// Every group finds the design's items on the sandbox drives, with the manifest's sizes, idle days,
/// default selection and holders.
#[test]
fn rules_find_the_design_items() {
    let mut c = Drive::new('C');
    let (found, items) = c.items(&Settings::default());
    let p = r"C:\Users\me";
    // (rule, item path, GiB, idle days, default on, in use)
    let want: &[Want] = &[
        ("cargo-target", format!(r"{p}\Projects\notes-sync\target"), 19.8, Some(74), true, None),
        ("venv", format!(r"{p}\Projects\ml-playground\.venv"), 7.6, Some(41), true, None),
        ("node_modules", format!(r"{p}\Projects\weather-cli\node_modules"), 4.9, Some(0), false, Some("node.exe")),
        ("node_modules", format!(r"{p}\Projects\pomelo-site\node_modules"), 2.8, Some(3), false, None),
        ("web-build", format!(r"{p}\Projects\pomelo-site\.next"), 0.7, Some(3), false, None),
        ("web-build", format!(r"{p}\Projects\weather-cli\dist"), 0.4, Some(0), false, Some("node.exe")),
        ("pnpm", format!(r"{p}\AppData\Local\pnpm\store"), 11.2, None, true, None),
        ("npm", format!(r"{p}\AppData\Local\npm-cache"), 6.4, None, true, None),
        ("gradle", format!(r"{p}\.gradle\caches"), 5.2, None, true, None),
        ("cargo", format!(r"{p}\.cargo"), 4.1, None, true, None),
        ("nuget", format!(r"{p}\.nuget\packages"), 3.2, None, true, None),
        ("pip", format!(r"{p}\AppData\Local\pip\cache"), 1.4, None, true, None),
        ("go", format!(r"{p}\go\pkg\mod"), 0.9, None, true, None),
        ("bun", format!(r"{p}\.bun\install\cache"), 0.625, None, true, None),
        ("chrome", format!(r"{p}\AppData\Local\Google\Chrome\User Data"), 3.8, None, false, Some("chrome.exe")),
        ("jetbrains", format!(r"{p}\AppData\Local\JetBrains"), 2.9, None, false, None),
        ("edge", format!(r"{p}\AppData\Local\Microsoft\Edge"), 2.4, None, false, None),
        ("user-temp", format!(r"{p}\AppData\Local\Temp"), 4.9, None, true, None),
        ("recycle-bin", r"C:\$Recycle.Bin".into(), 3.1, None, false, None),
        ("windows-update", r"C:\Windows\SoftwareDistribution\Download".into(), 2.7, None, true, None),
        ("installer-orphans", r"C:\Windows\Installer".into(), 1.6, None, true, None),
        ("windows-temp", r"C:\Windows\Temp".into(), 0.8, None, true, None),
    ];
    assert_eq!(items.len(), want.len(), "{:#?}", items.iter().map(|i| (&i.rule, &i.path)).collect::<Vec<_>>());
    for (rule, path, gib, idle, on, in_use) in want {
        let i = find_item(&items, rule, path);
        assert!((i.bytes as f64 / GIB - gib).abs() < 0.01, "{path}: {} GiB", i.bytes as f64 / GIB);
        assert_eq!((i.idle_days, i.default_on, i.in_use.as_deref()), (*idle, *on, *in_use), "{path}");
        assert_eq!(i.admin, path.starts_with(r"C:\Windows\"), "{path}");
        // the bytes are the manifest's, target by target
        let f = found.iter().find(|f| f.id() == i.id).unwrap();
        let (mut logical, mut slack) = (0, 0);
        for &t in &f.targets {
            let (l, s) = c.logical(&c.tree.path(t));
            logical += l;
            slack += s;
        }
        assert!(i.bytes.abs_diff(logical) <= slack, "{path}: {} vs manifest {logical}", i.bytes);
        assert_eq!(i.id, format!("{rule}:{}", i.node_id));
        assert_eq!(i.drive_id, "C:");
    }
    // names: the project folder for proj items, the rule's name otherwise
    let nm = find_item(&items, "node_modules", &format!(r"{p}\Projects\weather-cli\node_modules"));
    assert_eq!((nm.name.as_str(), nm.item.as_deref(), nm.group), ("weather-cli", Some("node_modules"), Group::Proj));
    let v = serde_json::to_value(nm).unwrap();
    let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    keys.sort();
    let want_keys = [
        "admin",
        "bytes",
        "defaultOn",
        "driveId",
        "group",
        "id",
        "idleDays",
        "inUse",
        "item",
        "name",
        "nodeId",
        "note",
        "path",
        "rule",
    ];
    assert_eq!(keys, want_keys);
    assert_eq!(
        (v["group"].as_str(), v["inUse"].as_str(), v["idleDays"].as_u64()),
        (Some("proj"), Some("node.exe"), Some(0))
    );
    let pn = find_item(&items, "pnpm", &format!(r"{p}\AppData\Local\pnpm\store"));
    assert_eq!((pn.name.as_str(), pn.item.as_deref(), pn.group), ("pnpm", None, Group::Dl));
    // the chrome item shows its User Data folder but deletes only the caches in it
    let ch = found.iter().find(|f| f.rule.id == "chrome").unwrap();
    assert!(ch.targets.iter().all(|&t| !["Bookmarks", "Preferences", "Default"].contains(&c.tree.name(t))));
    assert_eq!(ch.targets.len(), 5);
    // group order, then largest first
    let order: Vec<usize> = items.iter().map(|i| Group::ALL.iter().position(|&g| g == i.group).unwrap()).collect();
    assert!(order.windows(2).all(|w| w[0] <= w[1]));
    assert!(items.windows(2).all(|w| w[0].group != w[1].group || w[0].bytes >= w[1].bytes));

    let mut d = Drive::new('D');
    let (_, items) = d.items(&Settings::default());
    let got: Vec<(&str, &str, Option<u32>, bool)> =
        items.iter().map(|i| (i.rule.as_str(), i.path.as_str(), i.idle_days, i.default_on)).collect();
    assert_eq!(
        got,
        [
            ("cargo-target", r"D:\Code\rust-lab\target", Some(9), false),
            ("node_modules", r"D:\Code\big-monorepo\node_modules", Some(160), true),
            ("recycle-bin", r"D:\$Recycle.Bin", None, false),
        ]
    );

    // idleDays moves the default selection
    let s = Settings { idle_days: 60, ..Settings::default() };
    let (_, items) = c.items(&s);
    assert!(!find_item(&items, "venv", &format!(r"{p}\Projects\ml-playground\.venv")).default_on);
    assert!(find_item(&items, "cargo-target", &format!(r"{p}\Projects\notes-sync\target")).default_on);
}

#[test]
fn skipped_rules_leave_items_and_marks() {
    let mut c = Drive::new('C');
    let s = Settings { skip_rules: vec!["pnpm".into(), "chrome".into()], ..Settings::default() };
    let (found, items) = c.items(&s);
    assert!(items.iter().all(|i| i.rule != "pnpm" && i.rule != "chrome"));
    assert!(found.iter().any(|f| f.rule.id == "pnpm"), "still found (dupes skip its folders)");
    let store = c.id(r"Users\me\AppData\Local\pnpm\store");
    assert_eq!(c.labels.clean(store), None);
    let (_, _) = c.items(&Settings::default());
    assert_eq!(c.labels.clean(store), Some(CleanMark::Auto));
}

#[test]
fn marks_reach_rows_and_the_map() {
    let mut c = Drive::new('C');
    c.items(&Settings::default());
    let mark = |rel: &str| c.labels.clean(c.id(rel));
    assert_eq!(mark(r"Users\me\AppData\Local\pnpm\store"), Some(CleanMark::Auto));
    assert_eq!(mark(r"Users\me\AppData\Local\pnpm\store\#0.bin"), Some(CleanMark::Auto));
    assert_eq!(mark(r"Users\me\Projects\weather-cli\node_modules"), Some(CleanMark::Auto), "in use is no mark");
    assert_eq!(mark(r"Windows\SoftwareDistribution\Download"), None, "admin items are in Windows: locked wins");
    assert_eq!(mark(r"Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso"), Some(CleanMark::Ask), "big / pack");
    assert_eq!(mark("pagefile.sys"), None, "a locked system item shows no mark");
    assert_eq!(mark(r"Users\me\Projects\weather-cli\package.json"), None);
    let r = query::row(&c.tree, &c.labels, c.id(r"Users\me\AppData\Local\npm-cache"));
    assert_eq!(r.clean, Some(CleanMark::Auto));
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!((v["clean"].as_str(), v["private"].as_bool()), (Some("auto"), Some(false)));

    let md = query::map(&c.tree, &c.labels, 0, 2000).unwrap();
    assert!(md.flags.iter().any(|f| f & MAP_AUTO != 0) && md.flags.iter().any(|f| f & MAP_ASK != 0));
    assert_eq!(md.cleans.len(), 4);
    assert!(md.cleans[0] as f64 / GIB > 70.0, "auto {}", md.cleans[0] as f64 / GIB);
}

/// GPU shader caches and the app browsers' caches: found, shader caches checked by default, cleaned
/// (contents; the folders stay), the browsers' cookies and settings untouched.
#[test]
fn shader_and_app_browser_caches() {
    let t = TempDir::new("clean-gpu");
    let root = t.path().join("drive");
    let w = |rel: &str, n: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; n]).unwrap();
    };
    w("Users/me/AppData/Local/NVIDIA/DXCache/a.nvph", 9000);
    w("Users/me/AppData/Local/NVIDIA/GLCache/x/b.bin", 3000);
    w("Users/me/AppData/LocalLow/NVIDIA/PerDriverVersion/DXCache/c.bin", 2000);
    w("Users/me/AppData/Local/D3DSCache/0a1b/d.idx", 1000);
    w("Users/me/AppData/Local/Steam/htmlcache/Default/Cache/Cache_Data/e", 4000);
    w("Users/me/AppData/Local/Steam/htmlcache/Default/Cookies", 100);
    w("Users/me/AppData/Local/Overwolf/CefBrowserCache/Default/Code Cache/js/f", 5000);
    w("Users/me/AppData/Local/Overwolf/Settings/settings.json", 100);
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut tree = walk_tree(&root);
    let protect = Protect::base();
    let mut labels = Labels::compute(&tree, &protect);
    let env = env_in(0);
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    let list = items(&tree, &scope, "C:", &found, &Snapshot::default());
    let on: BTreeSet<(&str, bool)> = list.iter().map(|i| (i.rule.as_str(), i.default_on)).collect();
    let want: BTreeSet<(&str, bool)> =
        [("gpu-nvidia", true), ("d3dscache", true), ("steam", true), ("overwolf", true)].into_iter().collect();
    assert_eq!(on, want);
    let nv = list.iter().find(|i| i.rule == "gpu-nvidia").unwrap();
    assert_eq!(nv.path, r"C:\Users\me\AppData\Local\NVIDIA");
    let ids: Vec<String> = found.iter().map(Found::id).collect();
    let out = run::clean(&mut tree, &labels, &protect, &scope, &place, &Snapshot::default(), &ids, &mut |_| {});
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    assert!(out.freed_bytes >= 9000 + 3000 + 2000 + 1000 + 4000 + 5000);
    let after = on_disk(&root);
    for gone in [
        r"Users\me\AppData\Local\NVIDIA\DXCache\a.nvph",
        r"Users\me\AppData\Local\NVIDIA\GLCache\x",
        r"Users\me\AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache\c.bin",
        r"Users\me\AppData\Local\D3DSCache\0a1b",
        r"Users\me\AppData\Local\Steam\htmlcache\Default\Cache\Cache_Data",
        r"Users\me\AppData\Local\Overwolf\CefBrowserCache\Default\Code Cache\js",
    ] {
        assert!(!after.contains(gone), "{gone} should be gone");
    }
    for kept in [
        r"Users\me\AppData\Local\NVIDIA\DXCache",
        r"Users\me\AppData\Local\D3DSCache",
        r"Users\me\AppData\Local\Steam\htmlcache\Default\Cookies",
        r"Users\me\AppData\Local\Overwolf\Settings\settings.json",
    ] {
        assert!(after.contains(kept), "{kept} should stay");
    }
}

/// Squirrel apps: every `app-<version>` but the newest and the downloaded packages go (one item per app,
/// checked by default, held while the app runs); electron-updater downloads are a download cache.
#[test]
fn squirrel_old_versions_and_updater_downloads() {
    let t = TempDir::new("clean-squirrel");
    let root = t.path().join("drive");
    let w = |rel: &str, n: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; n]).unwrap();
    };
    let wand = "Users/me/AppData/Local/Wand";
    w(&format!("{wand}/Update.exe"), 100);
    w(&format!("{wand}/app-12.9.0/Wand.exe"), 3000);
    w(&format!("{wand}/app-12.10.1/Wand.exe"), 4000); // newest: 10 > 9 as numbers
    w(&format!("{wand}/app-12.48.1-beta/x"), 100); // not a version: left alone
    w(&format!("{wand}/packages/Wand-12.10.1-full.nupkg"), 5000);
    w(&format!("{wand}/packages/RELEASES"), 10);
    w("Users/me/AppData/Local/OneApp/Update.exe", 100); // one version, no packages: nothing
    w("Users/me/AppData/Local/OneApp/app-1.0.0/a.exe", 2000);
    w("Users/me/AppData/Local/NoSquirrel/app-1.0.0/a.exe", 2000); // no Update.exe: not Squirrel
    w("Users/me/AppData/Local/NoSquirrel/app-0.9.0/a.exe", 2000);
    w("Users/me/AppData/Local/pikpak-updater/pending/PikPak-Setup.exe", 6000);
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut tree = walk_tree(&root);
    let protect = Protect::base();
    let mut labels = Labels::compute(&tree, &protect);
    let env = env_in(0);
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    let list = items(&tree, &scope, "C:", &found, &Snapshot::default());
    let got: BTreeSet<(&str, &str, bool)> =
        list.iter().map(|i| (i.rule.as_str(), i.name.as_str(), i.default_on)).collect();
    let want: BTreeSet<(&str, &str, bool)> =
        [("squirrel-old", "Wand 旧版本", true), ("app-updater", "App 更新下载", true)].into_iter().collect();
    assert_eq!(got, want);
    let sq = list.iter().find(|i| i.rule == "squirrel-old").unwrap();
    assert_eq!(sq.path, r"C:\Users\me\AppData\Local\Wand");

    // held while the app runs
    let wand_exe = root.join(r"Users\me\AppData\Local\Wand\app-12.10.1\Wand.exe");
    let running = Snapshot { procs: vec![Proc::new("Wand.exe", &wand_exe.to_string_lossy(), "")] };
    let f = found.iter().find(|f| f.rule.id == "squirrel-old").unwrap();
    assert_eq!(
        running.holder(f.rule, Some(&root.join(r"Users\me\AppData\Local\Wand").to_string_lossy())).as_deref(),
        Some("Wand.exe")
    );

    let ids: Vec<String> = found.iter().map(Found::id).collect();
    let out = run::clean(&mut tree, &labels, &protect, &scope, &place, &Snapshot::default(), &ids, &mut |_| {});
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    let after = on_disk(&root);
    for gone in [
        r"Users\me\AppData\Local\Wand\app-12.9.0",
        r"Users\me\AppData\Local\Wand\packages\Wand-12.10.1-full.nupkg",
        r"Users\me\AppData\Local\pikpak-updater\pending",
    ] {
        assert!(!after.contains(gone), "{gone} should be gone");
    }
    for kept in [
        r"Users\me\AppData\Local\Wand\Update.exe",
        r"Users\me\AppData\Local\Wand\app-12.10.1\Wand.exe",
        r"Users\me\AppData\Local\Wand\app-12.48.1-beta\x",
        r"Users\me\AppData\Local\Wand\packages\RELEASES",
        r"Users\me\AppData\Local\OneApp\app-1.0.0\a.exe",
        r"Users\me\AppData\Local\NoSquirrel\app-0.9.0\a.exe",
        r"Users\me\AppData\Local\pikpak-updater",
    ] {
        assert!(after.contains(kept), "{kept} should stay");
    }
}

/// Temp places give up only what a day has passed by, entry by entry; an update's leavings only when all of
/// it is long untouched. Checked in the scan, and again on disk: what changed since stays, and says so.
#[test]
fn age_rules_leave_what_is_new() {
    let t = TempDir::new("clean-age");
    let root = t.path().join("drive");
    let w = |rel: &str, days: u64| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; 5000]).unwrap();
        age(&p, days);
        p
    };
    w("Users/me/AppData/Local/Temp/old.tmp", 5);
    w("Users/me/AppData/Local/Temp/new.tmp", 0);
    w("Users/me/AppData/Local/Temp/old-dir/a", 5);
    w("Users/me/AppData/Local/Temp/live-dir/old", 5);
    w("Users/me/AppData/Local/Temp/live-dir/new", 0);
    age(&root.join("Users/me/AppData/Local/Temp/old-dir"), 5);
    w("$WinREAgent/a", 20);
    let re = w("$WinREAgent/Backup/b", 4);
    for d in ["$WinREAgent/Backup", "$WinREAgent"] {
        age(&root.join(d), 20);
    }
    w("Windows/MEMORY.DMP", 3);

    let look = || {
        let tree = walk_tree(&root);
        let protect = Protect::base();
        let mut labels = Labels::compute(&tree, &protect);
        let env = env_in(0);
        let s = Settings::default();
        let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
        let found = mark(&tree, &mut labels, &scope);
        let mut got: Vec<(&str, String)> =
            found.iter().flat_map(|f| f.targets.iter().map(|&t| (f.rule.id, tree.path(t)))).collect();
        got.sort();
        (tree, labels, got)
    };
    let temp = |n: &str| ("user-temp", format!(r"Users\me\AppData\Local\Temp\{n}"));
    let dump = ("system-dumps", r"Windows\MEMORY.DMP".to_owned());
    assert_eq!(look().2, [dump.clone(), temp("old-dir"), temp("old.tmp")], "4 days: the update may still need it");
    age(&re, 20);
    let (mut tree, labels, got) = look();
    assert_eq!(got, [dump, ("update-leftovers", "$WinREAgent".into()), temp("old-dir"), temp("old.tmp")]);

    // written to between the scan and the click
    std::fs::write(root.join("Users/me/AppData/Local/Temp/old-dir/b"), b"x").unwrap();
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let (protect, env, s) = (Protect::base(), env_in(0), Settings::default());
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let id = find(&tree, &labels, &scope).iter().find(|f| f.rule.id == "user-temp").unwrap().id();
    let out = run::clean(&mut tree, &labels, &protect, &scope, &place, &Snapshot::default(), &[id], &mut |_| {});
    assert!(out.freed_bytes >= 5000 && out.done.len() == 1);
    assert_eq!(
        (out.skipped[0].reason, out.skipped[0].detail.as_deref()),
        (SkipReason::InUse, Some("1 项刚动过，留着"))
    );
    let left: BTreeSet<String> = on_disk(&root.join("Users/me/AppData/Local/Temp"));
    assert_eq!(
        left,
        ["live-dir", r"live-dir\new", r"live-dir\old", "new.tmp", "old-dir", r"old-dir\a", r"old-dir\b"]
            .map(String::from)
            .into()
    );

    // the helper looks for itself too
    age(&re, 1);
    let out = run::admin_at(&place, &env, "update-leftovers", &["$WinREAgent".into()], &mut || false).unwrap();
    assert_eq!((out.kept, out.errors, out.gone), (1, 0, false));
    assert!(re.exists());
}

#[test]
fn env_from_windows_variables() {
    let vars = |k: &str| match k {
        "USERPROFILE" => Some(r"d:\Users\Me\".to_string()),
        "SystemDrive" => Some("c:".to_string()),
        _ => None,
    };
    let e = Env::from_vars(vars, 5);
    assert_eq!(e, Env { profile: Some(('D', r"Users\Me".into())), system: Some('C'), now_ms: 5, msi: None });
    let s = Settings::default();
    let on_d = Scope { letter: 'd', env: &e, settings: &s, agent: &[] };
    assert_eq!((on_d.profile(), on_d.is_system()), (Some(r"Users\Me"), false));
    let on_c = Scope { letter: 'C', env: &e, settings: &s, agent: &[] };
    assert_eq!((on_c.profile(), on_c.is_system()), (None, true));
    assert_eq!(Env::from_vars(|_| None, 0), Env { profile: None, system: None, now_ms: 0, msi: None });
    let sb = Env::for_mode(Mode::Sandbox);
    assert_eq!(sb.profile, Some(('C', r"Users\me".into())));
}

/// NVIDIA's cache past any normal size says why.
#[test]
fn a_huge_nvidia_cache_says_why() {
    let note = |bytes: u64| {
        let mut e: Vec<crate::scan::Entry> = Vec::new();
        for (id, name) in ["", "Users", "me", "AppData", "Local", "NVIDIA", "DXCache", "a.nvph"].iter().enumerate() {
            let alloc = if id == 7 { bytes } else { 0 };
            e.push(crate::scan::Entry {
                id: id as u64,
                parent: id.saturating_sub(1) as u64,
                name: (*name).to_owned(),
                is_dir: id < 7,
                len: alloc,
                alloc,
                modified: 0,
                attrs: 0,
                file_key: None,
            });
        }
        let tree = Tree::build(Source::Walk, 0, e, None);
        let mut labels = Labels::compute(&tree, &Protect::base());
        let (env, s) = (env_in(0), Settings::default());
        let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
        let found = mark(&tree, &mut labels, &scope);
        let list = items(&tree, &scope, "C:", &found, &Snapshot::default());
        assert_eq!((list.len(), list[0].bytes, list[0].default_on), (1, bytes, true));
        list[0].note
    };
    assert_eq!(rules::NVIDIA_HUGE, 10 << 30);
    assert_eq!(note((10 << 30) - 1), None);
    assert!(note(10 << 30).unwrap().contains("管理 3D 设置"));
    assert!(rules::note("gpu-amd", u64::MAX).is_none());
}
