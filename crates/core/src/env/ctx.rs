//! What the detectors work with: the system view, the scans (for folders Windows won't list), small-file
//! readers, path templates, and the PATH lookup that finds a tool's default.

use super::sys::{file_name, join, norm, parent, within, Sys};
use super::{DriveTree, Group};
use crate::clean::rules::name_matches;
use std::io::Read;

/// Small text files (version files, settings, manifests) are read up to this.
pub const SMALL: u64 = 256 * 1024;

pub(crate) struct Ctx<'a> {
    pub sys: &'a Sys,
    pub drives: &'a [DriveTree<'a>],
}

/// One install (a version row) as found.
#[derive(Clone, Debug)]
pub(crate) struct Ver {
    pub label: String,
    pub version: Option<String>,
    pub path: String,
    pub by: Option<String>,
    pub default: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Data {
    pub name: String,
    pub path: String,
}

/// A tool as found, before sizes and order.
#[derive(Clone, Debug)]
pub(crate) struct Tool {
    pub id: &'static str,
    pub name: String,
    pub group: Group,
    pub note: Option<String>,
    pub versions: Vec<Ver>,
    pub data: Vec<Data>,
    /// Program names looked up on PATH for the default (without extension).
    pub exes: &'static [&'static str],
    /// The tool's own idea of its default (a folder), when PATH has none.
    pub setting: Option<String>,
    /// A tool with no versions is shown only from 10 MiB of data.
    pub min_data: bool,
    /// Several managers behind the versions are worth a note.
    pub managers_note: bool,
}

impl Tool {
    pub fn new(id: &'static str, name: &str, group: Group) -> Tool {
        Tool {
            id,
            name: name.to_owned(),
            group,
            note: None,
            versions: Vec::new(),
            data: Vec::new(),
            exes: &[],
            setting: None,
            min_data: false,
            managers_note: false,
        }
    }

    pub fn ver(&mut self, label: impl Into<String>, version: Option<String>, path: &str, by: &str) {
        self.versions.push(Ver {
            label: label.into(),
            version,
            path: norm(path),
            by: (!by.is_empty()).then(|| by.to_owned()),
            default: false,
        });
    }
}

/// Everything detection found, plus the places it knows (claims, for the unknown folders).
#[derive(Default)]
pub(crate) struct Found {
    pub tools: Vec<Tool>,
    /// Windows paths; a segment may hold one `*`.
    pub claims: Vec<String>,
}

impl Found {
    pub fn add(&mut self, t: Tool) {
        self.claims.extend(t.versions.iter().map(|v| v.path.clone()));
        self.claims.extend(t.data.iter().map(|d| d.path.clone()));
        if !t.versions.is_empty() || !t.data.is_empty() {
            self.tools.push(t);
        }
    }

    /// Claims every expansion of a template (unexpanded `*` stay patterns).
    pub fn claim(&mut self, c: &Ctx, tpl: &str) {
        self.claims.extend(c.expand(tpl));
    }
}

impl Ctx<'_> {
    // ---- paths ----

    pub fn home(&self) -> Option<String> {
        self.sys.var("USERPROFILE").map(norm)
    }

    /// One template alternative → a path (may still hold `*` segments); `None` if a variable is missing.
    /// `~` = the user folder; `%NAME%` = a variable.
    fn expand_one(&self, tpl: &str) -> Option<String> {
        let mut s = tpl.trim().to_owned();
        if let Some(rest) = s.strip_prefix('~') {
            s = format!("{}{rest}", self.home()?);
        }
        while let Some(i) = s.find('%') {
            let j = s[i + 1..].find('%')? + i + 1;
            let v = self.sys.var(&s[i + 1..j])?.to_owned();
            s.replace_range(i..=j, &v);
        }
        Some(norm(&s))
    }

    /// Paths of a template: the first `|`-alternative whose variables are all set.
    pub fn expand(&self, tpl: &str) -> Vec<String> {
        tpl.split('|').find_map(|t| self.expand_one(t)).into_iter().collect()
    }

    /// The existing folders a template names (`*` segments matched against folder names).
    pub fn find(&self, tpl: &str) -> Vec<String> {
        let mut out = Vec::new();
        for p in self.expand(tpl) {
            let segs: Vec<&str> = p.split('\\').collect();
            let mut cur = vec![segs[0].to_owned()];
            for s in &segs[1..] {
                let mut next = Vec::new();
                for c in &cur {
                    if s.contains('*') {
                        next.extend(self.dirs(c).into_iter().filter(|n| name_matches(s, n)).map(|n| join(c, &n)));
                    } else {
                        next.push(join(c, s));
                    }
                }
                cur = next;
            }
            out.extend(cur.into_iter().filter(|p| self.exists(p)));
        }
        out
    }

    /// The first existing path of a template.
    pub fn first(&self, tpl: &str) -> Option<String> {
        self.find(tpl).into_iter().next()
    }

    // ---- the disk ----

    fn meta(&self, p: &str) -> Option<std::fs::Metadata> {
        std::fs::metadata(self.sys.local(p)?).ok()
    }

    pub fn exists(&self, p: &str) -> bool {
        self.sys.local(p).is_some_and(|l| std::fs::symlink_metadata(l).is_ok())
    }

    pub fn is_dir(&self, p: &str) -> bool {
        self.meta(p).is_some_and(|m| m.is_dir())
    }

    pub fn is_file(&self, p: &str) -> bool {
        self.meta(p).is_some_and(|m| m.is_file())
    }

    /// Names in a folder (files and folders), sorted. A folder Windows won't list (WindowsApps) is taken
    /// from its drive's scan.
    pub fn names(&self, p: &str) -> Vec<(String, bool)> {
        let Some(local) = self.sys.local(p) else { return Vec::new() };
        let mut out: Vec<(String, bool)> = match std::fs::read_dir(&local) {
            Ok(rd) => rd
                .flatten()
                .map(|e| {
                    let dir = e.file_type().is_ok_and(|t| t.is_dir())
                        || (e.file_type().is_ok_and(|t| t.is_symlink()) && e.path().is_dir());
                    (e.file_name().to_string_lossy().into_owned(), dir)
                })
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => self.tree_names(p),
            Err(_) => Vec::new(),
        };
        out.sort();
        out
    }

    /// Folder names in a folder, sorted.
    pub fn dirs(&self, p: &str) -> Vec<String> {
        self.names(p).into_iter().filter(|(_, d)| *d).map(|(n, _)| n).collect()
    }

    /// A folder's children as its drive's scan saw them.
    fn tree_names(&self, p: &str) -> Vec<(String, bool)> {
        let Some(d) = self.drive_of(p) else { return Vec::new() };
        let Some(id) = d.tree.find(p.get(3..).unwrap_or("")) else { return Vec::new() };
        d.tree
            .children(id)
            .iter()
            .filter(|&&c| d.tree.is_live(c))
            .map(|&c| (d.tree.name(c).to_owned(), d.tree.node(c).is_dir))
            .collect()
    }

    pub fn drive_of(&self, p: &str) -> Option<&DriveTree<'_>> {
        let l = p.chars().next()?;
        self.drives.iter().find(|d| d.letter.eq_ignore_ascii_case(&l))
    }

    /// A small text file (at most `cap` bytes read; a longer file is cut there).
    pub fn read_cap(&self, p: &str, cap: u64) -> Option<String> {
        let f = std::fs::File::open(self.sys.local(p)?).ok()?;
        if !f.metadata().ok()?.is_file() {
            return None;
        }
        let mut buf = Vec::new();
        f.take(cap).read_to_end(&mut buf).ok()?;
        let s = String::from_utf8_lossy(&buf).into_owned();
        Some(s.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(s))
    }

    pub fn read(&self, p: &str) -> Option<String> {
        self.read_cap(p, SMALL)
    }

    /// A program's version from its version resource.
    pub fn exe_version(&self, p: &str) -> Option<String> {
        super::pe::read(&self.sys.local(p)?)?.best()
    }

    /// The first of `exes` (relative to `dir`) that has a version.
    pub fn exes_version(&self, dir: &str, exes: &[&str]) -> Option<String> {
        exes.iter().find_map(|e| self.exe_version(&join(dir, e)))
    }

    // ---- links and the default ----

    /// `p` with every link on the way followed (nvm's `C:\Program Files\nodejs`, scoop's `current`).
    pub fn resolve(&self, p: &str) -> String {
        let mut cur = norm(p);
        'again: for _ in 0..8 {
            let segs: Vec<&str> = cur.split('\\').collect();
            for i in 2..=segs.len() {
                let prefix = segs[..i].join("\\");
                let target = self.sys.link(&prefix).or_else(|| self.scoop_current(&prefix));
                if let Some(t) = target {
                    let rest = segs[i..].join("\\");
                    cur = join(&t, &rest);
                    continue 'again;
                }
            }
            break;
        }
        cur
    }

    /// Scoop's `apps\<app>\current` when it isn't a link (a copy): the version folder its manifest names.
    fn scoop_current(&self, p: &str) -> Option<String> {
        if !file_name(p).eq_ignore_ascii_case("current") || !file_name(&parent(&parent(p))).eq_ignore_ascii_case("apps")
        {
            return None;
        }
        let m = self.read(&join(p, "manifest.json"))?;
        let v = json_str(&m, "version")?;
        let dir = join(&parent(p), &v);
        self.is_dir(&dir).then_some(dir)
    }

    /// The folder the first program of `exes` on PATH really runs from: links, scoop shims, pyenv shims and
    /// rustup's proxies followed; Windows' Store aliases skipped.
    pub fn path_hit(&self, exes: &[&str]) -> Option<String> {
        if exes.is_empty() {
            return None;
        }
        let aliases = self.expand("%LOCALAPPDATA%\\Microsoft\\WindowsApps").pop();
        for dir in self.sys.path() {
            if aliases.as_deref().is_some_and(|a| within(dir, a)) {
                continue;
            }
            let real = self.resolve(dir);
            for exe in exes {
                for ext in [".exe", ".cmd", ".bat", ""] {
                    let f = join(&real, &format!("{exe}{ext}"));
                    if !self.is_file(&f) {
                        continue;
                    }
                    if let Some(t) = self.sys.link(&f) {
                        return Some(self.resolve(&parent(&t)));
                    }
                    if let Some(target) = self.read(&join(&real, &format!("{exe}.shim"))).and_then(|s| shim_target(&s))
                    {
                        return Some(self.resolve(&parent(&target)));
                    }
                    if file_name(&real).eq_ignore_ascii_case("shims")
                        && file_name(&parent(&real)).eq_ignore_ascii_case("pyenv-win")
                    {
                        if let Some(v) = self.pyenv_global(&parent(&real)) {
                            return Some(v);
                        }
                    }
                    if let Some(home) = self.cargo_home() {
                        if real.eq_ignore_ascii_case(&join(&home, "bin")) {
                            if let Some(t) = self.rustup_default() {
                                return Some(t);
                            }
                        }
                    }
                    return Some(real);
                }
            }
        }
        None
    }

    // ---- a few tools' own settings, shared by PATH lookup and detectors ----

    /// pyenv-win's root (`…\.pyenv\pyenv-win`).
    pub fn pyenv_root(&self) -> Option<String> {
        self.first("%PYENV%|%PYENV_ROOT%|~\\.pyenv\\pyenv-win")
    }

    /// The folder of pyenv's global version.
    pub fn pyenv_global(&self, root: &str) -> Option<String> {
        let v = self.sys.var("PYENV_VERSION").map(str::to_owned).or_else(|| {
            self.read(&join(root, "version"))?.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_owned)
        })?;
        let dir = join(&join(root, "versions"), &v);
        self.is_dir(&dir).then_some(dir)
    }

    pub fn cargo_home(&self) -> Option<String> {
        self.expand("%CARGO_HOME%|~\\.cargo").pop()
    }

    pub fn rustup_home(&self) -> Option<String> {
        self.expand("%RUSTUP_HOME%|~\\.rustup").pop()
    }

    /// The folder of rustup's default toolchain (RUSTUP_TOOLCHAIN, else `settings.toml`).
    pub fn rustup_default(&self) -> Option<String> {
        let home = self.rustup_home()?;
        let name = self.sys.var("RUSTUP_TOOLCHAIN").map(str::to_owned).or_else(|| {
            let s = self.read(&join(&home, "settings.toml"))?;
            toml_str(&s, "default_toolchain")
        })?;
        let tc = join(&home, "toolchains");
        let names = self.dirs(&tc);
        // `stable` → `stable-x86_64-pc-windows-msvc`
        let pick = names.iter().find(|n| n.eq_ignore_ascii_case(&name)).or_else(|| {
            names.iter().find(|n| n.to_ascii_lowercase().starts_with(&format!("{}-", name.to_ascii_lowercase())))
        })?;
        Some(join(&tc, pick))
    }
}

/// `path = "C:\…\node.exe"` in a scoop `.shim` file.
fn shim_target(s: &str) -> Option<String> {
    s.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "path").then(|| norm(v.trim().trim_matches('"')))
    })
}

/// `key = "value"` (or `key: value`, `KEY=value`) in a small settings file; quotes trimmed.
pub fn kv(s: &str, key: &str) -> Option<String> {
    s.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix(key)?.trim_start();
        let v = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':'))?;
        let v = v.trim().trim_matches('"').trim();
        (!v.is_empty()).then(|| v.to_owned())
    })
}

/// A top-level string of a TOML file (`key = "value"`).
pub fn toml_str(s: &str, key: &str) -> Option<String> {
    kv(s, key)
}

/// `"key": "value"` anywhere in a JSON text (the first one).
pub fn json_str(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut rest = s;
    while let Some(i) = rest.find(&pat) {
        let after = rest[i + pat.len()..].trim_start();
        if let Some(v) = after.strip_prefix(':') {
            let v = v.trim_start();
            if let Some(v) = v.strip_prefix('"') {
                return v.find('"').map(|j| v[..j].to_owned()).filter(|x| !x.is_empty());
            }
        }
        rest = &rest[i + pat.len()..];
    }
    None
}

/// Numbers of a version, to sort by (`v24.12.0` → [24, 12, 0]).
pub fn ver_key(s: &str) -> Vec<u64> {
    s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).take(6).filter_map(|x| x.parse().ok()).collect()
}

/// A version taken from a folder name: the part from its first digit (`jdk-25.0.1.8-hotspot` → `25.0.1.8-hotspot`).
pub fn digits_from(name: &str) -> Option<String> {
    let i = name.find(|c: char| c.is_ascii_digit())?;
    Some(name[i..].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_parsers() {
        assert_eq!(kv("root: C:\\nvm\npath: C:\\nodejs\n", "path").as_deref(), Some("C:\\nodejs"));
        assert_eq!(kv("JAVA_VERSION=\"25.0.1\"\n", "JAVA_VERSION").as_deref(), Some("25.0.1"));
        assert_eq!(
            toml_str("default_toolchain = \"stable-x86_64-pc-windows-msvc\"", "default_toolchain").as_deref(),
            Some("stable-x86_64-pc-windows-msvc")
        );
        assert_eq!(json_str(r#"{"name": "x", "version":"1.107.1"}"#, "version").as_deref(), Some("1.107.1"));
        assert_eq!(json_str(r#"{"version": 3}"#, "version"), None);
        assert_eq!(
            shim_target("path = \"C:\\Users\\me\\scoop\\apps\\nodejs\\current\\node.exe\"\n").as_deref(),
            Some(r"C:\Users\me\scoop\apps\nodejs\current\node.exe")
        );
        assert!(ver_key("v24.12.0") > ver_key("v22.21.1"));
        assert_eq!(digits_from("jdk-17.0.17.10-hotspot").as_deref(), Some("17.0.17.10-hotspot"));
    }
}
