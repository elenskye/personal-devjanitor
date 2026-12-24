//! The Recycle Bin: emptying it, and sending many files to it.

use super::*;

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
