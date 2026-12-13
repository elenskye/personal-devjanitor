//! CLEAN against the sandbox drives (the design's data) and small temp trees.

use super::inuse::{Proc, Snapshot};
use super::leftovers::Installed;
use super::run::{SkipReason, SkippedItem};
use super::*;
use crate::actions::Place;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::sandbox::spec::Kind;
use crate::sandbox::Manifest;
use crate::scan::engine::{scan_drive, ScanRequest};
use crate::scan::query::{self, MAP_ASK, MAP_AUTO, MAP_CUT, MAP_PRIVATE};
use crate::scan::Source;
use crate::testutil::TempDir;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const GIB: f64 = (1u64 << 30) as f64;

/// A scanned sandbox drive.
struct Drive {
    _t: TempDir,
    paths: Paths,
    root: PathBuf,
    letter: char,
    tree: Tree,
    labels: Labels,
    protect: Protect,
    manifest: Manifest,
    env: Env,
}

impl Drive {
    fn new(letter: char) -> Drive {
        let t = TempDir::new(&format!("clean-{letter}"));
        let paths = Paths::at(t.path(), Mode::Sandbox);
        paths.ensure().unwrap();
        let root = paths.sandbox_drive_root(&letter.to_string()).unwrap();
        let manifest = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let drive = crate::drives::sandbox().into_iter().find(|d| d.letter.starts_with(letter)).unwrap();
        let req = ScanRequest {
            drive,
            mode: Mode::Sandbox,
            sandbox_root: Some(root.clone()),
            volume_used: None,
            owner_window: None,
        };
        let out = scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let protect = Protect::for_drive(&paths, &format!("{letter}:"));
        let labels = Labels::compute(&out.tree, &protect);
        Drive {
            _t: t,
            paths,
            root,
            letter,
            tree: out.tree,
            labels,
            protect,
            manifest,
            env: Env::for_mode(Mode::Sandbox),
        }
    }

    fn scope<'a>(&'a self, settings: &'a Settings) -> Scope<'a> {
        Scope { letter: self.letter, env: &self.env, settings, agent: &[] }
    }

    fn place(&self) -> Place {
        Place::new(&self.paths, self.letter).unwrap()
    }

    fn id(&self, rel: &str) -> NodeId {
        self.tree.find(rel).unwrap_or_else(|| panic!("{rel} not in the tree"))
    }

    /// Logical bytes of `rel` in the manifest, and how far a scan may be off (half a scale step a file).
    fn logical(&self, rel: &str) -> (u64, u64) {
        let e = self.manifest.entry(rel).unwrap_or_else(|| panic!("{rel} not in the manifest"));
        let below = format!("{rel}\\");
        let files = self
            .manifest
            .entries
            .iter()
            .filter(|x| x.kind == Kind::File && (x.path == rel || x.path.starts_with(&below)))
            .count() as u64;
        (e.logical_bytes, files.max(1) * crate::sandbox::DEFAULT_SCALE / 2)
    }

    /// `run::clean` on this drive.
    fn clean(
        &mut self,
        settings: &Settings,
        snap: &Snapshot,
        ids: &[String],
        progress: &mut dyn FnMut(run::CleanProgress),
    ) -> run::Cleaned {
        let place = self.place();
        let scope = Scope { letter: self.letter, env: &self.env, settings, agent: &[] };
        run::clean(&mut self.tree, &self.labels, &self.protect, &scope, &place, snap, ids, progress)
    }

    /// Marks the labels for `settings` and returns the items.
    fn items(&mut self, settings: &Settings) -> (Vec<Found>, Vec<CleanItem>) {
        let scope = Scope { letter: self.letter, env: &self.env, settings, agent: &[] };
        let found = mark(&self.tree, &mut self.labels, &scope);
        let items = items(&self.tree, &scope, &format!("{}:", self.letter), &found, &Snapshot::take(Mode::Sandbox));
        (found, items)
    }
}

fn find_item<'a>(items: &'a [CleanItem], rule: &str, path: &str) -> &'a CleanItem {
    items
        .iter()
        .find(|i| i.rule == rule && i.path == path)
        .unwrap_or_else(|| panic!("no {rule} item at {path}: {:#?}", items.iter().map(|i| &i.path).collect::<Vec<_>>()))
}

/// Every entry below `root` (relative, `\`-separated), links not followed.
fn on_disk(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            out.insert(crate::sandbox::key(p.strip_prefix(root).unwrap()));
            if std::fs::symlink_metadata(&p).unwrap().is_dir() {
                stack.push(p);
            }
        }
    }
    out
}

fn below(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|r| r.starts_with('\\'))
}

// ---- rules ---------------------------------------------------------------------------------------------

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

// ---- clean_run -----------------------------------------------------------------------------------------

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

/// `days` from now: files written just now are that old.
fn env_in(days: i64) -> Env {
    let now_ms = crate::scan::engine::now_ms() + days * DAY_MS;
    Env { profile: Some(('C', r"Users\me".into())), system: Some('C'), now_ms, msi: None }
}

fn walk_tree(root: &Path) -> Tree {
    let mut entries = Vec::new();
    crate::scan::walk::read(root, 2, &mut |e| entries.push(e), &mut |_| {}).unwrap();
    Tree::build(Source::Walk, 0, entries, None)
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

/// A file another program holds open stays; everything else, also in the same folder, goes; the item
/// reports in use (n files held), not failed.
#[cfg(windows)]
#[test]
fn held_files_stay_and_read_as_in_use() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = TempDir::new("clean-held");
    let root = t.path().join("drive");
    let w = |rel: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; 5000]).unwrap();
    };
    w("Users/me/AppData/Local/Temp/sub/held.tmp");
    w("Users/me/AppData/Local/Temp/sub/free.tmp");
    w("Users/me/AppData/Local/Temp/z/other.tmp");
    w("Projects/app/package.json");
    w("Projects/app/node_modules/held.node");
    w("Projects/app/node_modules/free/index.js");
    let hold = |rel: &str| std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join(rel)).unwrap();
    let held = [hold("Users/me/AppData/Local/Temp/sub/held.tmp"), hold("Projects/app/node_modules/held.node")];
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut tree = walk_tree(&root);
    let protect = Protect::base();
    let mut labels = Labels::compute(&tree, &protect);
    let env = env_in(2);
    let s = Settings::default();
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    let mut clean = |rule: &str| {
        let ids: Vec<String> = found.iter().filter(|f| f.rule.id == rule).map(Found::id).collect();
        run::clean(&mut tree, &labels, &protect, &scope, &place, &Snapshot::default(), &ids, &mut |_| {})
    };
    // a project's folder: the rest goes, and only what stayed counts as that
    let out = clean("node_modules");
    assert!(root.join("Projects/app/node_modules/held.node").exists());
    assert!(!root.join("Projects/app/node_modules/free").exists(), "the held file's sibling goes too");
    assert!(out.freed_bytes >= 5000 && (5000..10_000).contains(&out.skipped[0].bytes), "{out:?}");

    let out = clean("user-temp");
    let after = on_disk(&root);
    assert!(after.contains(r"Users\me\AppData\Local\Temp\sub\held.tmp"));
    assert!(after.contains(r"Users\me\AppData\Local\Temp\sub\free.tmp"), "its program may need this one too");
    assert!(!after.contains(r"Users\me\AppData\Local\Temp\z"));
    assert_eq!(out.done.len(), 1, "what went is counted: {:?}", out.done);
    assert_eq!(out.skipped.len(), 1);
    assert_eq!(out.skipped[0].reason, SkipReason::InUse);
    assert_eq!(out.skipped[0].detail.as_deref(), Some("1 个文件被占用"));
    drop(held);
}

#[test]
fn clean_run_deletes_a_temp_tree() {
    clean_fixture(&TempDir::new("clean-fixture"), &|_, _| {});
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
    };
    let o = run::execute(&job, &place, &Snapshot::default());
    assert_eq!(o.errors, 1, "{o:?}");
    assert!(outside.join("deep").join("precious.txt").exists());
    let found = find(&tree, &labels, &scope);
    assert!(found.iter().all(|f| f.rule.id != "npm"), "a link is no cache folder");
}

/// The in-use check matches the item's program by path boundary.
#[test]
fn in_use_items_are_skipped() {
    let mut c = Drive::new('C');
    let s = Settings::default();
    let (_, items) = c.items(&s);
    let pomelo = find_item(&items, "node_modules", r"C:\Users\me\Projects\pomelo-site\node_modules").id.clone();
    // a dev server in pomelo-site; one in pomelo-site-old must not count
    let snap = Snapshot {
        procs: vec![
            Proc::new(
                "node.exe",
                r"C:\Program Files\nodejs\node.exe",
                r"node C:\Users\me\Projects\pomelo-site-old\x.js",
            ),
            Proc::new("code.exe", r"C:\x\code.exe", r#"code "C:\Users\me\Projects\pomelo-site""#),
        ],
    };
    let out = c.clean(&s, &snap, std::slice::from_ref(&pomelo), &mut |_| {});
    assert_eq!(out.skipped.len(), 1);
    assert_eq!((out.skipped[0].reason, out.skipped[0].detail.as_deref()), (SkipReason::InUse, Some("code.exe")));
    assert!(c.root.join("Users/me/Projects/pomelo-site/node_modules").read_dir().unwrap().next().is_some());
    let snap = Snapshot { procs: vec![snap.procs[0].clone()] };
    let out = c.clean(&s, &snap, &[pomelo], &mut |_| {});
    assert_eq!(out.done.len(), 1, "{:?}", out.skipped);
}

/// What the elevated helper does for an admin rule: only that rule's own places, and an answer the
/// unelevated side can prune its tree by.
#[test]
fn admin_clean_only_takes_the_rules_own_places() {
    let t = TempDir::new("clean-admin");
    let root = t.path().join("drive");
    let w = |rel: &str, n: usize| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![7u8; n]).unwrap();
    };
    const DL: &str = r"Windows\SoftwareDistribution\Download";
    w("Windows/Temp/a.tmp", 5000);
    w("Windows/SoftwareDistribution/Download/a.cab", 5000);
    w("Windows/SoftwareDistribution/Download/Sub/b.cab", 6000);
    w("Windows/System32/keep.dll", 100);
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let env = env_in(2);
    for (rule, good, bad) in [
        ("windows-update", DL, r"Windows\System32"),
        ("windows-update", DL, r"Windows"),
        ("windows-update", DL, r"Windows\SoftwareDistribution\Download\..\System32"),
        ("windows-update", DL, r"Windows\Temp"),
        ("windows-temp", r"Windows\Temp\a.tmp", r"Windows\Temp"),
        ("windows-temp", r"Windows\Temp\a.tmp", r"Windows\System32\keep.dll"),
        ("user-temp", r"Windows\Temp\a.tmp", r"Windows\Temp\a.tmp"),
        ("agent:x", DL, DL),
        ("nope", DL, DL),
    ] {
        let r = run::admin_at(&place, &env, rule, &[good.to_owned(), bad.to_owned()]);
        assert!(matches!(r, Err(crate::Error::Refused(_))), "{rule} {bad}");
    }
    assert!(
        root.join("Windows/Temp/a.tmp").exists() && root.join("Windows/SoftwareDistribution/Download/a.cab").exists()
    );

    let mut tree = walk_tree(&root);
    let out = run::admin_at(&place, &env, "windows-update", &[DL.to_owned()]).unwrap();
    assert_eq!((out.errors, out.kept, out.gone), (0, 0, false));
    assert_eq!(out.left, Some([DL.to_lowercase()].into()));
    let dl = root.join("Windows/SoftwareDistribution/Download");
    assert!(dl.is_dir() && !dl.join("Sub").exists());
    assert!(root.join("Windows/System32/keep.dll").exists());

    // pruned by the answer, not by looking: what it names stays, in any case
    let node = tree.find(DL).unwrap();
    let job = run::Job {
        id: format!("windows-update:{node}"),
        rule: rules::rule("windows-update").unwrap(),
        bytes: tree.node(node).alloc,
        how: How::Contents,
        targets: vec![(node, DL.into())],
        project: None,
        path: format!(r"C:\{DL}"),
        now_ms: env.now_ms,
    };
    let low = DL.to_lowercase();
    // a folder that couldn't be listed keeps all it had
    let left = [low.clone(), format!(r"{low}\a.cab"), format!(r"{low}\sub"), format!(r"{low}\sub\*")];
    let blind = run::Outcome { errors: 1, left: Some(left.into()), ..run::Outcome::default() };
    assert_eq!(run::prune(&mut tree, &place, &job, &blind).freed, 0);

    let left = [low.clone(), format!(r"{low}\sub"), format!(r"{low}\sub\b.cab")];
    let part = run::Outcome { errors: 1, left: Some(left.into()), ..run::Outcome::default() };
    let p = run::prune(&mut tree, &place, &job, &part);
    assert!(p.freed >= 5000 && p.stayed >= 6000, "{} {}", p.freed, p.stayed);
    assert!(tree.find(&format!(r"{DL}\Sub\b.cab")).is_some());
}

/// Sets the time of the file or (Windows) folder at `p` to `days` ago.
fn age(p: &Path, days: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    let mut o = std::fs::File::options();
    o.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x0200_0000); // FILE_FLAG_BACKUP_SEMANTICS: folders too
    }
    #[cfg(not(windows))]
    if p.is_dir() {
        o = std::fs::File::options();
        o.read(true);
    }
    o.open(p).unwrap().set_modified(t).unwrap();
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
    let out = run::admin_at(&place, &env, "update-leftovers", &["$WinREAgent".into()]).unwrap();
    assert_eq!((out.kept, out.errors, out.gone), (1, 0, false));
    assert!(re.exists());
}

/// Packages Windows Installer has no record of; the helper asks its own records again before deleting.
#[test]
fn installer_orphans() {
    let t = TempDir::new("clean-msi");
    let root = t.path().join("drive");
    let dir = root.join("Windows/Installer");
    std::fs::create_dir_all(dir.join("{GUID}")).unwrap();
    for n in ["1a2b.msi", "DEAD.msi", "dead.msp", "new.msi", "SourceHash{X}", "{GUID}/icon.msi"] {
        std::fs::write(dir.join(n), vec![1u8; 5000]).unwrap();
        age(&dir.join(n), if n == "new.msi" { 0 } else { 60 });
    }
    let tree = walk_tree(&root);
    let mut labels = Labels::compute(&tree, &Protect::base());
    let s = Settings::default();
    let known = |names: &[&str]| Some(std::sync::Arc::new(names.iter().map(|n| (*n).to_owned()).collect()));
    let env = Env { msi: known(&["1a2b.msi"]), ..env_in(0) };
    let scope = Scope { letter: 'C', env: &env, settings: &s, agent: &[] };
    let found = mark(&tree, &mut labels, &scope);
    assert_eq!(found.len(), 1);
    let mut paths: Vec<String> = found[0].targets.iter().map(|&t| tree.path(t)).collect();
    paths.sort();
    assert_eq!(paths, [r"Windows\Installer\DEAD.msi", r"Windows\Installer\dead.msp"]);
    assert_eq!(tree.path(found[0].node), r"Windows\Installer");
    let it = &items(&tree, &scope, "C:", &found, &Snapshot::default())[0];
    assert!(it.admin && it.default_on && it.bytes >= 10_000 && it.bytes < 5 * 4096);
    // no records to compare with: nothing is an orphan
    let blind = env_in(0);
    assert!(find(&tree, &labels, &Scope { env: &blind, ..scope }).is_empty());

    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let out = run::admin_at(&place, &blind, "installer-orphans", &paths).unwrap();
    assert_eq!((out.kept, out.gone), (2, false));
    // registered since the scan
    let now = Env { msi: known(&["1a2b.msi", "dead.msp"]), ..env_in(0) };
    let out = run::admin_at(&place, &now, "installer-orphans", &paths).unwrap();
    assert_eq!((out.kept, out.errors), (1, 0));
    assert_eq!(out.left, Some([r"windows\installer\dead.msp".to_owned()].into()));
    assert!(!dir.join("DEAD.msi").exists() && dir.join("1a2b.msi").exists() && dir.join("new.msi").exists());
}

/// An admin delete unlinks a junction, takes read-only files, and refuses an item whose real path is elsewhere.
#[cfg(windows)]
#[test]
fn admin_delete_never_leads_outside() {
    let t = TempDir::new("clean-pinned");
    let root = t.path().join("drive");
    let outside = t.path().join("outside");
    std::fs::create_dir_all(root.join("Windows/Temp/Sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let ro = root.join("Windows/Temp/Sub/ro.tmp");
    std::fs::write(&ro, b"x").unwrap();
    let mut p = std::fs::metadata(&ro).unwrap().permissions();
    p.set_readonly(true);
    std::fs::set_permissions(&ro, p).unwrap();
    let link = root.join(r"Windows\Temp\link");
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&outside).output();
    assert!(made.unwrap().status.success(), "mklink /J failed");

    // as if `link` had been a plain folder when it was listed
    let through = link.parent().unwrap().canonicalize().unwrap().join(r"link\keep.txt");
    let e = run::delete_pinned(&through).unwrap_err();
    assert!(e.to_string().contains("elsewhere"), "{e}");
    // the item's folder swapped for a junction after the first look: the real path is asked again and compared
    let letter = t.path().to_string_lossy().chars().next().unwrap();
    let e = run::real_parent(&Place::real(letter), &link.join("keep.txt")).unwrap_err();
    assert!(matches!(e, crate::Error::Refused(_)), "{e}");

    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let targets = [r"Windows\Temp\link".to_owned(), r"Windows\Temp\Sub".to_owned()];
    let out = run::admin_at(&place, &env_in(2), "windows-temp", &targets).unwrap();
    assert_eq!((out.errors, out.kept, out.first_error), (0, 0, None));
    assert!(root.join("Windows/Temp").read_dir().unwrap().next().is_none());
    assert!(outside.join("keep.txt").exists());
}

/// A folder a program runs in, or runs from, is held though no file of it is open for itself.
#[cfg(windows)]
#[test]
fn held_folders() {
    let t = TempDir::new("clean-held-dir");
    let (cwd, exe, free) = (t.path().join("cwd"), t.path().join("exe"), t.path().join("free"));
    for d in [&cwd, &exe, &free] {
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/a"), b"x").unwrap();
    }
    let ping = exe.join("sub/ping.exe");
    std::fs::copy(r"C:\Windows\System32\PING.EXE", &ping).unwrap();
    let start = |program: &Path, dir: &Path| {
        std::process::Command::new(program)
            .args(["-n", "30", "127.0.0.1"])
            .current_dir(dir)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut children =
        [start(Path::new(r"C:\Windows\System32\PING.EXE"), &cwd.join("sub")), start(&ping, Path::new(r"C:\"))];
    let got = [&cwd, &exe, &free].map(|d| run::held(d));
    for c in &mut children {
        c.kill().unwrap();
        c.wait().unwrap();
    }
    assert_eq!(got, [true, true, false]);
}

/// Emptying the real Recycle Bin keeps each user's folder and desktop.ini: done, not partly failed.
#[test]
fn recycle_bin_keeps_desktop_ini_without_failing() {
    let t = TempDir::new("clean-rb");
    let root = t.path().join("drive");
    let sid = root.join("$Recycle.Bin").join("S-1-5-21-1");
    std::fs::create_dir_all(&sid).unwrap();
    std::fs::write(sid.join("desktop.ini"), "[.ShellClassInfo]").unwrap();
    std::fs::write(sid.join("$RAB12.zip"), vec![1u8; 9000]).unwrap();
    let mut tree = walk_tree(&root);
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let rb = tree.find("$Recycle.Bin").unwrap();
    let job = run::Job {
        id: format!("recycle-bin:{rb}"),
        rule: rules::rule("recycle-bin").unwrap(),
        bytes: tree.node(rb).alloc,
        how: How::Contents,
        targets: vec![(rb, "$Recycle.Bin".into())],
        project: None,
        path: r"C:\$Recycle.Bin".into(),
        now_ms: 0,
    };
    // what SHEmptyRecycleBinW leaves behind
    std::fs::remove_file(sid.join("$RAB12.zip")).unwrap();
    let pruned = run::prune(&mut tree, &place, &job, &run::Outcome::default());
    assert_eq!(pruned.stayed, 0);
    assert!(pruned.freed >= 9000);
    let (done, skipped) = run::report(&job, &run::Outcome::default(), &pruned);
    assert!(done.is_some() && skipped.is_none());
}

// ---- lists ---------------------------------------------------------------------------------------------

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

// ---- duplicates ----------------------------------------------------------------------------------------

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

// ---- recycle many --------------------------------------------------------------------------------------

#[test]
fn sandbox_recycle_many() {
    let c = Drive::new('C');
    let place = c.place();
    let used = || crate::sandbox::used_now(&c.root).unwrap().unwrap();
    let used_before = used();
    assert_eq!(used_before, c.manifest.used_bytes);
    let a = r"Users\me\Downloads\论文终稿.pdf".to_string();
    let b = r"Users\me\Desktop\论文终稿.pdf".to_string();
    let r = crate::actions::recycle_many(
        &[(place.clone(), a.clone()), (place.clone(), b.clone()), (place.clone(), a.clone()), (place, String::new())],
        None,
    );
    let codes: Vec<&str> = r.iter().map(|x| x.as_ref().map_or_else(|e| e.code(), |()| "ok")).collect();
    assert_eq!(codes, ["ok", "ok", "gone", "protected"]);
    let pdf = c.manifest.entry(r"Users\me\Downloads\论文终稿.pdf").unwrap().logical_bytes;
    assert_eq!(used_before - used(), 2 * pdf, "used bytes drop by what left the fake drive");
    assert!(!c.root.join(r"Users/me/Downloads/论文终稿.pdf").exists());
    assert!(c.root.join(r"Users/me/Documents/论文/论文终稿.pdf").exists());
}

/// Windows CI: two files through one real IFileOperation. A prompt nobody answers fails, not hangs.
#[cfg(windows)]
#[test]
fn real_recycle_many() {
    let t = TempDir::new("recycle-many");
    let files: Vec<PathBuf> = ["dj-a.txt", "dj-b.txt"].iter().map(|n| t.path().join(n)).collect();
    for f in &files {
        std::fs::write(f, b"devjanitor").unwrap();
    }
    let full = crate::actions::shell_path(t.path());
    let letter = full.chars().next().unwrap();
    let place = Place::new(&Paths::at(t.path(), Mode::Real), letter).unwrap();
    let items: Vec<(Place, String)> =
        files.iter().map(|f| (place.clone(), crate::actions::shell_path(f)[3..].to_string())).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::actions::recycle_many(&items, None));
    });
    let r = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("IFileOperation did not return (a prompt?)");
    for (x, f) in r.iter().zip(&files) {
        assert!(x.is_ok(), "{}: {x:?}", f.display());
        assert!(!f.exists());
    }
}

// ---- env -----------------------------------------------------------------------------------------------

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

// ---- leftovers -----------------------------------------------------------------------------------------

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
