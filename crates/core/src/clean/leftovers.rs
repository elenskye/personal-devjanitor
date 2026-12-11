//! LEFTOVERS: app folders no installed program refers to any more (`list_leftovers`). Candidates are the
//! folders right below `AppData\Local`, `Roaming`, `LocalLow`, `ProgramData`, `Program Files` and
//! `Program Files (x86)`; one is claimed (not listed) when an installed program, service, Appx package,
//! Start-menu entry, running process, PATH entry or cleaning rule points into it or shares its name.
//! Listed: unclaimed, at least [`MIN_BYTES`], nothing in it changed for [`IDLE_DAYS`]. Program Files
//! folders are protected: size only.

use super::rules::{Base, Find, Group, RULES};
use super::{expand, find_below, Scope, DAY_MS};
use crate::mode::Mode;
use crate::scan::engine::full_path;
use crate::scan::labels::Labels;
use crate::scan::query::filetime_ms;
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MIN_BYTES: u64 = 20 * 1024 * 1024;
pub const IDLE_DAYS: u32 = 30;

/// What is installed, as far as leftovers go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// Lower-case folders something installed lives in or runs from (`c:\program files\foo`).
    pub paths: Vec<String>,
    /// Normalized names ([`norm`]) of programs, publishers and packages.
    pub names: Vec<String>,
    /// Lower-case file names of the packages Windows Installer still knows; none: unknown (then no
    /// `Windows\Installer` file counts as orphaned).
    pub msi: Option<HashSet<String>>,
}

/// Names that never tell anything apart (a folder called `Cache` is not claimed by "… Cache Cleaner").
const STOP_WORDS: &[&str] = &[
    "cache",
    "caches",
    "data",
    "temp",
    "user",
    "users",
    "files",
    "file",
    "update",
    "updates",
    "updater",
    "logs",
    "local",
    "roaming",
    "program",
    "programs",
    "common",
    "shared",
    "apps",
    "software",
    "windows",
    "microsoft",
    "corporation",
    "service",
    "services",
    "tools",
    "helper",
    "setup",
    "install",
    "installer",
    "desktop",
    "client",
    "studio",
    "launcher",
    "plugin",
    "plugins",
    "config",
    "settings",
    "backup",
    "storage",
];

/// Folders Windows (or every machine) has: never leftovers.
const ALWAYS: &[&str] = &[
    "microsoft",
    "packages",
    "temp",
    "programs",
    "comms",
    "connecteddevicesplatform",
    "d3dscache",
    "crashdumps",
    "packagemanagement",
    "publishers",
    "virtualstore",
    "placeholdertilelogofolder",
    "windowsapps",
    "modifiablewindowsapps",
    "common files",
    "internet explorer",
    "reference assemblies",
    "msbuild",
    "uninstall information",
    "package cache",
    "packagecache",
    "usoshared",
    "usoprivate",
    "ssh",
    "softwaredistribution",
    "peernetworking",
    "history",
    "fontcache",
    "sysreset",
    "microsoft.net",
    "dotnet",
    "windows sidebar",
    "windows nt",
    "windowspowershell",
    "application data",
    "desktop",
    "documents",
    "start menu",
    "templates",
    "regid.1991-06.com.microsoft",
    "devjanitor",
    "com.elenskye.devjanitor",
];

/// One leftover folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftover {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    /// Unix ms of the newest file inside.
    pub modified: i64,
    pub idle_days: u32,
    pub drive_id: String,
    pub node_id: NodeId,
    /// Below Program Files: size only, no button.
    pub protected: bool,
}

/// Lower-case letters and digits (and CJK), nothing else: `Visual Studio Code` → `visualstudiocode`.
pub fn norm(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(c))
        .collect()
}

/// The folder a registry path value names: `"C:\a\b.exe" --x`, `C:\a\b.exe,0`, `C:\a\` → `c:\a`.
/// None for `MsiExec.exe /X{…}`-like values and anything without a drive.
pub fn value_dir(v: &str) -> Option<String> {
    let v = v.trim();
    let v = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => {
            let low = v.to_lowercase();
            match low.find(".exe") {
                Some(i) => &v[..i + 4],
                None => v.split(',').next().unwrap_or(v),
            }
        }
    };
    let v = v.split(',').next().unwrap_or(v).trim().replace('/', "\\").to_lowercase();
    let v = v.trim_end_matches('\\');
    let b = v.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return None;
    }
    let last = v.rsplit('\\').next().unwrap_or("");
    let dir =
        if last.contains('.') && [".exe", ".dll", ".ico", ".bat", ".cmd", ".msi"].iter().any(|e| last.ends_with(e)) {
            v.rsplit_once('\\').map_or(v, |(d, _)| d)
        } else {
            v
        };
    (dir.len() > 3).then(|| dir.to_owned())
}

impl Installed {
    /// From raw registry values and process images.
    pub fn from_raw(paths: &[String], names: &[String], msi: Option<Vec<String>>) -> Installed {
        let mut p: Vec<String> = paths
            .iter()
            .filter_map(|x| value_dir(&expand_vars(x)))
            .filter(|d| !d.contains(r":\windows\") && !d.ends_with(r":\windows"))
            .collect();
        p.sort_unstable();
        p.dedup();
        let mut n: Vec<String> = Vec::new();
        for x in names {
            // Appx: `Publisher.Product_1.2.3_x64__hash` → the whole id and each dotted part
            let id = x.split('_').next().unwrap_or(x);
            n.push(norm(id));
            if id.contains('.') && !id.contains(' ') {
                // dotted parts: only telling ones (`WindowsTerminal`, not `Core` / `NET`)
                n.extend(id.split('.').map(norm).filter(|x| x.len() >= 5 && !STOP_WORDS.contains(&x.as_str())));
            }
        }
        n.retain(|x| x.chars().count() >= 3);
        n.sort_unstable();
        n.dedup();
        Installed { paths: p, names: n, msi: msi.map(|m| m.into_iter().collect()) }
    }

    /// The machine (registry, running processes, PATH) or the sandbox's table.
    fn read(mode: Mode) -> Installed {
        match mode {
            Mode::Sandbox => Installed::sandbox(),
            Mode::Real => {
                let (mut paths, names) = crate::env::sys::Sys::installed_programs();
                let snap = super::inuse::Snapshot::take(Mode::Real);
                paths.extend(snap.procs.into_iter().map(|p| p.image));
                paths.extend(crate::env::sys::Sys::real().path().iter().cloned());
                Installed::from_raw(&paths, &names, crate::env::sys::Sys::msi_packages())
            }
        }
    }

    /// Read at most every 30 s (the page and the Agent ask often; the registry walk takes a moment).
    pub fn now(mode: Mode) -> Arc<Installed> {
        static CACHE: Mutex<Option<(Mode, Instant, Arc<Installed>)>> = Mutex::new(None);
        let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((m, at, i)) = c.as_ref() {
            if *m == mode && at.elapsed() < Duration::from_secs(30) {
                return i.clone();
            }
        }
        let i = Arc::new(Installed::read(mode));
        *c = Some((mode, Instant::now(), i.clone()));
        i
    }

    /// The sandbox: everything on the fake drives is installed but Slack (left behind in `Roaming`).
    pub fn sandbox() -> Installed {
        let names = [
            "Visual Studio Code",
            "Discord Inc.",
            "Docker Desktop",
            "Google Chrome",
            "JetBrains s.r.o.",
            "Microsoft Edge",
            "Python 3.13",
            "Ollama",
            "Android Studio",
            "NVM for Windows",
            "DBeaver",
            "GitHub CLI",
            "Eclipse Adoptium",
            "Go Programming Language",
            "PostgreSQL 17",
            "Git",
            "WSL",
            "Windows Kits",
            "npm",
            "Microsoft Office",
        ];
        // the design's "其他" (other) groups and two-letter folders stand for installed things too
        let paths = [
            r"C:\Users\me\AppData\Local\其他",
            r"C:\Users\me\AppData\Roaming\其他",
            r"C:\ProgramData\其他",
            r"C:\Program Files\其他",
            r"C:\Program Files (x86)\其他",
            r"C:\Program Files\Go",
        ];
        Installed::from_raw(&paths.map(String::from), &names.map(String::from), Some(Vec::new()))
    }

    /// Whether something installed claims the folder `full` (lower-case full path) named `name`.
    pub fn claims(&self, full: &str, name: &str) -> bool {
        let full = full.trim_end_matches('\\');
        if self.paths.iter().any(|p| p == full || p.strip_prefix(full).is_some_and(|r| r.starts_with('\\'))) {
            return true;
        }
        let n = norm(name);
        if n.chars().count() >= 3
            && self.names.iter().any(|k| k.contains(&n) || (k.chars().count() >= 5 && n.contains(k.as_str())))
        {
            return true;
        }
        // a vendor or product word of the folder's name in an installed name
        let low = name.to_lowercase();
        low.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4 && !w.bytes().all(|b| b.is_ascii_digit()) && !STOP_WORDS.contains(w))
            .any(|w| self.names.iter().any(|k| k.contains(w)))
    }
}

/// `%ProgramFiles%\x` → `C:\Program Files\x` (the process's variables); unknown ones stay.
fn expand_vars(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) => {
                let var = &after[..j];
                match std::env::var(var) {
                    Ok(v) if !var.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(var);
                        out.push('%');
                    }
                }
                rest = &after[j + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Unix ms of the newest file below `id` (the folder's own time if it holds none).
fn newest(tree: &Tree, id: NodeId) -> i64 {
    let mut best = 0;
    let mut stack = vec![id];
    while let Some(x) = stack.pop() {
        for &k in tree.children(x) {
            let n = tree.node(k);
            if n.is_dir {
                stack.push(k);
            } else {
                best = best.max(n.modified);
            }
        }
    }
    filetime_ms(if best > 0 { best } else { tree.node(id).modified })
}

/// Names below the Start menus (shortcuts without `.lnk`, their folders), normalized.
fn start_menu(tree: &Tree, scope: &Scope) -> Vec<String> {
    let mut roots = Vec::new();
    if scope.is_system() {
        roots.extend(find_below(tree, 0, r"ProgramData\Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(p) = scope.profile().and_then(|p| find_below(tree, 0, p)) {
        roots.extend(find_below(tree, p, r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs"));
    }
    let mut out = Vec::new();
    let mut stack: Vec<(NodeId, u8)> = roots.into_iter().map(|r| (r, 0)).collect();
    while let Some((x, depth)) = stack.pop() {
        for &k in tree.children(x) {
            let name = tree.name(k);
            let stem = name.rsplit_once('.').filter(|(_, e)| ["lnk", "url"].contains(&e.to_lowercase().as_str()));
            out.push(norm(stem.map_or(name, |(s, _)| s)));
            if tree.node(k).is_dir && depth < 2 {
                stack.push((k, depth + 1));
            }
        }
    }
    out.retain(|x| x.chars().count() >= 3);
    out
}

/// The leftovers on the drive, largest first.
pub fn leftovers(tree: &Tree, labels: &Labels, scope: &Scope, installed: &Installed, drive_id: &str) -> Vec<Leftover> {
    if tree.is_empty() || labels.private(0) {
        return Vec::new();
    }
    let mut known = installed.clone();
    known.names.extend(start_menu(tree, scope));

    // candidates: (node, protected)
    let mut cands: Vec<(NodeId, bool)> = Vec::new();
    let dirs = |id: NodeId| -> Vec<NodeId> {
        tree.children(id).iter().copied().filter(|&k| tree.is_live(k) && tree.node(k).is_dir).collect()
    };
    let profile = scope.profile().and_then(|p| find_below(tree, 0, p));
    if let Some(p) = profile {
        for sub in ["Local", "Roaming", "LocalLow"] {
            if let Some(a) = find_below(tree, p, &format!(r"AppData\{sub}")) {
                cands.extend(dirs(a).into_iter().map(|k| (k, false)));
            }
        }
    }
    if scope.is_system() {
        if let Some(pd) = find_below(tree, 0, "ProgramData") {
            cands.extend(dirs(pd).into_iter().map(|k| (k, false)));
        }
        for pf in ["Program Files", "Program Files (x86)"] {
            if let Some(d) = find_below(tree, 0, pf) {
                cands.extend(dirs(d).into_iter().map(|k| (k, true)));
            }
        }
    }

    // what the cleaning rules know: a candidate holding a tool's or download cache's place is claimed (an
    // app cache rule says nothing about whether the app is still there)
    let mut ruled: HashSet<NodeId> = HashSet::new();
    for rule in RULES.iter().filter(|r| r.group != Group::App) {
        let Find::Paths { base, paths, show, .. } = rule.find else { continue };
        let start = match base {
            Base::Profile => profile,
            Base::System => scope.is_system().then_some(0),
            Base::Drive => Some(0),
        };
        let Some(start) = start else { continue };
        let mut ids = Vec::new();
        for p in paths {
            expand(tree, labels, start, p, &mut ids);
        }
        ids.extend(show.and_then(|s| find_below(tree, start, s)));
        for mut id in ids {
            while id != 0 {
                ruled.insert(id);
                id = tree.node(id).parent;
            }
        }
    }

    let mut out = Vec::new();
    for (k, in_pf) in cands {
        let name = tree.name(k);
        let low = name.to_lowercase();
        if ALWAYS.contains(&low.as_str()) || low.starts_with("windows ") || low.starts_with('.') || low.starts_with('$')
        {
            continue;
        }
        if labels.private(k) || labels.holds_private(k) || (labels.lock(k) && !in_pf) || ruled.contains(&k) {
            continue;
        }
        let bytes = tree.node(k).alloc;
        if bytes < MIN_BYTES {
            continue;
        }
        // a Squirrel app (its own updater inside) is installed
        if tree.children(k).iter().any(|&c| tree.name(c).eq_ignore_ascii_case("Update.exe")) {
            continue;
        }
        let path = full_path(scope.letter, &tree.path(k));
        if known.claims(&path.to_lowercase(), name) {
            continue;
        }
        let modified = newest(tree, k);
        let idle = ((scope.env.now_ms - modified).max(0) / DAY_MS) as u32;
        if modified > 0 && idle < IDLE_DAYS {
            continue;
        }
        out.push(Leftover {
            name: name.to_owned(),
            path,
            bytes,
            modified,
            idle_days: idle,
            drive_id: drive_id.to_owned(),
            node_id: k,
            protected: in_pf,
        });
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    out
}

/// `Windows\Installer`'s packages and patches Windows Installer no longer knows: (folder, bytes). None
/// when the registry could not be read or nothing is orphaned.
pub fn installer_orphans(tree: &Tree, scope: &Scope, installed: &Installed) -> Option<(NodeId, u64)> {
    let msi = installed.msi.as_ref().filter(|m| !m.is_empty())?;
    if !scope.is_system() {
        return None;
    }
    let dir = find_below(tree, 0, r"Windows\Installer")?;
    let bytes: u64 = tree
        .children(dir)
        .iter()
        .filter(|&&c| tree.is_live(c) && !tree.node(c).is_dir)
        .filter(|&&c| {
            let n = tree.name(c).to_lowercase();
            (n.ends_with(".msi") || n.ends_with(".msp")) && !msi.contains(&n)
        })
        .map(|&c| tree.node(c).alloc)
        .sum();
    (bytes > 0).then_some((dir, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_values_to_folders() {
        assert_eq!(
            value_dir(r#""C:\Program Files\Foo\foo.exe" --uninstall"#).as_deref(),
            Some(r"c:\program files\foo")
        );
        assert_eq!(value_dir(r"C:\Program Files\Foo\foo.exe,0").as_deref(), Some(r"c:\program files\foo"));
        assert_eq!(value_dir(r"C:\Users\me\AppData\Local\Bar\").as_deref(), Some(r"c:\users\me\appdata\local\bar"));
        assert_eq!(
            value_dir(r"C:\Users\me\AppData\Local\Bar\Update.exe --uninstall -s").as_deref(),
            Some(r"c:\users\me\appdata\local\bar")
        );
        assert_eq!(value_dir("MsiExec.exe /X{1234}"), None);
        assert_eq!(value_dir(r"C:\"), None);
    }

    #[test]
    fn claims_by_path_name_and_word() {
        let i = Installed::from_raw(
            &[
                r#""C:\Users\me\AppData\Local\Wand\Update.exe" --uninstall"#.into(),
                r"C:\Windows\System32\svchost.exe".into(),
            ],
            &[
                "JetBrains s.r.o.".into(),
                "OBS Studio".into(),
                "Microsoft.WindowsTerminal_1.21.0_x64__8wekyb3d8bbwe".into(),
            ],
            None,
        );
        assert!(i.claims(r"c:\users\me\appdata\local\wand", "Wand"));
        assert!(i.claims(r"c:\users\me\appdata\roaming\jetbrains", "JetBrains"));
        assert!(i.claims(r"c:\programdata\obs-studio", "obs-studio"));
        assert!(i.claims(r"c:\users\me\appdata\local\windowsterminal", "WindowsTerminal"));
        assert!(!i.claims(r"c:\users\me\appdata\roaming\slack", "Slack"));
        assert_eq!(i.paths, [r"c:\users\me\appdata\local\wand"], "system paths are not install paths");
        assert!(!i.claims(r"c:\programdata\cache", "Cache"), "stop words claim nothing");
    }
}
