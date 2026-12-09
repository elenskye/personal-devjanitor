//! Per-node labels of a scanned tree: file category (what the treemap colours by) and protected (`lock`).
//! One top-down pass, computed once per tree (after a scan, after loading from scan.db); not stored.
//! No per-node path strings: the pass carries the matching state down the tree.
//!
//! Category (docs/requirements.md「我的决定」2026-12-08): position first, then extension.
//! - Position: the [`PLACES`] table (anchored at the drive root, `*` = any name) and [`NAMES`] (project
//!   dependency / build folders, at any depth). A place's category holds for everything below it; a
//!   deeper place wins (a cache inside an app area is cache). Name rules only apply outside places
//!   (an app's bundled `node_modules` stays app) or inside dev ones.
//! - Otherwise by extension ([`ext_cat`]): media, doc, pack, else other.
//! - Folders take their place's category (other outside any place).
//!
//! Protected: `crate::protect`, through the same matcher as [`crate::protect::Protect::is_protected`].

use super::tree::{NodeId, Tree};
use crate::protect::{Act, Matcher, Partial, Pat, Protect};
use serde::{Deserialize, Serialize};

/// File category. Order = `CATS` in `src/api/types.ts` (the index is what `MapData.cat` carries).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cat {
    Sys,
    App,
    Dev,
    Cache,
    Media,
    Doc,
    Pack,
    Other,
}

impl Cat {
    pub const ALL: [Cat; 8] = [Cat::Sys, Cat::App, Cat::Dev, Cat::Cache, Cat::Media, Cat::Doc, Cat::Pack, Cat::Other];

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn from_index(i: u8) -> Cat {
        Cat::ALL.get(i as usize).copied().unwrap_or(Cat::Other)
    }
}

use Cat::*;

/// Places, relative to the drive root. Rules may be refined; keep them in this one table.
/// Where two end at the same folder, the first wins; a deeper one always wins.
#[rustfmt::skip]
const PLACES: &[(&str, Cat)] = &[
    // system
    ("Windows", Sys),
    ("Windows.old", Sys),
    ("System Volume Information", Sys),
    ("Recovery", Sys),
    ("Boot", Sys),
    ("bootmgr", Sys),
    ("BOOTNXT", Sys),
    ("pagefile.sys", Sys),
    ("hiberfil.sys", Sys),
    ("swapfile.sys", Sys),
    ("$Recycle.Bin", Cache),
    ("$*", Sys), // NTFS metadata ($MFT, $LogFile, $Extend …), $WinREAgent, $Windows.~BT …
    // apps
    ("Program Files", App),
    ("Program Files (x86)", App),
    ("ProgramData", App),
    (r"Users\*\AppData\Local\Programs", App),
    (r"Users\*\AppData\Local\Packages", App),
    (r"Users\*\AppData\Roaming", App),
    (r"Users\*\AppData\LocalLow", App),
    (r"Users\*\.vscode", App),
    // caches (deeper than the app / system places above: they win)
    (r"Windows\Temp", Cache),
    (r"Windows\SoftwareDistribution\Download", Cache),
    (r"Windows\Prefetch", Cache),
    (r"ProgramData\Package Cache", Cache),
    (r"ProgramData\Microsoft\Windows\WER", Cache),
    (r"Users\*\AppData\Local\Temp", Cache),
    (r"Users\*\AppData\Local\CrashDumps", Cache),
    (r"Users\*\AppData\Local\Microsoft\Windows\INetCache", Cache),
    (r"Users\*\AppData\Local\Microsoft\Windows\Explorer", Cache),
    (r"Users\*\AppData\Local\npm-cache", Cache),
    (r"Users\*\AppData\Roaming\npm-cache", Cache),
    (r"Users\*\AppData\Local\pnpm", Cache),
    (r"Users\*\AppData\Local\pnpm-cache", Cache),
    (r"Users\*\AppData\Local\Yarn", Cache),
    (r"Users\*\AppData\Local\pip", Cache),
    (r"Users\*\AppData\Local\uv", Cache),
    (r"Users\*\AppData\Local\pypoetry", Cache),
    (r"Users\*\AppData\Local\NuGet", Cache),
    (r"Users\*\AppData\Local\go-build", Cache),
    (r"Users\*\AppData\Local\ms-playwright", Cache),
    (r"Users\*\AppData\Local\electron", Cache),
    (r"Users\*\AppData\Local\electron-builder", Cache),
    (r"Users\*\AppData\Local\Google\Chrome", Cache),
    (r"Users\*\AppData\Local\Microsoft\Edge", Cache),
    (r"Users\*\AppData\Local\BraveSoftware", Cache),
    (r"Users\*\AppData\Local\Mozilla", Cache),
    (r"Users\*\AppData\Local\JetBrains", Cache),
    (r"Users\*\AppData\Local\NVIDIA\DXCache", Cache), // GPU shader caches
    (r"Users\*\AppData\Local\NVIDIA\GLCache", Cache),
    (r"Users\*\AppData\LocalLow\NVIDIA\PerDriverVersion", Cache),
    (r"Users\*\AppData\Local\AMD\DxCache", Cache),
    (r"Users\*\AppData\Local\AMD\DxcCache", Cache),
    (r"Users\*\AppData\Local\AMD\GLCache", Cache),
    (r"Users\*\AppData\Local\AMD\VkCache", Cache),
    (r"Users\*\AppData\Local\D3DSCache", Cache),
    (r"Users\*\AppData\Local\Steam\htmlcache", Cache),
    (r"Users\*\AppData\Local\Overwolf\CefBrowserCache", Cache),
    (r"Users\*\AppData\Roaming\*\Cache", Cache), // Electron apps: VS Code, Cursor, Slack, Discord …
    (r"Users\*\AppData\Roaming\*\CachedData", Cache),
    (r"Users\*\AppData\Roaming\*\CachedExtensionVSIXs", Cache),
    (r"Users\*\AppData\Roaming\*\Code Cache", Cache),
    (r"Users\*\AppData\Roaming\*\GPUCache", Cache),
    (r"Users\*\.nuget", Cache),
    (r"Users\*\.gradle", Cache),
    (r"Users\*\.m2", Cache),
    (r"Users\*\.npm", Cache),
    (r"Users\*\.bun\install\cache", Cache),
    (r"Users\*\.conda\pkgs", Cache),
    (r"Users\*\anaconda3\pkgs", Cache),
    (r"Users\*\miniconda3\pkgs", Cache),
    (r"Users\*\.cargo\registry", Cache),
    (r"Users\*\.cargo\git", Cache),
    (r"Users\*\go\pkg\mod", Cache),
    // dev: toolchains, virtual disks
    (r"Users\*\.rustup", Dev),
    (r"Users\*\.cargo", Dev),
    (r"Users\*\go", Dev),
    (r"Users\*\.dotnet", Dev),
    (r"Users\*\AppData\Local\Android", Dev),
    (r"Users\*\AppData\Local\Docker", Dev),
    (r"Users\*\AppData\Local\wsl", Dev),
];

/// `.vhdx` below these is dev (Docker / WSL distro disks), whatever the place says.
const VHDX_DEV: &[&str] =
    &[r"Users\*\AppData\Local\Docker", r"Users\*\AppData\Local\Packages", r"Users\*\AppData\Local\wsl"];

/// Project dependency / build folders, matched by name at any depth outside other places.
/// (`target`: Cargo and Maven both build there.)
const NAMES: &[&str] = &[
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".parcel-cache",
    ".pytest_cache",
    ".mypy_cache",
    ".tox",
    ".gradle",
    ".git",
    "target",
];

/// Category of a file name by its extension.
pub fn ext_cat(name: &str) -> Cat {
    let Some(ext) = ext_of(name) else { return Other };
    let mut buf = [0u8; 12];
    if ext.len() > buf.len() {
        return Other;
    }
    for (b, c) in buf.iter_mut().zip(ext.bytes()) {
        *b = c.to_ascii_lowercase();
    }
    match &buf[..ext.len()] {
        // images
        b"jpg" | b"jpeg" | b"png" | b"gif" | b"bmp" | b"webp" | b"heic" | b"heif" | b"tif" | b"tiff" | b"raw"
        | b"cr2" | b"cr3" | b"nef" | b"arw" | b"dng" | b"svg" | b"psd" | b"avif" | b"jxl"
        // audio
        | b"mp3" | b"wav" | b"flac" | b"aac" | b"m4a" | b"ogg" | b"opus" | b"wma" | b"aiff" | b"ape"
        // video
        | b"mp4" | b"mkv" | b"mov" | b"avi" | b"wmv" | b"flv" | b"webm" | b"m4v" | b"mpg" | b"mpeg" | b"m2ts"
        | b"mts" | b"3gp" | b"vob" => Media,
        b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"odt" | b"ods" | b"odp" | b"rtf"
        | b"txt" | b"md" | b"csv" | b"epub" | b"mobi" | b"azw3" | b"djvu" | b"xps" | b"pages" | b"numbers"
        | b"key" | b"one" | b"tex" => Doc,
        b"exe" | b"msi" | b"msix" | b"msixbundle" | b"appx" | b"appxbundle" | b"iso" | b"img" | b"zip" | b"7z"
        | b"rar" | b"tar" | b"gz" | b"tgz" | b"xz" | b"txz" | b"zst" | b"bz2" | b"cab" | b"dmg" | b"apk" => Pack,
        _ => Other,
    }
}

/// The extension without the dot: the last `.` part; none for no dot, a leading-dot-only name
/// (`.gitignore`) or a trailing dot.
pub fn ext_of(name: &str) -> Option<&str> {
    let dot = name.rfind('.')?;
    (dot > 0 && dot + 1 < name.len()).then(|| &name[dot + 1..])
}

const LOCK_BIT: u8 = 0x80;
/// A privacy folder or inside one (`Settings::privacy`).
const PRIVATE_BIT: u8 = 0x40;
/// One-click cleanable / for the owner to decide (`crate::clean::mark`).
const ASK_BIT: u8 = 0x20;
const AUTO_BIT: u8 = 0x10;
/// A folder with a privacy folder somewhere below it.
const HOLDS_PRIVATE_BIT: u8 = 0x08;
const CAT_MASK: u8 = 0x07;
/// The bits that depend on settings and the clean rules (cleared by [`Labels::clear_marks`]).
const MARKS: u8 = PRIVATE_BIT | ASK_BIT | AUTO_BIT | HOLDS_PRIVATE_BIT;

/// What cleaning makes of a node (`Row.clean`): `auto` = inside an item of one-click cleaning, `ask` =
/// listed for the owner to decide (big file, installer / archive, system item).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleanMark {
    Auto,
    Ask,
}

/// Category and lock of every node, index = [`NodeId`]; plus the privacy and clean marks set by
/// [`Labels::mark_private`] and `crate::clean::mark`. Nodes not reachable from the root (removed) keep
/// `Other`, unlocked.
#[derive(Clone, Debug)]
pub struct Labels {
    bits: Vec<u8>,
}

impl Labels {
    pub fn compute(tree: &Tree, protect: &Protect) -> Labels {
        let m = matcher(protect);
        let mut bits = vec![Other as u8; tree.len()];
        if tree.is_empty() {
            return Labels { bits };
        }
        bits[0] = Other as u8 | if m.root_locked() { LOCK_BIT } else { 0 };

        /// A folder whose children are being labelled.
        struct Frame {
            node: NodeId,
            next: u32,
            /// The place's category; `NONE` = no place (extension decides).
            ctx: u8,
            lock_tree: bool,
            vhdx: bool,
            /// Range in `arena`.
            parts: (u32, u32),
        }
        const NONE: u8 = 0xff;
        let mut arena: Vec<Partial> = m.start().to_vec();
        let mut stack =
            vec![Frame { node: 0, next: 0, ctx: NONE, lock_tree: false, vhdx: false, parts: (0, arena.len() as u32) }];
        let mut scratch: Vec<Partial> = Vec::new();
        while let Some(f) = stack.last_mut() {
            let kids = tree.children(f.node);
            let Some(&c) = kids.get(f.next as usize) else {
                let done = stack.pop().expect("non-empty");
                arena.truncate(done.parts.0 as usize);
                continue;
            };
            f.next += 1;
            let (ctx, lock_tree, vhdx, parts) = (f.ctx, f.lock_tree, f.vhdx, f.parts);
            let name = tree.name(c);
            let node = tree.node(c);
            scratch.clear();
            let open = ctx == NONE || ctx == Dev as u8;
            let st = m.step(&arena[parts.0 as usize..parts.1 as usize], name, open, &mut scratch);
            let here = st.cat.or(st.any_cat).unwrap_or(ctx);
            let lock = lock_tree || st.lock_here || st.lock_below;
            let vhdx = vhdx || st.vhdx;
            let cat = if node.is_dir {
                if here == NONE {
                    Other as u8
                } else {
                    here
                }
            } else if vhdx && ext_of(name).is_some_and(|e| e.eq_ignore_ascii_case("vhdx")) {
                Dev as u8
            } else if here == NONE {
                ext_cat(name) as u8
            } else {
                here
            };
            bits[c as usize] = cat | if lock { LOCK_BIT } else { 0 };
            if node.is_dir && !tree.children(c).is_empty() {
                let start = arena.len() as u32;
                arena.extend_from_slice(&scratch);
                stack.push(Frame {
                    node: c,
                    next: 0,
                    ctx: here,
                    lock_tree: lock_tree || st.lock_tree,
                    vhdx,
                    parts: (start, arena.len() as u32),
                });
            }
        }
        Labels { bits }
    }

    pub fn cat(&self, id: NodeId) -> Cat {
        Cat::from_index(self.bits[id as usize] & CAT_MASK)
    }

    pub fn lock(&self, id: NodeId) -> bool {
        self.bits[id as usize] & LOCK_BIT != 0
    }

    /// A privacy folder or anything inside one.
    pub fn private(&self, id: NodeId) -> bool {
        self.bits[id as usize] & PRIVATE_BIT != 0
    }

    /// Strictly inside a privacy folder (the folder itself is not: it is shown, closed).
    pub fn inside_private(&self, tree: &Tree, id: NodeId) -> bool {
        id != 0 && self.private(id) && self.private(tree.node(id).parent)
    }

    /// A folder with a privacy folder below it (recycling or cleaning it would touch that folder).
    pub fn holds_private(&self, id: NodeId) -> bool {
        self.bits[id as usize] & HOLDS_PRIVATE_BIT != 0
    }

    /// `Row.clean`: none for protected or private nodes; auto wins over ask.
    pub fn clean(&self, id: NodeId) -> Option<CleanMark> {
        let b = self.bits[id as usize];
        if b & (LOCK_BIT | PRIVATE_BIT) != 0 {
            None
        } else if b & AUTO_BIT != 0 {
            Some(CleanMark::Auto)
        } else if b & ASK_BIT != 0 {
            Some(CleanMark::Ask)
        } else {
            None
        }
    }

    /// Clears the privacy and clean marks (before marking them again for new settings).
    pub fn clear_marks(&mut self) {
        for b in &mut self.bits {
            *b &= !MARKS;
        }
    }

    /// Marks `id` and its whole (live) subtree.
    pub(crate) fn mark_tree(&mut self, tree: &Tree, id: NodeId, mark: CleanMark) {
        let bit = match mark {
            CleanMark::Auto => AUTO_BIT,
            CleanMark::Ask => ASK_BIT,
        };
        self.set_tree(tree, id, bit);
    }

    fn set_tree(&mut self, tree: &Tree, id: NodeId, bit: u8) {
        let mut stack = vec![id];
        while let Some(x) = stack.pop() {
            self.bits[x as usize] |= bit;
            stack.extend_from_slice(tree.children(x));
        }
    }

    /// Marks the privacy folders `rels` (relative to the drive root; missing ones are ignored), everything
    /// inside them, and every folder above them as holding one.
    pub fn mark_private(&mut self, tree: &Tree, rels: &[String]) {
        for rel in rels {
            let Some(id) = tree.find(rel) else { continue };
            self.set_tree(tree, id, PRIVATE_BIT);
            let mut cur = id;
            while cur != 0 {
                cur = tree.node(cur).parent;
                self.bits[cur as usize] |= HOLDS_PRIVATE_BIT;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.bits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }
}

/// The places, the vhdx rule and the protected patterns in one table; name rules on the side.
fn matcher(protect: &Protect) -> Matcher {
    let mut pats: Vec<Pat> = PLACES.iter().map(|&(p, c)| Pat::new(p, Act::Cat(c as u8))).collect();
    pats.extend(VHDX_DEV.iter().map(|p| Pat::new(p, Act::VhdxDev)));
    pats.extend(protect.patterns().iter().cloned());
    let names: Vec<(&str, u8)> = NAMES.iter().map(|&n| (n, Dev as u8)).collect();
    Matcher::new(pats, &names)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::scan::{attr, Entry, Source};
    use std::time::Instant;

    /// A tree from `\`-paths; a trailing `\` makes a folder.
    pub(crate) fn tree_of(paths: &[&str]) -> Tree {
        let mut entries = vec![Entry {
            id: 0,
            parent: 0,
            name: String::new(),
            is_dir: true,
            len: 0,
            alloc: 0,
            modified: 0,
            attrs: attr::DIRECTORY,
            file_key: None,
        }];
        let mut ids: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for p in paths {
            let is_dir = p.ends_with('\\');
            let comps: Vec<&str> = p.trim_end_matches('\\').split('\\').collect();
            let mut parent = 0;
            for (i, c) in comps.iter().enumerate() {
                let key = comps[..=i].join("\\").to_lowercase();
                let last = i + 1 == comps.len();
                let id = match ids.get(&key) {
                    Some(&id) => id,
                    None => {
                        let id = entries.len() as u64;
                        let dir = !last || is_dir;
                        entries.push(Entry {
                            id,
                            parent,
                            name: (*c).into(),
                            is_dir: dir,
                            len: if dir { 0 } else { 1000 },
                            alloc: if dir { 0 } else { 4096 },
                            modified: 0,
                            attrs: if dir { attr::DIRECTORY } else { 0 },
                            file_key: None,
                        });
                        ids.insert(key, id);
                        id
                    }
                };
                parent = id;
            }
        }
        Tree::build(Source::Walk, 0, entries, None)
    }

    fn label(t: &Tree, l: &Labels, p: &str) -> (Cat, bool) {
        let id = t.find(p).unwrap_or_else(|| panic!("no {p}"));
        (l.cat(id), l.lock(id))
    }

    #[test]
    fn extensions() {
        assert_eq!(ext_cat("a.JPG"), Media);
        assert_eq!(ext_cat("movie.mkv"), Media);
        assert_eq!(ext_cat("x.tar.gz"), Pack);
        assert_eq!(ext_cat("setup.EXE"), Pack);
        assert_eq!(ext_cat("report.docx"), Doc);
        assert_eq!(ext_cat("main.rs"), Other);
        assert_eq!(ext_cat("app.ts"), Other, "TypeScript, not a video stream");
        assert_eq!(ext_cat(".gitignore"), Other);
        assert_eq!(ext_cat("README"), Other);
        assert_eq!(ext_cat("file."), Other);
        assert_eq!(ext_cat("名字.pdf"), Doc);
        assert_eq!(ext_cat("x.averyveryverylongextension"), Other);
        assert_eq!(ext_of("a.b.c"), Some("c"));
        assert_eq!(ext_of(".bashrc"), None);
    }

    #[test]
    fn places_names_and_extensions() {
        let t = tree_of(&[
            r"Windows\System32\kernel32.dll",
            r"Windows\Temp\x.tmp",
            r"Windows\SoftwareDistribution\Download\kb.cab",
            r"Windows\Web\wall.jpg",
            r"Program Files\App\video.mp4",
            r"Program Files\nodejs\node_modules\npm\index.js",
            r"ProgramData\Package Cache\{id}\setup.msi",
            r"pagefile.sys",
            r"$MFT",
            r"$Recycle.Bin\S-1\$R1.iso",
            r"Users\me\AppData\Local\Temp\a.bin",
            r"Users\me\AppData\Local\Docker\wsl\data\ext4.vhdx",
            r"Users\me\AppData\Local\Packages\Canonical.Ubuntu\LocalState\ext4.vhdx",
            r"Users\me\AppData\Local\Packages\Other\settings.dat",
            r"Users\me\AppData\Roaming\Code\User\settings.json",
            r"Users\me\AppData\Roaming\Code\CachedData\x.bin",
            r"Users\me\AppData\Local\pnpm\store\v3\x",
            r"Users\me\.cargo\bin\cargo.exe",
            r"Users\me\.cargo\registry\cache\x.crate",
            r"Users\me\go\pkg\mod\x.zip",
            r"Users\me\go\bin\gopls.exe",
            r"Users\me\code\app\node_modules\left-pad\logo.png",
            r"Users\me\code\app\src\main.ts",
            r"Users\me\code\app\target\debug\app.exe",
            r"Users\me\code\app\.git\objects\pack\p.pack",
            r"Users\me\Downloads\x.iso",
            r"Users\me\Downloads\notes",
            r"Users\me\Pictures\cat.heic",
            r"Users\me\Documents\Empty\",
        ]);
        let l = Labels::compute(&t, &Protect::base());
        let cases: &[(&str, Cat, bool)] = &[
            ("", Other, true),
            ("Windows", Sys, true),
            (r"Windows\System32\kernel32.dll", Sys, true),
            (r"Windows\Temp\x.tmp", Cache, true),
            (r"Windows\SoftwareDistribution\Download\kb.cab", Cache, true),
            (r"Windows\Web\wall.jpg", Sys, true),
            (r"Program Files\App\video.mp4", App, true),
            (r"Program Files\nodejs\node_modules\npm\index.js", App, true),
            ("ProgramData", App, true),
            (r"ProgramData\Package Cache\{id}\setup.msi", Cache, false),
            ("pagefile.sys", Sys, true),
            ("$MFT", Sys, true),
            (r"$Recycle.Bin\S-1\$R1.iso", Cache, true),
            ("Users", Other, true),
            (r"Users\me", Other, true),
            (r"Users\me\AppData", Other, true),
            (r"Users\me\AppData\Local\Temp", Cache, false),
            (r"Users\me\AppData\Local\Temp\a.bin", Cache, false),
            (r"Users\me\AppData\Local\Docker\wsl\data\ext4.vhdx", Dev, false),
            (r"Users\me\AppData\Local\Packages\Canonical.Ubuntu\LocalState\ext4.vhdx", Dev, false),
            (r"Users\me\AppData\Local\Packages\Other\settings.dat", App, false),
            (r"Users\me\AppData\Roaming", App, true),
            (r"Users\me\AppData\Roaming\Code\User\settings.json", App, false),
            (r"Users\me\AppData\Roaming\Code\CachedData\x.bin", Cache, false),
            (r"Users\me\AppData\Local\pnpm\store\v3\x", Cache, false),
            (r"Users\me\.cargo\bin\cargo.exe", Dev, false),
            (r"Users\me\.cargo\registry\cache\x.crate", Cache, false),
            (r"Users\me\go\pkg\mod\x.zip", Cache, false),
            (r"Users\me\go\bin\gopls.exe", Dev, false),
            (r"Users\me\code", Other, false),
            (r"Users\me\code\app\node_modules", Dev, false),
            (r"Users\me\code\app\node_modules\left-pad\logo.png", Dev, false),
            (r"Users\me\code\app\src\main.ts", Other, false),
            (r"Users\me\code\app\target\debug\app.exe", Dev, false),
            (r"Users\me\code\app\.git\objects\pack\p.pack", Dev, false),
            (r"Users\me\Downloads\x.iso", Pack, false),
            (r"Users\me\Downloads\notes", Other, false),
            (r"Users\me\Pictures\cat.heic", Media, false),
            (r"Users\me\Documents\Empty", Other, false),
        ];
        for &(p, cat, lock) in cases {
            assert_eq!(label(&t, &l, p), (cat, lock), "{p}");
        }
    }

    /// The tree pass and the single-path check agree on every node.
    #[test]
    fn tree_pass_agrees_with_is_protected() {
        let t = tree_of(&[
            r"Windows\System32\x.dll",
            r"Users\me\NTUSER.DAT",
            r"Users\me\ntuser.dat.LOG1",
            r"Users\me\AppData\Roaming\Microsoft\Protect\k",
            r"Users\me\AppData\Roaming\Microsoft\Windows\Recent\a.lnk",
            r"Users\me\AppData\Local\Microsoft\Credentials\c",
            r"Users\me\AppData\Local\Microsoft\Edge\User Data\x",
            r"Users\me\AppData\Local\com.elenskye.devjanitor\scan.db",
            r"Users\me\Downloads\x.iso",
            r"Users\Public\Videos\v.mp4",
            r"ProgramData\Microsoft\Windows\WER\r.wer",
            r"ProgramData\Docker\x",
            r"Recovery\WindowsRE\winre.wim",
            r"$Extend\$UsnJrnl",
            r"bootmgr",
            r"Games\x.exe",
        ]);
        let paths =
            crate::paths::Paths::at(r"C:\Users\me\AppData\Local\com.elenskye.devjanitor", crate::mode::Mode::Real);
        for p in [Protect::base(), Protect::for_drive(&paths, "C:")] {
            let l = Labels::compute(&t, &p);
            for id in t.ids() {
                assert_eq!(l.lock(id), p.is_protected(&t.path(id)), "{}", t.path(id));
            }
        }
        let l = Labels::compute(&t, &Protect::for_drive(&paths, "C:"));
        assert!(l.lock(t.find(r"Users\me\AppData\Local\com.elenskye.devjanitor\scan.db").unwrap()));
        assert!(l.lock(t.find(r"Users\me\AppData\Local").unwrap()));
        assert!(!l.lock(t.find(r"Users\me\AppData\Local\Microsoft\Edge").unwrap()));
        let l = Labels::compute(&t, &Protect::base());
        assert!(!l.lock(t.find(r"Users\me\AppData\Local\com.elenskye.devjanitor\scan.db").unwrap()));
    }

    /// The rules against the design: scan the sandbox C: and compare with what the design says of each
    /// item (manifest `cat`, `clean`).
    ///
    /// Deliberate differences (the rules in docs/requirements.md win over the design):
    /// - `NTFS 元数据` stands in for `$MFT`, `$LogFile` … which a real scan sees by those names (sys and
    ///   protected by the `$*` rule); the stand-in's own name matches nothing.
    /// - The design locks all of `ProgramData`; the rule protects its system part (`ProgramData\Microsoft`)
    ///   and `ProgramData` itself (it contains that), not `ProgramData\Docker` or the rest.
    /// - Categories the rules see differently from the design: `.cargo\bin` is a toolchain (dev, the design
    ///   says cache), project folders without a dependency / build name (`src`, `其他`, `old-experiments`) go
    ///   by extension: no position rule guesses project roots.
    #[test]
    fn sandbox_drive_matches_the_design() {
        use crate::sandbox::spec::{Clean, Kind};
        let t = crate::testutil::TempDir::new("labels-sbx");
        let paths = crate::paths::Paths::at(t.path(), crate::mode::Mode::Sandbox);
        let root = paths.sandbox_drive_root("C").unwrap();
        let m = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let mut entries = Vec::new();
        crate::scan::walk::read(&root, 4, &mut |e| entries.push(e), &mut |_| {}).unwrap();
        let tree = Tree::build(Source::Walk, 0, entries, None);
        let labels = Labels::compute(&tree, &Protect::for_drive(&paths, "C:"));

        let (mut same, mut all) = (0u64, 0u64);
        let mut differ: Vec<String> = Vec::new();
        for e in m.entries.iter().filter(|e| e.kind == Kind::File) {
            let id = tree.find(&e.path).unwrap_or_else(|| panic!("{} not scanned", e.path));
            all += e.logical_bytes;
            if labels.cat(id) == e.cat {
                same += e.logical_bytes;
            } else {
                differ.push(format!(
                    "{} {:?}≠{:?} {:.1} GiB",
                    e.path,
                    labels.cat(id),
                    e.cat,
                    e.logical_bytes as f64 / (1u64 << 30) as f64
                ));
            }
        }
        let share = same as f64 / all as f64;
        assert!(
            share >= 0.95,
            "categories agree on {:.1}% of the bytes; differing:\n{}",
            share * 100.0,
            differ.join("\n")
        );

        let deliberate = |p: &str| {
            p.starts_with("NTFS 元数据") || (p.starts_with(r"ProgramData\") && !p.starts_with(r"ProgramData\Microsoft"))
        };
        let mut unlocked = Vec::new();
        for e in m.entries.iter().filter(|e| e.clean == Some(Clean::Lock) && !deliberate(&e.path)) {
            if !labels.lock(tree.find(&e.path).unwrap()) {
                unlocked.push(e.path.clone());
            }
        }
        assert!(unlocked.is_empty(), "locked in the design, not by the rule: {unlocked:?}");
        // and the deliberate ones really are as described
        assert!(!labels.lock(tree.find(r"ProgramData\Docker").unwrap()));
        assert!(
            labels.lock(tree.find("ProgramData").unwrap()) && labels.lock(tree.find(r"ProgramData\Microsoft").unwrap())
        );
        assert!(!labels.lock(tree.find("NTFS 元数据").unwrap()));
    }

    #[test]
    #[ignore = "perf: 1.5M nodes (run with --release)"]
    fn labels_one_and_a_half_million() {
        let mut e = vec![Entry {
            id: 0,
            parent: 0,
            name: String::new(),
            is_dir: true,
            len: 0,
            alloc: 0,
            modified: 0,
            attrs: attr::DIRECTORY,
            file_key: None,
        }];
        let n = 1_500_000u64;
        let names = ["Users", "Windows", "Program Files", "ProgramData", "Projects"];
        for (i, nm) in names.iter().enumerate() {
            e.push(Entry { id: i as u64 + 1, parent: 0, name: (*nm).into(), is_dir: true, ..e[0].clone() });
        }
        let dirs = n / 20;
        for i in 6..dirs {
            let name = if i % 50 == 0 { "node_modules".to_string() } else { format!("d{i}") };
            e.push(Entry { id: i, parent: if i < 60 { i % 5 + 1 } else { i / 8 }, name, is_dir: true, ..e[0].clone() });
        }
        for i in dirs..n {
            e.push(Entry {
                id: i,
                parent: 6 + (i * 7919) % (dirs - 6),
                name: format!("file{i}.{}", ["dll", "jpg", "pdf", "zip", "rs"][(i % 5) as usize]),
                is_dir: false,
                len: 10,
                alloc: 4096,
                modified: 0,
                attrs: 0,
                file_key: None,
            });
        }
        let t = Tree::build(Source::Mft, 0, e, None);
        let p = Protect::base();
        let start = Instant::now();
        let l = Labels::compute(&t, &p);
        eprintln!("labels {} nodes: {:?}", t.len(), start.elapsed());
        assert_eq!(l.len(), t.len());
    }
}
