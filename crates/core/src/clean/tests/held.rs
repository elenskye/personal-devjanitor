//! What is in use stays.

use super::*;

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
    // a new process takes hold of its directory a moment after it was started
    let t0 = std::time::Instant::now();
    let got = loop {
        let got = [&cwd, &exe, &free].map(|d| run::held(d));
        if got == [true, true, false] || t0.elapsed().as_secs() >= 10 {
            break got;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    for c in &mut children {
        c.kill().unwrap();
        c.wait().unwrap();
    }
    assert_eq!(got, [true, true, false]);
}
