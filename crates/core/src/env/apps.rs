//! PKG, BUILD and VM tools that need more than a folder: package managers, Visual Studio and the Windows
//! SDK, Android SDK, JetBrains, the VS Code family, Docker Desktop, WSL.

use super::ctx::{json_str, kv, ver_key, Ctx, Found, Tool};
use super::lang::{data, product_info, scoop_roots, INSTALLER};
use super::pe::leading_version;
use super::sys::{file_name, join};
use super::Group;
use serde::Deserialize;

/// `二`, `三` … for the notes.
pub(crate) fn count_word(n: usize) -> String {
    match n {
        2 => "两".into(),
        3 => "三".into(),
        4 => "四".into(),
        n => n.to_string(),
    }
}

/// App Installer's package version → winget's (`1.27.350.0` → `1.12.350`: winget 1.x ships in App
/// Installer 1.(x+15)); only when winget.exe can't be read.
fn winget_version(pkg: &str) -> Option<String> {
    let mut it = pkg.split('.').map(str::parse::<u32>);
    let (major, minor, build) = (it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?);
    (major == 1 && minor >= 15).then(|| format!("1.{}.{build}", minor - 15))
}

pub fn winget(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("winget", "winget", Group::Pkg);
    t.exes = &["winget"];
    let alias = c.first("%LOCALAPPDATA%\\Microsoft\\WindowsApps\\winget.exe");
    let mut best: Option<(Vec<u64>, String, String)> = None;
    for root in c.expand("%ProgramFiles%\\WindowsApps") {
        for n in c.dirs(&root) {
            // Microsoft.DesktopAppInstaller_1.27.350.0_x64__8wekyb3d8bbwe (not the _neutral_ resource packages)
            let Some(rest) = n.strip_prefix("Microsoft.DesktopAppInstaller_") else { continue };
            let mut parts = rest.split('_');
            let (Some(ver), Some(arch)) = (parts.next(), parts.next()) else { continue };
            if !matches!(arch, "x64" | "arm64" | "x86") {
                continue;
            }
            let k = ver_key(ver);
            if best.as_ref().is_none_or(|b| k > b.0) {
                best = Some((k, ver.to_owned(), join(&root, &n)));
            }
        }
    }
    match best {
        Some((_, pkg, path)) => {
            // winget.exe's own version (App Installer 1.28+ carries winget's number); else from the package's
            let v = c.exe_version(&join(&path, "winget.exe")).or_else(|| winget_version(&pkg));
            t.ver(v.clone().unwrap_or(pkg), v, &path, "Windows");
        }
        None => {
            if let Some(a) = alias {
                t.ver("winget", None, &a, "Windows");
            }
        }
    }
    f.add(t);
}

pub fn scoop(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("scoop", "scoop", Group::Pkg);
    t.exes = &["scoop"];
    for root in scoop_roots(c) {
        let apps = join(&root, "apps");
        if !c.is_dir(&apps) {
            continue;
        }
        let log = c.read(&join(&apps, r"scoop\current\CHANGELOG.md")).unwrap_or_default();
        // `## [v0.5.3](https://…) - 2025-…`
        let v = log.lines().find_map(|l| l.strip_prefix("## [")).and_then(leading_version);
        t.ver(v.clone().unwrap_or_else(|| "scoop".into()), v, &apps, "scoop");
        data(c, &mut t, "scoop\\cache", &join(&root, "cache"));
        data(c, &mut t, "scoop\\persist", &join(&root, "persist"));
        f.claims.push(root);
    }
    f.add(t);
}

pub fn choco(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("choco", "Chocolatey", Group::Pkg);
    t.exes = &["choco"];
    for root in c.find("%ChocolateyInstall%|%ProgramData%\\chocolatey") {
        let v = c.exes_version(&root, &["choco.exe", r"bin\choco.exe"]);
        t.ver(v.clone().unwrap_or_else(|| "Chocolatey".into()), v, &root, INSTALLER);
    }
    f.add(t);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VsState {
    installation_path: Option<String>,
    installation_version: Option<String>,
    catalog_info: Option<VsCatalog>,
    product: Option<VsProduct>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VsCatalog {
    product_line_version: Option<String>,
}

#[derive(Deserialize)]
struct VsProduct {
    id: Option<String>,
}

/// `BuildTools` → `Build Tools`.
fn edition(id: &str) -> String {
    let e = id.rsplit('.').next().unwrap_or(id);
    match e {
        "BuildTools" => "Build Tools".into(),
        "TeamExplorer" => "Team Explorer".into(),
        e => e.to_owned(),
    }
}

/// VS major → product year (`18` → `2026`).
fn vs_year(major: u64) -> Option<&'static str> {
    Some(match major {
        15 => "2017",
        16 => "2019",
        17 => "2022",
        18 => "2026",
        _ => return None,
    })
}

pub fn visual_studio(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("vs", "Visual Studio", Group::Build);
    // installer's records: one state.json per installed product
    for inst in c.find("%ProgramData%\\Microsoft\\VisualStudio\\Packages\\_Instances\\*") {
        let Some(text) = c.read_cap(&join(&inst, "state.json"), 16 << 20) else { continue };
        let Ok(s) = serde_json::from_str::<VsState>(&text) else { continue };
        let Some(path) = s.installation_path.map(|p| super::sys::norm(&p)) else { continue };
        let ed = s.product.and_then(|p| p.id).map(|id| edition(&id)).unwrap_or_else(|| file_name(&path).to_owned());
        let year = s
            .catalog_info
            .and_then(|ci| ci.product_line_version)
            .or_else(|| vs_year(*ver_key(s.installation_version.as_deref().unwrap_or("")).first()?).map(str::to_owned));
        let label = year.map_or_else(|| ed.clone(), |y| format!("{ed} {y}"));
        t.ver(label, s.installation_version, &path, INSTALLER);
    }
    // no records: the usual folders (`…\Microsoft Visual Studio\2022\Community`, `…\18\Community`)
    for tpl in ["%ProgramFiles%\\Microsoft Visual Studio\\*\\*", "%ProgramFiles(x86)%\\Microsoft Visual Studio\\*\\*"] {
        for p in c.find(tpl) {
            let parent = super::sys::parent(&p);
            let y = file_name(&parent);
            let year = match y.parse::<u64>() {
                Ok(n) if n < 100 => vs_year(n).map(str::to_owned),
                Ok(_) => Some(y.to_owned()),
                Err(_) => continue,
            };
            if t.versions.iter().any(|v| v.path.eq_ignore_ascii_case(&p)) || !c.is_dir(&join(&p, "Common7")) {
                continue;
            }
            let ed = edition(file_name(&p));
            let v = c.exe_version(&join(&p, r"Common7\IDE\devenv.exe"));
            t.ver(year.map_or_else(|| ed.clone(), |y| format!("{ed} {y}")), v, &p, INSTALLER);
        }
    }
    let products = t.versions.len();
    // the newest product is the default (the SDK row never is)
    if let Some(d) = (0..products).max_by_key(|&i| ver_key(t.versions[i].version.as_deref().unwrap_or(""))) {
        t.versions[d].default = true;
    }
    if products >= 2 {
        t.note = Some(format!("装了{}套", count_word(products)));
    }
    for kits in c.find("%ProgramFiles(x86)%\\Windows Kits\\10") {
        let newest = c
            .dirs(&join(&kits, "Include"))
            .into_iter()
            .filter(|v| v.starts_with("10."))
            .max_by_key(|v| ver_key(v))
            .map(|v| v.strip_suffix(".0").unwrap_or(&v).to_owned());
        t.ver(newest.as_ref().map_or_else(|| "SDK".into(), |v| format!("SDK {v}")), newest, &kits, INSTALLER);
    }
    data(c, &mut t, "Package Cache", "%ProgramData%\\Package Cache");
    for p in [
        "%LOCALAPPDATA%\\Microsoft\\VisualStudio",
        "%APPDATA%\\Microsoft\\VisualStudio",
        "%ProgramData%\\Microsoft\\VisualStudio",
        "%LOCALAPPDATA%\\Temp\\VSFeedbackIntelliCodeLogs",
        "C:\\Microsoft",
    ] {
        f.claim(c, p);
    }
    f.add(t);
}

/// The SDK's parts shown as rows: (folder, label, versions are `android-N`).
const ANDROID_PARTS: &[(&str, &str)] = &[
    ("platforms", "platforms"),
    ("build-tools", "build-tools"),
    ("ndk", "ndk"),
    ("cmake", "cmake"),
    ("platform-tools", "platform-tools"),
    ("cmdline-tools", "cmdline-tools"),
    ("emulator", "emulator"),
    ("system-images", "system-images"),
];

pub fn android(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("android", "Android SDK", Group::Build);
    let mut roots: Vec<String> = Vec::new();
    for tpl in ["%ANDROID_HOME%", "%ANDROID_SDK_ROOT%", "%LOCALAPPDATA%\\Android\\Sdk", "C:\\Android\\android-sdk"] {
        for r in c.find(tpl) {
            if !roots.iter().any(|q| q.eq_ignore_ascii_case(&r)) {
                roots.push(r);
            }
        }
    }
    for root in &roots {
        for (dir, label) in ANDROID_PARTS {
            let p = join(root, dir);
            if !c.is_dir(&p) {
                continue;
            }
            // the newest of what is inside: `android-36` → 36, `36.1.0` → 36.1.0; system images stay plain
            let v = if *dir == "system-images" || *dir == "platform-tools" || *dir == "emulator" {
                None
            } else {
                c.dirs(&p)
                    .into_iter()
                    .filter_map(|n| {
                        let d = n.strip_prefix("android-").unwrap_or(&n);
                        d.starts_with(|ch: char| ch.is_ascii_digit()).then(|| d.to_owned())
                    })
                    .max_by_key(|v| ver_key(v))
            };
            t.ver(v.as_ref().map_or_else(|| label.to_string(), |v| format!("{label} {v}")), v, &p, "Android Studio");
        }
        if let Some(i) = t.versions.iter().position(|v| v.label.starts_with("platforms")) {
            t.versions[i].default = true;
        }
    }
    data(c, &mut t, ".android\\avd", "%ANDROID_AVD_HOME%|%ANDROID_USER_HOME%\\avd|~\\.android\\avd");
    for p in [
        "~\\.android",
        "%LOCALAPPDATA%\\Android",
        "%LOCALAPPDATA%\\Google\\AndroidStudio*",
        "%APPDATA%\\Google\\AndroidStudio*",
    ] {
        f.claim(c, p);
    }
    f.claims.extend(roots);
    // Android Studio itself
    for p in c.find("%ProgramFiles%\\Android\\Android Studio*") {
        if let Some((_, v)) = product_info(c, &p) {
            t.ver(format!("Android Studio {v}"), Some(v), &p, INSTALLER);
        }
    }
    f.add(t);
}

/// `IntelliJ IDEA` → `IDEA`; others as they are.
fn jb_short(name: &str) -> &str {
    name.strip_prefix("IntelliJ ").unwrap_or(name)
}

pub fn jetbrains(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("jetbrains", "JetBrains", Group::Build);
    for (tpl, by) in [
        ("%ProgramFiles%\\JetBrains\\*", INSTALLER),
        ("%LOCALAPPDATA%\\Programs\\*", "Toolbox"),
        ("%LOCALAPPDATA%\\JetBrains\\Toolbox\\apps\\*\\*\\*", "Toolbox"),
        ("%LOCALAPPDATA%\\JetBrains\\Toolbox\\apps\\*", "Toolbox"),
    ] {
        for p in c.find(tpl) {
            if let Some((name, v)) = product_info(c, &p) {
                if !name.contains("Android Studio") {
                    t.ver(format!("{} {v}", jb_short(&name)), Some(v), &p, by);
                }
            }
        }
    }
    data(c, &mut t, "Local\\JetBrains", "%LOCALAPPDATA%\\JetBrains");
    data(c, &mut t, "Roaming\\JetBrains", "%APPDATA%\\JetBrains");
    f.claim(c, "~\\.java");
    f.add(t);
}

/// (id, name, install folders, data folders (name, where)).
type Code = (&'static str, &'static str, &'static [&'static str], &'static [(&'static str, &'static str)]);

/// VS Code and its forks.
const CODES: &[Code] = &[
    (
        "vscode",
        "VS Code",
        &["%LOCALAPPDATA%\\Programs\\Microsoft VS Code", "%ProgramFiles%\\Microsoft VS Code"],
        &[("Roaming\\Code", "%APPDATA%\\Code"), (".vscode", "~\\.vscode")],
    ),
    (
        "cursor",
        "Cursor",
        &["%LOCALAPPDATA%\\Programs\\cursor", "%ProgramFiles%\\Cursor"],
        &[("Roaming\\Cursor", "%APPDATA%\\Cursor"), (".cursor", "~\\.cursor")],
    ),
];

pub fn codes(c: &Ctx, f: &mut Found) {
    for (id, name, installs, datas) in CODES {
        let mut t = Tool::new(id, name, Group::Build);
        for tpl in *installs {
            for p in c.find(tpl) {
                let v = c.read(&join(&p, r"resources\app\package.json")).and_then(|s| json_str(&s, "version"));
                t.ver(v.clone().unwrap_or_else(|| (*name).to_owned()), v, &p, INSTALLER);
            }
        }
        for (_, v, p) in super::lang::scoop_versions(c, if *id == "vscode" { "vscode" } else { id }) {
            t.ver(&v, Some(v.clone()), &p, "scoop");
        }
        for (dn, tpl) in *datas {
            data(c, &mut t, dn, tpl);
        }
        f.add(t);
    }
}

pub fn docker(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("docker", "Docker Desktop", Group::Vm);
    t.note = Some("vhdx 只增不减".into());
    for p in c.find("%ProgramFiles%\\Docker") {
        let v = c.exes_version(
            &p,
            &[r"Docker\Docker Desktop.exe", r"Docker\resources\bin\docker.exe", "docker.exe", "dockerd.exe"],
        );
        t.ver(v.clone().unwrap_or_else(|| "Docker".into()), v, &p, INSTALLER);
    }
    for (name, tpl) in [
        ("ext4.vhdx", "%LOCALAPPDATA%\\Docker\\wsl\\data\\ext4.vhdx"),
        ("docker_data.vhdx", "%LOCALAPPDATA%\\Docker\\wsl\\disk\\docker_data.vhdx"),
        ("main\\ext4.vhdx", "%LOCALAPPDATA%\\Docker\\wsl\\main\\ext4.vhdx"),
        ("ProgramData\\Docker", "%ProgramData%\\Docker"),
        ("ProgramData\\DockerDesktop", "%ProgramData%\\DockerDesktop"),
    ] {
        file_or_dir(c, &mut t, name, tpl);
    }
    for p in ["%LOCALAPPDATA%\\Docker", "%APPDATA%\\Docker", "%APPDATA%\\Docker Desktop", "~\\.docker"] {
        f.claim(c, p);
    }
    f.add(t);
}

/// Like `data`, for a file too (a virtual disk).
fn file_or_dir(c: &Ctx, t: &mut Tool, name: &str, tpl: &str) {
    for p in c.expand(tpl) {
        if c.exists(&p) {
            t.data.push(super::ctx::Data { name: name.to_owned(), path: p });
        }
    }
}

pub fn wsl(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("wsl", "WSL", Group::Vm);
    t.exes = &["wsl"];
    for p in c.find("%ProgramFiles%\\WSL") {
        let v = c.exe_version(&join(&p, "wsl.exe"));
        t.ver(v.clone().unwrap_or_else(|| "WSL".into()), v, &p, "Windows");
    }
    for d in c.sys.wsl() {
        // Docker Desktop's own distros are its data
        if d.name.to_ascii_lowercase().starts_with("docker-desktop") {
            continue;
        }
        let vhdx = join(&d.base, "ext4.vhdx");
        let p = if c.exists(&vhdx) { vhdx } else { d.base.clone() };
        if c.exists(&p) {
            t.data.push(super::ctx::Data { name: d.name.clone(), path: p });
        }
        f.claims.push(d.base.clone());
    }
    f.claim(c, "%LOCALAPPDATA%\\wsl");
    f.add(t);
}

/// `key=value` of a small file in `dir` (DBeaver's `.eclipseproduct`).
pub(crate) fn file_key(c: &Ctx, dir: &str, file: &str, key: &str) -> Option<String> {
    let s = c.read(&join(dir, file))?;
    if key.is_empty() {
        return s.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_owned);
    }
    kv(&s, key).or_else(|| json_str(&s, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(winget_version("1.27.350.0").as_deref(), Some("1.12.350"));
        assert_eq!(winget_version("2.0.0.0"), None);
        assert_eq!(edition("Microsoft.VisualStudio.Product.BuildTools"), "Build Tools");
        assert_eq!(edition("Microsoft.VisualStudio.Product.Enterprise"), "Enterprise");
        assert_eq!(jb_short("IntelliJ IDEA"), "IDEA");
        assert_eq!(count_word(2), "两");
    }
}
