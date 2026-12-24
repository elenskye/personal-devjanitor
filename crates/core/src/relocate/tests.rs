use super::engine::{self, suffixed, there, DEL, OLD, PART};
use super::*;
use crate::testutil::TempDir;
use std::fs;
use std::sync::atomic::Ordering;

const U: &str = r"C:\Users\me";

fn facts() -> Facts {
    Facts {
        services: vec![r"c:\program files\vpn\driver".into()],
        programs: vec![r"c:\games\steam".into()],
        one_drive: vec![r"C:\Users\me\OneDrive".into()],
        ..Facts::sandbox(U)
    }
}

fn kind(full: &str, app: bool) -> Result<Plan, String> {
    plan(&facts(), &Protect::base(), full, app)
}

#[test]
fn what_moves_and_how() {
    let is = |p: &str, app, k, admin| {
        let got = kind(p, app).unwrap_or_else(|e| panic!("{p}: {e}"));
        assert_eq!((got.kind, got.admin, got.link()), (k, admin, k == Kind::App), "{p}");
    };
    is(r"C:\Users\me\Documents", false, Kind::Known, false);
    is(r"C:\users\ME\downloads", true, Kind::Known, false);
    is(r"C:\Users\me\Documents\photos", false, Kind::Folder, false);
    is(r"C:\Users\me\Documents\WeChat Files", true, Kind::App, false);
    is(r"C:\Users\me\Projects", false, Kind::Folder, false);
    is(r"C:\Users\me\.ollama", false, Kind::App, false);
    is(r"C:\Users\me\AppData\Local\Programs\Foo", false, Kind::App, false);
    is(r"C:\Users\me\AppData\Roaming\Foo", false, Kind::App, false);
    is(r"C:\Users\me\AppData\Local\Microsoft\Edge", false, Kind::App, false);
    is(r"C:\Program Files\Foo", false, Kind::App, true);
    is(r"C:\Program Files (x86)\Vendor\Foo", false, Kind::App, true);
    is(r"C:\Games\Steam\steamapps", false, Kind::App, false);
    is(r"D:\stuff", false, Kind::Folder, false);
}

#[test]
fn what_stays() {
    for p in [
        r"C:\",
        r"C:\Users",
        r"C:\Users\me",
        r"C:\Windows",
        r"C:\Windows\Temp",
        r"C:\ProgramData\Foo",
        r"C:\Program Files",
        r"C:\Program Files\WindowsApps\x",
        r"C:\Program Files\Common Files\x",
        r"C:\Program Files\Microsoft Office",
        r"C:\Program Files\Windows Defender",
        r"C:\Program Files\VPN",
        r"C:\Users\me\AppData",
        r"C:\Users\me\AppData\Local",
        r"C:\Users\me\AppData\Local\Microsoft",
        r"C:\Users\me\AppData\Local\Microsoft\Windows",
        r"C:\Users\me\AppData\Local\Packages",
        r"C:\Users\me\AppData\Local\Packages\x",
        r"C:\Users\me\AppData\Local\Programs",
        r"C:\Users\me\AppData\Local\Temp\x",
        r"C:\Users\me\AppData\Roaming\Microsoft",
        r"C:\Users\me\AppData\Roaming\Microsoft\Protect",
        r"C:\Users\me\OneDrive",
        r"C:\Users\me\OneDrive\x",
        r"C:\Users\me\Links",
        r"C:\Users\me\OneDrive - Contoso",
        r"C:\Windows.old",
        r"C:\Users\Public\Documents",
        r"D:\WindowsApps\x",
        r"D:\WpSystem",
        r"C:\$Recycle.Bin",
        r"C:\Users\me\x.dj-old",
    ] {
        assert!(kind(p, false).is_err() && kind(p, true).is_err(), "{p}: {:?}", kind(p, true));
    }
}

/// Windows' folders inside each other, or in one place, don't move as one.
#[test]
fn windows_folders_in_one_another_stay() {
    let mut f = facts();
    for (k, p) in &mut f.known {
        match k {
            Known::Documents | Known::Music => *p = r"D:\Docs".into(),
            Known::Pictures => *p = r"D:\Docs\Pictures".into(),
            _ => {}
        }
    }
    assert!(plan(&f, &Protect::base(), r"D:\Docs", false).unwrap_err().contains("几个文件夹"));
    f.known.retain(|(k, _)| *k != Known::Music);
    assert!(plan(&f, &Protect::base(), r"D:\Docs", false).unwrap_err().contains("里面有"));
    assert_eq!(plan(&f, &Protect::base(), r"D:\Docs\Pictures", false).unwrap().kind, Kind::Known);
}

#[test]
fn the_helper_moves_programs_only() {
    let o = |from: &str, to: &str| Order { from: from.into(), to: to.into(), back: false, link: true };
    let ok = |o: &Order| admin_allowed(&facts(), o);
    assert_eq!(ok(&o(r"C:\Program Files\Foo", r"D:\Moved\Foo")), Ok(()));
    assert!(ok(&o(r"C:\Users\me\Documents\x", r"D:\Moved\x")).is_err());
    assert!(ok(&o(r"C:\Program Files\VPN", r"D:\Moved\VPN")).is_err());
    assert!(ok(&o(r"C:\Windows\System32", r"D:\Moved\x")).is_err());
    for to in [r"D:\Foo", r"D:\Moved\a\b", r"D:\Moved\", r"D:\Moved\..", r"D:Moved\x"] {
        assert!(ok(&o(r"C:\Program Files\Foo", to)).is_err() || split(to).is_err(), "{to}");
    }
    assert!(ok(&Order { link: false, ..o(r"C:\Program Files\Foo", r"D:\Moved\Foo") }).is_err());
}

struct Disk {
    t: TempDir,
    c: Place,
    d: Place,
}

impl Disk {
    fn new(tag: &str) -> Disk {
        let t = TempDir::new(tag);
        for l in ["C", "D", "bin"] {
            fs::create_dir(t.path().join(l)).unwrap();
        }
        let place = |l: char| Place::rooted(l, t.path().join(l.to_string()), t.path().join("bin"));
        let (c, d) = (place('C'), place('D'));
        let a = t.path().join("C").join("data").join("app");
        fs::create_dir_all(a.join("sub").join("empty")).unwrap();
        fs::write(a.join("one.txt"), b"one").unwrap();
        fs::write(a.join("sub").join("big.bin"), vec![7u8; 3 << 20]).unwrap();
        fs::write(a.join("sub").join("zero"), b"").unwrap();
        Disk { t, c, d }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.t.path().join(rel.replace('\\', std::path::MAIN_SEPARATOR_STR))
    }

    fn go(&self, back: bool, link: bool, stop: &AtomicBool, on: &mut dyn FnMut(Progress)) -> Result<Moved, Fail> {
        let o = Order { from: r"C:\data\app".into(), to: r"D:\Moved\app".into(), back, link };
        run(&o, (&self.c, &self.d), None, &|| None, false, stop, on)
    }

    fn whole(&self, rel: &str) {
        let r = self.p(rel);
        assert!(!engine::is_link(&r), "{rel} is a link");
        assert_eq!(fs::read(r.join("one.txt")).unwrap(), b"one");
        assert_eq!(fs::read(r.join("sub").join("big.bin")).unwrap(), vec![7u8; 3 << 20]);
        assert!(r.join("sub").join("empty").is_dir() && r.join("sub").join("zero").is_file());
    }

    fn tidy(&self) {
        for (d, n) in [("C\\data", "app"), ("D\\Moved", "app")] {
            for s in [OLD, PART, DEL] {
                assert!(!there(&suffixed(&self.p(&format!(r"{d}\{n}")), s)), "{d}\\{n}{s} left");
            }
        }
    }
}

static NO: AtomicBool = AtomicBool::new(false);

#[test]
fn there_and_back_with_a_link() {
    let k = Disk::new("reloc-link");
    let mut phases = Vec::new();
    let m = k
        .go(false, true, &NO, &mut |p| {
            if phases.last() != Some(&p.phase) {
                phases.push(p.phase);
            }
        })
        .unwrap();
    assert_eq!(m, Moved { files: 3, bytes: 3 + (3 << 20), left: None });
    assert_eq!(phases, [Phase::Copy, Phase::Check, Phase::Swap, Phase::Delete]);
    k.whole(r"D\Moved\app");
    assert!(engine::is_link(&k.p(r"C\data\app")));
    // the old path still works, and what is written through it lands on the other drive
    fs::write(k.p(r"C\data\app\new.txt"), b"new").unwrap();
    assert_eq!(fs::read(k.p(r"D\Moved\app\new.txt")).unwrap(), b"new");
    k.tidy();
    k.go(true, true, &NO, &mut |_| {}).unwrap();
    k.whole(r"C\data\app");
    assert_eq!(fs::read(k.p(r"C\data\app\new.txt")).unwrap(), b"new");
    assert!(!there(&k.p(r"D\Moved\app")));
    k.tidy();
}

#[test]
fn there_and_back_without_a_link() {
    let k = Disk::new("reloc-plain");
    k.go(false, false, &NO, &mut |_| {}).unwrap();
    k.whole(r"D\Moved\app");
    assert!(!there(&k.p(r"C\data\app")));
    k.go(true, false, &NO, &mut |_| {}).unwrap();
    k.whole(r"C\data\app");
    assert!(!there(&k.p(r"D\Moved\app")));
    k.tidy();
}

#[test]
fn stop_and_a_full_place_change_nothing() {
    for at in [Phase::Copy, Phase::Check] {
        let k = Disk::new("reloc-stop");
        let stop = AtomicBool::new(false);
        let r = k.go(false, true, &stop, &mut |p| {
            if p.phase == at {
                stop.store(true, Ordering::SeqCst);
            }
        });
        assert_eq!(r, Err(Fail::Stopped));
        k.whole(r"C\data\app");
        assert!(!there(&k.p(r"D\Moved\app")));
        k.tidy();
    }
    let k = Disk::new("reloc-taken");
    fs::create_dir_all(k.p(r"D\Moved\app")).unwrap();
    assert!(matches!(k.go(false, true, &NO, &mut |_| {}), Err(Fail::Failed(_))));
    k.whole(r"C\data\app");
    assert_eq!(free_name(&k.d, "app").unwrap(), r"D:\Moved\app 2");
    assert_eq!(free_name(&k.d, "other").unwrap(), r"D:\Moved\other");
    let o = Order { from: r"C:\data\app".into(), to: r"D:\Moved\x".into(), back: false, link: false };
    let r = run(&o, (&k.c, &k.d), None, &|| Some(1 << 30), false, &NO, &mut |_| {});
    assert!(matches!(r, Err(Fail::Failed(w)) if w.contains("放不下")));
}

#[test]
fn a_move_that_did_not_happen_leaves_no_empty_moved() {
    for at in [Phase::Copy, Phase::Check] {
        let k = Disk::new("reloc-home-stop");
        let stop = AtomicBool::new(false);
        let r = k.go(false, true, &stop, &mut |p| {
            if p.phase == at {
                stop.store(true, Ordering::SeqCst);
            }
        });
        assert_eq!(r, Err(Fail::Stopped));
        assert!(!there(&k.p(r"D\Moved")), "stopped in {at:?}");
    }
    let k = Disk::new("reloc-home-full");
    let o = Order { from: r"C:\data\app".into(), to: r"D:\Moved\app".into(), back: false, link: false };
    assert!(run(&o, (&k.c, &k.d), None, &|| Some(1), false, &NO, &mut |_| {}).is_err());
    assert!(!there(&k.p(r"D\Moved")));
    // one that was there before stays, empty or not
    fs::create_dir(k.p(r"D\Moved")).unwrap();
    assert!(run(&o, (&k.c, &k.d), None, &|| Some(1), false, &NO, &mut |_| {}).is_err());
    assert!(there(&k.p(r"D\Moved")));
    fs::write(k.p(r"D\Moved\mine.txt"), b"mine").unwrap();
    assert!(run(&o, (&k.c, &k.d), None, &|| Some(1), false, &NO, &mut |_| {}).is_err());
    assert_eq!(fs::read(k.p(r"D\Moved\mine.txt")).unwrap(), b"mine");
    k.whole(r"C\data\app");
}

/// Files written, changed and deleted after the copy are in the new place as they are at the swap.
#[test]
fn changes_during_the_copy_are_caught_up() {
    let k = Disk::new("reloc-live");
    let app = k.p(r"C\data\app");
    let mut once = true;
    k.go(false, false, &NO, &mut |p| {
        if p.phase == Phase::Copy && std::mem::take(&mut once) {
            fs::write(app.join("one.txt"), b"one, longer").unwrap();
            fs::remove_file(app.join("sub").join("zero")).unwrap();
            fs::create_dir(app.join("late")).unwrap();
            fs::write(app.join("late").join("x"), b"x").unwrap();
        }
    })
    .unwrap();
    let new = k.p(r"D\Moved\app");
    assert_eq!(fs::read(new.join("one.txt")).unwrap(), b"one, longer");
    assert_eq!(fs::read(new.join("late").join("x")).unwrap(), b"x");
    assert!(!there(&new.join("sub").join("zero")) && there(&new.join("sub").join("big.bin")));
    k.tidy();
}

/// A commit that fails (Windows refuses the new location) leaves the folder where it was.
#[test]
fn a_failed_commit_puts_everything_back() {
    let k = Disk::new("reloc-undo");
    fs::create_dir(k.p(r"D\Moved")).unwrap();
    let (src, dst) = (k.p(r"C\data\app"), k.p(r"D\Moved\app"));
    let undone = std::cell::Cell::new(false);
    let job = Job {
        src: &src,
        dst: &dst,
        replace_link: false,
        commit: Commit { make: &|| Err("no".into()), undo: &|| undone.set(true) },
        free: &|| None,
        owners: false,
    };
    assert_eq!(engine::relocate(&job, &NO, &mut |_| {}), Err(Fail::Failed("no".into())));
    assert!(undone.get());
    k.whole(r"C\data\app");
    assert!(!there(&dst));
    k.tidy();
}

/// The app went away at each step: the next run ends in the new place with nothing lost.
#[test]
fn interrupted_moves_are_picked_up() {
    let cut = |tag: &str, f: &dyn Fn(&Disk)| {
        let k = Disk::new(tag);
        fs::create_dir(k.p(r"D\Moved")).unwrap();
        f(&k);
        k.go(false, true, &NO, &mut |_| {}).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        k.whole(r"D\Moved\app");
        assert!(engine::is_link(&k.p(r"C\data\app")), "{tag}");
        k.tidy();
    };
    let (c, d) = (r"C\data\app", r"D\Moved\app");
    let dup = |k: &Disk, to: &Path| {
        for s in ["sub/empty", "sub"] {
            fs::create_dir_all(to.join(s)).unwrap();
        }
        for s in ["one.txt", "sub/big.bin", "sub/zero"] {
            fs::copy(k.p(c).join(s), to.join(s)).unwrap();
        }
    };
    cut("reloc-cut-copy", &|k| fs::create_dir(suffixed(&k.p(d), PART)).unwrap());
    cut("reloc-cut-frozen", &|k| {
        dup(k, &suffixed(&k.p(d), PART));
        fs::rename(k.p(c), suffixed(&k.p(c), OLD)).unwrap();
    });
    cut("reloc-cut-placed", &|k| {
        dup(k, &k.p(d));
        fs::rename(k.p(c), suffixed(&k.p(c), OLD)).unwrap();
    });
    cut("reloc-cut-linked", &|k| {
        dup(k, &k.p(d));
        fs::rename(k.p(c), suffixed(&k.p(c), OLD)).unwrap();
        sys::make_link(&k.p(c), &k.p(d)).unwrap();
    });
    cut("reloc-cut-deleting", &|k| {
        dup(k, &k.p(d));
        fs::rename(k.p(c), suffixed(&k.p(c), DEL)).unwrap();
        fs::remove_file(suffixed(&k.p(c), DEL).join("one.txt")).unwrap();
        sys::make_link(&k.p(c), &k.p(d)).unwrap();
    });
    cut("reloc-cut-remade", &|k| {
        fs::rename(k.p(c), suffixed(&k.p(c), OLD)).unwrap();
        fs::create_dir(k.p(c)).unwrap(); // some program made it again, empty
    });
    // the only copy there is never goes, whatever its name
    for (tag, left) in
        [("reloc-only-part", suffixed(Path::new(d), PART)), ("reloc-only-del", suffixed(Path::new(c), DEL))]
    {
        let k = Disk::new(tag);
        fs::create_dir(k.p(r"D\Moved")).unwrap();
        let left = k.p(&left.to_string_lossy());
        fs::rename(k.p(c), &left).unwrap();
        let home = |back| {
            let o = Order { from: r"C:\data\app".into(), to: r"D:\Moved\app".into(), back, link: true };
            half_way(&o, (&k.c, &k.d))
        };
        assert!(home(false), "{tag}");
        assert!(matches!(k.go(false, true, &NO, &mut |_| {}), Err(Fail::Failed(_))), "{tag}");
        assert_eq!(fs::read(left.join("one.txt")).unwrap(), b"one", "{tag}");
    }
    // a copy that isn't the same is never taken for a finished one
    let k = Disk::new("reloc-cut-other");
    dup(&k, &k.p(d));
    fs::write(k.p(d).join("one.txt"), b"two").unwrap();
    fs::rename(k.p(c), suffixed(&k.p(c), OLD)).unwrap();
    assert!(matches!(k.go(false, true, &NO, &mut |_| {}), Err(Fail::Failed(_))));
    assert!(there(&suffixed(&k.p(c), OLD)) && there(&k.p(d)));
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    #[test]
    fn attributes_times_links_and_permissions_come_along() {
        let k = Disk::new("reloc-look");
        let app = k.p(r"C\data\app");
        let out = k.p(r"C\outside");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("keep"), b"keep").unwrap();
        sys::make_link(&app.join("jump"), &out).unwrap();
        fs::write(app.join("one.txt:stream"), b"more").unwrap();
        fs::write(s(&app.join("sub")) + ":note", b"folder stream").unwrap();
        sys::make_link(&app.join("within"), &app.join("sub")).unwrap();
        fn s(p: &Path) -> String {
            crate::actions::shell_path(p)
        }
        let run = |cmd: &str, args: &[&str]| {
            assert!(std::process::Command::new(cmd).args(args).output().unwrap().status.success(), "{cmd} {args:?}");
        };
        run("attrib", &["+r", "+h", &s(&app.join("one.txt"))]);
        run("attrib", &["+r", &s(&app.join("sub"))]);
        run("icacls", &[&s(&app.join("sub")), "/grant", "*S-1-5-32-546:(OI)(CI)(RX)"]); // Guests
        let look = |p: &Path| {
            let m = fs::symlink_metadata(p).unwrap();
            (m.file_attributes() & 0x7, m.last_write_time(), m.creation_time())
        };
        let acl = |p: &Path| {
            let o = std::process::Command::new("icacls").arg(s(p)).output().unwrap();
            String::from_utf8_lossy(&o.stdout).matches("Guests").count()
        };
        let before = (look(&app.join("one.txt")), look(&app.join("sub")), look(&app));
        assert_eq!(acl(&app.join("sub").join("big.bin")), 1, "the grant is there to begin with");
        k.go(false, true, &NO, &mut |_| {}).unwrap();
        let new = k.p(r"D\Moved\app");
        assert_eq!((look(&new.join("one.txt")), look(&new.join("sub")), look(&new)), before);
        assert_eq!(fs::read(new.join("one.txt:stream")).unwrap(), b"more");
        assert_eq!(fs::read(s(&new.join("sub")) + ":note").unwrap(), b"folder stream");
        assert!(sys::points_to(&new.join("within"), &new.join("sub")), "a link into the folder follows it");
        assert!(sys::points_to(&new.join("jump"), &out) && out.join("keep").is_file());
        assert_eq!((acl(&new.join("sub")), acl(&new.join("sub").join("big.bin")), acl(&new)), (1, 1, 0));
        k.tidy();
        // read-only things don't stop the cleanup
        run("attrib", &["-r", "-h", &s(&new.join("one.txt"))]);
    }

    #[test]
    fn an_open_file_stops_it_before_anything_happens() {
        let k = Disk::new("reloc-open");
        let f = fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(k.p(r"C\data\app\one.txt")).unwrap();
        let r = k.go(false, true, &NO, &mut |_| {});
        assert!(matches!(&r, Err(Fail::Failed(w)) if w.contains("正开着") || w.contains("正用着")), "{r:?}");
        drop(f);
        k.whole(r"C\data\app");
        assert!(!there(&k.p(r"D\Moved\app")));
        k.tidy();
        // a handle that shows up only during the copy: the copy goes, the folder stays
        let mut f = None;
        let one = k.p(r"C\data\app\one.txt");
        let r = k.go(false, true, &NO, &mut |p| {
            if p.phase == Phase::Copy && f.is_none() {
                f = fs::OpenOptions::new().read(true).share_mode(0x1).open(&one).ok();
            }
        });
        assert!(matches!(r, Err(Fail::Failed(_))), "{r:?}");
        drop(f);
        k.whole(r"C\data\app");
        assert!(!there(&k.p(r"D\Moved\app")));
        k.tidy();
    }

    /// What times don't tell: a write through another name of the file, after the copy.
    #[test]
    fn a_write_that_left_no_trace_is_not_lost() {
        let k = Disk::new("reloc-quiet");
        let (one, twin) = (k.p(r"C\data\app\one.txt"), k.p(r"C\twin.txt"));
        fs::hard_link(&one, &twin).unwrap();
        let mut once = true;
        k.go(false, false, &NO, &mut |p| {
            if p.phase == Phase::Check && std::mem::take(&mut once) {
                let was = fs::metadata(&twin).unwrap().modified().unwrap();
                fs::write(&twin, b"two").unwrap();
                fs::File::options().write(true).open(&twin).unwrap().set_modified(was).unwrap();
            }
        })
        .unwrap();
        assert_eq!(fs::read(k.p(r"D\Moved\app\one.txt")).unwrap(), b"two");
        k.tidy();
    }

    /// A view of a file outlives its handle and doesn't stop the rename: the move does.
    #[test]
    fn a_mapped_file_stops_it() {
        use ::windows::Win32::Foundation::{CloseHandle, HANDLE};
        use ::windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE, PAGE_READWRITE,
        };
        use std::os::windows::io::AsRawHandle;
        let k = Disk::new("reloc-mapped");
        let mut view = None;
        let one = k.p(r"C\data\app\one.txt");
        let r = k.go(false, false, &NO, &mut |p| {
            if p.phase == Phase::Copy && view.is_none() {
                let f = fs::File::options().read(true).write(true).open(&one).unwrap();
                // SAFETY: a live handle; the view is unmapped below.
                unsafe {
                    let h = CreateFileMappingW(HANDLE(f.as_raw_handle()), None, PAGE_READWRITE, 0, 0, None).unwrap();
                    view = Some(MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, 0));
                    CloseHandle(h).unwrap();
                }
            }
        });
        assert!(matches!(r, Err(Fail::Failed(_))), "{r:?}");
        k.whole(r"C\data\app");
        k.tidy();
        // SAFETY: mapped above.
        unsafe { UnmapViewOfFile(view.unwrap()) }.unwrap();
        k.go(false, false, &NO, &mut |_| {}).unwrap();
        k.whole(r"D\Moved\app");
    }
}
