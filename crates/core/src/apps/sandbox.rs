//! The fake machine's apps, over the fake drives: what APPS lists in sandbox mode, and "uninstalling" them
//! (the folder goes from the fake drive, the id into `<data>\apps-removed.txt`).

use super::run::{Ctl, End};
use super::{App, Entry, How, Package, Raw, Root};
use crate::actions::Place;
use crate::error::{Error, Result};
use crate::paths::Paths;
use std::sync::atomic::Ordering;
use std::time::Duration;
use Root::{Machine, Machine32, User};

const REMOVED: &str = "apps-removed.txt";
const DAY: i64 = 86_400_000;

struct Fake {
    root: Root,
    key: &'static str,
    name: &'static str,
    publisher: &'static str,
    version: &'static str,
    dir: &'static str,
    uninstall: &'static str,
    /// Days before the sandbox's today; negative: no record.
    opened: i64,
}

#[rustfmt::skip]
const ENTRIES: &[Fake] = &[
    Fake { root: Machine, key: "Docker Desktop", name: "Docker Desktop", publisher: "Docker Inc.", version: "4.52.0", dir: r"C:\Program Files\Docker", uninstall: r#""C:\Program Files\Docker\Docker Desktop Installer.exe" uninstall"#, opened: 2 },
    Fake { root: Machine, key: "O365ProPlusRetail - zh-cn", name: "Microsoft 365 - zh-cn", publisher: "Microsoft Corporation", version: "16.0.19426", dir: r"C:\Program Files\Microsoft Office", uninstall: r#""C:\Program Files\Microsoft Office\OfficeClickToRun.exe""#, opened: 12 },
    Fake { root: Machine, key: "IntelliJ IDEA 2026.3", name: "IntelliJ IDEA 2026.3", publisher: "JetBrains s.r.o.", version: "263.1021", dir: r"C:\Program Files\JetBrains\IntelliJ IDEA 2026.3", uninstall: r"C:\Program Files\JetBrains\IntelliJ IDEA 2026.3\bin\Uninstall.exe", opened: 1 },
    Fake { root: Machine, key: "PyCharm 2025.2", name: "PyCharm 2025.2", publisher: "JetBrains s.r.o.", version: "252.2355", dir: r"C:\Program Files\JetBrains\PyCharm 2025.2", uninstall: r"C:\Program Files\JetBrains\PyCharm 2025.2\bin\Uninstall.exe", opened: 213 },
    Fake { root: User, key: "{771FD6B0-FA20-440A-A002-3B3BAC16DC50}_is1", name: "Microsoft Visual Studio Code (User)", publisher: "Microsoft Corporation", version: "1.107.0", dir: r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code", uninstall: r#""C:\Users\me\AppData\Local\Programs\Microsoft VS Code\unins000.exe""#, opened: 0 },
    Fake { root: User, key: "{44E83376-CE68-45EB-8FC1-393500EB558C}_is1", name: "Ollama version 0.13.2", publisher: "Ollama", version: "0.13.2", dir: r"C:\Users\me\AppData\Local\Programs\Ollama", uninstall: r#""C:\Users\me\AppData\Local\Programs\Ollama\unins000.exe""#, opened: 96 },
    Fake { root: Machine, key: "PostgreSQL 17", name: "PostgreSQL 17", publisher: "PostgreSQL Global Development Group", version: "17.6", dir: r"C:\Program Files\PostgreSQL\17", uninstall: r#""C:\Program Files\PostgreSQL\17\uninstall-postgresql.exe""#, opened: 154 },
    Fake { root: Machine, key: "DBeaver", name: "DBeaver 25.3.0", publisher: "DBeaver Corp", version: "25.3.0", dir: r"C:\Program Files\DBeaver", uninstall: r#""C:\Program Files\DBeaver\Uninstall.exe" /allusers"#, opened: 31 },
    Fake { root: Machine, key: "Git_is1", name: "Git", publisher: "The Git Development Community", version: "2.52.0", dir: r"C:\Program Files\Git", uninstall: r#""C:\Program Files\Git\unins000.exe""#, opened: 4 },
    Fake { root: Machine, key: "{6E9AC4D2-0D50-4C2A-8A30-0F52D9A6A1C7}", name: "GitHub CLI", publisher: "GitHub, Inc.", version: "2.83.2", dir: r"C:\Program Files\GitHub CLI", uninstall: "MsiExec.exe /X{6E9AC4D2-0D50-4C2A-8A30-0F52D9A6A1C7}", opened: -1 },
    Fake { root: Machine, key: "{A9C0B2C3-7C1F-4B57-9F0E-0B1D7B6E4F21}", name: "Go Programming Language amd64 go1.27.3", publisher: "https://go.dev", version: "1.27.3", dir: r"C:\Program Files\Go", uninstall: "MsiExec.exe /I{A9C0B2C3-7C1F-4B57-9F0E-0B1D7B6E4F21}", opened: -1 },
    Fake { root: Machine, key: "Steam App 990001", name: "星港物语", publisher: "Pomelo Games", version: "", dir: r"D:\Games\SteamLibrary", uninstall: r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/990001"#, opened: 187 },
    Fake { root: Machine32, key: "{C4E1F7A2-5B38-4D9C-9E21-7A0B6D3F8C15}", name: "纸飞机大战", publisher: "Pomelo Games", version: "1.2.0", dir: r"D:\Games\Paper Planes", uninstall: "MsiExec.exe /X{C4E1F7A2-5B38-4D9C-9E21-7A0B6D3F8C15}", opened: 512 },
    Fake { root: User, key: "slack", name: "Slack", publisher: "Slack Technologies Inc.", version: "4.47.65", dir: "", uninstall: r#""C:\Users\me\AppData\Local\slack\Update.exe" --uninstall"#, opened: 260 },
    Fake { root: Machine32, key: "{3adf39a6-d5fc-4685-86b5-94f1f3cfec5c}", name: "Microsoft Visual C++ v14 Redistributable (x64) - 14.52.37025", publisher: "Microsoft Corporation", version: "14.52.37025", dir: "", uninstall: r#""C:\ProgramData\Package Cache\{3adf39a6-d5fc-4685-86b5-94f1f3cfec5c}\VC_redist.x64.exe" /uninstall"#, opened: -1 },
    Fake { root: Machine32, key: "{bd40e761-3e88-4202-9b53-26c6bed3d467}", name: "Microsoft Windows Desktop Runtime - 10.0.0 (x64)", publisher: "Microsoft Corporation", version: "10.0.0", dir: "", uninstall: r#""C:\ProgramData\Package Cache\{bd40e761-3e88-4202-9b53-26c6bed3d467}\windowsdesktop-runtime-10.0.0-win-x64.exe" /uninstall"#, opened: -1 },
    Fake { root: Machine, key: "{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}_Display.Driver", name: "NVIDIA 图形驱动程序 610.60", publisher: "NVIDIA Corporation", version: "610.60", dir: "", uninstall: r#""C:\WINDOWS\SysWOW64\RunDll32.EXE" "C:\Program Files\NVIDIA Corporation\Installer2\InstallerCore\NVI2.DLL",UninstallPackage Display.Driver"#, opened: -1 },
];

/// Its uninstaller is gone.
const BROKEN: &str = "slack";
/// Windows Installer fails on it (1603): its folder is gone.
const NO_WAY_OUT: &str = "纸飞机大战";

/// (package name, shown name, publisher, comes with Windows, opened days ago)
#[rustfmt::skip]
const PACKAGES: &[(&str, &str, &str, bool, i64)] = &[
    ("5319275A.WhatsAppDesktop", "WhatsApp", "WhatsApp Inc.", false, 45),
    ("Microsoft.WindowsCalculator", "计算器", "Microsoft Corporation", true, 8),
    ("Microsoft.ZuneMusic", "媒体播放器", "Microsoft Corporation", true, -1),
];

pub fn removed(paths: &Paths) -> Vec<String> {
    let t = std::fs::read_to_string(paths.data_dir().join(REMOVED)).unwrap_or_default();
    t.lines().map(str::to_owned).collect()
}

/// Notes that the app is gone.
pub fn remove(paths: &Paths, id: &str) -> Result<()> {
    let file = paths.data_dir().join(REMOVED);
    let mut all = removed(paths);
    all.push(id.to_owned());
    std::fs::write(&file, all.join("\n")).map_err(|e| Error::io(&file, e))
}

impl Raw {
    pub fn sandbox(paths: &Paths) -> Raw {
        let gone = removed(paths);
        let today = crate::sandbox::today_ms();
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let mut raw = Raw::default();
        for e in ENTRIES.iter().filter(|e| !gone.contains(&super::entry_id(e.root, e.key))) {
            if e.opened >= 0 {
                let what = match e.dir {
                    "" => format!(r"c:\start menu\programs\{}.lnk", e.name.to_lowercase()),
                    d => format!(r"{}\app.exe", d.to_lowercase()),
                };
                raw.opened.push((what, today - e.opened * DAY));
            }
            raw.entries.push(Entry {
                root: e.root,
                key: e.key.into(),
                name: e.name.into(),
                publisher: some(e.publisher),
                version: some(e.version),
                location: some(e.dir),
                icon: None,
                uninstall: e.uninstall.into(),
                msi: e.uninstall.starts_with("MsiExec"),
                estimated: e.dir.is_empty().then_some(24 << 20),
                broken: e.key == BROKEN,
            });
        }
        for &(id, name, publisher, builtin, opened) in PACKAGES {
            let full_name = format!("{id}_1.0.0.0_x64__sandbox");
            if gone.contains(&format!("s:{full_name}")) {
                continue;
            }
            let family = format!("{id}_sandbox");
            if opened >= 0 {
                raw.opened.push((format!("{}!app", family.to_lowercase()), today - opened * DAY));
            }
            raw.packages.push(Package {
                full_name,
                family,
                name: name.into(),
                publisher: some(publisher),
                version: some("1.0.0.0"),
                path: None,
                builtin,
                game: false,
            });
        }
        raw
    }
}

/// A moment's work, then the app's folder is gone from the fake drive. PyCharm's "window" is closed without
/// uninstalling; PostgreSQL leaves its folder behind; the paper planes' msiexec fails.
pub fn uninstall(paths: &Paths, app: &App, ctl: &Ctl) -> End {
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 150 }));
        if ctl.next.load(Ordering::SeqCst) || ctl.stop.load(Ordering::SeqCst) {
            return End::Left;
        }
    }
    if app.name.starts_with("PyCharm") {
        return End::Kept;
    }
    if app.name == NO_WAY_OUT {
        return End::Installer(1603);
    }
    let done = (|| -> Result<()> {
        if let (How::Entry { .. }, Some(dir)) = (&app.how, &app.path) {
            let letter = dir.chars().next().unwrap_or('C');
            let local = Place::new(paths, letter)?.path_of(dir.get(3..).unwrap_or(""))?;
            if !app.name.starts_with("PostgreSQL") && dir.len() > 3 && local.is_dir() {
                std::fs::remove_dir_all(&local).map_err(|e| Error::io(&local, e))?;
            }
        }
        remove(paths, &app.id)
    })();
    done.map_or_else(|e| End::Failed(e.to_string()), |()| End::Done)
}
