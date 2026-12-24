//! APPS: what is installed, its own uninstallers one after another, and the folders they leave.
//!
//! ```text
//! machine  the uninstall entries of the registry (HKLM, HKLM 32-bit, HKCU), the user's Store packages, when
//!          programs were last opened (UserAssist) and what Start's app ids start, Steam's own records;
//!          starting an uninstaller
//! mod      the page's list: names, kinds, folders, sizes (from the scans), last opened
//! run      the queue: one uninstaller at a time, done when its entry is gone
//! residue  what is still on disk of an uninstalled app, and moving it to the Recycle Bin
//! sandbox  the fake machine's apps
//! ```
//!
//! Entries the owner can't uninstall are not listed (`SystemComponent`, `NoRemove`, updates of another
//! program, no uninstaller at all), nor is DevJanitor itself.

pub mod machine;
pub mod residue;
pub mod run;
pub mod sandbox;

use crate::clean::leftovers::{Installed, STOP_WORDS};
use crate::env::sys::{file_name, join, norm as norm_path, parent, within, Sys};
use crate::env::{DriveTree, EnvRef};
use crate::mode::Mode;
use crate::paths::Paths;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

/// Where an uninstall entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Root {
    Machine,
    Machine32,
    User,
}

impl Root {
    pub const ALL: [Root; 3] = [Root::Machine, Root::Machine32, Root::User];

    fn tag(self) -> &'static str {
        match self {
            Root::Machine => "m",
            Root::Machine32 => "m32",
            Root::User => "u",
        }
    }
}

/// One uninstall entry as the registry has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub root: Root,
    /// The subkey's name.
    pub key: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub location: Option<String>,
    pub icon: Option<String>,
    pub uninstall: String,
    /// Windows Installer's: uninstalled with `msiexec /X<key>`.
    pub msi: bool,
    pub estimated: Option<u64>,
    /// The uninstaller isn't there any more (its drive is): the entry is all that is left.
    pub broken: bool,
}

/// One Store (MSIX) package of this user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub full_name: String,
    pub family: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub path: Option<String>,
    /// Comes with Windows (Microsoft's, not a game).
    pub builtin: bool,
    pub game: bool,
}

/// What Steam has on record for a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamGame {
    pub dir: String,
    pub bytes: Option<u64>,
    pub played: Option<i64>,
}

/// The machine as read.
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub entries: Vec<Entry>,
    pub packages: Vec<Package>,
    /// (lower-case path, shortcut or app id → unix ms).
    pub opened: Vec<(String, i64)>,
    /// Start's apps: app id → the path its entry starts, both lower-case.
    pub ids: HashMap<String, String>,
    /// By Steam app id.
    pub steam: HashMap<String, SteamGame>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Desktop,
    Game,
    Store,
    /// Drivers, runtimes, Windows' own Store apps.
    Component,
}

/// How an app is uninstalled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    Entry { root: Root, key: String, exe: String, args: String },
    Package { full_name: String, family: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub kind: Kind,
    /// Its folder (a Store app: with its data) from the scans; else what it says itself.
    pub bytes: Option<u64>,
    /// `bytes` is the app's own word, not measured.
    pub claimed: bool,
    /// Unix ms. Read on this machine, shown on the page only: the Agent doesn't get it.
    pub opened: Option<i64>,
    pub path: Option<String>,
    #[serde(rename = "ref")]
    pub node: Option<EnvRef>,
    pub broken: bool,
    /// Broken because msiexec failed with this code ([`run::mark_hopeless`]).
    pub msi_error: Option<u32>,
    #[serde(skip)]
    pub how: How,
    /// The entry's `InstallLocation` as written, there or not.
    #[serde(skip)]
    pub location: Option<String>,
    /// `path` is the app's own folder for certain (it says so, or the folder has its name).
    #[serde(skip)]
    pub sure: bool,
    /// The program its icon comes from, without `.exe`.
    #[serde(skip)]
    pub stem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsReport {
    /// Largest first.
    pub apps: Vec<App>,
    /// Drives with apps on them and no scan (`D:`): those sizes are missing.
    pub unscanned: Vec<String>,
}

/// An uninstall string as (program, arguments). Quoted, or cut after the first `.exe` (`.cmd`, `.bat`) that
/// ends a word.
pub fn split_command(s: &str) -> (String, String) {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('"') {
        let (exe, args) = rest.split_once('"').unwrap_or((rest, ""));
        return (exe.trim().to_owned(), args.trim().to_owned());
    }
    let low = s.to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat"] {
        let mut from = 0;
        while let Some(i) = low[from..].find(ext) {
            let end = from + i + ext.len();
            if s[end..].chars().next().is_none_or(char::is_whitespace) {
                return (s[..end].to_owned(), s[end..].trim().to_owned());
            }
            from = end;
        }
    }
    let (exe, args) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    (exe.to_owned(), args.trim().to_owned())
}

/// Folder names that say nothing about whose they are.
const GENERIC: &[&str] = &[
    "bin",
    "app",
    "application",
    "applications",
    "uninstall",
    "uninst",
    "uninstaller",
    "installer",
    "install",
    "setup",
    "program",
    "programs",
    "resources",
    "x64",
    "x86",
    "win64",
    "win32",
    "current",
    "update",
    "launcher",
    "client",
    "software",
    "games",
    "tools",
];

fn generic(name: &str) -> bool {
    GENERIC.contains(&name.to_lowercase().as_str()) || !name.chars().any(char::is_alphabetic) || version_like(name)
}

/// `3.45.3.407`, `v2.1`, `app-1.0.9`.
fn version_like(name: &str) -> bool {
    let n = name.trim_start_matches("app-").trim_start_matches(['v', 'V']);
    n.contains('.') && n.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The app's name without version, architecture and language: `WinRAR 5.91 (64 位)` → `WinRAR`.
pub fn plain_name(name: &str) -> String {
    let mut s = String::new();
    let mut depth = 0u32;
    for c in name.chars() {
        match c {
            '(' | '（' | '[' => depth += 1,
            ')' | '）' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => s.push(c),
            _ => {}
        }
    }
    let low = |w: &str| w.to_lowercase();
    let noise = |w: &str| {
        let w = low(w);
        version_like(&w)
            || matches!(
                w.as_str(),
                "x64" | "x86" | "bit" | "位" | "64-bit" | "32-bit" | "64位" | "32位" | "-" | "version"
            )
            || (w.len() == 5 && w.as_bytes()[2] == b'-' && w.is_ascii())
    };
    let words: Vec<&str> = s.split_whitespace().filter(|w| !noise(w)).collect();
    let out = words.join(" ").trim_matches(['-', ' ', ',', '_']).to_owned();
    if out.is_empty() {
        name.trim().to_owned()
    } else {
        out
    }
}

/// The registry key as a name (`WeChat`, `Git_is1`); not a GUID, a Steam number, an id made of both.
fn key_name(key: &str) -> Option<String> {
    let k = key.trim_end_matches("_is1");
    let plain = !k.contains(['{', '_']) && !k.starts_with("Steam App ");
    plain.then(|| flat(k)).filter(|n| telling(n))
}

/// The names ([`flat`]) a folder of this app may have: its name, its registry key, its own folder.
pub fn names_of(app: &App) -> Vec<String> {
    let mut v = vec![flat(&plain_name(&app.name))];
    match &app.how {
        How::Entry { key, .. } => v.extend(key_name(key)),
        How::Package { family, .. } => v.push(flat(family)),
    }
    if app.sure {
        v.extend(app.path.as_deref().map(file_name).filter(|n| !generic(n)).map(flat));
    }
    v.retain(|n| telling(n) && !GENERIC.contains(&n.as_str()) && !STOP_WORDS.contains(&n.as_str()));
    v.sort_unstable();
    v.dedup();
    v
}

/// A name as compared here: lower-case letters and digits of any script, `+` and `#` (Steam++ is not Steam).
pub(crate) fn flat(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric() || matches!(c, '+' | '#')).collect()
}

/// Long enough to tell one app from another (two CJK characters are).
pub(crate) fn telling(n: &str) -> bool {
    let len = n.chars().count();
    len >= 3 || (len >= 2 && !n.is_ascii())
}

/// Folders that belong to no single app: never one's install folder.
pub fn shared_place(path: &str) -> bool {
    let p = norm_path(path).to_lowercase();
    let segs: Vec<&str> = p.split('\\').skip(1).collect();
    match segs.as_slice() {
        [] => true,
        ["windows" | "$recycle.bin" | "system volume information" | "recovery" | "boot", ..] => true,
        ["users"] | ["users", _] => true,
        ["users", _, "appdata"] | ["users", _, "appdata", "local" | "roaming" | "locallow"] => true,
        ["users", _, "appdata", "local", "programs" | "packages" | "temp" | "package cache" | "microsoft"] => true,
        ["users", _, "appdata", "roaming", "microsoft", ..] => true,
        ["users", _, _] => true,
        ["program files" | "program files (x86)"] => true,
        ["program files" | "program files (x86)", "common files" | "windowsapps" | "installshield installation information"] => {
            true
        }
        ["programdata"] | ["programdata", "microsoft" | "package cache", ..] => true,
        _ => {
            matches!(segs.last(), Some(&("steamapps" | "steamlibrary")))
                || (segs.len() >= 2 && segs[segs.len() - 2..] == ["steamapps", "common"])
        }
    }
}

/// The entry's own folder: what it says, else the folder its icon or uninstaller is in (that one only counts
/// as certain when it has the app's name). `alone`: no other folder is beside this one; only then the folder
/// above a version is the app's (`PostgreSQL\17` next to `PostgreSQL\16` isn't).
fn folder(
    e: &Entry,
    steam: Option<&SteamGame>,
    exists: &dyn Fn(&str) -> bool,
    alone: &dyn Fn(&str) -> bool,
) -> (Option<String>, bool) {
    if let Some(g) = steam {
        return (Some(norm_path(&g.dir)), true);
    }
    let absolute = |p: &str| p.as_bytes().get(1) == Some(&b':') && p.len() > 3;
    let (name, key) = (flat(&plain_name(&e.name)), key_name(&e.key));
    let named = |dir: &str| {
        let n = flat(file_name(dir));
        let like = telling(&name) && (name.contains(&n) || n.contains(&name));
        telling(&n) && (like || key.as_ref() == Some(&n))
    };
    if let Some(loc) = e.location.as_deref().map(norm_path).filter(|l| absolute(l)) {
        // `WeMeet\3.45.3.407`: the app is the folder above its version
        let mut loc = loc;
        while generic(file_name(&loc)) && named(&parent(&loc)) && alone(&loc) {
            loc = parent(&loc);
        }
        if !shared_place(&loc) && exists(&loc) {
            let deep = loc.matches('\\').count() >= 2;
            return (Some(loc.clone()), deep || named(&loc));
        }
    }
    let (exe, _) = split_command(&e.uninstall);
    let icon = e.icon.as_deref().map(|i| i.trim().trim_matches('"').split(',').next().unwrap_or("").to_owned());
    for file in [Some(exe), icon].into_iter().flatten() {
        let file = norm_path(file.trim_matches('"'));
        if !absolute(&file) {
            continue;
        }
        let low = file.to_lowercase();
        if [r"\package cache\", r"\installshield installation information\", r"\intel package cache", r"\windows\"]
            .iter()
            .any(|s| low.contains(s))
        {
            continue;
        }
        let mut dir = parent(&file);
        // (`Foo\bin` is Foo's whatever is beside it)
        let part = |d: &str| {
            let n = file_name(d).to_lowercase();
            n != "installer" && GENERIC.contains(&n.as_str())
        };
        while dir.len() > 3 && generic(file_name(&dir)) && !shared_place(&parent(&dir)) && (part(&dir) || alone(&dir)) {
            dir = parent(&dir);
        }
        if shared_place(&dir) || !exists(&dir) || generic(file_name(&dir)) {
            continue;
        }
        // only a folder with the app's name: an uninstaller may live in another program's
        if named(&dir) {
            return (Some(dir), true);
        }
    }
    (None, false)
}

/// Words that make an entry a driver or a runtime.
const PARTS: &[&str] = &[
    "redistributable",
    "redist",
    "runtime",
    "driver",
    "drivers",
    "sdk",
    "framework",
    "directx",
    "openal",
    "physx",
    "chipset",
];
const PART_PHRASES: &[&str] = &[
    "驱动",
    "software development kit",
    "compatibility fix",
    "update health tools",
    "management engine",
    "visual studio installer",
    "python launcher",
    "vs_",
];

fn is_part(name: &str) -> bool {
    let low = name.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric()).any(|w| PARTS.contains(&w))
        || PART_PHRASES.iter().any(|p| low.contains(p))
}

/// Where games are installed.
const GAME_DIRS: &[&str] = &[
    r"\steamapps\common\",
    r"\epic games\",
    r"\riot games\",
    r"\gog games\",
    r"\gog galaxy\games\",
    r"\ubisoft game launcher\games\",
    r"\ea games\",
    r"\xboxgames\",
];

fn kind_of(e: &Entry, dir: Option<&str>) -> Kind {
    let uri = e.uninstall.to_lowercase();
    let dir = format!("{}\\", dir.unwrap_or("").to_lowercase());
    let launcher = |n: &str| n.to_lowercase().contains("launcher");
    if uri.contains("steam://uninstall") || (GAME_DIRS.iter().any(|g| dir.contains(g)) && !launcher(&e.name)) {
        Kind::Game
    } else if is_part(&e.name) {
        Kind::Component
    } else {
        Kind::Desktop
    }
}

/// The Steam app id of a `steam://uninstall/<id>` entry.
pub fn steam_id(e: &Entry) -> Option<&str> {
    let (_, id) = e.uninstall.split_once("steam://uninstall/")?;
    let id = id.trim_matches(['"', ' ']);
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

pub fn entry_id(root: Root, key: &str) -> String {
    format!("{}:{key}", root.tag())
}

impl Raw {
    pub fn read(paths: &Paths, sys: &Sys) -> Raw {
        match paths.mode() {
            Mode::Sandbox => Raw::sandbox(paths),
            Mode::Real => Raw::real(sys),
        }
    }

    /// What these entries and packages claim, for a search of leftovers. (The real machine has more to say:
    /// services, running programs, PATH; see [`others`].)
    pub fn installed(&self) -> Installed {
        let mut paths: Vec<String> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for e in self.entries.iter().filter(|e| !e.broken) {
            paths.extend(e.location.iter().chain(&e.icon).cloned());
            paths.push(e.uninstall.clone());
            names.extend([e.name.clone(), e.key.clone()]);
            names.extend(e.publisher.clone());
        }
        for p in &self.packages {
            paths.extend(p.path.clone());
            names.push(p.family.clone());
        }
        Installed::from_raw(&paths, &names)
    }
}

/// Everything installed or running now, read fresh.
pub fn others(paths: &Paths) -> Installed {
    match paths.mode() {
        Mode::Sandbox => Raw::sandbox(paths).installed(),
        Mode::Real => Installed::read(Mode::Real),
    }
}

/// The page's list. `drives`: the latest scan of every scanned drive.
pub fn report(raw: &Raw, sys: &Sys, drives: &[DriveTree]) -> AppsReport {
    let exists = |p: &str| sys.local(p).is_some_and(|l| l.is_dir());
    let alone = |p: &str| {
        let Some(Ok(list)) = sys.local(&parent(p)).map(std::fs::read_dir) else { return false };
        list.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).count() <= 1
    };
    let mut apps: Vec<App> = Vec::new();
    for e in &raw.entries {
        if flat(&e.name) == "devjanitor" {
            continue;
        }
        let steam = steam_id(e).and_then(|id| raw.steam.get(id));
        let (path, sure) = folder(e, steam, &exists, &alone);
        let (exe, args) = match e.msi {
            true => (r"%SystemRoot%\System32\msiexec.exe".to_owned(), format!("/X{}", e.key)),
            false => split_command(&e.uninstall),
        };
        let stem = e.icon.as_deref().and_then(|i| {
            let f = file_name(i.trim().trim_matches('"').split(',').next().unwrap_or("")).to_lowercase();
            f.strip_suffix(".exe").map(flat).filter(|s| telling(s) && !generic(s) && !s.starts_with("unins"))
        });
        apps.push(App {
            id: entry_id(e.root, &e.key),
            name: e.name.trim().to_owned(),
            publisher: e.publisher.clone(),
            version: e.version.clone(),
            kind: kind_of(e, path.as_deref()),
            // an entry whose uninstaller is gone says nothing true about size any more
            bytes: steam.and_then(|g| g.bytes).or(e.estimated.filter(|_| !e.broken)),
            claimed: true,
            opened: steam.and_then(|g| g.played),
            path,
            node: None,
            broken: e.broken,
            msi_error: None,
            how: How::Entry { root: e.root, key: e.key.clone(), exe, args },
            location: e.location.clone(),
            sure,
            stem,
        });
    }
    for p in &raw.packages {
        apps.push(App {
            id: format!("s:{}", p.full_name),
            name: p.name.trim().to_owned(),
            publisher: p.publisher.clone(),
            version: p.version.clone(),
            kind: if p.game {
                Kind::Game
            } else if p.builtin {
                Kind::Component
            } else {
                Kind::Store
            },
            bytes: None,
            claimed: false,
            opened: None,
            path: p.path.as_deref().map(norm_path),
            node: None,
            broken: false,
            msi_error: None,
            how: How::Package { full_name: p.full_name.clone(), family: p.family.clone() },
            location: None,
            sure: true,
            stem: None,
        });
    }
    same_twice(&mut apps);
    let unscanned = sizes(&mut apps, sys, drives);
    opened(&mut apps, raw, sys);
    apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    AppsReport { apps, unscanned }
}

/// The same program registered twice under the same key and uninstaller (a 32-bit view of the same entry).
fn same_twice(apps: &mut Vec<App>) {
    let mut seen = BTreeSet::new();
    apps.retain(|a| match &a.how {
        How::Entry { key, exe, args, .. } => {
            seen.insert((a.name.to_lowercase(), key.to_lowercase(), exe.to_lowercase(), args.clone()))
        }
        How::Package { .. } => true,
    });
}

/// Where the user's data of a Store app is.
pub fn package_data(sys: &Sys, family: &str) -> Option<String> {
    Some(join(sys.var("LOCALAPPDATA")?, &format!(r"Packages\{family}")))
}

/// Sizes from the scans: the app's folder less other apps' folders in it, and a Store app's data.
fn sizes(apps: &mut [App], sys: &Sys, drives: &[DriveTree]) -> Vec<String> {
    let find = |path: &str| -> Option<(u64, EnvRef)> {
        let d = drives.iter().find(|d| path.chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&d.letter)))?;
        let id = d.tree.find(path.get(3..).unwrap_or("")).filter(|&id| id != 0 && d.tree.is_live(id))?;
        Some((d.tree.node(id).alloc, EnvRef { drive_id: d.drive_id.to_owned(), node_id: id }))
    };
    let dirs: Vec<String> = apps.iter().filter_map(|a| a.path.clone()).collect();
    let mut unscanned = BTreeSet::new();
    for a in apps {
        let Some(path) = a.path.clone() else { continue };
        let Some((bytes, node)) = find(&path) else {
            if !drives.iter().any(|d| path.chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&d.letter))) {
                unscanned.extend(path.get(..2).map(str::to_uppercase));
            }
            continue;
        };
        let inside: BTreeSet<&str> =
            dirs.iter().map(String::as_str).filter(|d| within(d, &path) && !d.eq_ignore_ascii_case(&path)).collect();
        let outer =
            inside.iter().filter(|d| !inside.iter().any(|o| o != *d && within(d, o) && !o.eq_ignore_ascii_case(d)));
        let less: u64 = outer.filter_map(|d| find(d)).map(|(b, _)| b).sum();
        let data = match &a.how {
            How::Package { family, .. } => package_data(sys, family).and_then(|p| find(&p)).map_or(0, |(b, _)| b),
            How::Entry { .. } => 0,
        };
        a.bytes = Some(bytes.saturating_sub(less) + data);
        a.claimed = false;
        a.node = Some(node);
    }
    unscanned.into_iter().collect()
}

/// Office's programs, each with the word a product of that one alone is named with (`Microsoft OneNote` beside
/// the suite, in the same folder).
const OFFICE: &[(&str, &str)] = &[
    ("winword", "word"),
    ("excel", "excel"),
    ("powerpnt", "powerpoint"),
    ("outlook", "outlook"),
    ("onenote", "onenote"),
    ("msaccess", "access"),
    ("mspub", "publisher"),
    ("visio", "visio"),
    ("winproj", "project"),
];

/// The program an app id (`Chrome`, `Microsoft.Office.WINWORD.EXE.15`) stands for, lower-case: what Start's list
/// says, else for an id of Office's the program of that name in an app's folder. `None`: not known.
fn program(id: &str, ids: &HashMap<String, String>, apps: &[App], sys: &Sys) -> Option<String> {
    if let Some(target) = ids.get(id) {
        return target.ends_with(".exe").then(|| target.clone());
    }
    let (exe, version) = id.strip_prefix("microsoft.office.")?.rsplit_once(".exe.")?;
    let version: u32 = version.parse().ok()?;
    if exe.is_empty() || !exe.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // (Office 16 still writes `.15`)
    let below =
        [version.saturating_add(1), version].map(|v| [format!(r"root\Office{v}"), format!("Office{v}")]).concat();
    apps.iter()
        .filter_map(|a| a.path.as_deref())
        .flat_map(|p| below.iter().map(move |d| join(&join(p, d), &format!("{exe}.exe"))))
        .find(|f| sys.local(f).is_some_and(|l| l.is_file()))
        .map(|f| f.to_lowercase())
}

/// Which of the apps installed in one folder a program there counts for. Office's: the product named after it,
/// else the suites (named after no single program). Others: the last listed.
fn owners(apps: &[App], mut homes: Vec<usize>, stem: &str) -> Vec<usize> {
    let Some(&(_, word)) = OFFICE.iter().find(|(exe, _)| *exe == stem) else {
        return homes.pop().into_iter().collect();
    };
    let named = |i: usize, word: &str| flat(&plain_name(&apps[i].name)).contains(word);
    let own: Vec<usize> = homes.iter().copied().filter(|&i| named(i, word)).collect();
    if !own.is_empty() {
        return own;
    }
    homes.retain(|&i| !OFFICE.iter().any(|(_, w)| named(i, w)));
    homes
}

/// When each app was last opened: a program in its folder (the innermost app's), a shortcut with its name, its
/// Store id, an app id that stands for a program.
fn opened(apps: &mut [App], raw: &Raw, sys: &Sys) {
    let mut best: Vec<Option<i64>> = apps.iter().map(|a| a.opened).collect();
    let mut put = |i: usize, at: i64| best[i] = best[i].max(Some(at));
    let mut names: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, a) in apps.iter().enumerate() {
        for n in names_of(a) {
            names.entry(n).or_default().push(i);
        }
    }
    for (what, at) in &raw.opened {
        if let Some((family, _)) = what.split_once('!') {
            for (i, a) in apps.iter().enumerate() {
                if matches!(&a.how, How::Package { family: f, .. } if f.eq_ignore_ascii_case(family)) {
                    put(i, *at);
                }
            }
            continue;
        }
        let resolved = program(what, &raw.ids, apps, sys);
        let what = resolved.as_deref().unwrap_or(what);
        let file = file_name(what);
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        if ext == "exe" && what.contains('\\') {
            // uninstallers and updaters were opened, the app wasn't
            if stem.contains("unins") || stem.contains("setup") {
                continue;
            }
            let depth = |a: &App| a.path.as_deref().filter(|p| within(what, p)).map(str::len);
            if let Some(innermost) = apps.iter().filter_map(depth).max() {
                let homes = (0..apps.len()).filter(|&i| depth(&apps[i]) == Some(innermost)).collect();
                for i in owners(apps, homes, stem) {
                    put(i, *at);
                }
                continue;
            }
        }
        let key = flat(&plain_name(if what.contains('\\') { stem } else { what }));
        for &i in names.get(&key).into_iter().flatten() {
            put(i, *at);
        }
    }
    for (a, b) in apps.iter_mut().zip(best) {
        a.opened = b;
    }
}

#[cfg(test)]
mod tests;
