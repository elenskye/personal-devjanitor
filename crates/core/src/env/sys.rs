//! The system view ENV detection reads through: where a Windows path is on disk, links, PATH, environment
//! variables, WSL distros and today's date. Real mode reads the machine (Windows registry, process env);
//! the sandbox has fixed tables over the fake drives; tests build their own.

use crate::mode::Mode;
use crate::paths::Paths;
use crate::sandbox::spec;
use std::collections::HashMap;
use std::path::PathBuf;

/// A WSL distro (HKCU\…\Lxss\{guid}).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    /// Its folder (holds `ext4.vhdx`).
    pub base: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sys {
    /// Fake drives: letter → folder standing for its root. `None`: Windows paths are real paths.
    pub(crate) roots: Option<Vec<(char, PathBuf)>>,
    /// Fake links (lower-case Windows path → target); real mode asks the file system.
    pub(crate) links: Vec<(String, String)>,
    /// PATH, in order, expanded.
    pub(crate) path: Vec<String>,
    /// Upper-case names.
    pub(crate) vars: HashMap<String, String>,
    pub(crate) wsl: Vec<Distro>,
    /// Days since 1970.
    pub(crate) today: i64,
    /// Places taken as known though nothing claims them (the sandbox's stand-in folders).
    pub(crate) known: Vec<String>,
}

/// Variables detection reads (beside the process's own ones): the registry has the current values when
/// the app was started before they were set.
const REG_VARS: &[&str] = &[
    "JAVA_HOME",
    "ANDROID_HOME",
    "ANDROID_SDK_ROOT",
    "ANDROID_USER_HOME",
    "ANDROID_AVD_HOME",
    "GOROOT",
    "GOPATH",
    "GOMODCACHE",
    "CONDA",
    "CONDA_PREFIX",
    "RUSTUP_HOME",
    "CARGO_HOME",
    "RUSTUP_TOOLCHAIN",
    "NVM_HOME",
    "NVM_SYMLINK",
    "FNM_DIR",
    "VOLTA_HOME",
    "SCOOP",
    "SCOOP_GLOBAL",
    "PYENV",
    "PYENV_ROOT",
    "UV_PYTHON_INSTALL_DIR",
    "PIPX_HOME",
    "DOTNET_ROOT",
    "NUGET_PACKAGES",
    "OLLAMA_MODELS",
    "HF_HOME",
    "HF_HUB_CACHE",
    "VCPKG_ROOT",
    "ChocolateyInstall",
    "BUN_INSTALL",
    "DENO_DIR",
];

impl Sys {
    pub fn for_mode(mode: Mode, paths: &Paths) -> Sys {
        match mode {
            Mode::Sandbox => Sys::sandbox(paths),
            Mode::Real => Sys::real(),
        }
    }

    /// The machine as it is now.
    pub fn real() -> Sys {
        let mut vars: HashMap<String, String> = std::env::vars().map(|(k, v)| (k.to_uppercase(), v)).collect();
        for k in REG_VARS {
            if let Some(v) = reg::user_or_machine_var(k) {
                vars.insert(k.to_uppercase(), expand(&v, &vars));
            }
        }
        let path = match reg::path() {
            Some(p) if !p.is_empty() => p,
            _ => vars.get("PATH").cloned().unwrap_or_default(),
        };
        let path = split_path(&expand(&path, &vars));
        let today = crate::now_ms().div_euclid(86_400_000);
        Sys { roots: None, links: Vec::new(), path, vars, wsl: reg::wsl(), today, known: Vec::new() }
    }

    /// What the machine's registry says is installed: (paths, names); see [`crate::clean::leftovers`].
    pub fn installed_programs() -> (Vec<String>, Vec<String>) {
        reg::installed()
    }

    /// File names (lower-case) of the packages Windows Installer still knows; none when unreadable.
    pub fn msi_packages() -> Option<Vec<String>> {
        reg::msi_packages()
    }

    /// The fake drives of the sandbox, a user `me` and the design's PATH (DEFAULT flags as in
    /// `design/src/r1/env-data.mjs`).
    pub fn sandbox(paths: &Paths) -> Sys {
        let roots = spec::DRIVES
            .iter()
            .filter_map(|d| {
                let l = d.letter.chars().next()?;
                Some((l, paths.sandbox_drive_root(d.letter)?))
            })
            .collect();
        Sys::fake(roots)
    }

    /// The sandbox's tables over the given fake roots.
    pub(crate) fn fake(roots: Vec<(char, PathBuf)>) -> Sys {
        let me = r"C:\Users\me";
        let vars: HashMap<String, String> = [
            ("USERPROFILE", me.to_owned()),
            ("LOCALAPPDATA", format!(r"{me}\AppData\Local")),
            ("APPDATA", format!(r"{me}\AppData\Roaming")),
            ("PROGRAMFILES", r"C:\Program Files".into()),
            ("PROGRAMFILES(X86)", r"C:\Program Files (x86)".into()),
            ("PROGRAMDATA", r"C:\ProgramData".into()),
            ("SYSTEMDRIVE", "C:".into()),
            ("SYSTEMROOT", r"C:\Windows".into()),
            ("JAVA_HOME", r"C:\Program Files\Eclipse Adoptium\jdk-25.0.1.8-hotspot".into()),
            ("NVM_HOME", format!(r"{me}\AppData\Roaming\nvm")),
            ("NVM_SYMLINK", r"C:\Program Files\nodejs".into()),
            ("ANDROID_HOME", format!(r"{me}\AppData\Local\Android\Sdk")),
            ("PYENV", format!(r"{me}\.pyenv\pyenv-win")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let path = [
            r"C:\Program Files\Eclipse Adoptium\jdk-25.0.1.8-hotspot\bin",
            r"C:\Windows\system32",
            r"C:\Windows",
            r"C:\Program Files\nodejs\",
            r"C:\Program Files\dotnet\",
            r"C:\Program Files\Go\bin",
            r"C:\Program Files\Git\cmd",
            r"C:\Program Files\GitHub CLI\",
            r"C:\Program Files\Docker\Docker\resources\bin",
            r"C:\Program Files\PostgreSQL\17\bin",
            r"C:\Users\me\AppData\Local\Programs\Python\Python313\Scripts\",
            r"C:\Users\me\AppData\Local\Programs\Python\Python313\",
            r"C:\Users\me\.pyenv\pyenv-win\bin",
            r"C:\Users\me\.pyenv\pyenv-win\shims",
            r"C:\Users\me\.cargo\bin",
            r"C:\Users\me\go\bin",
            r"C:\Users\me\.bun\bin",
            r"C:\Users\me\scoop\shims",
            r"C:\Users\me\AppData\Roaming\nvm",
            r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\bin",
            r"C:\Users\me\AppData\Local\Programs\Ollama",
            r"C:\Users\me\.local\bin",
            r"C:\Users\me\AppData\Local\Microsoft\WindowsApps",
        ]
        .iter()
        .map(|p| norm(p))
        .collect();
        // the design's "everything else" folders and the stand-in for NTFS metadata: not unknown folders
        let mut known = vec![r"C:\NTFS 元数据".to_owned()];
        for d in spec::DRIVES {
            if let Some((_, tree)) = spec::drive(d.letter) {
                tree.walk(&mut |n| {
                    if n.name == "其他" {
                        known.push(n.path.clone());
                    }
                });
            }
        }
        Sys {
            roots: Some(roots),
            links: vec![(r"c:\program files\nodejs".into(), format!(r"{me}\AppData\Roaming\nvm\v24.12.0"))],
            path,
            vars,
            wsl: vec![Distro { name: "Ubuntu-24.04".into(), base: format!(r"{me}\AppData\Local\Packages\Ubuntu") }],
            today: spec::days_from_civil(spec::TODAY.0, spec::TODAY.1, spec::TODAY.2),
            known,
        }
    }

    /// Where a Windows path (`C:\Users\me`) is on disk; `None` if its drive isn't there.
    pub fn local(&self, win: &str) -> Option<PathBuf> {
        let win = norm(win);
        let Some(roots) = &self.roots else {
            return cfg!(windows).then(|| PathBuf::from(if win.len() == 2 { format!("{win}\\") } else { win }));
        };
        let letter = win.chars().next()?.to_ascii_uppercase();
        let (_, root) = roots.iter().find(|(l, _)| l.eq_ignore_ascii_case(&letter))?;
        let mut p = root.clone();
        for seg in win.get(3..).unwrap_or("").split('\\').filter(|s| !s.is_empty()) {
            if seg == "." || seg == ".." {
                return None;
            }
            p.push(seg);
        }
        Some(p)
    }

    /// This machine, not the sandbox.
    pub(crate) fn is_real(&self) -> bool {
        self.roots.is_none()
    }

    /// The target of a symlink or junction at `win` (absolute Windows path), if it is one.
    pub fn link(&self, win: &str) -> Option<String> {
        let win = norm(win);
        if self.roots.is_some() {
            let low = win.to_lowercase();
            return self.links.iter().find(|(k, _)| *k == low).map(|(_, v)| v.clone());
        }
        let p = self.local(&win)?;
        if !std::fs::symlink_metadata(&p).ok()?.file_type().is_symlink() && !is_junction(&p) {
            return None;
        }
        let t = std::fs::read_link(&p).ok()?;
        let t = t.to_string_lossy();
        let t = t.strip_prefix(r"\\?\").unwrap_or(&t);
        if t.get(1..2) == Some(":") {
            Some(norm(t))
        } else {
            Some(norm(&join(&parent(&win), t)))
        }
    }

    pub fn path(&self) -> &[String] {
        &self.path
    }

    /// An environment variable (case-insensitive name), non-empty.
    pub fn var(&self, k: &str) -> Option<&str> {
        self.vars.get(&k.to_uppercase()).map(String::as_str).filter(|v| !v.trim().is_empty())
    }

    /// Variables whose name starts with `prefix` (upper-case), sorted by name.
    pub fn vars_with_prefix(&self, prefix: &str) -> Vec<(&str, &str)> {
        let mut v: Vec<(&str, &str)> = self
            .vars
            .iter()
            .filter(|(k, v)| k.starts_with(prefix) && !v.is_empty())
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        v.sort();
        v
    }

    pub fn wsl(&self) -> &[Distro] {
        &self.wsl
    }

    pub fn today(&self) -> i64 {
        self.today
    }

    pub fn known(&self) -> &[String] {
        &self.known
    }
}

#[cfg(windows)]
fn is_junction(p: &std::path::Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & 0x400 != 0)
}

#[cfg(not(windows))]
fn is_junction(_: &std::path::Path) -> bool {
    false
}

/// Folders of installed programs, and of what services and drivers run (lower-case).
pub fn program_places() -> (Vec<String>, Vec<String>) {
    let dir = |v: &String| {
        crate::clean::leftovers::value_dir(crate::clean::leftovers::expand_vars(v).trim().trim_start_matches(r"\??\"))
    };
    let services: Vec<String> = reg::services().iter().filter_map(dir).collect();
    let programs = reg::installed().0.iter().filter_map(dir).filter(|p| !services.contains(p)).collect();
    (programs, services)
}

/// `c:/a//b\` → `C:\a\b`; `\\?\` dropped; quotes trimmed.
pub fn norm(p: &str) -> String {
    let p = p.trim().trim_matches('"');
    let p = p.strip_prefix(r"\\?\").unwrap_or(p);
    let b = p.as_bytes();
    let (mut out, rest) = if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        (format!("{}:", (b[0] as char).to_ascii_uppercase()), &p[2..])
    } else {
        (String::new(), p)
    };
    for seg in rest.split(['\\', '/']).filter(|s| !s.is_empty()) {
        out.push('\\');
        out.push_str(seg);
    }
    out
}

pub fn join(a: &str, b: &str) -> String {
    let b = b.trim_start_matches(['\\', '/']);
    if b.is_empty() {
        norm(a)
    } else {
        norm(&format!("{a}\\{b}"))
    }
}

pub fn parent(p: &str) -> String {
    match p.rfind('\\') {
        Some(i) if i > 2 => p[..i].to_owned(),
        Some(_) => p[..2].to_owned(),
        None => p.to_owned(),
    }
}

pub fn file_name(p: &str) -> &str {
    p.rsplit('\\').next().unwrap_or(p)
}

/// `child` is `dir` or below it (case-insensitive).
pub fn within(child: &str, dir: &str) -> bool {
    let (c, d) = (child.as_bytes(), dir.as_bytes());
    c.len() >= d.len()
        && c[..d.len()].eq_ignore_ascii_case(d)
        && (c.len() == d.len() || c[d.len()] == b'\\' || d.last() == Some(&b'\\'))
}

/// `%NAME%` replaced from `vars` (upper-case keys); unknown names left as they are.
pub fn expand(s: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 && vars.contains_key(&after[..j].to_uppercase()) => {
                out.push_str(&vars[&after[..j].to_uppercase()]);
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// PATH entries, normalised, empties and repeats left out.
fn split_path(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in s.split(';').map(norm).filter(|p| p.len() >= 2) {
        if !out.iter().any(|q| q.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out
}

#[cfg(windows)]
pub(crate) mod reg {
    use super::Distro;
    use crate::win::from_wide;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, FILETIME, WIN32_ERROR,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY,
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, RRF_NOEXPAND, RRF_RT_REG_DWORD,
        RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    };

    const USER_ENV: &str = "Environment";
    const MACHINE_ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

    /// A string value (REG_SZ or REG_EXPAND_SZ, not expanded).
    pub fn string(root: HKEY, key: &str, name: &str) -> Option<String> {
        try_string(root, key, name).ok().flatten()
    }

    /// [`string`]; `Ok(None)`: there is none, `Err`: it can't be read.
    fn try_string(root: HKEY, key: &str, name: &str) -> Result<Option<String>, WIN32_ERROR> {
        let (k, n) = (HSTRING::from(key), HSTRING::from(name));
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let mut len = 0u32;
        // SAFETY: size query with null buffer; strings outlive the call.
        let r = unsafe { RegGetValueW(root, &k, &n, flags, None, None, Some(&mut len)) };
        if matches!(r, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Ok(None);
        }
        if r.is_err() || len > 1 << 20 {
            return Err(r);
        }
        if len < 2 {
            return Ok(None);
        }
        let mut buf = vec![0u16; len as usize / 2 + 1];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: `buf` holds `bytes` bytes.
        let r = unsafe { RegGetValueW(root, &k, &n, flags, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) };
        if r.is_err() {
            return Err(r);
        }
        Ok(Some(from_wide(&buf)).filter(|s| !s.is_empty()))
    }

    /// A REG_DWORD value.
    pub fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
        let (mut v, mut len) = (0u32, 4u32);
        // SAFETY: `v` holds `len` bytes; strings outlive the call.
        let r = unsafe {
            RegGetValueW(
                root,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut v).cast()),
                Some(&mut len),
            )
        };
        r.is_ok().then_some(v)
    }

    /// Names and bytes of `key`'s binary values.
    pub fn binary_values(root: HKEY, key: &str) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut k = HKEY::default();
        // SAFETY: `k` receives an opened handle, closed below.
        if unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut k) }.is_err() {
            return out;
        }
        let (mut name, mut data) = (vec![0u16; 16_384], vec![0u8; 4096]);
        for i in 0..MAX_KEYS {
            let (mut n, mut d, mut ty) = (name.len() as u32, data.len() as u32, 0u32);
            // SAFETY: `name` holds `n` UTF-16 units, `data` holds `d` bytes.
            let r = unsafe {
                RegEnumValueW(
                    k,
                    i,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut n,
                    None,
                    Some(&mut ty),
                    Some(data.as_mut_ptr()),
                    Some(&mut d),
                )
            };
            if r == ERROR_MORE_DATA {
                continue; // longer than any we want
            }
            if r.is_err() {
                break;
            }
            if ty == REG_BINARY.0 {
                out.push((String::from_utf16_lossy(&name[..n as usize]), data[..d as usize].to_vec()));
            }
        }
        // SAFETY: opened above.
        unsafe {
            let _ = RegCloseKey(k);
        }
        out
    }

    pub fn user_or_machine_var(name: &str) -> Option<String> {
        string(HKEY_CURRENT_USER, USER_ENV, name).or_else(|| string(HKEY_LOCAL_MACHINE, MACHINE_ENV, name))
    }

    /// Machine PATH, then the user's (as Windows builds a new process's PATH).
    pub fn path() -> Option<String> {
        let m = string(HKEY_LOCAL_MACHINE, MACHINE_ENV, "Path");
        let u = string(HKEY_CURRENT_USER, USER_ENV, "Path");
        match (m, u) {
            (None, None) => None,
            (m, u) => Some(format!("{};{}", m.unwrap_or_default(), u.unwrap_or_default())),
        }
    }

    pub fn wsl() -> Vec<Distro> {
        let mut out = Vec::new();
        let mut key = HKEY::default();
        // SAFETY: `key` receives an opened handle, closed below.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(LXSS), None, KEY_READ, &mut key) }.is_err() {
            return out;
        }
        for i in 0..256u32 {
            let mut name = [0u16; 128];
            let mut len = name.len() as u32;
            // SAFETY: `name` holds `len` UTF-16 units.
            let r = unsafe {
                RegEnumKeyExW(key, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None)
            };
            if r.is_err() {
                break;
            }
            let sub = format!(r"{LXSS}\{}", String::from_utf16_lossy(&name[..len as usize]));
            let (Some(n), Some(b)) =
                (string(HKEY_CURRENT_USER, &sub, "DistributionName"), string(HKEY_CURRENT_USER, &sub, "BasePath"))
            else {
                continue;
            };
            out.push(Distro { name: n, base: super::norm(&b) });
        }
        // SAFETY: opened above.
        unsafe {
            let _ = RegCloseKey(key);
        }
        out
    }

    /// When `key` was last written (FILETIME).
    pub fn written(root: HKEY, key: &str) -> Option<u64> {
        let (mut k, mut at) = (HKEY::default(), FILETIME::default());
        // SAFETY: the key is closed below; the out-pointer is to a live local.
        unsafe {
            RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut k).ok().ok()?;
            let r = RegQueryInfoKeyW(k, None, None, None, None, None, None, None, None, None, None, Some(&raw mut at));
            let _ = RegCloseKey(k);
            r.ok().ok()?;
        }
        Some(u64::from(at.dwHighDateTime) << 32 | u64::from(at.dwLowDateTime))
    }

    /// The names of `key`'s subkeys (at most [`MAX_KEYS`]), as far as they can be read.
    pub fn subkeys(root: HKEY, key: &str) -> Vec<String> {
        read_subkeys(root, key).0
    }

    /// All of `key`'s subkeys, none when there is no such key; `Err`: some can't be read.
    fn try_subkeys(root: HKEY, key: &str) -> Result<Vec<String>, WIN32_ERROR> {
        match read_subkeys(root, key) {
            (names, ERROR_NO_MORE_ITEMS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Ok(names),
            (_, e) => Err(e),
        }
    }

    const MAX_KEYS: u32 = 20_000;

    /// What was read, and what ended it (`ERROR_NO_MORE_ITEMS`: that was all).
    fn read_subkeys(root: HKEY, key: &str) -> (Vec<String>, WIN32_ERROR) {
        let mut out = Vec::new();
        let mut end = ERROR_MORE_DATA;
        let mut k = HKEY::default();
        // SAFETY: `k` receives an opened handle, closed below.
        let r = unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut k) };
        if r.is_err() {
            return (out, r);
        }
        for i in 0..MAX_KEYS {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: `name` holds `len` UTF-16 units.
            let r = unsafe {
                RegEnumKeyExW(k, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None)
            };
            if r.is_err() {
                end = r;
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        // SAFETY: opened above.
        unsafe {
            let _ = RegCloseKey(k);
        }
        (out, end)
    }

    pub const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    pub const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
    const APPX: &str =
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    const MSI_USERDATA: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";

    /// Every service's and driver's image, and what svchost loads for it, as written.
    pub fn services() -> Vec<String> {
        let mut out = Vec::new();
        for sub in subkeys(HKEY_LOCAL_MACHINE, SERVICES) {
            out.extend(string(HKEY_LOCAL_MACHINE, &format!(r"{SERVICES}\{sub}"), "ImagePath"));
            out.extend(string(HKEY_LOCAL_MACHINE, &format!(r"{SERVICES}\{sub}\Parameters"), "ServiceDll"));
        }
        out
    }

    /// What the machine says is installed: (paths, names). Paths: uninstall entries' install location,
    /// icon and uninstaller; services' images. Names: uninstall entries' names and publishers, Appx packages.
    pub fn installed() -> (Vec<String>, Vec<String>) {
        let (mut paths, mut names) = (Vec::new(), Vec::new());
        for (root, base) in
            [(HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_LOCAL_MACHINE, UNINSTALL_32), (HKEY_CURRENT_USER, UNINSTALL)]
        {
            for sub in subkeys(root, base) {
                let key = format!(r"{base}\{sub}");
                for v in ["InstallLocation", "DisplayIcon", "UninstallString", "QuietUninstallString"] {
                    paths.extend(string(root, &key, v));
                }
                for v in ["DisplayName", "Publisher"] {
                    names.extend(string(root, &key, v));
                }
                names.push(sub);
            }
        }
        paths.extend(services());
        names.extend(subkeys(HKEY_CURRENT_USER, APPX));
        (paths, names)
    }

    /// Lower-case file names of the packages and patches Windows Installer still knows (`LocalPackage`); none
    /// when anything there can't be read: a package missed here would pass for one nobody needs.
    pub fn msi_packages() -> Option<Vec<String>> {
        let mut out = Vec::new();
        for sid in try_subkeys(HKEY_LOCAL_MACHINE, MSI_USERDATA).ok()? {
            let products = format!(r"{MSI_USERDATA}\{sid}\Products");
            for p in try_subkeys(HKEY_LOCAL_MACHINE, &products).ok()? {
                let key = format!(r"{products}\{p}\InstallProperties");
                out.extend(try_string(HKEY_LOCAL_MACHINE, &key, "LocalPackage").ok()?);
            }
            let patches = format!(r"{MSI_USERDATA}\{sid}\Patches");
            for p in try_subkeys(HKEY_LOCAL_MACHINE, &patches).ok()? {
                out.extend(try_string(HKEY_LOCAL_MACHINE, &format!(r"{patches}\{p}"), "LocalPackage").ok()?);
            }
        }
        let out: Vec<String> = out
            .iter()
            .filter_map(|p| p.rsplit(['\\', '/']).next())
            .filter(|n| !n.is_empty())
            .map(str::to_lowercase)
            .collect();
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(not(windows))]
mod reg {
    use super::Distro;

    pub fn installed() -> (Vec<String>, Vec<String>) {
        (Vec::new(), Vec::new())
    }

    pub fn services() -> Vec<String> {
        Vec::new()
    }

    pub fn msi_packages() -> Option<Vec<String>> {
        None
    }

    pub fn user_or_machine_var(_: &str) -> Option<String> {
        None
    }

    pub fn path() -> Option<String> {
        None
    }

    pub fn wsl() -> Vec<Distro> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(norm(r"c:/Program Files//nodejs\"), r"C:\Program Files\nodejs");
        assert_eq!(norm(r"\\?\C:\x"), r"C:\x");
        assert_eq!(norm(r#""C:\a b""#), r"C:\a b");
        assert_eq!(norm("C:"), "C:");
        assert_eq!(join(r"C:\a", r"b\c"), r"C:\a\b\c");
        assert_eq!(parent(r"C:\a\b"), r"C:\a");
        assert_eq!(parent(r"C:\a"), "C:");
        assert!(within(r"C:\Users\me\x", r"c:\users\ME"));
        assert!(within(r"C:\Users\me", r"C:\Users\me"));
        assert!(!within(r"C:\Users\meow", r"C:\Users\me"));
        let vars: HashMap<String, String> = [("A".to_owned(), "x".to_owned())].into();
        assert_eq!(expand("%a%\\b;%nope%;100%", &vars), "x\\b;%nope%;100%");
        assert_eq!(split_path(r"C:\a;;c:\A\;D:\b"), vec![r"C:\a".to_owned(), r"D:\b".to_owned()]);
    }

    #[test]
    fn fake_mapping() {
        let s = Sys::fake(vec![('C', PathBuf::from("/x/C"))]);
        assert_eq!(s.local(r"C:\Users\me"), Some(PathBuf::from("/x/C/Users/me")));
        assert_eq!(s.local(r"D:\x"), None);
        assert_eq!(s.local(r"C:\a\..\b"), None);
        assert_eq!(s.link(r"C:\Program Files\NodeJS\").as_deref(), Some(r"C:\Users\me\AppData\Roaming\nvm\v24.12.0"));
        assert_eq!(s.var("localappdata"), Some(r"C:\Users\me\AppData\Local"));
        assert!(s.known().iter().any(|k| k == r"C:\Users\me\AppData\Roaming\其他"));
    }
}
