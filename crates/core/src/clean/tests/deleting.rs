//! What a clean deletes: only inside its items, never through a link.

use super::*;

fn below(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|r| r.starts_with('\\'))
}

/// Cleaning deletes exactly the selected items' targets, skips what is in use or unknown, and
/// prunes the tree.
#[test]
fn clean_run_deletes_only_inside_its_items() {
    let mut c = Drive::new('C');
    let s = Settings::default();
    let (found, items) = c.items(&s);
    let p = r"C:\Users\me";
    let id = |rule: &str, path: String| find_item(&items, rule, &path).id.clone();
    let ids = vec![
        id("cargo-target", format!(r"{p}\Projects\notes-sync\target")),
        id("pnpm", format!(r"{p}\AppData\Local\pnpm\store")),
        id("chrome", format!(r"{p}\AppData\Local\Google\Chrome\User Data")),
        id("node_modules", format!(r"{p}\Projects\weather-cli\node_modules")),
        id("user-temp", format!(r"{p}\AppData\Local\Temp")),
        id("recycle-bin", r"C:\$Recycle.Bin".into()),
        id("windows-update", r"C:\Windows\SoftwareDistribution\Download".into()),
        "nope:999999".into(),
    ];
    let bytes = |i: &str| items.iter().find(|x| x.id == i).unwrap().bytes;
    let before = on_disk(&c.root);
    let tree_before = c.tree.clone();
    let mut ticks = Vec::new();
    let out = c.clean(&s, &Snapshot::take(Mode::Sandbox), &ids, &mut |p| ticks.push(p));

    let done: Vec<&str> = out.done.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(done, [&ids[0], &ids[1], &ids[4], &ids[5], &ids[6]]);
    for d in &out.done {
        assert_eq!(d.bytes, bytes(&d.id), "{}", d.id);
    }
    let sk = |reason, detail: Option<&str>, i: usize, b: u64| SkippedItem {
        id: ids[i].clone(),
        reason,
        detail: detail.map(Into::into),
        bytes: b,
    };
    assert_eq!(
        out.skipped,
        [
            sk(SkipReason::Gone, None, 7, 0),
            sk(SkipReason::InUse, Some("chrome.exe"), 2, bytes(&ids[2])),
            sk(SkipReason::InUse, Some("node.exe"), 3, bytes(&ids[3])),
        ]
    );
    assert_eq!(out.freed_bytes, out.done.iter().map(|d| d.bytes).sum::<u64>());
    assert_eq!((ticks.len(), ticks.last().unwrap().done, ticks.last().unwrap().total), (8, 7, 7));
    assert_eq!(ticks.last().unwrap().freed_bytes, out.freed_bytes);

    // on disk: only what was below the cleaned targets is gone
    let after = on_disk(&c.root);
    let gone: Vec<&String> = before.difference(&after).collect();
    let targets: Vec<(String, How)> = found
        .iter()
        .filter(|f| done.contains(&f.id().as_str()))
        .flat_map(|f| f.targets.iter().map(|&t| (tree_before.path(t), f.how)))
        .collect();
    assert!(!gone.is_empty());
    for g in &gone {
        let inside = targets.iter().any(|(t, how)| below(g, t) || (*how == How::Whole && *g == t));
        assert!(inside, "{g} was deleted but is not inside a cleaned item");
    }
    assert!(after.is_subset(&before));
    for (t, how) in &targets {
        // contents rules keep the folder, whole ones remove it; nothing is left in it
        assert_eq!(after.contains(t), *how == How::Contents, "{t}");
        assert!(!after.iter().any(|a| below(a, t)), "{t} not emptied");
    }
    assert!(targets.iter().any(|(_, h)| *h == How::Whole) && targets.iter().any(|(_, h)| *h == How::Contents));
    assert!(after.iter().any(|a| below(a, r"Users\me\Projects\weather-cli\node_modules")), "in use: kept");
    assert!(after.iter().any(|a| below(a, r"Users\me\AppData\Local\Google\Chrome\User Data\Default\Cache")));

    // the tree: emptied, sizes freed
    let store = c.id(r"Users\me\AppData\Local\pnpm\store");
    assert!(c.tree.children(store).is_empty() && c.tree.node(store).alloc == 0);
    assert_eq!(c.tree.root_alloc() + out.freed_bytes, tree_before.root_alloc());
    let removed: u64 = out.removed.iter().map(|r| r.1).sum();
    assert_eq!(c.tree.live_len() as u64 + removed, tree_before.live_len() as u64);

    // again: what was emptied is no item any more
    let found = find(&c.tree, &c.labels, &c.scope(&s));
    let (jobs, skipped) = run::plan(&c.tree, &c.labels, &c.protect, &c.scope(&s), &found, &ids[..2]);
    assert!(jobs.is_empty());
    assert!(skipped.iter().all(|x| x.reason == SkipReason::Gone));
}

/// A temp profile with caches, a project and links pointing out of it.
fn fixture(root: &Path, outside: &Path) {
    let w = |rel: &str, n: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; n]).unwrap();
    };
    w("Users/me/AppData/Local/Temp/a.tmp", 3000);
    w("Users/me/AppData/Local/Temp/sub/b.tmp", 5000);
    w("Users/me/AppData/Local/npm-cache/_cacache/x", 4000);
    w("Users/me/Projects/app/package.json", 10);
    w("Users/me/Projects/app/node_modules/m/index.js", 6000);
    w("Users/me/Projects/app/src/main.js", 100);
    w("Users/me/Documents/keep.txt", 100);
    // read-only files are deleted too
    let ro = root.join("Users/me/AppData/Local/Temp/sub/b.tmp");
    let mut perm = std::fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&ro, perm).unwrap();
    std::fs::create_dir_all(outside.join("deep")).unwrap();
    std::fs::write(outside.join("deep").join("precious.txt"), "keep me").unwrap();
    std::fs::write(outside.join("single.txt"), "keep me too").unwrap();
}

/// Cleans a fixture through a rooted place and checks nothing outside the targets went.
fn clean_fixture(t: &TempDir, links: &dyn Fn(&Path, &Path)) {
    let root = t.path().join("drive");
    let outside = t.path().join("outside");
    fixture(&root, &outside);
    links(&root, &outside);
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut tree = walk_tree(&root);
    let protect = Protect::base();
    let mut labels = Labels::compute(&tree, &protect);
    let env = env_in(2);
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    let ids: Vec<String> = found.iter().map(Found::id).collect();
    let mut rules: Vec<&str> = found.iter().map(|f| f.rule.id).collect();
    rules.sort();
    assert_eq!(rules, ["node_modules", "npm", "user-temp"]);
    let out = run::clean(&mut tree, &labels, &protect, &scope, &place, &Snapshot::default(), &ids, &mut |_| {});
    assert_eq!(out.done.len(), 3, "{:?}", out.skipped);
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
    assert!(out.freed_bytes >= 3000 + 5000 + 4000 + 6000);
    let after = on_disk(&root);
    let want: BTreeSet<String> = [
        "Users",
        r"Users\me",
        r"Users\me\AppData",
        r"Users\me\AppData\Local",
        r"Users\me\AppData\Local\Temp",
        r"Users\me\AppData\Local\npm-cache",
        r"Users\me\Projects",
        r"Users\me\Projects\app",
        r"Users\me\Projects\app\package.json",
        r"Users\me\Projects\app\src",
        r"Users\me\Projects\app\src\main.js",
        r"Users\me\Documents",
        r"Users\me\Documents\keep.txt",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(after, want);
    assert_eq!(std::fs::read_to_string(outside.join("deep").join("precious.txt")).unwrap(), "keep me");
    assert_eq!(std::fs::read_to_string(outside.join("single.txt")).unwrap(), "keep me too");
}

#[test]
fn clean_run_deletes_a_temp_tree() {
    clean_fixture(&TempDir::new("clean-fixture"), &|_, _| {});
}

/// Stopped between two files: what went stays gone and counts as freed, the rest stays and is reported.
#[test]
fn a_stopped_clean_keeps_the_rest_and_says_so() {
    let t = TempDir::new("clean-stop");
    let root = t.path().join("drive");
    fixture(&root, &t.path().join("outside"));
    for i in 0..20 {
        std::fs::write(root.join(format!("Users/me/Projects/app/node_modules/m/{i}.js")), [7u8; 5000]).unwrap();
    }
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut tree = walk_tree(&root);
    let rel = r"Users\me\Projects\app\node_modules";
    let node = tree.find(rel).unwrap();
    let job = run::Job {
        id: format!("node_modules:{node}"),
        rule: rules::rule("node_modules").unwrap(),
        bytes: tree.node(node).alloc,
        how: How::Whole,
        targets: vec![(node, rel.into())],
        project: None,
        path: format!(r"C:\{rel}"),
        now_ms: 0,
    };
    let before = on_disk(&root);
    let mut asked = 0;
    let o = run::execute(&job, &place, &Snapshot::default(), &mut || {
        asked += 1;
        asked > 10
    });
    assert!(o.stopped && !o.gone, "{o:?}");
    assert_eq!((o.errors, o.first_error.as_deref()), (0, None));
    let went = before.difference(&on_disk(&root)).count();
    assert!(went > 0 && went < 20, "{went}");

    let all = tree.node(node).alloc;
    let p = run::prune(&mut tree, &place, &job, &o);
    assert!(p.freed > 0 && p.stayed > 0 && p.freed + p.stayed <= all, "{p:?}");
    let (done, skipped) = run::report(&job, &o, &p);
    assert_eq!(done.unwrap().bytes, p.freed);
    let s = skipped.unwrap();
    assert_eq!((s.reason, s.detail.as_deref(), s.bytes), (SkipReason::Failed, Some("停了，没清完"), p.stayed));

    // stopped from the start: nothing is touched
    let before = on_disk(&root);
    let o = run::execute(&job, &place, &Snapshot::default(), &mut || true);
    assert!(o.stopped && !o.gone && o.errors == 0, "{o:?}");
    assert_eq!(on_disk(&root), before);
}

/// Links inside a target are unlinked, never followed.
#[cfg(unix)]
#[test]
fn clean_run_unlinks_symlinks() {
    clean_fixture(&TempDir::new("clean-symlink"), &|root, outside| {
        let local = root.join("Users/me/AppData/Local");
        std::os::unix::fs::symlink(outside, local.join("npm-cache/_cacache/out-dir")).unwrap();
        std::os::unix::fs::symlink(outside.join("single.txt"), local.join("Temp/out-file")).unwrap();
        std::os::unix::fs::symlink(outside, local.join("Temp/sub/out-dir")).unwrap();
    });
}

/// Windows CI: junctions inside a target are removed as links, what they point to stays.
#[cfg(windows)]
#[test]
fn clean_run_unlinks_junctions() {
    clean_fixture(&TempDir::new("clean-junction"), &|root, outside| {
        let link = root.join(r"Users\me\AppData\Local\npm-cache\_cacache\out-dir");
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(outside)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "mklink /J failed");
    });
}

/// A target that is itself a link out of the drive is never emptied.
#[cfg(unix)]
#[test]
fn a_target_that_is_a_link_is_refused() {
    let t = TempDir::new("clean-link-target");
    let root = t.path().join("drive");
    let outside = t.path().join("outside");
    fixture(&root, &outside);
    std::fs::remove_dir_all(root.join("Users/me/AppData/Local/npm-cache")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("Users/me/AppData/Local/npm-cache")).unwrap();
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let tree = walk_tree(&root);
    let protect = Protect::base();
    let labels = Labels::compute(&tree, &protect);
    let env = Env { profile: Some(('C', r"Users\me".into())), system: Some('C'), now_ms: 0, msi: None };
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    // whatever the walk made of the link, a hand-made job on it must not reach outside
    let npm = tree.find(r"Users\me\AppData\Local\npm-cache").unwrap();
    let job = run::Job {
        id: format!("npm:{npm}"),
        rule: rules::rule("npm").unwrap(),
        bytes: 1,
        how: How::Contents,
        targets: vec![(npm, tree.path(npm))],
        project: None,
        path: r"C:\Users\me\AppData\Local\npm-cache".into(),
        now_ms: 0,
    };
    let o = run::execute(&job, &place, &Snapshot::default(), &mut || false);
    assert_eq!(o.errors, 1, "{o:?}");
    assert!(outside.join("deep").join("precious.txt").exists());
    let found = find(&tree, &labels, &scope);
    assert!(found.iter().all(|f| f.rule.id != "npm"), "a link is no cache folder");
}
