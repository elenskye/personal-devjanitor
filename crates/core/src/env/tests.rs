//! ENV against the sandbox drives (the design's `design/src/r1/env-data.mjs`) and small temp layouts.

use super::sys::Sys;
use super::*;
use crate::mode::Mode;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::sandbox::{self, Manifest};
use crate::scan::engine::{scan_drive, ScanRequest};
use crate::testutil::TempDir;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The sandbox drives, built; `letters` scanned.
struct Sandbox {
    _t: TempDir,
    paths: Paths,
    scans: Vec<(String, char, Tree, Labels)>,
    manifest: Manifest,
}

impl Sandbox {
    fn new(name: &str, letters: &[char]) -> Sandbox {
        let t = TempDir::new(name);
        let paths = Paths::at(t.path(), Mode::Sandbox);
        paths.ensure().unwrap();
        let mut manifest = None;
        let mut scans = Vec::new();
        for d in crate::drives::sandbox() {
            let letter = d.letter.chars().next().unwrap();
            let root = paths.sandbox_drive_root(&letter.to_string()).unwrap();
            let m = sandbox::materialise(&paths, &root, sandbox::DEFAULT_SCALE).unwrap();
            if letter == 'C' {
                manifest = Some(m);
            }
            if !letters.contains(&letter) {
                continue;
            }
            let req = ScanRequest {
                drive: d,
                mode: Mode::Sandbox,
                sandbox_root: Some(root),
                volume_used: None,
                owner_window: None,
            };
            let out = scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
            let id = format!("{letter}:");
            let labels = Labels::compute(&out.tree, &Protect::for_drive(&paths, &id));
            scans.push((id, letter, out.tree, labels));
        }
        Sandbox { _t: t, paths, scans, manifest: manifest.unwrap() }
    }

    fn report(&mut self, settings: &Settings) -> EnvReport {
        let env = clean::Env::for_mode(Mode::Sandbox);
        for (_, letter, tree, labels) in &mut self.scans {
            clean::mark(tree, labels, &clean::Scope { letter: *letter, env: &env, settings, agent: &[] });
        }
        let drives: Vec<DriveTree> = self
            .scans
            .iter()
            .map(|(id, letter, tree, labels)| DriveTree { drive_id: id, letter: *letter, tree, labels })
            .collect();
        report(&Sys::sandbox(&self.paths), &drives, &env, settings)
    }

    /// Logical bytes of a C: path in the design, and how far a scan may be off (half a scale step a file).
    fn logical(&self, path: &str) -> (u64, u64) {
        let rel = path.strip_prefix(r"C:\").unwrap();
        let e = self.manifest.entry(rel).unwrap_or_else(|| panic!("{rel} not in the manifest"));
        let below = format!("{rel}\\");
        let files = self
            .manifest
            .entries
            .iter()
            .filter(|x| x.kind == sandbox::spec::Kind::File && (x.path == rel || x.path.starts_with(&below)))
            .count() as u64;
        (e.logical_bytes, files.max(1) * sandbox::DEFAULT_SCALE / 2)
    }
}

// ---- env-data.mjs, read as text -------------------------------------------------------------------------

const ENV_DATA: &str = include_str!("../../../../design/src/r1/env-data.mjs");

#[derive(Debug, Default)]
struct WantTool {
    group: String,
    name: String,
    note: Option<String>,
    /// (label, default, old, path)
    versions: Vec<(String, bool, bool, String)>,
    /// (name, path)
    data: Vec<(String, String)>,
}

/// `key: 'x'` / `` key: `x` `` on a line, `${ME}` and `\\` resolved.
fn field(line: &str, key: &str) -> Option<String> {
    let at = line.find(&format!("{key}: "))? + key.len() + 2;
    let q = line[at..].chars().next().filter(|c| *c == '\'' || *c == '`')?;
    let rest = &line[at + 1..];
    let end = rest.find(q)?;
    Some(rest[..end].replace("${ME}", r"C:\\Users\\me").replace(r"\\", r"\"))
}

fn design_tools() -> Vec<WantTool> {
    let mut out: Vec<WantTool> = Vec::new();
    let mut group = String::new();
    let mut in_data = false;
    for line in ENV_DATA.lines().map(str::trim) {
        if line.starts_with("export const UNKNOWN") {
            break;
        }
        if line.starts_with("{ id: ") {
            group = field(line, "id").unwrap();
        } else if line.starts_with("{ name: ") && line.contains(" v: [") {
            out.push(WantTool {
                group: group.clone(),
                name: field(line, "name").unwrap(),
                note: field(line, "note"),
                ..WantTool::default()
            });
            in_data = line.contains("c: [");
        } else if line.starts_with("], c: [") {
            in_data = true;
        } else if line.starts_with("{ v: ") {
            let t = out.last_mut().unwrap();
            let flag = |k: &str| line.contains(&format!("{k}: true"));
            t.versions.push((field(line, "v").unwrap(), flag("def"), flag("old"), field(line, "path").unwrap()));
        } else if in_data && line.starts_with("{ name: ") {
            out.last_mut().unwrap().data.push((field(line, "name").unwrap(), field(line, "path").unwrap()));
        }
    }
    out
}

/// The sandbox's C: as the design draws it: every tool, version row and data row of env-data.mjs, in its
/// order, with its sizes; and its one unknown folder.
#[test]
fn sandbox_matches_the_design() {
    let mut s = Sandbox::new("env-sbx", &['C', 'D', 'E']);
    let r = s.report(&Settings::default());
    let want = design_tools();
    assert_eq!(want.len(), 22, "env-data.mjs read: {want:#?}");

    let got: Vec<(&EnvGroup, &EnvTool)> = r.groups.iter().flat_map(|g| g.tools.iter().map(move |t| (g, t))).collect();
    let names = |v: &[(&EnvGroup, &EnvTool)]| v.iter().map(|(_, t)| t.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&got), want.iter().map(|t| t.name.clone()).collect::<Vec<_>>());
    let near = |what: &str, bytes: Option<u64>, path: &str| {
        let (logical, slack) = s.logical(path);
        let b = bytes.unwrap_or_else(|| panic!("{what}: no size"));
        assert!(b.abs_diff(logical) <= slack, "{what}: {b} vs {logical} (±{slack})");
    };
    for ((g, t), w) in got.iter().zip(&want) {
        let id = serde_json::to_value(g.id).unwrap();
        assert_eq!(id.as_str().unwrap(), w.group, "{}", w.name);
        assert_eq!(t.note, w.note, "{}", w.name);
        let rows: Vec<(String, bool, bool, String)> =
            t.versions.iter().map(|v| (v.label.clone(), v.is_default, v.old, v.path.clone())).collect();
        assert_eq!(rows, w.versions, "{}", w.name);
        let data: Vec<(String, String)> = t.data.iter().map(|d| (d.name.clone(), d.path.clone())).collect();
        assert_eq!(data, w.data, "{}", w.name);
        for v in &t.versions {
            near(&v.path, v.bytes, &v.path);
            let n = v.node.as_ref().unwrap();
            assert_eq!(n.drive_id, "C:");
        }
        for d in &t.data {
            near(&d.path, d.bytes, &d.path);
            assert!(d.node.is_some());
        }
        if t.versions.len() > 1 {
            assert_eq!(t.versions.iter().filter(|v| v.is_default).count(), 1, "{}", w.name);
        }
    }
    assert!(r.unscanned.is_empty());

    // the one folder nobody claims
    let line = ENV_DATA.lines().find(|l| l.starts_with("export const UNKNOWN")).unwrap();
    let (name, path, modified) =
        (field(line, "name").unwrap(), field(line, "path").unwrap(), field(line, "modified").unwrap());
    assert_eq!(r.unknown.len(), 1, "{:#?}", r.unknown);
    let u = &r.unknown[0];
    assert_eq!((u.name.as_str(), u.path.as_str()), (name.as_str(), path.as_str()));
    near(&u.path, Some(u.bytes), &u.path);
    let (y, m, d) = (modified[..4].parse().unwrap(), modified[5..7].parse().unwrap(), modified[8..].parse().unwrap());
    assert_eq!(u.modified, (sandbox::spec::days_from_civil(y, m, d) * 86_400 + 12 * 3600) * 1000);
    // debug build, shared with the other tests running in parallel: 1.2 s seen on the Windows runner
    assert!(r.took_ms < 3000, "{} ms", r.took_ms);

    // the wire format of the contract (src/api/types.ts)
    let v = serde_json::to_value(&r).unwrap();
    let keys = |o: &serde_json::Value| o.as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
    let set = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(keys(&v), set(&["groups", "unknown", "unscanned", "tookMs"]));
    let tool = &v["groups"][0]["tools"][0];
    assert_eq!(keys(tool), set(&["id", "name", "note", "versions", "data"]));
    assert_eq!(
        keys(&tool["versions"][0]),
        set(&["label", "version", "path", "bytes", "by", "isDefault", "old", "ref"])
    );
    assert_eq!(keys(&tool["data"][0]), set(&["name", "path", "bytes", "ref"]));
    assert_eq!(keys(&tool["data"][0]["ref"]), set(&["driveId", "nodeId"]));
    assert_eq!(keys(&v["unknown"][0]), set(&["name", "path", "bytes", "modified", "ref"]));
    assert_eq!(v["groups"][0]["id"], "lang");
}

/// Without a scan of C: the tools are still found (from the disk), sizes are null and C: is listed.
#[test]
fn unscanned_drives_give_null_sizes() {
    let mut s = Sandbox::new("env-unscanned", &['D']);
    let r = s.report(&Settings::default());
    assert_eq!(r.unscanned, vec!["C:".to_string()]);
    let node = r.groups[0].tools.iter().find(|t| t.id == "node").unwrap();
    assert_eq!(node.versions.len(), 4);
    assert!(node.versions.iter().all(|v| v.bytes.is_none() && v.node.is_none()));
    assert!(r.unknown.is_empty(), "unknown folders only on scanned drives");
}

/// A privacy folder is never reported: not as a data row, a version, or an unknown folder.
#[test]
fn privacy_folders_are_never_reported() {
    let mut s = Sandbox::new("env-privacy", &['C']);
    let settings = Settings {
        privacy: vec![r"C:\Users\me\.ollama".into(), r"C:\Users\me\.wdm".into(), r"C:\Users\me\.pyenv".into()],
        ..Settings::default()
    };
    let r = s.report(&settings);
    let all: Vec<&str> = r
        .groups
        .iter()
        .flat_map(|g| &g.tools)
        .flat_map(|t| t.versions.iter().map(|v| v.path.as_str()).chain(t.data.iter().map(|d| d.path.as_str())))
        .chain(r.unknown.iter().map(|u| u.path.as_str()))
        .collect();
    for p in &all {
        assert!(!p.contains(r"\.ollama") && !p.contains(r"\.wdm") && !p.contains(r"\.pyenv"), "{p}");
    }
    let python = r.groups[0].tools.iter().find(|t| t.id == "python").unwrap();
    assert_eq!(python.versions.len(), 1);
    assert_eq!(python.note, None, "one manager left");
    assert!(r.unknown.is_empty());
}

/// Unknown: claimed folders (a tool's data, a clean item, Downloads …) are not listed; a folder below the
/// threshold is not either.
#[test]
fn unknown_folders_are_the_unclaimed_big_ones() {
    let mut s = Sandbox::new("env-unknown", &['C']);
    let r = s.report(&Settings::default());
    let paths: Vec<&str> = r.unknown.iter().map(|u| u.path.as_str()).collect();
    assert_eq!(paths, vec![r"C:\Users\me\.wdm"]);
    // .ollama (6.3 GiB, Ollama's), .gradle (a tool's and a clean item's), .nuget, Downloads: claimed
    for claimed in [r"C:\Users\me\.ollama", r"C:\Users\me\.gradle", r"C:\Users\me\.nuget", r"C:\Users\me\Downloads"] {
        assert!(!paths.contains(&claimed));
    }
    assert!(r.unknown[0].bytes >= UNKNOWN_MIN);
}

// ---- temp layouts ---------------------------------------------------------------------------------------

/// A fake C: in a temp dir, files written as given (`Exe` contents built with a version resource).
struct Layout {
    t: TempDir,
}

impl Layout {
    fn new(name: &str) -> Layout {
        Layout { t: TempDir::new(name) }
    }

    fn root(&self) -> PathBuf {
        self.t.path().to_path_buf()
    }

    fn file(&self, rel: &str, bytes: &[u8]) -> &Self {
        let p = self.root().join(rel.replace('\\', std::path::MAIN_SEPARATOR_STR));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
        self
    }

    fn exe(&self, rel: &str, version: &str) -> &Self {
        let n: Vec<u16> = version.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        let fixed = [0, 1, 2, 3].map(|i| n.get(i).copied().unwrap_or(0));
        self.file(rel, &pe::build(version, fixed))
    }

    fn dir(&self, rel: &str) -> &Self {
        std::fs::create_dir_all(self.root().join(rel.replace('\\', std::path::MAIN_SEPARATOR_STR))).unwrap();
        self
    }

    /// The fake system on this C:, with `path` as PATH and `vars` set.
    fn sys(&self, path: &[&str], vars: &[(&str, &str)]) -> Sys {
        let mut sys = Sys::fake(vec![('C', self.root())]);
        sys.path = path.iter().map(|s| s.to_string()).collect();
        sys.links.clear();
        // the fake's folders only, none of its tool variables (NVM_SYMLINK, JAVA_HOME …)
        let base = ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA"];
        sys.vars.retain(|k, _| base.contains(&k.as_str()) || k.starts_with("SYSTEM"));
        for (k, v) in vars {
            sys.vars.insert(k.to_uppercase(), v.to_string());
        }
        sys
    }
}

fn tools_of(sys: &Sys) -> Vec<EnvTool> {
    let r = report(sys, &[], &clean::Env::for_mode(Mode::Sandbox), &Settings::default());
    r.groups.into_iter().flat_map(|g| g.tools).collect()
}

fn tool<'a>(tools: &'a [EnvTool], id: &str) -> &'a EnvTool {
    tools
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no {id}: {:#?}", tools.iter().map(|t| &t.id).collect::<Vec<_>>()))
}

fn rows(t: &EnvTool) -> Vec<(&str, bool, bool)> {
    t.versions.iter().map(|v| (v.version.as_deref().unwrap_or(""), v.is_default, v.old)).collect()
}

/// GitHub's Windows runner: installers' folders, the tool cache and `JAVA_HOME_*` variables.
#[test]
fn detects_a_runner_like_layout() {
    let l = Layout::new("env-runner");
    l.exe(r"Program Files\nodejs\node.exe", "22.21.1")
        .exe(r"hostedtoolcache\windows\Python\3.12.10\x64\python.exe", "3.12.10")
        .exe(r"hostedtoolcache\windows\Python\3.9.13\x64\python.exe", "3.9.13")
        .file(r"hostedtoolcache\windows\Python\3.12.10\x64.complete", b"")
        .file(r"hostedtoolcache\windows\go\1.24.6\x64\VERSION", b"go1.24.6\n")
        .file(r"hostedtoolcache\windows\Java_Temurin-Hotspot_jdk\21.0.8-9.0\x64\release", b"JAVA_VERSION=\"21.0.8\"\n")
        .file(r"hostedtoolcache\windows\Java_Temurin-Hotspot_jdk\17.0.16-8\x64\release", b"JAVA_VERSION=\"17.0.16\"\n")
        .dir(r"Program Files\dotnet\sdk\9.0.305")
        .dir(r"Program Files\dotnet\sdk\8.0.414");
    let java17 = r"C:\hostedtoolcache\windows\Java_Temurin-Hotspot_jdk\17.0.16-8\x64";
    let sys = l.sys(
        &[r"C:\hostedtoolcache\windows\Python\3.12.10\x64", r"C:\Program Files\nodejs", r"C:\Program Files\dotnet"],
        &[("JAVA_HOME", java17), ("JAVA_HOME_17_X64", java17), ("RUNNER_TOOL_CACHE", r"C:\hostedtoolcache\windows")],
    );
    let t = tools_of(&sys);
    assert_eq!(rows(tool(&t, "node")), vec![("22.21.1", true, false)]);
    // PATH picks 3.12 over the newer-looking order; 3.9 is past its end
    assert_eq!(rows(tool(&t, "python")), vec![("3.12.10", true, false), ("3.9.13", false, true)]);
    assert_eq!(rows(tool(&t, "go")), vec![("1.24.6", true, false)]);
    // no java on PATH: JAVA_HOME is the setting
    assert_eq!(rows(tool(&t, "java")), vec![("17.0.16", true, false), ("21.0.8", false, false)]);
    // dotnet on PATH: the newest SDK in it; .NET 8 ended 2026-11-10
    assert_eq!(rows(tool(&t, "dotnet")), vec![("9.0.305", true, false), ("8.0.414", false, true)]);
    for x in &t {
        for v in &x.versions {
            assert!(v.bytes.is_none() && Path::new(&l.root()).exists());
        }
    }
}

/// A full version in a folder's name beats the exe's resource (the runner's R.exe in `R-4.6.2` says 3.0.0).
#[test]
fn folder_name_version_beats_the_exe() {
    let l = Layout::new("env-rname");
    l.exe(r"Program Files\R\R-4.6.2\bin\R.exe", "3.0.0");
    let t = tools_of(&l.sys(&[], &[]));
    assert_eq!(rows(tool(&t, "r")), vec![("4.6.2", true, false)]);
}

/// Defaults: the first PATH hit wins (WindowsApps aliases skipped), else the tool's setting, else newest.
#[test]
fn default_follows_path_then_setting_then_newest() {
    let l = Layout::new("env-default");
    l.exe(r"Users\me\AppData\Local\Programs\Python\Python311\python.exe", "3.11.9")
        .exe(r"Users\me\AppData\Local\Programs\Python\Python313\python.exe", "3.13.9")
        .exe(r"Users\me\AppData\Local\Microsoft\WindowsApps\python.exe", "0.0.0");
    let apps = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps";
    let p311 = r"C:\Users\me\AppData\Local\Programs\Python\Python311";
    let py = |path: &[&str]| {
        rows(tool(&tools_of(&l.sys(path, &[])), "python"))
            .into_iter()
            .map(|r| (r.0.to_owned(), r.1))
            .collect::<Vec<_>>()
    };
    assert_eq!(py(&[apps, p311]), vec![("3.11.9".into(), true), ("3.13.9".into(), false)]);
    assert_eq!(py(&[apps]), vec![("3.13.9".into(), true), ("3.11.9".into(), false)], "alias only: newest");
    assert_eq!(py(&[]), vec![("3.13.9".into(), true), ("3.11.9".into(), false)]);

    // nvm: the link it switches is the setting when nothing on PATH resolves
    l.dir(r"Users\me\AppData\Roaming\nvm\v20.19.5").dir(r"Users\me\AppData\Roaming\nvm\v22.21.1");
    let nvm = [("NVM_SYMLINK", r"C:\Program Files\nodejs")];
    let mut sys = l.sys(&[], &nvm);
    sys.links.push((r"c:\program files\nodejs".into(), r"C:\Users\me\AppData\Roaming\nvm\v20.19.5".into()));
    let t = tools_of(&sys);
    assert_eq!(rows(tool(&t, "node")), vec![("20.19.5", true, false), ("22.21.1", false, false)]);
    // through PATH (the link's folder) the same
    let mut sys = l.sys(&[r"C:\Program Files\nodejs"], &nvm);
    sys.links.push((r"c:\program files\nodejs".into(), r"C:\Users\me\AppData\Roaming\nvm\v20.19.5".into()));
    l.file(r"Users\me\AppData\Roaming\nvm\v20.19.5\node.exe", b"MZ");
    assert_eq!(rows(tool(&tools_of(&sys), "node"))[0], ("20.19.5", true, false));

    // rustup: .cargo\bin on PATH means rustup's default toolchain
    l.file(r"Users\me\.cargo\bin\rustc.exe", b"MZ")
        .file(r"Users\me\.rustup\settings.toml", b"default_toolchain = \"1.80.0-x86_64-pc-windows-msvc\"\n")
        .dir(r"Users\me\.rustup\toolchains\1.80.0-x86_64-pc-windows-msvc")
        .dir(r"Users\me\.rustup\toolchains\stable-x86_64-pc-windows-msvc");
    let t = tools_of(&l.sys(&[r"C:\Users\me\.cargo\bin"], &[]));
    let rust = tool(&t, "rust");
    let def: Vec<&str> = rust.versions.iter().filter(|v| v.is_default).map(|v| v.label.as_str()).collect();
    assert_eq!(def.len(), 1);
    assert!(def[0].contains("1.80.0"), "{:?}", rust.versions);
}

/// The unknown threshold and claims on a hand-made scan: a big unclaimed dot-folder is found, a
/// claimed one (a tool's data) and a small one are not.
#[test]
fn unknown_threshold_and_claims() {
    use crate::scan::{Entry, Source};
    let mut entries = vec![Entry {
        id: 0,
        parent: 0,
        name: String::new(),
        is_dir: true,
        len: 0,
        alloc: 0,
        modified: 0,
        attrs: 0,
        file_key: None,
    }];
    let mut add = |parent: u64, name: &str, dir: bool, bytes: u64| {
        let id = entries.len() as u64;
        entries.push(Entry {
            id,
            parent,
            name: name.into(),
            is_dir: dir,
            len: bytes,
            alloc: bytes,
            modified: 133_000_000_000_000_000,
            attrs: 0,
            file_key: None,
        });
        id
    };
    let users = add(0, "Users", true, 0);
    let me = add(users, "me", true, 0);
    for (name, mib) in [(".wdm", 700u64), (".tiny", 100), (".gradle", 900)] {
        let d = add(me, name, true, 0);
        add(d, "blob.bin", false, mib << 20);
    }
    let tree = Tree::build(Source::Walk, 0, entries, None);
    let labels = Labels::compute(&tree, &Protect::base());
    let l = Layout::new("env-unknown-tmp");
    l.dir(r"Users\me\.gradle");
    let sys = l.sys(&[], &[]);
    let drives = [DriveTree { drive_id: "C:", letter: 'C', tree: &tree, labels: &labels }];
    let r = report(&sys, &drives, &clean::Env::for_mode(Mode::Sandbox), &Settings::default());
    let found: Vec<(&str, u64)> = r.unknown.iter().map(|u| (u.name.as_str(), u.bytes >> 20)).collect();
    assert_eq!(found, vec![(".wdm", 700)]);
}
