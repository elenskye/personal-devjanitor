//! The one-click rules (docs/requirements.md「清理」): one table. Paths are relative to their base and
//! `\`-separated; a segment may hold one `*` (any run of characters), matched ASCII-case-insensitively.
//!
//! - proj: dependency / build folders found by name anywhere in the owner's folders (not under
//!   `AppData`, not inside app / system / cache places), only next to (or holding) their project's marker.
//!   Deleted whole.
//! - dl / app / sys: fixed places below the user profile (real: `%USERPROFILE%`, sandbox `Users\me`),
//!   the system drive's root or every drive's root. Cache folders lose their contents (the folder stays);
//!   file patterns (`thumbcache_*.db`) are deleted file by file.
//! - admin rules: places only an administrator can empty. The elevated helper cleans them and takes
//!   nothing but the paths written here ([`is_place`]).
//! - age ([`Age`]): places other programs may be writing to right now (Temp, dumps, what an update left) only
//!   give up what nothing has touched for a while; checked in the scan and again on disk before deleting.
//! - agent: rules the Agent added (RULE cards, `agent::store`): a pattern below the user profile, each
//!   match deleted whole. Made at run time ([`agent_rule`]) and handed to [`super::Scope::agent`].

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Proj,
    Dl,
    App,
    Sys,
    /// Rules the Agent added (RULE cards).
    Agent,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::Proj, Group::Dl, Group::App, Group::Sys, Group::Agent];
}

/// Where a path rule's paths start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// The user profile (on its drive only).
    Profile,
    /// The system drive's root.
    System,
    /// Every drive's root.
    Drive,
}

/// What cleaning a target deletes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Everything inside the folder; the folder stays.
    Contents,
    /// The item itself (a project's dependency folder, a cache file).
    Whole,
}

/// How long something must have been left alone before a rule takes it (days).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    Any,
    /// Every entry of the place by itself, each deleted whole: a folder is as new as the newest thing in it.
    /// A place that is a file is its own entry.
    Each(u32),
    /// The place as a whole: one newer file anywhere in it and it isn't offered.
    All(u32),
}

impl Age {
    pub fn days(self) -> u32 {
        match self {
            Age::Any => 0,
            Age::Each(d) | Age::All(d) => d,
        }
    }
}

/// The project marker a dependency / build folder must have.
#[derive(Clone, Copy, Debug)]
pub enum Marker {
    /// A sibling with one of these names (globs).
    Sibling(&'static [&'static str]),
    /// A child with one of these names.
    Inside(&'static [&'static str]),
    /// Inside a project (any [`PROJECT_MARKERS`] at or above its folder) and next to one of these.
    InProject(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub enum Find {
    Proj {
        names: &'static [&'static str],
        marker: Marker,
        /// All matches in one project are one item (`__pycache__` in every package).
        merge: bool,
    },
    Paths {
        base: Base,
        paths: &'static [&'static str],
        how: How,
        /// The folder the item shows (relative to the base) when the targets are several; else the largest.
        show: Option<&'static str>,
    },
    /// Squirrel apps (`AppData\Local\<app>` holding `Update.exe`): the `app-<version>` folders but the
    /// newest, and the downloaded `packages\*.nupkg`. One item per app, held while anything of it runs.
    Squirrel,
    /// `Windows\Installer`: packages and patches Windows Installer has no record of (`Env::msi`).
    InstallerOrphans,
}

/// Where [`Find::InstallerOrphans`] looks, below the system drive.
pub const INSTALLER_DIR: &str = r"Windows\Installer";

/// The programs that hold a rule's folders (`clean::inuse`). A process holds them if its exe name is in
/// `exe`; or its exe is in `host` and its command line contains one of `args`; or its image path
/// contains one of `path`. Lower-case.
#[derive(Clone, Copy, Debug, Default)]
pub struct Holders {
    pub exe: &'static [&'static str],
    pub host: &'static [&'static str],
    pub args: &'static [&'static str],
    pub path: &'static [&'static str],
}

#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// `CleanRule.id`; stable (settings store it).
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    /// Needs admin: cleaned by the elevated helper (`scan::helper`).
    pub admin: bool,
    /// Its places are protected but cleaning them is what the rule is for (the Recycle Bin).
    pub in_protected: bool,
    /// Checked in the one-click list by default (besides the groups that always are: download caches, idle projects).
    pub default_on: bool,
    pub find: Find,
    pub age: Age,
    pub holders: Holders,
}

/// Names that mark a project folder (for [`Marker::InProject`]).
pub const PROJECT_MARKERS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "Pipfile",
    "build.gradle*",
    "settings.gradle*",
    "pom.xml",
    "go.mod",
    "*.csproj",
    "*.fsproj",
    "*.sln",
    ".git",
];

/// Tool folders never looked into when they are not an item themselves (their insides are not the
/// owner's projects: a package's `node_modules` inside `node_modules` belongs to the outer one).
pub const NO_DESCEND: &[&str] = &[
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".gradle",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".parcel-cache",
    ".git",
];

const NODE_HOST: &[&str] = &["node.exe"];
const PY_HOST: &[&str] = &["python.exe", "pythonw.exe", "py.exe"];
const JAVA_HOST: &[&str] = &["java.exe", "javaw.exe"];
const NONE: Holders = Holders { exe: &[], host: &[], args: &[], path: &[] };

const fn exe(names: &'static [&'static str]) -> Holders {
    Holders { exe: names, host: &[], args: &[], path: &[] }
}

const fn proj(id: &'static str, name: &'static str, names: &'static [&'static str], marker: Marker) -> Rule {
    Rule {
        id,
        group: Group::Proj,
        name,
        admin: false,
        in_protected: false,
        default_on: false,
        find: Find::Proj { names, marker, merge: false },
        age: Age::Any,
        holders: NONE,
    }
}

const fn at(
    id: &'static str,
    group: Group,
    name: &'static str,
    base: Base,
    paths: &'static [&'static str],
    show: Option<&'static str>,
    holders: Holders,
) -> Rule {
    Rule {
        id,
        group,
        name,
        admin: false,
        in_protected: false,
        default_on: false,
        find: Find::Paths { base, paths, how: How::Contents, show },
        age: Age::Any,
        holders,
    }
}

const fn admin(
    id: &'static str,
    group: Group,
    name: &'static str,
    default_on: bool,
    age: Age,
    paths: &'static [&'static str],
) -> Rule {
    Rule {
        id,
        group,
        name,
        admin: true,
        in_protected: true,
        default_on,
        find: Find::Paths { base: Base::System, paths, how: How::Contents, show: None },
        age,
        holders: NONE,
    }
}

use Base::{Drive, Profile};
use Group::{App, Dl, Sys};

#[rustfmt::skip]
pub const RULES: &[Rule] = &[
    // ---- proj: deleted whole; the project is the folder holding the marker
    proj("node_modules", "node_modules", &["node_modules"], Marker::Sibling(&["package.json"])),
    proj("venv", "Python 虚拟环境", &[".venv", "venv"], Marker::Inside(&["pyvenv.cfg"])),
    Rule {
        id: "pycache", group: Group::Proj, name: "__pycache__", admin: false, in_protected: false, default_on: false,
        find: Find::Proj { names: &["__pycache__"], marker: Marker::InProject(&["*.py"]), merge: true },
        age: Age::Any, holders: NONE,
    },
    proj("cargo-target", "Rust target", &["target"], Marker::Sibling(&["Cargo.toml"])),
    proj("web-build", "前端构建产物",
        &["dist", "build", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache"],
        Marker::Sibling(&["package.json"])),
    proj("gradle-build", "Gradle 构建产物", &[".gradle", "build"], Marker::Sibling(&["build.gradle*", "settings.gradle*"])),
    proj("dotnet-build", ".NET bin / obj", &["bin", "obj"], Marker::Sibling(&["*.csproj", "*.fsproj", "*.vbproj"])),

    // ---- dl: package managers' download caches (contents)
    at("npm", Dl, "npm", Profile, &[r"AppData\Local\npm-cache"], None,
        Holders { exe: &["npm.exe"], host: NODE_HOST, args: &["npm-cli.js", "npx-cli.js"], path: &[] }),
    at("pnpm", Dl, "pnpm", Profile, &[r"AppData\Local\pnpm\store", r"AppData\Local\pnpm-cache"], None,
        Holders { exe: &["pnpm.exe"], host: NODE_HOST, args: &["pnpm.cjs", "pnpm.js", r"\pnpm\bin"], path: &[] }),
    at("yarn", Dl, "Yarn", Profile, &[r"AppData\Local\Yarn\Cache"], None,
        Holders { exe: &["yarn.exe"], host: NODE_HOST, args: &["yarn.js", "yarn.cjs", r"\yarn\bin"], path: &[] }),
    at("bun", Dl, "Bun", Profile, &[r".bun\install\cache"], None, exe(&["bun.exe", "bunx.exe"])),
    at("pip", Dl, "pip", Profile, &[r"AppData\Local\pip\cache"], None,
        Holders { exe: &["pip.exe", "pip3.exe"], host: PY_HOST, args: &["-m pip", r"\pip\", "pip.exe"], path: &[] }),
    at("uv", Dl, "uv", Profile, &[r"AppData\Local\uv\cache"], None, exe(&["uv.exe", "uvx.exe"])),
    at("poetry", Dl, "Poetry", Profile, &[r"AppData\Local\pypoetry\Cache"], None,
        Holders { exe: &["poetry.exe"], host: PY_HOST, args: &["poetry"], path: &[] }),
    at("conda", Dl, "Conda", Profile, &[r".conda\pkgs", r"miniconda3\pkgs", r"anaconda3\pkgs"], None,
        Holders { exe: &["conda.exe", "mamba.exe", "micromamba.exe"], host: PY_HOST, args: &["conda"], path: &[] }),
    at("cargo", Dl, "cargo", Profile, &[r".cargo\registry", r".cargo\git"], Some(".cargo"),
        exe(&["cargo.exe", "rustc.exe"])),
    at("nuget", Dl, "NuGet", Profile, &[r".nuget\packages"], None,
        Holders { exe: &["nuget.exe", "msbuild.exe"], host: &["dotnet.exe"], args: &["nuget", "restore", "build", "msbuild"], path: &[] }),
    at("gradle", Dl, "Gradle", Profile, &[r".gradle\caches"], None,
        Holders { exe: &["gradle.exe"], host: JAVA_HOST, args: &["gradle"], path: &[] }),
    at("maven", Dl, "Maven", Profile, &[r".m2\repository"], None,
        Holders { exe: &["mvn.exe", "mvnd.exe"], host: JAVA_HOST, args: &["maven", "plexus-classworlds"], path: &[] }),
    at("go", Dl, "Go", Profile, &[r"go\pkg\mod", r"AppData\Local\go-build"], None, exe(&["go.exe", "gopls.exe"])),
    at("playwright", Dl, "Playwright", Profile, &[r"AppData\Local\ms-playwright"], None,
        Holders { exe: &[], host: NODE_HOST, args: &["playwright"], path: &[r"\ms-playwright\"] }),
    // electron-updater's downloads (`<app>-updater\pending`): what an app fetched for its next update
    at("app-updater", Dl, "App 更新下载", Profile, &[r"AppData\Local\*-updater"], None, NONE),
    at("electron", Dl, "Electron", Profile, &[r"AppData\Local\electron\Cache", r"AppData\Local\electron-builder\Cache"], None,
        Holders { exe: &["electron.exe"], host: NODE_HOST, args: &["electron-builder", r"\electron\"], path: &[] }),

    // ---- app: cache subfolders only (never profiles, cookies, passwords, settings)
    at("chrome", App, "Chrome", Profile, &[
        r"AppData\Local\Google\Chrome\User Data\*\Cache",
        r"AppData\Local\Google\Chrome\User Data\*\Code Cache",
        r"AppData\Local\Google\Chrome\User Data\*\GPUCache",
        r"AppData\Local\Google\Chrome\User Data\*\Service Worker\CacheStorage",
        r"AppData\Local\Google\Chrome\User Data\ShaderCache",
        r"AppData\Local\Google\Chrome\User Data\GrShaderCache",
        r"AppData\Local\Google\Chrome\User Data\component_crx_cache",
        r"AppData\Local\Google\Chrome\User Data\extensions_crx_cache",
    ], Some(r"AppData\Local\Google\Chrome\User Data"), exe(&["chrome.exe"])),
    at("edge", App, "Edge", Profile, &[
        r"AppData\Local\Microsoft\Edge\User Data\*\Cache",
        r"AppData\Local\Microsoft\Edge\User Data\*\Code Cache",
        r"AppData\Local\Microsoft\Edge\User Data\*\GPUCache",
        r"AppData\Local\Microsoft\Edge\User Data\*\Service Worker\CacheStorage",
        r"AppData\Local\Microsoft\Edge\User Data\ShaderCache",
        r"AppData\Local\Microsoft\Edge\User Data\GrShaderCache",
        r"AppData\Local\Microsoft\Edge\User Data\component_crx_cache",
        r"AppData\Local\Microsoft\Edge\User Data\extensions_crx_cache",
    ], Some(r"AppData\Local\Microsoft\Edge"), exe(&["msedge.exe"])),
    at("brave", App, "Brave", Profile, &[
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\*\Cache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\*\Code Cache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\*\GPUCache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\*\Service Worker\CacheStorage",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\ShaderCache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\GrShaderCache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\component_crx_cache",
        r"AppData\Local\BraveSoftware\Brave-Browser\User Data\extensions_crx_cache",
    ], Some(r"AppData\Local\BraveSoftware\Brave-Browser\User Data"), exe(&["brave.exe"])),
    at("firefox", App, "Firefox", Profile, &[r"AppData\Local\Mozilla\Firefox\Profiles\*\cache2"],
        Some(r"AppData\Local\Mozilla\Firefox\Profiles"), exe(&["firefox.exe"])),
    at("vscode", App, "VS Code", Profile, &[
        r"AppData\Roaming\Code\Cache",
        r"AppData\Roaming\Code\CachedData",
        r"AppData\Roaming\Code\Code Cache",
        r"AppData\Roaming\Code\GPUCache",
        r"AppData\Roaming\Code\CachedExtensionVSIXs",
    ], Some(r"AppData\Roaming\Code"), exe(&["code.exe"])),
    at("cursor", App, "Cursor", Profile, &[
        r"AppData\Roaming\Cursor\Cache",
        r"AppData\Roaming\Cursor\CachedData",
        r"AppData\Roaming\Cursor\Code Cache",
        r"AppData\Roaming\Cursor\GPUCache",
        r"AppData\Roaming\Cursor\CachedExtensionVSIXs",
    ], Some(r"AppData\Roaming\Cursor"), exe(&["cursor.exe"])),
    at("jetbrains", App, "JetBrains", Profile, &[r"AppData\Local\JetBrains\*\caches"], Some(r"AppData\Local\JetBrains"),
        exe(&["idea64.exe", "idea.exe", "pycharm64.exe", "webstorm64.exe", "clion64.exe", "rider64.exe", "goland64.exe",
            "phpstorm64.exe", "rubymine64.exe", "datagrip64.exe", "rustrover64.exe", "dataspell64.exe", "fleet.exe"])),
    at("slack", App, "Slack", Profile, &[
        r"AppData\Roaming\Slack\Cache",
        r"AppData\Roaming\Slack\Code Cache",
        r"AppData\Roaming\Slack\GPUCache",
    ], Some(r"AppData\Roaming\Slack"), exe(&["slack.exe"])),
    at("discord", App, "Discord", Profile, &[
        r"AppData\Roaming\discord\Cache",
        r"AppData\Roaming\discord\Code Cache",
        r"AppData\Roaming\discord\GPUCache",
    ], Some(r"AppData\Roaming\discord"), exe(&["discord.exe"])),
    at("teams", App, "Teams", Profile, &[
        r"AppData\Roaming\Microsoft\Teams\Cache",
        r"AppData\Roaming\Microsoft\Teams\Code Cache",
        r"AppData\Roaming\Microsoft\Teams\GPUCache",
        r"AppData\Local\Packages\MSTeams_*\LocalCache\Microsoft\MSTeams\EBWebView\*\Cache",
        r"AppData\Local\Packages\MSTeams_*\LocalCache\Microsoft\MSTeams\EBWebView\*\Code Cache",
        r"AppData\Local\Packages\MSTeams_*\LocalCache\Microsoft\MSTeams\EBWebView\*\GPUCache",
    ], None, exe(&["ms-teams.exe", "teams.exe"])),
    // Chromium-based app browsers: cache subfolders of their user-data dir (never cookies, local storage)
    Rule { default_on: true, ..at("steam", App, "Steam 网页缓存", Profile, &[
        r"AppData\Local\Steam\htmlcache\*\Cache",
        r"AppData\Local\Steam\htmlcache\*\Code Cache",
        r"AppData\Local\Steam\htmlcache\*\GPUCache",
        r"AppData\Local\Steam\htmlcache\ShaderCache",
        r"AppData\Local\Steam\htmlcache\GrShaderCache",
        r"AppData\Local\Steam\htmlcache\GraphiteDawnCache",
    ], Some(r"AppData\Local\Steam\htmlcache"), exe(&["steam.exe", "steamwebhelper.exe"])) },
    // Rebuilt by Steam per game; on whichever drive a library is (below Program Files it is protected)
    Rule { default_on: true, ..at("steam-shaders", App, "Steam 着色器缓存", Drive, &[
        r"SteamLibrary\steamapps\shadercache",
        r"*\SteamLibrary\steamapps\shadercache",
        r"Steam\steamapps\shadercache",
        r"*\Steam\steamapps\shadercache",
    ], None, exe(&["steam.exe"])) },
    Rule { default_on: true, ..at("overwolf", App, "Overwolf", Profile, &[
        r"AppData\Local\Overwolf\CefBrowserCache\*\Cache",
        r"AppData\Local\Overwolf\CefBrowserCache\*\Code Cache",
        r"AppData\Local\Overwolf\CefBrowserCache\*\GPUCache",
        r"AppData\Local\Overwolf\CefBrowserCache\GrShaderCache",
        r"AppData\Local\Overwolf\CefBrowserCache\GraphiteDawnCache",
    ], Some(r"AppData\Local\Overwolf\CefBrowserCache"),
        exe(&["overwolf.exe", "overwolfbrowser.exe", "overwolfhelper.exe", "overwolfhelper64.exe"])) },
    // Full packages its updater fetched and never drops; installed wherever its owner put it
    Rule { default_on: true, ..at("baidu-update", App, "百度网盘更新包", Drive, &[
        r"BaiduNetdisk\AutoUpdate\Download",
        r"*\BaiduNetdisk\AutoUpdate\Download",
        r"*\*\BaiduNetdisk\AutoUpdate\Download",
        r"Users\*\AppData\Roaming\baidu\BaiduNetdisk\AutoUpdate\Download",
    ], None, Holders { exe: &["baidunetdisk.exe"], host: &[], args: &[], path: &[r"\baidunetdisk\autoupdate\"] }) },
    // Old versions Squirrel updaters leave (Discord, WeMod / Wand, GitHub Desktop, Postman …)
    Rule {
        id: "squirrel-old", group: App, name: "旧版本", admin: false, in_protected: false, default_on: true,
        find: Find::Squirrel, age: Age::Any, holders: NONE,
    },
    // GPU shader caches (gpu-nvidia: see also [`note`]): rebuilt by the driver (first game start after cleaning recompiles). Files a running
    // game holds just stay (reported as partly failed).
    Rule { default_on: true, ..at("gpu-nvidia", App, "NVIDIA 着色器缓存", Profile, &[
        r"AppData\Local\NVIDIA\DXCache",
        r"AppData\Local\NVIDIA\GLCache",
        r"AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache",
        r"AppData\LocalLow\NVIDIA\PerDriverVersion\GLCache",
    ], Some(r"AppData\Local\NVIDIA"), NONE) },
    Rule { default_on: true, ..at("gpu-amd", App, "AMD 着色器缓存", Profile, &[
        r"AppData\Local\AMD\DxCache",
        r"AppData\Local\AMD\DxcCache",
        r"AppData\Local\AMD\GLCache",
        r"AppData\Local\AMD\VkCache",
    ], Some(r"AppData\Local\AMD"), NONE) },
    Rule { default_on: true, ..at("gpu-intel", App, "Intel 着色器缓存", Profile, &[
        r"AppData\Local\Intel\ShaderCache",
        r"AppData\LocalLow\Intel\ShaderCache",
    ], None, NONE) },
    Rule { default_on: true, ..at("d3dscache", App, "DirectX 着色器缓存", Profile, &[r"AppData\Local\D3DSCache"], None, NONE) },

    // ---- sys, no admin
    Rule { default_on: true, age: Age::Each(1), ..at("user-temp", Sys, "用户 Temp", Profile, &[r"AppData\Local\Temp"], None, NONE) },
    Rule { default_on: true, ..at("crash-dumps", Sys, "崩溃转储", Profile, &[r"AppData\Local\CrashDumps"], None, NONE) },
    Rule { default_on: true, ..at("wer", Sys, "错误报告", Profile, &[r"AppData\Local\Microsoft\Windows\WER"], None, NONE) },
    Rule {
        id: "thumbnails", group: Sys, name: "缩略图缓存", admin: false, in_protected: false, default_on: false,
        find: Find::Paths {
            base: Profile,
            paths: &[r"AppData\Local\Microsoft\Windows\Explorer\thumbcache_*.db"],
            how: How::Whole,
            show: Some(r"AppData\Local\Microsoft\Windows\Explorer"),
        },
        age: Age::Any, holders: NONE,
    },
    // Real mode empties it through the shell (SHEmptyRecycleBinW); `$*` is protected, this rule is why.
    Rule {
        id: "recycle-bin", group: Sys, name: "回收站", admin: false, in_protected: true, default_on: false,
        find: Find::Paths { base: Drive, paths: &["$Recycle.Bin"], how: How::Contents, show: None },
        age: Age::Any, holders: NONE,
    },

    // ---- admin: the elevated helper empties these places
    admin("windows-temp", Sys, "系统 Temp", true, Age::Each(1), &[r"Windows\Temp", r"Windows\SystemTemp"]),
    admin("windows-update", Sys, "Windows 更新缓存", true, Age::Any, &[r"Windows\SoftwareDistribution\Download"]),
    admin("delivery-optimization", Sys, "传递优化缓存", true, Age::Any, &[
        r"Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
        r"Windows\SoftwareDistribution\DeliveryOptimization",
    ]),
    admin("system-wer", Sys, "系统错误报告", true, Age::Any, &[r"ProgramData\Microsoft\Windows\WER"]),
    admin("system-logs", Sys, "系统日志", true, Age::Each(1), &[
        r"Windows\Logs\CBS",
        r"ProgramData\USOShared\Logs\System",
        r"ProgramData\USOShared\Logs\User",
    ]),
    admin("system-dumps", Sys, "系统崩溃转储", true, Age::Each(1), &[
        r"Windows\LiveKernelReports",
        r"Windows\Minidump",
        r"Windows\MEMORY.DMP",
        r"Windows\System32\config\systemprofile\AppData\Local\CrashDumps",
        r"Windows\SysWOW64\config\systemprofile\AppData\Local\CrashDumps",
        r"Windows\ServiceProfiles\*\AppData\Local\CrashDumps",
    ]),
    // A package is copied here before Windows Installer records it: a day's grace
    Rule {
        id: "installer-orphans", group: Sys, name: "没人用的安装包", admin: true, in_protected: true, default_on: true,
        find: Find::InstallerOrphans, age: Age::Each(1), holders: NONE,
    },
    // What a Windows update works in and may still need to finish or roll back: only when long untouched
    admin("update-leftovers", Sys, "更新残留", true, Age::All(10), &["$WinREAgent", "$Windows.~BT", "$Windows.~WS"]),
    // Vendors' leavings: off by default (decided 2026-12-13): SupportAssist can't go back without its snapshots,
    // a program's REPAIR may ask for its installer
    admin("dell-snapshots", App, "Dell SupportAssist 快照", false, Age::Any, &[
        r"ProgramData\Dell\SARemediation\SystemRepair\Snapshots",
    ]),
    admin("vendor-installers", App, "厂商安装包", false, Age::Any, &[
        r"Users\Public\Documents\Downloaded Installations",
        r"ProgramData\Downloaded Installations",
        r"ProgramData\*\Downloaded Installations",
        r"Windows\System32\config\systemprofile\AppData\Local\Downloaded Installations",
        r"Windows\SysWOW64\config\systemprofile\AppData\Local\Downloaded Installations",
    ]),
    admin("overwolf-setup", App, "Overwolf 安装包", false, Age::Each(1), &[r"ProgramData\Overwolf\Setup", r"ProgramData\Overwolf\Temp"]),
];

pub fn rule(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == id)
}

/// Whether rule `r` may delete `rel` (below the drive root): one of its places, or an entry right inside one
/// for rules that go entry by entry ([`Age::Each`]).
pub fn is_place(r: &Rule, rel: &str) -> bool {
    let segs: Vec<&str> = rel.split('\\').collect();
    if segs.iter().any(|s| s.is_empty() || *s == "." || *s == "..") {
        return false;
    }
    let at = |p: &str, segs: &[&str]| {
        let want: Vec<&str> = p.split('\\').collect();
        want.len() == segs.len() && want.iter().zip(segs).all(|(w, s)| name_matches(w, s))
    };
    let inside = &segs[..segs.len() - 1];
    match (r.find, r.age) {
        (Find::InstallerOrphans, _) => at(INSTALLER_DIR, inside) && is_package(segs[segs.len() - 1]),
        // a place that is a file (`MEMORY.DMP`) is its own entry
        (Find::Paths { paths, .. }, Age::Each(_)) => {
            paths.iter().any(|p| at(p, inside) || (p.ends_with(".DMP") && at(p, &segs)))
        }
        (Find::Paths { paths, .. }, _) => paths.iter().any(|p| at(p, &segs)),
        _ => false,
    }
}

/// What cleaning one of `r`'s targets deletes.
pub fn how(r: &Rule) -> How {
    match (r.find, r.age) {
        (_, Age::Each(_)) => How::Whole,
        (Find::Paths { how, .. }, _) => how,
        _ => How::Whole,
    }
}

/// A Windows Installer package or patch by name.
pub fn is_package(name: &str) -> bool {
    name_matches("*.msi", name) || name_matches("*.msp", name)
}

/// `CleanRule.id` prefix of the Agent's rules: `agent:<id>`.
pub const AGENT_PREFIX: &str = "agent:";

/// Whether `id` is shaped like an Agent rule's (`agent:` + letters, digits, `-`, `_`).
pub fn is_agent_id(id: &str) -> bool {
    id.strip_prefix(AGENT_PREFIX).is_some_and(|r| {
        !r.is_empty() && r.len() <= 64 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// The rule for an Agent rule (`agent:<id>`, `pattern` below the user profile, `\`-separated, one `*` per
/// segment). Interned: one leaked `Rule` per distinct (id, name, pattern), so `Found` keeps its
/// `&'static Rule` (a handful of rules a session, a few hundred bytes each).
pub fn agent_rule(id: &str, name: &str, pattern: &str) -> &'static Rule {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, PoisonError};
    type Key = (String, String, String);
    static MADE: OnceLock<Mutex<HashMap<Key, &'static Rule>>> = OnceLock::new();
    let full = format!("{AGENT_PREFIX}{id}");
    let key = (full, name.to_owned(), pattern.to_owned());
    let mut made = MADE.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(r) = made.get(&key) {
        return r;
    }
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    let paths: &'static [&'static str] = Box::leak(vec![leak(pattern)].into_boxed_slice());
    let rule: &'static Rule = Box::leak(Box::new(Rule {
        id: leak(&key.0),
        group: Group::Agent,
        name: leak(name),
        admin: false,
        in_protected: false,
        default_on: false,
        find: Find::Paths { base: Base::Profile, paths, how: How::Whole, show: None },
        age: Age::Any,
        holders: NONE,
    }));
    made.insert(key, rule);
    rule
}

/// A name against a glob with at most one `*` (ASCII-case-insensitive).
pub fn name_matches(pat: &str, name: &str) -> bool {
    let eq = |a: &str, b: &str| a.len() == b.len() && a.as_bytes().eq_ignore_ascii_case(b.as_bytes());
    match pat.split_once('*') {
        None => eq(pat, name),
        Some((pre, post)) => {
            name.len() >= pre.len() + post.len()
                && name.is_char_boundary(pre.len())
                && name.is_char_boundary(name.len() - post.len())
                && eq(pre, &name[..pre.len()])
                && eq(post, &name[name.len() - post.len()..])
        }
    }
}

/// `CleanRule` as the page sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanRule {
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    pub admin: bool,
}

/// Every rule, in group order (`clean_rules`).
pub fn list() -> Vec<CleanRule> {
    list_with(&[])
}

/// Every rule and the Agent's (`agent`, last), in group order.
pub fn list_with(agent: &[&'static Rule]) -> Vec<CleanRule> {
    let mut out: Vec<CleanRule> = RULES
        .iter()
        .chain(agent.iter().copied())
        .map(|r| CleanRule { id: r.id, group: r.group, name: r.name, admin: r.admin })
        .collect();
    out.sort_by_key(|r| Group::ALL.iter().position(|&g| g == r.group));
    out
}

/// NVIDIA's shader cache from here on isn't a normal one: the driver's own limit is a few GB, unless its owner
/// set 着色器缓存大小 to 无限制.
pub const NVIDIA_HUGE: u64 = 10 << 30;

/// What to say about an item of `bytes`: why it is that much and what stops it.
pub fn note(rule: &str, bytes: u64) -> Option<&'static str> {
    (rule == "gpu-nvidia" && bytes >= NVIDIA_HUGE).then_some(
        "「着色器缓存大小」多半是无限制，清了还会涨回来。到 NVIDIA 控制面板 → 管理 3D 设置 → 着色器缓存大小，改成 10 GB",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_shaped() {
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate rule ids");
        for r in RULES {
            assert!(r.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'));
            assert!(
                !r.admin || matches!(r.find, Find::Paths { base: Base::System, .. } | Find::InstallerOrphans),
                "{}",
                r.id
            );
        }
        for id in ["node_modules", "npm", "chrome", "user-temp", "windows-update", "recycle-bin"] {
            assert!(rule(id).is_some(), "{id}");
        }
        let v = serde_json::to_value(list()).unwrap();
        assert_eq!(
            v[0],
            serde_json::json!({ "id": "node_modules", "group": "proj", "name": "node_modules", "admin": false })
        );
        let groups: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["group"].as_str().unwrap()).collect();
        assert!(groups.windows(2).all(|w| {
            let at = |g: &str| ["proj", "dl", "app", "sys"].iter().position(|x| *x == g).unwrap();
            at(w[0]) <= at(w[1])
        }));
    }

    #[test]
    fn agent_rules_are_interned_and_listed_last() {
        let a = agent_rule("r1", "Turborepo 的缓存", r"Projects\*\.turbo");
        assert!(std::ptr::eq(a, agent_rule("r1", "Turborepo 的缓存", r"Projects\*\.turbo")));
        assert!(!std::ptr::eq(a, agent_rule("r1", "改了名", r"Projects\*\.turbo")));
        assert_eq!((a.id, a.group, a.admin), ("agent:r1", Group::Agent, false));
        let l = list_with(&[a]);
        assert_eq!(l.last().unwrap().id, "agent:r1");
        assert_eq!(serde_json::to_value(l.last().unwrap()).unwrap()["group"], "agent");
        assert!(is_agent_id("agent:r1") && is_agent_id("agent:a-b_9"));
        for bad in ["agent:", "r1", "agent:a b", "agent:a:b"] {
            assert!(!is_agent_id(bad), "{bad}");
        }
    }

    #[test]
    fn places_of_admin_rules() {
        let is = |id: &str, rel: &str| is_place(rule(id).unwrap(), rel);
        assert!(is("windows-update", r"windows\softwaredistribution\DOWNLOAD"));
        assert!(!is("windows-update", r"Windows\SoftwareDistribution\Download\x"), "the place, not what is in it");
        assert!(is("update-leftovers", "$WinREAgent") && !is("update-leftovers", r"$WinREAgent\Backup"));
        // entry by entry: right inside the place, not the place, not deeper
        assert!(is("windows-temp", r"Windows\Temp\x.log"));
        for bad in [r"Windows\Temp", r"Windows\Temp\a\b", r"Windows\Temp\..", r"Windows\Temp\", r"Windows\System32", ""]
        {
            assert!(!is("windows-temp", bad), "{bad}");
        }
        assert!(is("system-dumps", r"Windows\MEMORY.DMP") && is("system-dumps", r"Windows\Minidump\1.dmp"));
        assert!(!is("system-dumps", r"Windows\Minidump"));
        assert!(is("system-dumps", r"Windows\ServiceProfiles\LocalService\AppData\Local\CrashDumps\a.dmp"));
        assert!(
            is("installer-orphans", r"Windows\Installer\1a2b.msi")
                && is("installer-orphans", r"Windows\Installer\x.MSP")
        );
        for bad in
            [r"Windows\Installer", r"Windows\Installer\{GUID}", r"Windows\Installer\{GUID}\a.msi", r"Windows\x.msi"]
        {
            assert!(!is("installer-orphans", bad), "{bad}");
        }
        assert!(is("vendor-installers", r"ProgramData\Alienware\Downloaded Installations"));
        assert!(!is("npm", r"Users\me\Documents") && !is("node_modules", "x"));
    }

    #[test]
    fn globs() {
        assert!(name_matches("package.json", "Package.JSON"));
        assert!(name_matches("*.csproj", "App.csproj"));
        assert!(!name_matches("*.csproj", "csproj"));
        assert!(name_matches("build.gradle*", "build.gradle.kts"));
        assert!(name_matches("thumbcache_*.db", "thumbcache_1280.db"));
        assert!(!name_matches("thumbcache_*.db", "iconcache_1280.db"));
        assert!(name_matches("MSTeams_*", "MSTeams_8wekyb3d8bbwe"));
        assert!(name_matches("*", "名字"));
        assert!(!name_matches("a*b", "名"));
    }
}
