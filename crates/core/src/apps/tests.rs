use super::residue::{find, recycle, Around, Residue};
use super::run::{folder_gone, forget, installer_said, mark_hopeless, uninstall, Ctl, End, MsiFailure};
use super::*;
use crate::clean::leftovers::Installed;
use crate::mode::Mode;
use crate::paths::Paths;
use crate::testutil::TempDir;
use std::collections::HashMap;

fn entry(key: &str, name: &str, uninstall: &str) -> Entry {
    Entry {
        root: Root::Machine,
        key: key.into(),
        name: name.into(),
        publisher: None,
        version: None,
        location: None,
        icon: None,
        uninstall: uninstall.into(),
        msi: false,
        estimated: None,
        broken: false,
    }
}

fn place(e: &Entry, there: &[&str]) -> (Option<String>, bool) {
    place_by(e, there, true)
}

fn place_by(e: &Entry, there: &[&str], alone: bool) -> (Option<String>, bool) {
    folder(e, None, &|p| there.iter().any(|t| t.eq_ignore_ascii_case(p)), &|_| alone)
}

#[test]
fn uninstall_strings() {
    let s = |x: &str| split_command(x);
    assert_eq!(s(r#""C:\a b\u.exe" /allusers"#), (r"C:\a b\u.exe".into(), "/allusers".into()));
    assert_eq!(
        s(r"C:\Program Files\A.exe.d\Uninstall.exe"),
        (r"C:\Program Files\A.exe.d\Uninstall.exe".into(), "".into())
    );
    assert_eq!(
        s(r"E:\x y\OWUninstaller.exe --uninstall-app=a.exeb"),
        (r"E:\x y\OWUninstaller.exe".into(), "--uninstall-app=a.exeb".into())
    );
    assert_eq!(
        s(r#""C:\W\RunDll32.EXE" "C:\P F\NVI2.DLL",UninstallPackage Display.Driver"#),
        (r"C:\W\RunDll32.EXE".into(), r#""C:\P F\NVI2.DLL",UninstallPackage Display.Driver"#.into())
    );
    assert_eq!(s("MsiExec.exe /X{1}"), ("MsiExec.exe".into(), "/X{1}".into()));
    assert_eq!(s(r"C:\My App\remove me.cmd"), (r"C:\My App\remove me.cmd".into(), "".into()));
}

#[test]
fn plain_names() {
    for (a, b) in [
        ("WinRAR 5.91 (64 位)", "WinRAR"),
        ("PotPlayer-64 bit", "PotPlayer-64"),
        ("Python 3.13.0 (64-bit)", "Python"),
        ("Microsoft 365 - zh-cn", "Microsoft 365"),
        ("Radmin VPN 2.1.1", "Radmin VPN"),
        ("(x)", "(x)"),
        ("腾讯会议", "腾讯会议"),
    ] {
        assert_eq!(plain_name(a), b);
    }
}

#[test]
fn a_missing_uninstaller_is_broken_only_when_that_is_certain() {
    let there = |p: &str| match p {
        "C:" | "E:" | r"C:\a\u.exe" => Some(true),
        r"C:\locked\u.exe" => None,
        _ => Some(false),
    };
    let m = |s: &str| machine::missing(s, &there);
    assert!(m(r#""C:\gone\u.exe" /S"#) && m(r"C:\My App\Update.exe --uninstall"));
    assert!(!m(r"C:\a\u.exe"));
    assert!(!m(r"C:\locked\u.exe"), "unreadable isn't missing");
    assert!(!m(r"F:\x\u.exe"), "its drive isn't plugged in");
    assert!(!m(r"C:\Program Files\x y z"), "cut at a space: no program name");
    assert!(!m(r"C:\WINDOWS\SysWOW64\RunDll32.EXE x.dll") && !m("MsiExec.exe /X{1}"));
}

#[test]
fn folders() {
    // what the entry says, above its version folder
    let mut e = entry("WeMeet", "腾讯会议", r#""E:\S\WeMeet\3.45.3.407\WeMeetUninstall.exe""#);
    e.location = Some(r#""E:\S\WeMeet\3.45.3.407""#.into());
    assert_eq!(place(&e, &[r"E:\S\WeMeet", r"E:\S\WeMeet\3.45.3.407"]), (Some(r"E:\S\WeMeet".into()), true));
    // another version beside it: only its own
    assert_eq!(
        place_by(&e, &[r"E:\S\WeMeet", r"E:\S\WeMeet\3.45.3.407"], false),
        (Some(r"E:\S\WeMeet\3.45.3.407".into()), true)
    );
    let mut vs =
        entry("{1}", "Microsoft Visual Studio Installer", r#""C:\V\Microsoft Visual Studio\Installer\setup.exe" /u"#);
    assert_eq!(place_by(&vs, &[r"C:\V\Microsoft Visual Studio"], false).0, None);
    vs.location = Some(r"C:\V\Microsoft Visual Studio\Installer".into());
    let there = [r"C:\V\Microsoft Visual Studio", r"C:\V\Microsoft Visual Studio\Installer"];
    assert_eq!(place_by(&vs, &there, false).0.as_deref(), Some(there[1]));
    // from the uninstaller: only a folder with the app's name
    let e = entry("PotPlayer64", "PotPlayer-64 bit", r"E:\S\PotPlayer\uninstall.exe");
    assert_eq!(place(&e, &[r"E:\S\PotPlayer"]), (Some(r"E:\S\PotPlayer".into()), true));
    let e = entry("Overwolf_abc", "Control", r"E:\S\Thunderstore\overwolf\OWUninstaller.exe --uninstall-app=abc");
    assert_eq!(place(&e, &[r"E:\S\Thunderstore\overwolf"]).0, None);
    let e = entry("x", "Alienware OC", r#""C:\ProgramData\Package Cache\{1}\A.exe" /uninstall"#);
    assert_eq!(place(&e, &[r"C:\ProgramData\Package Cache\{1}"]).0, None);
    // a place of many programs is nobody's
    let mut e = entry("y", "Foo", "MsiExec.exe /X{1}");
    for shared in [
        r"C:\Program Files",
        r"C:\",
        r"C:\Users\me\AppData\Local\Programs",
        r"C:\Windows\Foo",
        r"D:\SteamLibrary\steamapps\common",
    ] {
        e.location = Some(shared.into());
        assert_eq!(place(&e, &[shared]).0, None, "{shared}");
    }
    // one folder below the drive's root with another name: listed, not certain
    e.location = Some(r"F:\Angry Birds\".into());
    assert_eq!(place(&e, &[r"F:\Angry Birds"]), (Some(r"F:\Angry Birds".into()), false));
}

#[test]
fn kinds() {
    let k = |name: &str, un: &str, dir: Option<&str>| kind_of(&entry("k", name, un), dir);
    assert_eq!(k("Microsoft Visual C++ 2013 Redistributable (x64) - 12.0.40664", "u.exe", None), Kind::Component);
    assert_eq!(k("NVIDIA 图形驱动程序 610.60", "u.exe", None), Kind::Component);
    assert_eq!(k("PlayStation(R) PC SDK Runtime", "u.exe", None), Kind::Component);
    assert_eq!(k("DriverHub", "u.exe", None), Kind::Desktop);
    assert_eq!(k("Driver San Francisco", "s.exe steam://uninstall/1", None), Kind::Game);
    assert_eq!(k("Valorant", "u.exe", Some(r"C:\Riot Games\VALORANT")), Kind::Game);
    assert_eq!(k("Epic Games Launcher", "u.exe", Some(r"C:\Program Files (x86)\Epic Games\Launcher")), Kind::Desktop);
}

#[test]
fn user_assist() {
    assert_eq!(machine::rot13(r"P:\Cebtenz Svyrf\k64.rkr"), r"C:\Program Files\x64.exe");
    let mut v = vec![0u8; 72];
    assert_eq!(machine::opened_at(&v), None);
    v[60..68].copy_from_slice(&134_000_000_000_000_000i64.to_le_bytes());
    assert_eq!(machine::opened_at(&v), Some(1_755_526_400_000));
    assert_eq!(machine::opened_at(&v[..64]), None);
}

#[test]
fn last_opened_goes_to_the_innermost_app() {
    let mut steam = entry("Steam", "Steam", r"E:\Steam\uninstall.exe");
    steam.location = Some(r"E:\Steam".into());
    let mut game = entry("Steam App 1", "赛博", r#""E:\Steam\steam.exe" steam://uninstall/1"#);
    game.publisher = Some("CD".into());
    let raw = Raw {
        entries: vec![steam, game, entry("WeChat", "微信", r"E:\x\u.exe")],
        packages: vec![Package {
            full_name: "A_1".into(),
            family: "A_fam".into(),
            name: "A".into(),
            ..Package::default()
        }],
        ids: HashMap::new(),
        opened: vec![
            (r"e:\steam\steam.exe".into(), 5),
            (r"e:\steam\uninstall.exe".into(), 99),
            (r"e:\steam\steamapps\common\cyber\bin\c.exe".into(), 7),
            (r"c:\start menu\wechat.lnk".into(), 11),
            ("a_fam!app".into(), 13),
        ],
        steam: [(
            "1".to_owned(),
            SteamGame { dir: r"E:\Steam\steamapps\common\Cyber".into(), bytes: Some(10), played: Some(3) },
        )]
        .into(),
    };
    let t = TempDir::new("apps-opened");
    std::fs::create_dir_all(t.path().join("Steam")).unwrap();
    let sys = Sys::fake(vec![('E', t.path().to_path_buf())]);
    let r = report(&raw, &sys, &[]);
    let at = |id: &str| r.apps.iter().find(|a| a.id == id).unwrap().opened;
    assert_eq!(
        (at("m:Steam"), at("m:Steam App 1"), at("m:WeChat"), at("s:A_1")),
        (Some(5), Some(7), Some(11), Some(13))
    );
    assert_eq!(r.unscanned, ["E:"]);
    assert!(serde_json::to_string(&r).unwrap().contains(r#""kind":"game""#));
}

#[test]
fn last_opened_by_app_id() {
    let at_dir = |key: &str, name: &str, dir: &str| {
        let mut e = entry(key, name, &format!(r"{dir}\uninstall.exe"));
        e.location = Some(dir.into());
        e
    };
    let office = r"E:\Office";
    let t = TempDir::new("apps-ids");
    for f in
        [r"Office\root\Office16\winword.exe", r"Office\root\Office16\onenote.exe", r"Office\root\Office16\excel.exe"]
    {
        let p = f.split('\\').fold(t.path().to_path_buf(), |p, s| p.join(s));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }
    for d in ["Chrome", "Note"] {
        std::fs::create_dir_all(t.path().join(d)).unwrap();
    }
    let sys = Sys::fake(vec![('E', t.path().to_path_buf())]);
    let opened = |ids: &[(&str, &str)], log: &[(&str, i64)]| {
        let raw = Raw {
            entries: vec![
                at_dir("O365", "Microsoft 365 - zh-cn", office),
                at_dir("OneNote", "Microsoft OneNote - zh-cn", office),
                at_dir("Chrome", "Google Chrome", r"E:\Chrome"),
                at_dir("Note", "Note", r"E:\Note"),
            ],
            opened: log.iter().map(|&(w, at)| (w.to_owned(), at)).collect(),
            ids: ids.iter().map(|&(a, b)| (a.to_owned(), b.to_owned())).collect(),
            ..Raw::default()
        };
        let r = report(&raw, &sys, &[]);
        ["m:O365", "m:OneNote", "m:Chrome", "m:Note"].map(|id| r.apps.iter().find(|a| a.id == id).unwrap().opened)
    };
    // what Start's list says
    let ids = [
        ("chrome", r"e:\chrome\chrome.exe"),
        ("microsoft.office.winword.exe.15", r"e:\office\root\office16\winword.exe"),
        ("microsoft.office.onenote.exe.15", r"e:\office\root\office16\onenote.exe"),
        ("manual", r"e:\note\readme.html"),
    ];
    let log =
        [("chrome", 4), ("microsoft.office.winword.exe.15", 7), ("microsoft.office.onenote.exe.15", 9), ("manual", 11)];
    assert_eq!(opened(&ids, &log), [Some(7), Some(9), Some(4), None]);
    // Office's ids without the list: the program in an app's folder; the suite's newest counts
    let log = [
        ("microsoft.office.winword.exe.15", 7),
        ("microsoft.office.excel.exe.15", 8),
        ("microsoft.office.powerpnt.exe.15", 30),
        ("microsoft.office.winword.exe.beta", 31),
        ("chrome", 4),
        ("visualstudio.1a2b", 5),
    ];
    // (`chrome` is also this entry's key: a name match without the list)
    assert_eq!(opened(&[], &log), [Some(8), None, Some(4), None]);
}

#[test]
fn steam_records() {
    let t = TempDir::new("apps-steam");
    let write = |rel: &str, text: &str| {
        let p = rel.split('\\').fold(t.path().to_path_buf(), |p, s| p.join(s));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        r"C\Steam\steamapps\libraryfolders.vdf",
        "\"libraryfolders\"\n{\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Lib\"\n\t}\n}\n",
    );
    write(
        r"D\Lib\steamapps\appmanifest_42.acf",
        "\"AppState\"\n{\n\t\"installdir\"\t\t\"Cyberpunk 2077\"\n\t\"LastPlayed\"\t\t\"1797173782\"\n\t\"SizeOnDisk\"\t\t\"88301438457\"\n}\n",
    );
    write(r"D\Lib\steamapps\appmanifest_43.acf", "\"installdir\"\t\"..\\\\..\\\\Windows\"\n");
    let sys = Sys::fake(vec![('C', t.path().join("C")), ('D', t.path().join("D"))]);
    let e =
        |id: &str| entry(&format!("Steam App {id}"), "g", &format!(r#""C:\Steam\steam.exe" steam://uninstall/{id}"#));
    let s = machine::steam(&[e("42"), e("43"), e("44"), entry("x", "x", "y.exe")], &sys);
    assert_eq!(s.len(), 1, "a folder name that leads elsewhere is not taken");
    let g = &s["42"];
    assert_eq!(g.dir, r"D:\Lib\steamapps\common\Cyberpunk 2077");
    assert_eq!((g.bytes, g.played), (Some(88_301_438_457), Some(1_797_173_782_000)));
}

// ---- the sandbox: the whole way ----

struct World {
    _t: TempDir,
    paths: Paths,
    sys: Sys,
}

impl World {
    fn new(tag: &str) -> World {
        let t = TempDir::new(tag);
        let paths = Paths::at(t.path(), Mode::Sandbox);
        crate::sandbox::materialise_all(&paths, crate::sandbox::DEFAULT_SCALE).unwrap();
        let sys = Sys::sandbox(&paths);
        World { _t: t, paths, sys }
    }

    fn apps(&self) -> Vec<App> {
        report(&Raw::sandbox(&self.paths), &self.sys, &[]).apps
    }

    fn app(&self, name: &str) -> App {
        self.apps().into_iter().find(|a| a.name.starts_with(name)).unwrap()
    }

    fn find(&self, app: &App, privacy: &[String]) -> Vec<Residue> {
        let others = Raw::sandbox(&self.paths).installed();
        find(app, &Around { paths: &self.paths, sys: &self.sys, others: &others, privacy })
    }

    fn there(&self, p: &str) -> bool {
        self.sys.local(p).unwrap().exists()
    }
}

#[test]
fn uninstall_then_its_leftovers() {
    let w = World::new("apps-run");
    let docker = w.app("Docker");
    assert_eq!(docker.path.as_deref(), Some(r"C:\Program Files\Docker"));
    assert!(w.find(&docker, &[]).iter().all(|r| !r.path.starts_with(r"C:\Program Files")), "still installed");
    assert_eq!(uninstall(&w.paths, &docker, None, &Ctl::default(), &mut |_| {}), End::Done);
    assert!(!w.there(r"C:\Program Files\Docker") && !w.apps().iter().any(|a| a.name == "Docker Desktop"));
    let mut left = w.find(&docker, &[]);
    left.sort_by(|a, b| a.path.cmp(&b.path));
    let seen: Vec<(&str, bool)> = left.iter().map(|r| (r.path.as_str(), r.sure)).collect();
    assert_eq!(seen, [(r"C:\ProgramData\Docker", true), (r"C:\Users\me\AppData\Local\Docker", true)]);
    // a privacy folder in one of them keeps it off the list
    assert_eq!(w.find(&docker, &[r"C:\ProgramData\Docker\x".into()]).len(), 1);
    // only what the search still finds moves
    let ids = [left[0].id.clone(), "c:\\windows".into()];
    let r = recycle(&w.paths, &left, &ids, None);
    assert!(r[0].is_ok() && r[1].as_ref().is_err_and(|e| e.code() == "gone"));
    assert!(!w.there(r"C:\ProgramData\Docker") && w.there(r"C:\Windows"));
    assert_eq!(w.find(&docker, &[]).len(), 1);
}

#[test]
fn an_own_folder_left_in_program_files() {
    let w = World::new("apps-pf");
    let pg = w.app("PostgreSQL");
    assert_eq!((pg.path.as_deref(), pg.sure), (Some(r"C:\Program Files\PostgreSQL"), true));
    uninstall(&w.paths, &pg, None, &Ctl::default(), &mut |_| {});
    let left = w.find(&pg, &[]);
    assert_eq!(left.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), [r"C:\Program Files\PostgreSQL"]);
    assert!(recycle(&w.paths, &left, &[left[0].id.clone()], None)[0].is_ok());
    assert!(!w.there(r"C:\Program Files\PostgreSQL") && w.there(r"C:\Program Files\Git"));
}

#[test]
fn only_like_it_is_not_checked() {
    let w = World::new("apps-like");
    // JetBrains is also PyCharm's: the folder of the version is like the name, no more
    let idea = w.app("IntelliJ");
    uninstall(&w.paths, &idea, None, &Ctl::default(), &mut |_| {});
    let left = w.find(&idea, &[]);
    let jb: Vec<_> = left.iter().filter(|r| r.path.contains("JetBrains")).map(|r| (r.path.as_str(), r.sure)).collect();
    assert_eq!(jb, [(r"C:\Users\me\AppData\Local\JetBrains\IntelliJIdea2025.3", false)]);
    let db = w.app("DBeaver");
    uninstall(&w.paths, &db, None, &Ctl::default(), &mut |_| {});
    let left = w.find(&db, &[]);
    assert_eq!(
        left.iter().map(|r| (r.path.as_str(), r.sure)).collect::<Vec<_>>(),
        [(r"C:\Users\me\AppData\Roaming\DBeaverData", false)]
    );
}

#[test]
fn kept_left_and_a_broken_entry() {
    let w = World::new("apps-broken");
    assert_eq!(uninstall(&w.paths, &w.app("PyCharm"), None, &Ctl::default(), &mut |_| {}), End::Kept);
    let ctl = Ctl::default();
    ctl.next.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(uninstall(&w.paths, &w.app("Git"), None, &ctl, &mut |_| {}), End::Left);
    let mut no = |_: &str| -> crate::Result<()> { panic!("the sandbox asks no administrator") };
    assert_eq!(forget(&w.paths, &w.app("Git"), &mut no).unwrap_err().code(), "refused");
    let slack = w.app("Slack");
    assert!(slack.broken);
    let file = forget(&w.paths, &slack, &mut no).unwrap();
    assert!(
        file.starts_with(w.paths.data_dir()) && std::fs::read_to_string(&file).unwrap().contains(r"Uninstall\slack]")
    );
    assert!(!w.apps().iter().any(|a| a.name == "Slack"));
    let left = w.find(&slack, &[]);
    assert_eq!(
        left.iter().map(|r| (r.path.as_str(), r.sure)).collect::<Vec<_>>(),
        [(r"C:\Users\me\AppData\Roaming\Slack", true)]
    );
    // its folder is still there: it may work without its uninstaller
    let mut git = w.app("Git");
    git.broken = true;
    super::sandbox::remove(&w.paths, &git.id).unwrap();
    let left = w.find(&git, &[]);
    assert!(left.iter().any(|r| r.path == r"C:\Program Files\Git") && left.iter().all(|r| !r.sure));
    assert_eq!(uninstall(&w.paths, &git, None, &Ctl::default(), &mut |_| panic!("started")), End::Done);
}

#[test]
fn a_failed_msi_without_its_folder_can_only_be_cleared() {
    let w = World::new("apps-msi");
    let planes = w.app("纸飞机");
    assert!(!planes.broken, "a missing folder alone says nothing: many of these uninstall fine");
    assert_eq!(uninstall(&w.paths, &planes, None, &Ctl::default(), &mut |_| {}), End::Installer(1603));
    assert!(folder_gone(&planes, &w.sys) && !folder_gone(&w.app("Git"), &w.sys));
    assert_eq!(installer_said(&planes, 1603, &w.sys), "Windows Installer 报错 1603，它的文件夹已经不在了");
    assert_eq!(installer_said(&w.app("Git"), 1618, &w.sys), "Windows Installer 报错 1618");

    let marked = |name: &str, code: u32| {
        let mut apps = vec![w.app(name)];
        let failed = [(apps[0].id.clone(), MsiFailure::new(&apps[0], code, &w.sys))].into();
        mark_hopeless(&mut apps, &failed, &w.sys);
        apps.remove(0)
    };
    let dead = marked("纸飞机", 1603);
    assert!(dead.broken && dead.msi_error == Some(1603));
    // another install running: try again later; a folder that is there: its installer may yet do it
    assert!(!marked("纸飞机", 1618).broken && !marked("Git", 1603).broken);
    assert!(marked("Git", 1605).broken, "not installed for Windows Installer: the entry is all there is");

    let mut no = |_: &str| -> crate::Result<()> { panic!("the sandbox asks no administrator") };
    assert_eq!(forget(&w.paths, &planes, &mut no).unwrap_err().code(), "refused");
    let file = forget(&w.paths, &dead, &mut no).unwrap();
    assert!(std::fs::read_to_string(file).unwrap().contains(r"WOW6432Node"));
    assert!(!w.apps().iter().any(|a| a.name == "纸飞机大战"));
}

#[test]
fn a_store_games_data_may_hold_saves() {
    let w = World::new("apps-saves");
    let mut a = w.app("WhatsApp");
    a.kind = Kind::Game;
    let How::Package { family, .. } = &a.how else { panic!() };
    let dir = w.sys.local(&package_data(&w.sys, family).unwrap()).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("save"), "x").unwrap();
    super::sandbox::remove(&w.paths, &a.id).unwrap();
    let left = w.find(&a, &[]);
    assert_eq!(left.iter().map(|r| (r.saves, r.sure)).collect::<Vec<_>>(), [(true, false)]);
}

#[test]
fn what_runs_or_is_shared_is_not_offered() {
    let w = World::new("apps-claims");
    let docker = w.app("Docker");
    uninstall(&w.paths, &docker, None, &Ctl::default(), &mut |_| {});
    let others =
        Installed::from_raw(&[r"C:\ProgramData\Docker\bin\agent.exe".into()], &["Docker Compose Helper".into()]);
    let left = find(&docker, &Around { paths: &w.paths, sys: &w.sys, others: &others, privacy: &[] });
    // one holds a running program; the other's name is also an installed program's
    assert_eq!(
        left.iter().map(|r| (r.path.as_str(), r.sure)).collect::<Vec<_>>(),
        [(r"C:\Users\me\AppData\Local\Docker", false)]
    );
}
