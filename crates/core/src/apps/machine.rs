//! The machine behind APPS: the registry, the Store's packages, UserAssist, Steam's records; starting an
//! uninstaller, removing a package, taking a dead uninstall entry out. Read-only but for the last three.

use super::{split_command, steam_id, Entry, Raw, SteamGame};
use crate::env::sys::{file_name, join, norm, parent, Sys};
use std::collections::HashMap;

/// A running process: (pid, parent pid, lower-case exe name).
pub type Proc = (u32, u32, String);

/// The process [`launch`] started, with our handle on it.
pub struct Child {
    pub pid: u32,
    #[cfg(windows)]
    process: std::os::windows::io::OwnedHandle,
}

impl Raw {
    /// The machine as it is now (empty off Windows).
    pub fn real(sys: &Sys) -> Raw {
        #[cfg(windows)]
        {
            let entries = win::entries(sys);
            let steam = steam(&entries, sys);
            let opened = win::opened();
            let ids = win::app_ids(&opened);
            Raw { entries, packages: win::packages(), opened, ids, steam }
        }
        #[cfg(not(windows))]
        {
            let _ = sys;
            Raw::default()
        }
    }
}

/// The values of `"key"  "value"` lines in Valve's text format, in order (nesting ignored).
fn vdf<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |l| {
        let mut q = l.trim().splitn(5, '"');
        let (_, k, _, v) = (q.next()?, q.next()?, q.next()?, q.next()?);
        k.eq_ignore_ascii_case(key).then(|| v.replace(r"\\", r"\"))
    })
}

/// Steam's games on record: its libraries' `appmanifest_<id>.acf` (folder, size, last played).
pub fn steam(entries: &[Entry], sys: &Sys) -> HashMap<String, SteamGame> {
    let read = |p: &str| sys.local(p).and_then(|l| std::fs::read_to_string(l).ok());
    let mut out = HashMap::new();
    let games: Vec<(&Entry, &str)> = entries.iter().filter_map(|e| Some((e, steam_id(e)?))).collect();
    let mut homes: Vec<String> = Vec::new();
    for (e, _) in &games {
        let home = parent(&norm(&split_command(&e.uninstall).0));
        if !homes.iter().any(|h| h.eq_ignore_ascii_case(&home)) {
            homes.push(home);
        }
    }
    let mut libs = homes.clone();
    for h in &homes {
        if let Some(t) = read(&join(h, r"steamapps\libraryfolders.vdf")) {
            libs.extend(vdf(&t, "path").map(|p| norm(&p)));
        }
    }
    for (_, id) in games {
        for lib in &libs {
            let Some(t) = read(&join(lib, &format!(r"steamapps\appmanifest_{id}.acf"))) else { continue };
            let Some(dir) = vdf(&t, "installdir").next().filter(|d| !d.is_empty() && !d.contains(['\\', '/'])) else {
                continue;
            };
            let number = |k: &str| vdf(&t, k).next().and_then(|v| v.parse::<i64>().ok()).filter(|&n| n > 0);
            let game = SteamGame {
                dir: join(lib, &format!(r"steamapps\common\{dir}")),
                bytes: number("SizeOnDisk").map(|n| n as u64),
                played: number("LastPlayed").map(|s| s * 1000),
            };
            out.insert(id.to_owned(), game);
            break;
        }
    }
    out
}

/// UserAssist's value names are ROT13.
pub fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a' + 13) % 26) + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A' + 13) % 26) + b'A') as char,
            c => c,
        })
        .collect()
}

/// When the program was last opened, from a UserAssist value (FILETIME at byte 60), as unix ms.
pub fn opened_at(data: &[u8]) -> Option<i64> {
    let t = i64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
    let ms = t / 10_000 - 11_644_473_600_000;
    (ms > 0).then_some(ms)
}

/// Whether the uninstaller a command names is missing though its drive is there. `None`: can't tell.
pub fn missing(uninstall: &str, there: &dyn Fn(&str) -> Option<bool>) -> bool {
    let exe = norm(&split_command(uninstall).0);
    let low = exe.to_lowercase();
    let file = file_name(&low);
    if exe.as_bytes().get(1) != Some(&b':')
        || low.get(2..).is_some_and(|r| r.starts_with(r"\windows\"))
        || ![".exe", ".cmd", ".bat"].iter().any(|e| file.ends_with(e))
    {
        return false;
    }
    there(&exe[..2]) == Some(true) && there(&exe) == Some(false)
}

#[cfg(windows)]
pub use win::{forget_user, launch, package_there, procs, registered, remove_package};

#[cfg(not(windows))]
mod other {
    use super::Proc;
    use crate::apps::Root;
    use crate::error::{Error, Result};

    fn none<T>() -> Result<T> {
        Err(Error::Unsupported("uninstalling is Windows only".into()))
    }

    pub fn launch(_: &str, _: &str, _: Option<isize>) -> Result<Option<super::Child>> {
        none()
    }
    pub fn procs() -> Vec<Proc> {
        Vec::new()
    }
    impl super::Child {
        pub fn exit_code(&self) -> Option<u32> {
            None
        }
    }
    pub fn registered(_: Root, _: &str) -> bool {
        false
    }
    pub fn package_there(_: &str) -> bool {
        false
    }
    pub fn remove_package(_: &str) -> Result<()> {
        none()
    }
    pub fn forget_user(_: &str) -> Result<()> {
        none()
    }
}
#[cfg(not(windows))]
pub use other::*;

#[cfg(windows)]
mod win {
    use super::{missing, opened_at, rot13, Child, Proc};
    use crate::actions::win::{sta, wide};
    use crate::apps::{Entry, Package, Root};
    use crate::env::sys::{expand, reg, Sys};
    use crate::error::{Error, Result};
    use std::collections::HashMap;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
    use windows::ApplicationModel::PackageSignatureKind;
    use windows::Management::Deployment::PackageManager;
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND, PROPERTYKEY};
    use windows::Win32::System::ApplicationInstallationAndServicing::{MsiQueryProductStateW, INSTALLSTATE_UNKNOWN};
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessId};
    use windows::Win32::UI::Shell::{
        FOLDERID_AppsFolder, IShellItem2, SHCreateItemInKnownFolder, SHGetKnownFolderPath, ShellExecuteExW,
        KF_FLAG_DEFAULT, KF_FLAG_DONT_VERIFY, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn base(root: Root) -> (HKEY, &'static str) {
        match root {
            Root::Machine => (HKEY_LOCAL_MACHINE, reg::UNINSTALL),
            Root::Machine32 => (HKEY_LOCAL_MACHINE, reg::UNINSTALL_32),
            Root::User => (HKEY_CURRENT_USER, reg::UNINSTALL),
        }
    }

    fn is_guid(s: &str) -> bool {
        s.len() == 38
            && s.starts_with('{')
            && s.ends_with('}')
            && s[1..37].bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
    }

    /// Something is at `p`; `None` when that can't be told.
    fn there(p: &str) -> Option<bool> {
        let p = if p.len() == 2 { format!("{p}\\") } else { p.to_owned() };
        match std::fs::symlink_metadata(p) {
            Ok(_) => Some(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        }
    }

    /// The uninstall entries Windows offers to uninstall.
    pub fn entries(sys: &Sys) -> Vec<Entry> {
        let mut out = Vec::new();
        for root in Root::ALL {
            let (hive, base) = base(root);
            for key in reg::subkeys(hive, base) {
                out.extend(entry(sys, root, &key));
            }
        }
        out
    }

    pub fn entry(sys: &Sys, root: Root, key: &str) -> Option<Entry> {
        let (hive, base) = base(root);
        let path = format!(r"{base}\{key}");
        let text = |v: &str| reg::string(hive, &path, v).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let file = |v: &str| text(v).map(|s| expand(&s, &sys.vars));
        let on = |v: &str| reg::dword(hive, &path, v) == Some(1);
        let name = text("DisplayName")?;
        if on("SystemComponent") || on("NoRemove") || text("ParentKeyName").is_some() {
            return None;
        }
        if text("ReleaseType").is_some_and(|t| ["Update", "Hotfix", "Security Update", "ServicePack"].contains(&&*t)) {
            return None;
        }
        let uninstall = file("UninstallString");
        let msi = is_guid(key)
            && (on("WindowsInstaller")
                || uninstall.as_ref().is_some_and(|u| {
                    let u = u.to_lowercase();
                    u.contains("msiexec") && u.contains(&key.to_lowercase())
                }));
        if uninstall.is_none() && !msi {
            return None;
        }
        let uninstall = uninstall.unwrap_or_default();
        let broken = if msi {
            // SAFETY: the string is NUL-terminated and outlives the call.
            unsafe { MsiQueryProductStateW(&HSTRING::from(key)) == INSTALLSTATE_UNKNOWN }
        } else {
            missing(&uninstall, &there)
        };
        Some(Entry {
            root,
            key: key.to_owned(),
            name,
            publisher: text("Publisher"),
            version: text("DisplayVersion"),
            location: file("InstallLocation"),
            icon: file("DisplayIcon"),
            uninstall,
            msi,
            estimated: reg::dword(hive, &path, "EstimatedSize").filter(|&k| k > 0).map(|k| u64::from(k) * 1024),
            broken,
        })
    }

    /// The entry is still there (a key left without its values isn't).
    pub fn registered(root: Root, key: &str) -> bool {
        let (hive, base) = base(root);
        let path = format!(r"{base}\{key}");
        reg::string(hive, &path, "DisplayName").is_some() || reg::string(hive, &path, "UninstallString").is_some()
    }

    /// Microsoft's publisher ids: what comes with Windows.
    const MICROSOFT: [&str; 2] = ["8wekyb3d8bbwe", "cw5n1h2txyewy"];
    /// Windows doesn't offer to uninstall these (its Store, Security, languages, the runtimes of others).
    const KEEP: &[&str] = &[
        "Microsoft.WindowsStore",
        "Microsoft.StorePurchaseApp",
        "Microsoft.SecHealthUI",
        "Microsoft.DesktopAppInstaller",
        "Microsoft.Winget.Source",
        "Microsoft.LanguageExperiencePack",
        "Microsoft.Ink.Handwriting",
        "Microsoft.MicrosoftEdge",
        "Microsoft.WidgetsPlatformRuntime",
        "Microsoft.ApplicationCompatibilityEnhancements",
        "MicrosoftCorporationII.WinAppRuntime",
    ];

    /// The user's Store packages, without frameworks, resources and what belongs to Windows itself.
    pub fn packages() -> Vec<Package> {
        let mut out = Vec::new();
        let Ok(list) = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new())) else {
            return out;
        };
        for p in list {
            let Ok(id) = p.Id() else { continue };
            let (Ok(full), Ok(family), Ok(name)) = (id.FullName(), id.FamilyName(), id.Name()) else { continue };
            let (full, family, name) = (full.to_string_lossy(), family.to_string_lossy(), name.to_string_lossy());
            let yes = |r: windows::core::Result<bool>| r.unwrap_or(false);
            if yes(p.IsFramework()) || yes(p.IsResourcePackage()) || yes(p.IsOptional()) || yes(p.IsBundle()) {
                continue;
            }
            let kind = p.SignatureKind().unwrap_or(PackageSignatureKind::System);
            if kind == PackageSignatureKind::System || KEEP.iter().any(|k| name.starts_with(k)) {
                continue;
            }
            let shown = p.GetAppListEntries().and_then(|l| l.Size()).unwrap_or(0) > 0;
            // a desktop program's own companion package goes with that program
            if !shown && kind != PackageSignatureKind::Store {
                continue;
            }
            let text = |r: windows::core::Result<HSTRING>| {
                r.ok().map(|s| s.to_string_lossy()).filter(|s| !s.trim().is_empty() && !s.starts_with("ms-resource:"))
            };
            let path = text(p.InstalledPath());
            let game = path.as_deref().is_some_and(|d| std::path::Path::new(d).join("MicrosoftGame.config").is_file());
            let version = id.Version().ok().map(|v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision));
            out.push(Package {
                name: text(p.DisplayName()).unwrap_or_else(|| name.rsplit('.').next().unwrap_or(&name).to_owned()),
                publisher: text(p.PublisherDisplayName()),
                version,
                path,
                builtin: !game && (!shown || MICROSOFT.iter().any(|m| family.ends_with(m))),
                game,
                full_name: full,
                family,
            });
        }
        out
    }

    pub fn package_there(full_name: &str) -> bool {
        let found = PackageManager::new()
            .and_then(|m| m.FindPackageByUserSecurityIdPackageFullName(&HSTRING::new(), &HSTRING::from(full_name)));
        found.is_ok()
    }

    /// Removes a Store app for this user (no window: the Store has none for it).
    pub fn remove_package(full_name: &str) -> Result<()> {
        let fail = |m: String| Error::io(full_name, std::io::Error::other(m));
        let op = PackageManager::new()
            .and_then(|m| m.RemovePackageAsync(&HSTRING::from(full_name)))
            .map_err(|e| fail(e.message()))?;
        match op.join() {
            Ok(r) => match r.ErrorText().map(|t| t.to_string_lossy()) {
                Ok(t) if !t.trim().is_empty() => Err(fail(t)),
                _ => Ok(()),
            },
            Err(e) => {
                let why = op.GetResults().and_then(|r| r.ErrorText()).map(|t| t.to_string_lossy()).unwrap_or_default();
                Err(fail(if why.trim().is_empty() { e.message() } else { why }))
            }
        }
    }

    const USER_ASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";

    /// What Explorer noted as opened: (lower-case path, shortcut or app id, unix ms).
    pub fn opened() -> Vec<(String, i64)> {
        let mut out = Vec::new();
        for guid in reg::subkeys(HKEY_CURRENT_USER, USER_ASSIST) {
            for (name, data) in reg::binary_values(HKEY_CURRENT_USER, &format!(r"{USER_ASSIST}\{guid}\Count")) {
                let Some(at) = opened_at(&data) else { continue };
                let name = rot13(&name);
                let name = match name.get(..38).filter(|g| is_guid(g)) {
                    Some(g) => known_folder(g).map_or(name.clone(), |d| format!("{d}{}", &name[38..])),
                    None => name,
                };
                out.push((name.to_lowercase(), at));
            }
        }
        out
    }

    fn known_folder(guid: &str) -> Option<String> {
        let id = GUID::try_from(&guid[1..37]).ok()?;
        // SAFETY: the string is the call's own, handed to us.
        unsafe { owned(SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None).ok()?) }
    }

    /// A string the shell allocated for us, copied and freed.
    ///
    /// # Safety
    /// `p` is NUL-terminated, from `CoTaskMemAlloc`, and not used again.
    unsafe fn owned(p: PWSTR) -> Option<String> {
        // SAFETY: the caller's word.
        unsafe {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }

    /// `System.Link.TargetParsingPath`: what a shortcut starts.
    const LINK_TARGET: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

    /// What the app ids among `opened` start, as Start's list of apps has it (`shell:AppsFolder`, made of the
    /// Start menu's shortcuts and their `System.AppUserModel.ID`): app id → path, both lower-case. An id Start
    /// doesn't list is left out. Asked one by one: reading the whole list takes seconds.
    pub fn app_ids(opened: &[(String, i64)]) -> HashMap<String, String> {
        let ids: Vec<String> =
            opened.iter().map(|(what, _)| what).filter(|w| !w.contains(['\\', '!'])).cloned().collect();
        sta("app ids", move || {
            let mut out = HashMap::new();
            for id in ids {
                // SAFETY: COM is initialised on this thread; the shell's string goes to `owned`, once.
                let target = unsafe {
                    SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, &HSTRING::from(&id))
                        .and_then(|item: IShellItem2| item.GetString(&LINK_TARGET))
                        .ok()
                        .and_then(|p| owned(p))
                };
                if let Some(target) = target {
                    out.insert(id, target.to_lowercase());
                }
            }
            Ok(out)
        })
        .unwrap_or_default()
    }

    impl Child {
        /// What it ended with; `None` while it runs.
        pub fn exit_code(&self) -> Option<u32> {
            const STILL_ACTIVE: u32 = 259;
            let mut code = STILL_ACTIVE;
            // SAFETY: a process handle we own; `code` is a live local.
            unsafe { GetExitCodeProcess(HANDLE(self.process.as_raw_handle()), &raw mut code) }.ok()?;
            (code != STILL_ACTIVE).then_some(code)
        }
    }

    /// Starts an uninstaller the way Windows' own list does: its own window, its own UAC prompt. None when
    /// another program took the request over. The user refusing is [`Error::UacDenied`].
    pub fn launch(exe: &str, args: &str, owner: Option<isize>) -> Result<Option<Child>> {
        let (exe, args) = (expand_real(exe), args.to_owned());
        sta("uninstall", move || {
            let dir = std::path::Path::new(&exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let (file, params, dir) = (wide(&exe), wide(&args), wide(&dir));
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                hwnd: HWND(owner.unwrap_or(0) as *mut _),
                lpFile: PCWSTR(file.as_ptr()),
                lpParameters: PCWSTR(params.as_ptr()),
                lpDirectory: if dir.len() > 1 { PCWSTR(dir.as_ptr()) } else { PCWSTR::null() },
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            // SAFETY: `info` is fully initialised with its size; the strings outlive the call.
            match unsafe { ShellExecuteExW(&raw mut info) } {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Err(Error::UacDenied),
                Err(e) => return Err(Error::io(&exe, std::io::Error::other(e.message()))),
            }
            if info.hProcess.is_invalid() {
                return Ok(None);
            }
            // SAFETY: the handle is ours (SEE_MASK_NOCLOSEPROCESS): `OwnedHandle` closes it.
            let (pid, process) =
                unsafe { (GetProcessId(info.hProcess), OwnedHandle::from_raw_handle(info.hProcess.0)) };
            Ok((pid != 0).then_some(Child { pid, process }))
        })
    }

    fn expand_real(s: &str) -> String {
        let vars = std::env::vars().map(|(k, v)| (k.to_uppercase(), v)).collect();
        expand(s, &vars)
    }

    pub fn procs() -> Vec<Proc> {
        struct Snap(HANDLE);
        impl Drop for Snap {
            fn drop(&mut self) {
                // SAFETY: a handle we opened and own.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
        // SAFETY: plain Win32 call.
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
        let snap = Snap(snap);
        let mut out = Vec::new();
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        // SAFETY: `e` is sized; the snapshot handle is live.
        let mut ok = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
        while ok {
            let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..end]).to_lowercase();
            out.push((e.th32ProcessID, e.th32ParentProcessID, name));
            // SAFETY: as above.
            ok = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
        }
        out
    }

    /// Deletes this user's uninstall entry `key` (one subkey's name, nothing else).
    pub fn forget_user(key: &str) -> Result<()> {
        if key.is_empty() || key.contains(['\\', '/']) {
            return Err(Error::Refused(format!("not a key name: {key:?}")));
        }
        let path = format!(r"{}\{key}", reg::UNINSTALL);
        // SAFETY: the string is NUL-terminated and outlives the call.
        let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&path)) };
        r.ok().map_err(|e| Error::io(&path, std::io::Error::other(e.message())))
    }
}
