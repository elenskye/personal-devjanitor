//! The invented C: drive: a port of the design's `design/src/lib/data.mjs` (same names, sizes in binary GB,
//! categories, cleanability, and the same seeded PRNG), so the sandbox app shows what the design boards show.
//! D: and E: are small inventions of our own (the design only shows their size), so every sandbox drive scans.
//! Pseudo files (a grain folder's splits) are named `#<i>.<ext>`, the extension fitting their category.
//!
//! Kept as Rust (not an embedded data file) because the tree is small, the compiler checks it, and the
//! derived values (pseudo files, file counts, dates) come from code that has to be ported anyway.
//! When the tree changes here, bump `sandbox::SPEC_VERSION` so existing sandboxes are rebuilt.

use serde::{Deserialize, Serialize};

pub const GIB: f64 = (1u64 << 30) as f64;

/// The design's "today": the dates of the invented files are counted back from it.
pub const TODAY: (i32, u32, u32) = (2026, 12, 7);

/// File category (what the treemap colours by); shared with the scan labels.
pub use crate::scan::labels::Cat;

/// What DevJanitor can do with it: auto = one-click clean, ask = you decide, lock = protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clean {
    Auto,
    Ask,
    Lock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Dir,
    File,
}

pub struct DriveSpec {
    pub letter: &'static str,
    pub label: &'static str,
    pub fs: &'static str,
    pub total_gb: f64,
}

pub const DISK: DriveSpec = DriveSpec { letter: "C:", label: "Windows", fs: "NTFS", total_gb: 476.0 };
pub const DATA: DriveSpec = DriveSpec { letter: "D:", label: "Data", fs: "NTFS", total_gb: 931.0 };
pub const USB: DriveSpec = DriveSpec { letter: "E:", label: "USB", fs: "exFAT", total_gb: 119.0 };

/// The packages in `Windows\Installer` the sandbox's Windows Installer has on record.
pub const MSI_KNOWN: &[&str] = &["1d4e88a.msi"];

/// Every invented drive, in drive order.
pub const DRIVES: [&DriveSpec; 3] = [&DISK, &DATA, &USB];

/// The spec and resolved tree of drive `letter` (`C`, `C:`).
pub fn drive(letter: &str) -> Option<(&'static DriveSpec, Node)> {
    let want = letter.trim_end_matches([':', '\\', '/']);
    let spec = DRIVES.into_iter().find(|d| d.letter.trim_end_matches(':').eq_ignore_ascii_case(want))?;
    let raw = match spec.letter {
        "C:" => raw(),
        "D:" => raw_d(),
        _ => raw_e(),
    };
    Some((spec, finish(raw, None)))
}

/// A resolved node of the invented drive.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    /// Windows path, e.g. `C:\Users\me`; the root is `C:`.
    pub path: String,
    pub kind: Kind,
    /// Logical size in bytes (dirs: sum of children).
    pub bytes: u64,
    /// Logical number of files the UI shows (a "grain" folder stands for thousands of files but is
    /// materialised as a few pseudo files).
    pub files: u64,
    pub cat: Cat,
    pub clean: Option<Clean>,
    /// `YYYY-MM-DD`.
    pub modified: String,
    /// Children are pseudo files `#0.<ext>..#n.<ext>` (the design's `grain`), not spelled out by name
    /// (plus any named extras, after them).
    pub grain: bool,
    /// Files: what their bytes on disk are made from. Files with the same key have the same bytes (the
    /// planted duplicates); otherwise the path is the key, so no two files are alike by accident.
    pub content: Option<String>,
    /// Dirs: largest first (as the design sorts them); pseudo files in generation order.
    pub children: Vec<Node>,
}

impl Node {
    pub fn walk(&self, f: &mut impl FnMut(&Node)) {
        f(self);
        for c in &self.children {
            c.walk(f);
        }
    }

    /// Child by path segments below this node, e.g. `find(&["Users", "me"])`.
    pub fn find(&self, segs: &[&str]) -> Option<&Node> {
        segs.iter().try_fold(self, |n, s| n.children.iter().find(|c| c.name == *s))
    }
}

/// The whole invented C: drive, resolved (deterministic).
pub fn tree() -> Node {
    finish(raw(), None)
}

// ---- raw tree (mirror of data.mjs RAW; keep it in step) ----------------------------------------------

struct Raw {
    name: &'static str,
    body: Body,
    cat: Option<Cat>,
    clean: Option<Clean>,
    modified: Option<&'static str>,
    /// Grain folders: named children beside the pseudo files; their bytes come out of the grain's total.
    extra: Vec<Raw>,
    content: Option<&'static str>,
}

enum Body {
    Dir(Vec<Raw>),
    File(f64),
    /// A folder we don't spell out: `gb` split into `n` pseudo files.
    Grain(f64, u32),
}

fn raw_node(name: &'static str, body: Body) -> Raw {
    Raw { name, body, cat: None, clean: None, modified: None, extra: Vec::new(), content: None }
}
fn d(name: &'static str, children: Vec<Raw>) -> Raw {
    raw_node(name, Body::Dir(children))
}
fn f(name: &'static str, gb: f64) -> Raw {
    raw_node(name, Body::File(gb))
}
fn g(name: &'static str, gb: f64, n: u32) -> Raw {
    raw_node(name, Body::Grain(gb, n))
}
/// A project marker (`package.json`, `Cargo.toml` …): empty, dated like the project's sources.
fn marker(name: &'static str, date: &'static str) -> Raw {
    f(name, 0.0).modified(date)
}
/// One copy of a planted duplicate: same name, size and bytes wherever it appears.
fn dup(name: &'static str, mb: f64, cat: Cat, date: &'static str) -> Raw {
    f(name, mb / 1024.0).cat(cat).modified(date).same(name)
}

impl Raw {
    fn cat(mut self, c: Cat) -> Self {
        self.cat = Some(c);
        self
    }
    fn clean(mut self, c: Clean) -> Self {
        self.clean = Some(c);
        self
    }
    fn modified(mut self, date: &'static str) -> Self {
        self.modified = Some(date);
        self
    }
    fn with(mut self, extra: Vec<Raw>) -> Self {
        self.extra = extra;
        self
    }
    fn same(mut self, key: &'static str) -> Self {
        self.content = Some(key);
        self
    }
}

fn mb(n: f64) -> f64 {
    n / 1024.0
}

/// What the ENV page's demo (`design/src/r1/env-data.mjs`) adds to the user folder and to Program Files,
/// taken out of the media folders, Downloads' 其他, Program Files' 其他 and Games (C: stays 397.9 GB).
fn env_user() -> f64 {
    4.2 + 2.6 + 0.9 + 1.5 + 6.3 + 2.8 + mb(752.0 + 374.0 + 214.0 + 306.0 + 712.0)
}
fn env_pf() -> f64 {
    mb(338.0 + 301.0 + 276.0 + 236.0 + 418.0 + 262.0 + 358.0 + 47.0 + 34.0)
}

#[rustfmt::skip]
fn raw() -> Raw {
    use Cat::*;
    use Clean::*;
    d("C:", vec![
        d("Users", vec![
            d("me", vec![
                d("AppData", vec![
                    d("Local", vec![
                        d("Docker", vec![d("wsl", vec![d("data", vec![f("ext4.vhdx", 38.6).cat(Dev).clean(Ask)])])]).cat(Dev),
                        d("pnpm", vec![g("store", 11.2, 60).clean(Auto)]).cat(Cache),
                        d("Packages", vec![d("Ubuntu", vec![f("ext4.vhdx", 7.1).cat(Dev).clean(Ask)]), g("其他", 2.7, 18)]).cat(App),
                        g("npm-cache", 6.4, 40).cat(Cache).clean(Auto),
                        g("Temp", 4.9, 50).cat(Cache).clean(Auto),
                        d("Google", vec![d("Chrome", vec![d("User Data", vec![
                            d("Default", vec![
                                g("Cache", 2.1, 10).clean(Auto),
                                g("Code Cache", 0.9, 6).clean(Auto),
                                d("Service Worker", vec![g("CacheStorage", 0.4, 4).clean(Auto)]),
                                f("Bookmarks", 0.0),
                                f("Preferences", 0.0),
                            ]),
                            g("GrShaderCache", 0.2, 2).clean(Auto),
                            g("ShaderCache", 0.2, 2).clean(Auto),
                        ])])]).cat(Cache),
                        d("Programs", vec![
                            d("Python", vec![g("Python313", mb(212.0), 10)]),
                            g("Microsoft VS Code", mb(412.0), 10),
                            g("Ollama", 1.4, 6),
                            g("其他", 3.1 - mb(212.0) - mb(412.0) - 1.4, 10),
                        ]).cat(App),
                        d("JetBrains", vec![d("IntelliJIdea2025.3", vec![g("caches", 2.9, 14).clean(Auto), f("port", 0.0)])]).cat(Cache),
                        d("Microsoft", vec![d("Edge", vec![d("User Data", vec![
                            d("Default", vec![
                                g("Cache", 1.5, 8).clean(Auto),
                                g("Code Cache", 0.6, 4).clean(Auto),
                                g("GPUCache", 0.2, 2).clean(Auto),
                                f("Bookmarks", 0.0),
                            ]),
                            g("GrShaderCache", 0.1, 2).clean(Auto),
                        ])])]).cat(Cache),
                        d("pip", vec![g("cache", 1.4, 12).clean(Auto)]).cat(Cache),
                        d("Android", vec![d("Sdk", vec![d("platforms", vec![g("android-36", 1.2, 8)]), g("system-images", 3.0, 6)])]).cat(Dev),
                    ]),
                    d("Roaming", vec![
                        g("Code", 2.2, 12), g("Slack", 1.3, 8), g("discord", 1.1, 8), g("npm", 0.6, 6),
                        d("nvm", vec![g("v24.12.0", mb(96.0), 8), g("v22.21.1", mb(91.0), 8), g("v18.20.8", mb(81.0), 8)]).cat(Dev),
                        g("DBeaverData", mb(138.0), 6), g("GitHub CLI", mb(1.0), 1),
                        g("其他", 4.4 - mb(96.0 + 91.0 + 81.0) - mb(138.0) - mb(1.0), 30),
                    ]).cat(App),
                    g("LocalLow", 2.1, 12).cat(App),
                ]),
                d("Projects", vec![
                    // project dates: idle 74 / 41 / 0 / 3 days before TODAY, as the design's one-click board
                    d("notes-sync", vec![
                        g("target", 19.8, 70).cat(Dev).clean(Auto),
                        g("src", 0.4, 10).modified("2026-09-24"),
                        g("其他", 1.5, 8).modified("2026-09-24"),
                        marker("Cargo.toml", "2026-09-24"),
                    ]),
                    d("ml-playground", vec![
                        g("data", 9.9, 14).cat(Doc).modified("2026-10-27")
                            .with(vec![dup("ml-dataset-v3.zip", 2457.6, Pack, "2026-03-02")]),
                        g(".venv", 7.6, 40).clean(Auto).with(vec![f("pyvenv.cfg", 0.0)]),
                        g("其他", 0.9, 8).modified("2026-10-27"),
                        marker("pyproject.toml", "2026-10-27"),
                    ]),
                    d("weather-cli", vec![
                        g("node_modules", 4.9, 60).clean(Auto),
                        g("dist", 0.4, 6).clean(Auto),
                        g("其他", 1.0, 8).modified("2026-12-07"),
                        marker("package.json", "2026-12-07"),
                    ]),
                    g("old-experiments", 4.5, 22).clean(Ask),
                    d("pomelo-site", vec![
                        g("node_modules", 2.8, 40).clean(Auto),
                        g(".next", 0.7, 8).clean(Auto),
                        g("其他", 0.4, 6).modified("2026-12-04"),
                        marker("package.json", "2026-12-04"),
                    ]),
                ]).cat(Dev),
                // the planted duplicates (design DUPES): extras of grain folders, their bytes taken from the grain
                d("Downloads", vec![
                    g("压缩包", 12.4, 9).cat(Pack).clean(Ask).with(vec![
                        dup("ml-dataset-v3.zip", 2457.6, Pack, "2026-03-02"),
                        dup("2026 相册导出.zip", 1228.8, Pack, "2026-10-03"),
                    ]),
                    g("视频", 9.7, 6).cat(Media).with(vec![dup("GX010231.MP4", 3686.4, Media, "2026-08-14")]),
                    g("安装包", 8.3, 14).cat(Pack).clean(Ask)
                        .with(vec![dup("node-v24.11.0-x64.msi", 31.0, Pack, "2026-11-02")]),
                    f("ubuntu-26.04-desktop-amd64.iso", 6.1).cat(Pack).clean(Ask).modified("2026-05-08"),
                    g("其他", 5.1 - (env_user() - 18.0) - (48.0 + 31.0) / 1024.0, 30).cat(Doc),
                    dup("论文终稿.pdf", 48.0, Doc, "2026-05-22"),
                    dup("node-v24.11.0-x64.msi", 31.0, Pack, "2026-11-02"),
                ]),
                g("Videos", 17.9 - 7.0, 16).cat(Media)
                    .with(vec![d("2026-08 海边", vec![dup("GX010231.MP4", 3686.4, Media, "2026-08-14")])]),
                g("Pictures", 18.4 - 7.0, 60).cat(Media).with(vec![dup("2026 相册导出.zip", 1228.8, Pack, "2026-10-03")]),
                g("Documents", 12.9 - 4.0, 50).cat(Doc).with(vec![
                    d("备份", vec![
                        dup("ml-dataset-v3.zip", 2457.6, Pack, "2026-04-19"),
                        // same size, other bytes: never a duplicate
                        f("ml-dataset-v2.zip", 2.4).cat(Pack).modified("2026-01-15"),
                    ]),
                    d("论文", vec![dup("论文终稿.pdf", 48.0, Doc, "2026-05-21")]),
                    d("装机", vec![dup("node-v24.11.0-x64.msi", 31.0, Pack, "2026-11-03")]),
                ]),
                d(".gradle", vec![g("caches", 5.2, 30).clean(Auto), g("其他", 0.7, 6)]).cat(Cache),
                d(".cargo", vec![g("registry", 4.1, 30).clean(Auto), g("bin", 0.7, 6)]).cat(Cache),
                d(".rustup", vec![d("toolchains", vec![
                    g("stable-x86_64-pc-windows-msvc", 1.7, 8),
                    g("nightly-2026-08-02-x86_64-pc-windows-msvc", 1.9, 8),
                ])]).cat(Dev),
                d(".ollama", vec![g("models", 6.3, 12)]).cat(Other),
                d(".cache", vec![d("huggingface", vec![g("hub", 2.8, 10).cat(Other)])]).cat(Cache),
                d(".android", vec![g("avd", 2.6, 6)]).cat(Other),
                d("scoop", vec![
                    d("apps", vec![d("nodejs-lts", vec![g("20.19.5", mb(88.0), 6)]), g("其他", 1.1 - mb(88.0), 12).cat(Other)]),
                    g("cache", 0.4, 8).cat(Other),
                ]).cat(App),
                d("go", vec![d("pkg", vec![g("mod", 0.9, 20).clean(Auto)])]).cat(Cache),
                d(".bun", vec![g("bin", mb(112.0), 4), d("install", vec![g("cache", mb(640.0), 20).cat(Cache).clean(Auto)])]).cat(Dev),
                g(".wdm", mb(712.0), 23).cat(Other).modified("2026-03-11"),
                d(".pyenv", vec![d("pyenv-win", vec![d("versions", vec![g("3.12.10", mb(198.0), 10), g("3.10.11", mb(176.0), 10)])])]).cat(Dev),
                g(".claude", mb(306.0), 12).cat(Other),
                d(".local", vec![d("share", vec![d("claude", vec![d("versions", vec![f("2.3.1", mb(214.0))])])])]).cat(Other),
                d(".nuget", vec![g("packages", 3.2, 20).clean(Auto)]).cat(Cache),
                g(".vscode", 1.1, 10).cat(App),
                g("Desktop", 0.9, 10).cat(Doc).with(vec![
                    dup("论文终稿.pdf", 48.0, Doc, "2026-05-21"),
                    dup("node-v24.11.0-x64.msi", 31.0, Pack, "2026-11-03"),
                ]),
            ]),
            g("Public", 1.2, 8).cat(Doc),
        ]),
        d("Program Files", vec![
            d("Microsoft Visual Studio", vec![d("18", vec![g("Community", 10.6, 30)]), d("2022", vec![g("BuildTools", 14.9 - 10.6, 12)])]),
            d("JetBrains", vec![g("IntelliJ IDEA 2026.3", 4.1, 14), g("PyCharm 2025.2", 6.8 - 4.1, 10)]),
            g("Games", 5.2 - (env_pf() - 1.6), 10),
            g("Microsoft Office", 4.1, 20),
            g("Docker", 3.2, 12),
            d("dotnet", vec![d("sdk", vec![g("10.0.100", 1.2, 8), g("8.0.416", 2.3 - 1.2, 6)])]),
            d("Eclipse Adoptium", vec![g("jdk-25.0.1.8-hotspot", mb(338.0), 8), g("jdk-17.0.17.10-hotspot", mb(301.0), 8)]),
            d("PostgreSQL", vec![g("17", mb(418.0), 8)]),
            g("Git", mb(358.0), 10),
            g("Go", mb(276.0), 8),
            g("DBeaver", mb(262.0), 6),
            g("WSL", mb(236.0), 4),
            g("GitHub CLI", mb(47.0), 2),
            d("WindowsApps", vec![g("Microsoft.DesktopAppInstaller_1.27.350.0_x64", mb(34.0), 4)]),
            g("其他", 2.1 - 1.6, 20),
        ]).cat(App).clean(Lock),
        d("Windows", vec![
            g("WinSxS", 11.8, 80).clean(Ask),
            g("System32", 6.9, 60),
            // what Windows Installer has on record: MSI_KNOWN; the other two packages are nobody's any more
            g("Installer", 4.2, 24).with(vec![
                f("3f2a1c8.msi", 1.1).modified("2025-03-11"),
                f("5b7d20e.msp", 0.5).modified("2026-02-15"),
                f("1d4e88a.msi", 0.6).modified("2026-08-05"),
            ]),
            d("SoftwareDistribution", vec![g("Download", 2.7, 16).cat(Cache).clean(Auto), g("其他", 0.2, 4)]),
            g("SysWOW64", 1.4, 20),
            g("assembly", 1.1, 10),
            g("Temp", 0.8, 12).cat(Cache).clean(Auto),
            g("Fonts", 0.6, 10),
            g("其他", 1.7, 24),
        ]).cat(Sys).clean(Lock),
        f("pagefile.sys", 16.0).cat(Sys).clean(Lock),
        f("hiberfil.sys", 12.7).cat(Sys).clean(Ask),
        d("ProgramData", vec![g("Microsoft", 5.6, 30), g("Package Cache", 4.4, 20).cat(Cache).clean(Ask), g("Docker", 1.1, 6), g("其他", 1.2, 12)]).cat(App).clean(Lock),
        d("Program Files (x86)", vec![d("Windows Kits", vec![g("10", 4.9, 24)]), g("Microsoft", 3.1, 16), g("其他", 1.7, 14)]).cat(App).clean(Lock),
        g("System Volume Information", 9.4, 5).cat(Sys).clean(Ask),
        g("$Recycle.Bin", 3.1, 12).cat(Cache).clean(Auto),
        g("NTFS 元数据", 1.9, 3).cat(Sys).clean(Lock),
        f("swapfile.sys", 0.3).cat(Sys).clean(Lock),
    ])
}

/// D: "Data", 318 GB used.
#[rustfmt::skip]
fn raw_d() -> Raw {
    use Cat::*;
    use Clean::*;
    d("D:", vec![
        d("Games", vec![g("SteamLibrary", 120.0, 40)]).cat(App),
        d("Media", vec![g("Videos", 64.0, 30), g("Photos", 38.5, 60), g("Music", 9.5, 40)]).cat(Media),
        g("Backup", 42.0, 12).cat(Pack).clean(Ask),
        d("Code", vec![
            d("big-monorepo", vec![
                g("node_modules", 6.2, 50).clean(Auto),
                g("src", 1.1, 20).modified("2026-06-30"),
                marker("package.json", "2026-06-30"),
            ]),
            d("rust-lab", vec![
                g("target", 12.4, 40).clean(Auto),
                g("src", 0.3, 8).modified("2026-11-28"),
                marker("Cargo.toml", "2026-11-28"),
            ]),
        ]).cat(Dev),
        g("VMs", 14.0, 4).cat(Dev).clean(Ask),
        g("Documents", 2.0, 30).cat(Doc),
        g("$Recycle.Bin", 1.0, 4).cat(Cache).clean(Auto),
        g("System Volume Information", 7.0, 3).cat(Sys).clean(Lock),
    ])
}

/// E: "USB", 23.4 GB used.
#[rustfmt::skip]
fn raw_e() -> Raw {
    use Cat::*;
    use Clean::*;
    d("E:", vec![
        g("DCIM", 9.8, 60).cat(Media),
        g("Installers", 6.1, 10).cat(Pack).clean(Ask),
        g("Movies", 5.2, 4).cat(Media),
        g("Documents", 2.3, 40).cat(Doc),
    ])
}

/// A Rust-only file of a fake drive (not in data.mjs): what ENV detection reads.
pub enum Literal {
    Text(&'static str),
    /// A program carrying a version resource: (ProductVersion, fixed version).
    Exe(&'static str, [u16; 4]),
}

/// The small files and fake programs on drive `letter` that ENV detection reads (release files, version
/// files, settings, manifests, `node.exe` …). Rust-only: they count 0 logical bytes, so no size of the
/// design moves; folders they need that the tree lacks are made (also at 0 bytes).
#[rustfmt::skip]
pub fn literals(letter: &str) -> Vec<(&'static str, Literal)> {
    use Literal::{Exe, Text};
    if !letter.starts_with('C') {
        return Vec::new();
    }
    vec![
        // Node: nvm (its link C:\Program Files\nodejs → v24.12.0 is the sandbox system view's)
        (r"Users\me\AppData\Roaming\nvm\settings.txt", Text("root: C:\\Users\\me\\AppData\\Roaming\\nvm\r\npath: C:\\Program Files\\nodejs\r\n")),
        (r"Users\me\AppData\Roaming\nvm\v24.12.0\node.exe", Exe("24.12.0", [24, 12, 0, 0])),
        (r"Users\me\AppData\Roaming\nvm\v22.21.1\node.exe", Exe("22.21.1", [22, 21, 1, 0])),
        (r"Users\me\AppData\Roaming\nvm\v18.20.8\node.exe", Exe("18.20.8", [18, 20, 8, 0])),
        (r"Users\me\scoop\apps\nodejs-lts\20.19.5\node.exe", Exe("20.19.5", [20, 19, 5, 0])),
        (r"Users\me\scoop\apps\nodejs-lts\20.19.5\manifest.json", Text("{\n    \"version\": \"20.19.5\"\n}\n")),
        (r"Users\me\scoop\apps\scoop\current\CHANGELOG.md", Text("## [v0.5.3](https://github.com/ScoopInstaller/Scoop/compare/v0.5.2...v0.5.3) - 2025-08-12\n")),
        // Python: python.org, pyenv-win (global 3.12.10, but PATH has Python313 first), the Store alias
        (r"Users\me\AppData\Local\Programs\Python\Python313\python.exe", Exe("3.13.9", [3, 13, 9150, 1013])),
        (r"Users\me\.pyenv\pyenv-win\version", Text("3.12.10\n")),
        (r"Users\me\.pyenv\pyenv-win\shims\python.bat", Text("@echo off\r\n")),
        (r"Users\me\AppData\Local\Microsoft\WindowsApps\python.exe", Exe("0.0.0", [0, 0, 0, 0])),
        (r"Users\me\AppData\Local\Microsoft\WindowsApps\winget.exe", Exe("1.12.350", [1, 12, 350, 0])),
        // Rust
        (r"Users\me\.rustup\settings.toml", Text("version = \"12\"\ndefault_toolchain = \"stable-x86_64-pc-windows-msvc\"\nprofile = \"default\"\n")),
        (r"Users\me\.rustup\toolchains\stable-x86_64-pc-windows-msvc\lib\rustlib\multirust-channel-manifest.toml",
            Text("manifest-version = \"2\"\ndate = \"2025-12-11\"\n\n[pkg.cargo]\nversion = \"0.93.0 (083ac5135 2025-12-05)\"\n\n[pkg.rust]\nversion = \"1.92.0 (ded5c06cf 2025-12-08)\"\n")),
        (r"Users\me\.rustup\toolchains\nightly-2026-08-02-x86_64-pc-windows-msvc\lib\rustlib\multirust-channel-manifest.toml",
            Text("manifest-version = \"2\"\ndate = \"2026-08-02\"\n\n[pkg.rust]\nversion = \"1.94.0-nightly (3f1d2b7a1 2026-08-01)\"\n")),
        (r"Users\me\.cargo\bin\rustc.exe", Exe("1.28.2", [1, 28, 2, 0])),
        (r"Users\me\.cargo\bin\cargo.exe", Exe("1.28.2", [1, 28, 2, 0])),
        // Java
        (r"Program Files\Eclipse Adoptium\jdk-25.0.1.8-hotspot\release", Text("IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_RUNTIME_VERSION=\"25.0.1+8-LTS\"\nJAVA_VERSION=\"25.0.1\"\n")),
        (r"Program Files\Eclipse Adoptium\jdk-25.0.1.8-hotspot\bin\java.exe", Exe("25.0.1", [25, 0, 1, 8])),
        (r"Program Files\Eclipse Adoptium\jdk-17.0.17.10-hotspot\release", Text("IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"17.0.17\"\n")),
        (r"Program Files\Eclipse Adoptium\jdk-17.0.17.10-hotspot\bin\java.exe", Exe("17.0.17", [17, 0, 17, 10])),
        // .NET, Go, Bun
        (r"Program Files\dotnet\dotnet.exe", Exe("10.0.0", [10, 0, 0, 0])),
        (r"Program Files\Go\VERSION", Text("go1.27.3\ntime 2026-11-04T17:30:00Z\n")),
        (r"Program Files\Go\bin\go.exe", Exe("1.27.3", [1, 27, 3, 0])),
        (r"Users\me\.bun\bin\bun.exe", Exe("1.3.4", [1, 3, 4, 0])),
        // Visual Studio: the installer's records, the SDK's headers
        (r"ProgramData\Microsoft\VisualStudio\Packages\_Instances\8f3e2c1a\state.json", Text(r#"{"installationName":"VisualStudio/18.0.1+11205.157","installationPath":"C:\\Program Files\\Microsoft Visual Studio\\18\\Community","installationVersion":"18.0.11205.157","catalogInfo":{"productLineVersion":"2026","productDisplayVersion":"18.0.1"},"product":{"id":"Microsoft.VisualStudio.Product.Community"}}"#)),
        (r"ProgramData\Microsoft\VisualStudio\Packages\_Instances\4b7d9e02\state.json", Text(r#"{"installationName":"VisualStudio/17.14.21+36717.8","installationPath":"C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools","installationVersion":"17.14.36717.8","catalogInfo":{"productLineVersion":"2022","productDisplayVersion":"17.14.21"},"product":{"id":"Microsoft.VisualStudio.Product.BuildTools"}}"#)),
        (r"Program Files (x86)\Windows Kits\10\Include\10.0.26100.0\um\winver.h", Text("/* fake */\n")),
        (r"Program Files (x86)\Windows Kits\10\Include\10.0.22621.0\um\winver.h", Text("/* fake */\n")),
        // JetBrains, VS Code
        (r"Program Files\JetBrains\IntelliJ IDEA 2026.3\product-info.json", Text(r#"{"name": "IntelliJ IDEA", "version": "2026.3", "buildNumber": "263.4204.11", "productCode": "IU"}"#)),
        (r"Program Files\JetBrains\PyCharm 2025.2\product-info.json", Text(r#"{"name": "PyCharm", "version": "2025.2", "buildNumber": "252.23892.515", "productCode": "PY"}"#)),
        (r"Users\me\AppData\Local\Programs\Microsoft VS Code\resources\app\package.json", Text(r#"{"name": "code-oss-dev", "version": "1.107.1"}"#)),
        // Docker, WSL, Ollama, Claude Code
        (r"Program Files\Docker\Docker\Docker Desktop.exe", Exe("4.53.0", [4, 53, 0, 0])),
        (r"Program Files\WSL\wsl.exe", Exe("2.6.1", [2, 6, 1, 0])),
        (r"Users\me\AppData\Local\Programs\Ollama\ollama.exe", Exe("0.13.2", [0, 13, 2, 0])),
        (r"Users\me\.local\bin\claude.exe", Exe("2.3.1", [2, 3, 1, 0])),
        // databases and tools
        (r"Program Files\PostgreSQL\17\bin\postgres.exe", Exe("17.6", [17, 0, 6, 0])),
        (r"Program Files\DBeaver\.eclipseproduct", Text("name=DBeaver\nid=org.jkiss.dbeaver.core.product\nversion=25.3.0\n")),
        (r"Program Files\Git\cmd\git.exe", Exe("2.52.0.windows.1", [2, 52, 0, 1])),
        (r"Program Files\GitHub CLI\gh.exe", Exe("2.83.1", [2, 83, 1, 0])),
    ]
}

/// The extension of pseudo file `i` of a grain folder of category `cat`.
fn pseudo_ext(cat: Cat, i: usize) -> &'static str {
    let pick: &[&'static str] = match cat {
        Cat::Media => &["jpg", "mp4", "png", "mov", "heic"],
        Cat::Doc => &["pdf", "docx", "xlsx", "txt", "pptx"],
        Cat::Pack => &["zip", "exe", "msi", "7z", "iso"],
        Cat::Dev => &["js", "rs", "py", "o", "json"],
        Cat::Sys => &["dll", "sys", "dat", "mui", "bin"],
        Cat::App => &["dll", "pak", "dat", "bin", "json"],
        Cat::Cache => &["bin", "dat", "tmp", "cache", "idx"],
        Cat::Other => &["bin", "dat"],
    };
    pick[i % pick.len()]
}

// ---- derivation (port of data.mjs `finish`; the order of PRNG draws must stay identical) --------------

/// The design's seeded PRNG (mulberry32 seeded by a string hash), bit-for-bit.
struct Rng(u32);

impl Rng {
    fn new(seed: &str) -> Rng {
        // JS strings are UTF-16: length and charCodeAt count code units.
        let units: Vec<u16> = seed.encode_utf16().collect();
        let mut h: u32 = 1_779_033_703 ^ units.len() as u32;
        for &c in &units {
            h = (h ^ c as u32).wrapping_mul(3_432_918_353);
            h = h.rotate_left(13);
        }
        Rng(h)
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        (t ^ (t >> 14)) as f64 / 4_294_967_296.0
    }
}

struct Parent<'a> {
    path: &'a str,
    cat: Cat,
    clean: Option<Clean>,
}

fn finish(raw: Raw, parent: Option<&Parent>) -> Node {
    let path = match parent {
        None => raw.name.to_string(),
        Some(p) => format!("{}\\{}", p.path, raw.name),
    };
    let cat = raw.cat.or(parent.map(|p| p.cat)).unwrap_or(Cat::Other);
    let clean = raw.clean.or(parent.and_then(|p| p.clean));
    let mut r = Rng::new(&path);

    let mut node = Node {
        name: raw.name.to_string(),
        path,
        kind: Kind::Dir,
        bytes: 0,
        files: 0,
        cat,
        clean,
        modified: String::new(),
        grain: false,
        content: raw.content.map(str::to_string),
        children: Vec::new(),
    };

    match raw.body {
        Body::Grain(gb, n) => {
            // heavy-tailed size mix, as in the design
            let ws: Vec<f64> = (0..n).map(|_| r.next().powf(2.6) + 0.02).collect();
            let sum: f64 = ws.iter().sum();
            // named extras (own seeds: the grain's draws stay as in the design); their bytes come out of
            // the pseudo files' share, so the folder keeps the design's size
            let me = Parent { path: &node.path, cat, clean };
            let extra: Vec<Node> = raw.extra.into_iter().map(|c| finish(c, Some(&me))).collect();
            let extra_gb = extra.iter().map(|c| c.bytes as f64).sum::<f64>() / GIB;
            let share = gb - extra_gb;
            node.grain = true;
            node.children = ws
                .iter()
                .enumerate()
                .map(|(i, w)| Node {
                    name: format!("#{i}.{}", pseudo_ext(cat, i)),
                    path: format!("{}\\#{i}.{}", node.path, pseudo_ext(cat, i)),
                    kind: Kind::File,
                    bytes: (share * w / sum * GIB).round() as u64,
                    files: 1,
                    cat,
                    clean,
                    modified: String::new(), // filled below (inherits the folder's)
                    grain: false,
                    content: None,
                    children: Vec::new(),
                })
                .collect();
            let pseudo = node.children.len();
            node.children.extend(extra);
            node.bytes = node.children.iter().map(|c| c.bytes).sum();
            let k = match cat {
                Cat::Media => 180.0,
                Cat::Pack => 6.0,
                _ => 5200.0,
            };
            let extra_files: u64 = node.children[pseudo..].iter().map(|c| c.files).sum();
            node.files = ((gb * k * (0.6 + r.next() * 0.8)).round() as u64).max(3) + extra_files;
        }
        Body::File(gb) => {
            node.kind = Kind::File;
            node.bytes = (gb * GIB).round() as u64;
            node.files = 1;
        }
        Body::Dir(children) => {
            let me = Parent { path: &node.path, cat, clean };
            let mut kids: Vec<Node> = children.into_iter().map(|c| finish(c, Some(&me))).collect();
            kids.sort_by_key(|k| std::cmp::Reverse(k.bytes)); // stable, like Array.prototype.sort
            node.bytes = kids.iter().map(|c| c.bytes).sum();
            node.files = kids.iter().map(|c| c.files).sum();
            node.children = kids;
        }
    }

    let days =
        if clean == Some(Clean::Auto) { (r.next() * 60.0).round() } else { (r.next() * r.next() * 900.0).round() }
            as i64;
    node.modified = raw.modified.map(str::to_string).unwrap_or_else(|| date_string(days_before_today(days)));
    if node.grain {
        // pseudo files inherit the folder's date; named extras keep their own
        for c in node.children.iter_mut().filter(|c| c.name.starts_with('#') && c.kind == Kind::File) {
            c.modified = node.modified.clone();
        }
    }
    node
}

// ---- dates (no chrono: two small civil-calendar conversions, Howard Hinnant's algorithms) -------------

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y as i32, m, d)
}

fn days_before_today(days: i64) -> i64 {
    days_from_civil(TODAY.0, TODAY.1, TODAY.2) - days
}

fn date_string(epoch_days: i64) -> String {
    let (y, m, d) = civil_from_days(epoch_days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `YYYY-MM-DD` → days since 1970-01-01.
pub fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.splitn(3, '-').map(str::parse::<u32>);
    let (y, m, d) = (it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y as i32, m, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values printed by node from design/src/lib/data.mjs.
    #[test]
    fn matches_the_design() {
        let t = tree();
        let used = t.bytes as f64 / GIB;
        assert!((used - 397.9).abs() < 1e-6, "used {used}");

        let store = t.find(&["Users", "me", "AppData", "Local", "pnpm", "store"]).unwrap();
        assert!(store.grain);
        assert_eq!(store.children.len(), 60);
        let want = [0.08763796356625732, 0.632559018418054, 0.1537982309159713];
        for (c, w) in store.children.iter().zip(want) {
            assert_eq!(c.bytes, (w * GIB).round() as u64, "{}", c.path);
        }
        assert_eq!(store.files, 70070);
        assert_eq!(store.modified, "2026-11-20");
        assert_eq!(store.clean, Some(Clean::Auto));
        assert_eq!(store.cat, Cat::Cache);

        let winsxs = t.find(&["Windows", "WinSxS"]).unwrap();
        assert_eq!(winsxs.files, 63898);
        assert_eq!(winsxs.modified, "2026-08-08");
        assert_eq!(winsxs.children[79].bytes, (0.09635091717579067 * GIB).round() as u64);

        let iso = t.find(&["Users", "me", "Downloads", "ubuntu-26.04-desktop-amd64.iso"]).unwrap();
        assert_eq!(iso.modified, "2026-05-08");
        assert_eq!(iso.kind, Kind::File);

        let (mut files, mut dirs) = (0, 0);
        t.walk(&mut |n| match n.kind {
            Kind::File => files += 1,
            Kind::Dir if !n.grain => dirs += 1,
            Kind::Dir => {}
        });
        assert_eq!((files, dirs), (1801, 78));
    }

    #[test]
    fn deterministic_and_sorted() {
        let (a, b) = (tree(), tree());
        let mut pa = Vec::new();
        a.walk(&mut |n| pa.push((n.path.clone(), n.bytes, n.modified.clone())));
        let mut pb = Vec::new();
        b.walk(&mut |n| pb.push((n.path.clone(), n.bytes, n.modified.clone())));
        assert_eq!(pa, pb);
        a.walk(&mut |n| {
            if !n.grain {
                assert!(n.children.windows(2).all(|w| w[0].bytes >= w[1].bytes), "{}", n.path);
            }
        });
        assert_eq!(a.children[0].name, "Users");
    }

    #[test]
    fn other_drives_and_pseudo_names() {
        let (spec, d) = drive("d").unwrap();
        assert_eq!((spec.label, d.name.as_str()), ("Data", "D:"));
        assert!(((d.bytes as f64 / GIB) - 318.0).abs() < 1e-6);
        let (_, e) = drive("E:").unwrap();
        assert!(((e.bytes as f64 / GIB) - 23.4).abs() < 1e-6);
        assert!(drive("F:").is_none());
        let (_, c) = drive("C:").unwrap();
        assert_eq!(c.bytes, tree().bytes);
        let store = c.find(&["Users", "me", "AppData", "Local", "pnpm", "store"]).unwrap();
        assert_eq!(store.children[0].name, "#0.bin");
        assert_eq!(store.children[3].name, "#3.cache");
        let vids = c.find(&["Users", "me", "Videos"]).unwrap();
        // the pseudo files (a planted duplicate sits in a folder of its own)
        assert!(vids.children.iter().filter(|f| f.kind == Kind::File).all(|f| [
            ".jpg", ".mp4", ".png", ".mov", ".heic"
        ]
        .iter()
        .any(|x| f.name.ends_with(x))));
    }

    #[test]
    fn paths_are_windows_style() {
        let t = tree();
        assert_eq!(t.path, "C:");
        assert_eq!(t.find(&["Users", "me"]).unwrap().path, r"C:\Users\me");
    }

    #[test]
    fn calendar_roundtrip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 7)), (2026, 12, 7));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29) + 1), (2024, 3, 1));
        assert_eq!(parse_date("2026-05-08"), Some(days_from_civil(2026, 5, 8)));
        assert_eq!(parse_date("2026-13-08"), None);
        assert_eq!(parse_date("nope"), None);
    }
}
