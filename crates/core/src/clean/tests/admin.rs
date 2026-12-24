//! The admin rules, as the elevated helper runs them.

use super::*;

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
        let r = run::admin_at(&place, &env, rule, &[good.to_owned(), bad.to_owned()], &mut || false);
        assert!(matches!(r, Err(crate::Error::Refused(_))), "{rule} {bad}");
    }
    assert!(
        root.join("Windows/Temp/a.tmp").exists() && root.join("Windows/SoftwareDistribution/Download/a.cab").exists()
    );

    let mut tree = walk_tree(&root);
    let out = run::admin_at(&place, &env, "windows-update", &[DL.to_owned()], &mut || false).unwrap();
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

/// STOP reaches the elevated delete too: what is left is in the answer.
#[test]
fn a_stopped_admin_clean_says_what_is_left() {
    let t = TempDir::new("clean-admin-stop");
    let root = t.path().join("drive");
    let dl = root.join("Windows/SoftwareDistribution/Download");
    std::fs::create_dir_all(dl.join("Sub")).unwrap();
    for i in 0..10 {
        std::fs::write(dl.join(format!("Sub/{i}.cab")), [7u8; 100]).unwrap();
    }
    let place = Place::rooted('C', root.clone(), t.path().join("bin"));
    let mut asked = 0;
    let targets = [r"Windows\SoftwareDistribution\Download".to_owned()];
    let out = run::admin_at(&place, &env_in(2), "windows-update", &targets, &mut || {
        asked += 1;
        asked > 6
    })
    .unwrap();
    assert!(out.stopped && !out.gone, "{out:?}");
    assert_eq!(out.errors, 0, "{out:?}");
    let files = dl.join("Sub").read_dir().unwrap().count();
    assert!(files > 0 && files < 10, "{files}");
    // the folder itself, `Sub` and the files still in it
    assert_eq!(out.left.unwrap().len(), files + 2);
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
    let out = run::admin_at(&place, &blind, "installer-orphans", &paths, &mut || false).unwrap();
    assert_eq!((out.kept, out.gone), (2, false));
    // registered since the scan
    let now = Env { msi: known(&["1a2b.msi", "dead.msp"]), ..env_in(0) };
    let out = run::admin_at(&place, &now, "installer-orphans", &paths, &mut || false).unwrap();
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
    let out = run::admin_at(&place, &env_in(2), "windows-temp", &targets, &mut || false).unwrap();
    assert_eq!((out.errors, out.kept, out.first_error), (0, 0, None));
    assert!(root.join("Windows/Temp").read_dir().unwrap().next().is_none());
    assert!(outside.join("keep.txt").exists());
}
