//! Protected places and privacy folders.

use super::*;

/// Protected places never become items (but the Recycle Bin's rule is for one), and never list rows of
/// INSTALLERS; nothing the rules found holds a protected node.
#[test]
fn protected_places_are_left_out() {
    let mut c = Drive::new('C');
    let (found, _) = c.items(&Settings::default());
    for f in &found {
        for &t in &f.targets {
            let locked = c.labels.lock(t) || c.protect.is_protected(&c.tree.path(t));
            assert!(!locked || f.rule.admin || f.rule.in_protected, "{} holds protected {}", f.id(), c.tree.path(t));
        }
    }
    // a project inside Windows, a cache in a protected profile folder: not items
    let t = crate::scan::labels::tests::tree_of(&[
        r"Windows\System32\tool\package.json",
        r"Windows\System32\tool\node_modules\a.js",
        r"Users\me\AppData\Local\npm-cache\_cacache\x",
        r"Users\me\AppData\Local\Temp\x.tmp",
        r"Users\me\Projects\app\package.json",
        r"Users\me\Projects\app\node_modules\b.js",
    ]);
    let p = Protect::base();
    let mut l = Labels::compute(&t, &p);
    let env = Env { profile: Some(('C', r"Users\me".into())), system: Some('C'), now_ms: 9 * DAY_MS, msi: None };
    let s = Settings::default();
    let found = mark(&t, &mut l, &Scope { letter: 'C', env: &env, settings: &s, agent: &[] });
    let mut got: Vec<String> = found.iter().map(|f| t.path(f.node)).collect();
    got.sort();
    assert_eq!(
        got,
        [r"Users\me\AppData\Local\Temp", r"Users\me\AppData\Local\npm-cache", r"Users\me\Projects\app\node_modules"]
    );
    // the drive's packs never include protected files
    let packs = lists::packs(&c.tree, &c.labels, &c.scope(&Settings::default()), "C:", 1000);
    assert!(packs.rows.iter().all(|r| !r.row.lock));
}

/// Privacy folders: closed in the tree, never items, list rows, duplicates or clean targets.
#[test]
fn privacy_folders_are_never_touched() {
    let mut c = Drive::new('C');
    let (old_found, _) = c.items(&Settings::default());
    let s = Settings {
        privacy: vec![r"C:\Users\me\Projects\notes-sync".into(), r"C:\Users\me\Downloads\压缩包".into()],
        ..Settings::default()
    };
    let (found, items) = c.items(&s);
    let ns = c.id(r"Users\me\Projects\notes-sync");
    let zips = c.id(r"Users\me\Downloads\压缩包");
    assert!(c.labels.private(ns) && c.labels.private(zips));
    assert!(c.labels.holds_private(c.id(r"Users\me\Projects")) && c.labels.holds_private(0));
    assert!(items.iter().all(|i| !i.path.contains("notes-sync")));
    assert!(found.iter().all(|f| f.targets.iter().all(|&t| !c.labels.private(t) && !c.labels.holds_private(t))));

    // the tree: the folder is listed, closed; what's inside is refused
    let r = query::row(&c.tree, &c.labels, ns);
    assert!(r.private && r.kids == 0 && r.clean.is_none());
    let target = c.id(r"Users\me\Projects\notes-sync\target");
    assert_eq!(query::visible(&c.tree, &c.labels, target).unwrap_err().code(), "refused");
    assert!(query::open_children(&c.tree, &c.labels, ns).is_empty());
    let projects = c.id(r"Users\me\Projects");
    let md = query::map(&c.tree, &c.labels, projects, 500).unwrap();
    let at = md.ids.iter().position(|&i| i == ns).unwrap();
    assert_eq!(md.flags[at] & (MAP_PRIVATE | MAP_CUT), MAP_PRIVATE | MAP_CUT);
    assert!(!md.ids.contains(&target));
    let locked: u64 = md.ids.iter().filter(|&&i| c.labels.lock(i) || c.labels.private(i)).count() as u64;
    assert!(locked > 0);
    assert!(md.cleans[3] >= c.tree.node(ns).alloc, "privacy bytes count as lock: {:?}", md.cleans);
    assert_eq!(md.cleans.iter().sum::<u64>(), c.tree.node(projects).alloc);

    // lists and dupes
    let sc = c.scope(&s);
    let big = lists::big(&c.tree, &c.labels, &sc, "C:", 10_000);
    let packs = lists::packs(&c.tree, &c.labels, &sc, "C:", 10_000);
    for r in big.rows.iter().chain(&packs.rows) {
        assert!(!r.path.contains("notes-sync") && !r.path.contains("压缩包"), "{}", r.path);
    }
    let cands = dupes::candidates(&c.tree, &c.labels, &sc, &c.place(), "C:", &found, false);
    assert!(cands.iter().all(|x| !x.path.contains("notes-sync") && !x.path.contains("压缩包")));

    // an id from before the folder became private: skipped as private, nothing deleted
    let old = old_found.iter().find(|f| f.rule.id == "cargo-target" && f.targets[0] == target).unwrap().id();
    let (jobs, skipped) = run::plan(&c.tree, &c.labels, &c.protect, &sc, &found, std::slice::from_ref(&old));
    assert!(jobs.is_empty());
    assert_eq!(skipped[0].reason, SkipReason::Private);
    // and the row actions refuse them
    assert_eq!(crate::actions::recyclable(&c.tree, &c.labels, &c.protect, ns).unwrap_err().code(), "refused");
    assert_eq!(crate::actions::recyclable(&c.tree, &c.labels, &c.protect, projects).unwrap_err().code(), "refused");
    assert!(c.root.join("Users/me/Projects/notes-sync/target").is_dir());
}
