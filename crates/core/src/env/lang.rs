//! LANG: the big languages, each with its own detector (several installers, a default of its own).

use super::ctx::{digits_from, json_str, kv, toml_str, Ctx, Found, Tool};
use super::pe::leading_version;
use super::sys::{file_name, join};
use super::Group;

pub const INSTALLER: &str = "安装包";
pub const TOOLCACHE: &str = "toolcache";

/// The hosted runners' tool cache (`C:\hostedtoolcache\windows`).
pub(crate) fn toolcache(c: &Ctx) -> Option<String> {
    c.first("%RUNNER_TOOL_CACHE%|%AGENT_TOOLSDIRECTORY%").or_else(|| c.first(r"C:\hostedtoolcache\windows"))
}

/// Tool cache installs of `tool` (`node`, `Python`, `Java_Temurin-Hotspot_jdk`): (version folder name, path of
/// its `x64` folder, or the version folder).
pub(crate) fn toolcache_versions(c: &Ctx, tool: &str) -> Vec<(String, String)> {
    let Some(tc) = toolcache(c) else { return Vec::new() };
    let mut out = Vec::new();
    for t in c.dirs(&tc).into_iter().filter(|t| crate::clean::rules::name_matches(tool, t)) {
        let dir = join(&tc, &t);
        for v in c.dirs(&dir) {
            let vd = join(&dir, &v);
            let x64 = join(&vd, "x64");
            out.push((v, if c.is_dir(&x64) { x64 } else { vd }));
        }
    }
    out
}

/// A scoop root's installs of apps matching `app` (globs): (app, version, path); `current` skipped.
pub(crate) fn scoop_versions(c: &Ctx, app: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for root in scoop_roots(c) {
        let apps = join(&root, "apps");
        for a in c.dirs(&apps).into_iter().filter(|a| crate::clean::rules::name_matches(app, a)) {
            let dir = join(&apps, &a);
            for v in c.dirs(&dir).into_iter().filter(|v| !v.eq_ignore_ascii_case("current")) {
                out.push((a.clone(), v.clone(), join(&dir, &v)));
            }
        }
    }
    out
}

pub(crate) fn scoop_roots(c: &Ctx) -> Vec<String> {
    let mut r: Vec<String> = c.find("%SCOOP%|~\\scoop");
    r.extend(c.find("%SCOOP_GLOBAL%|%ProgramData%\\scoop"));
    r
}

pub fn node(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("node", "Node.js", Group::Lang);
    t.exes = &["node"];
    t.managers_note = true;
    let nvm = c.first("%NVM_HOME%|%APPDATA%\\nvm");
    // nvm's link (C:\Program Files\nodejs) is where nvm's current version shows; not an install itself
    let nvm_link = c
        .expand("%NVM_SYMLINK%")
        .pop()
        .or_else(|| nvm.as_deref().and_then(|n| kv(&c.read(&join(n, "settings.txt"))?, "path")))
        .map(|p| super::sys::norm(&p));
    if let Some(root) = &nvm {
        for v in c
            .dirs(root)
            .into_iter()
            .filter(|v| v.starts_with('v') && v[1..].starts_with(|ch: char| ch.is_ascii_digit()))
        {
            t.ver(&v[1..], Some(v[1..].to_owned()), &join(root, &v), "nvm");
        }
        if let Some(l) = &nvm_link {
            t.setting = c.sys.link(l);
        }
    }
    for dir in c.find("%ProgramFiles%\\nodejs") {
        if c.sys.link(&dir).is_some() || nvm_link.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&dir)) {
            continue;
        }
        let v = c.exe_version(&join(&dir, "node.exe"));
        t.ver(v.clone().unwrap_or_else(|| "Node.js".into()), v, &dir, INSTALLER);
    }
    let fnm = c.first("%FNM_DIR%|%APPDATA%\\fnm");
    if let Some(root) = &fnm {
        let nv = join(root, "node-versions");
        for v in c.dirs(&nv) {
            let ver = v.trim_start_matches('v').to_owned();
            let inst = join(&join(&nv, &v), "installation");
            t.ver(&ver, Some(ver.clone()), if c.is_dir(&inst) { &inst } else { &nv }, "fnm");
        }
    }
    let volta = c.first("%VOLTA_HOME%|%LOCALAPPDATA%\\Volta");
    if let Some(root) = &volta {
        let img = join(root, r"tools\image\node");
        for v in c.dirs(&img) {
            t.ver(&v, Some(v.clone()), &join(&img, &v), "Volta");
        }
    }
    for (_, v, p) in scoop_versions(c, "nodejs*") {
        t.ver(&v, Some(v.clone()), &p, "scoop");
    }
    for (v, p) in toolcache_versions(c, "node") {
        t.ver(&v, Some(v.clone()), &p, TOOLCACHE);
    }
    for (name, tpl) in [
        ("pnpm store", "%LOCALAPPDATA%\\pnpm\\store"),
        ("npm-cache", "%LOCALAPPDATA%\\npm-cache"),
        ("npm 全局", "%APPDATA%\\npm"),
        ("Yarn 缓存", "%LOCALAPPDATA%\\Yarn\\Cache"),
        ("node-gyp", "%LOCALAPPDATA%\\node-gyp"),
    ] {
        data(c, &mut t, name, tpl);
    }
    for p in [
        "%LOCALAPPDATA%\\pnpm",
        "%LOCALAPPDATA%\\pnpm-cache",
        "%LOCALAPPDATA%\\Yarn",
        "~\\.npm",
        "~\\.yarn",
        "~\\.node-gyp",
        "~\\.pnpm-store",
        "~\\.node_repl_history",
        "~\\.npmrc",
    ] {
        f.claim(c, p);
    }
    for p in [&nvm, &fnm, &volta].into_iter().flatten() {
        f.claims.push(p.clone());
    }
    f.add(t);
}

/// A data folder of a tool, if it is there.
pub(crate) fn data(c: &Ctx, t: &mut Tool, name: &str, tpl: &str) {
    for p in c.find(tpl) {
        if !t.data.iter().any(|d| d.path.eq_ignore_ascii_case(&p)) {
            t.data.push(super::ctx::Data { name: name.to_owned(), path: p });
        }
    }
}

/// `Python313` → `3.13`.
fn python_from_folder(name: &str) -> Option<String> {
    let d = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    let d: String = d.chars().take_while(char::is_ascii_digit).collect();
    (d.len() >= 2).then(|| format!("{}.{}", &d[..1], &d[1..]))
}

pub fn python(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("python", "Python", Group::Lang);
    t.exes = &["python"];
    t.managers_note = true;
    for tpl in [
        "%LOCALAPPDATA%\\Programs\\Python\\Python3*",
        "%ProgramFiles%\\Python3*",
        "%ProgramFiles(x86)%\\Python3*",
        "C:\\Python3*",
        "C:\\Python27",
    ] {
        for dir in c.find(tpl) {
            let v = c.exe_version(&join(&dir, "python.exe")).or_else(|| python_from_folder(file_name(&dir)));
            t.ver(v.clone().unwrap_or_else(|| file_name(&dir).to_owned()), v, &dir, INSTALLER);
        }
    }
    // the Python install manager (`py install`)
    for dir in c.find("%LOCALAPPDATA%\\Python\\pythoncore-*") {
        let v = c
            .exe_version(&join(&dir, "python.exe"))
            .or_else(|| digits_from(file_name(&dir)).map(|d| d.split('-').next().unwrap_or("").to_owned()));
        t.ver(v.clone().unwrap_or_else(|| file_name(&dir).to_owned()), v, &dir, "py");
    }
    let pyenv = c.pyenv_root();
    if let Some(root) = &pyenv {
        let vs = join(root, "versions");
        for v in c.dirs(&vs) {
            t.ver(&v, Some(v.clone()), &join(&vs, &v), "pyenv");
        }
        if t.setting.is_none() {
            t.setting = c.pyenv_global(root);
        }
    }
    let uv = c.first("%UV_PYTHON_INSTALL_DIR%|%APPDATA%\\uv\\python");
    if let Some(root) = &uv {
        for v in c.dirs(root).into_iter().filter(|v| !v.starts_with('.')) {
            let mut parts = v.split('-');
            let (imp, ver) = (parts.next().unwrap_or(""), parts.next().map(str::to_owned));
            let label = match (&ver, imp) {
                (Some(x), "cpython") => x.clone(),
                (Some(x), i) => format!("{i} {x}"),
                (None, _) => v.clone(),
            };
            t.ver(label, ver, &join(root, &v), "uv");
        }
    }
    for root in conda_roots(c) {
        let base_ver = conda_python(c, &root);
        t.ver(base_ver.clone().unwrap_or_else(|| "base".to_owned()), base_ver, &root, "Conda");
        let envs = join(&root, "envs");
        for e in c.dirs(&envs) {
            let p = join(&envs, &e);
            if c.is_dir(&join(&p, "conda-meta")) {
                let v = conda_python(c, &p);
                t.ver(v.as_ref().map_or_else(|| e.clone(), |v| format!("{e} {v}")), v, &p, "Conda");
            }
        }
        f.claims.push(root);
    }
    for (_, v, p) in scoop_versions(c, "python*") {
        t.ver(&v, Some(v.clone()), &p, "scoop");
    }
    for (v, p) in toolcache_versions(c, "Python") {
        t.ver(&v, Some(v.clone()), &p, TOOLCACHE);
    }
    for (name, tpl) in [
        ("pip cache", "%LOCALAPPDATA%\\pip\\cache"),
        ("uv cache", "%LOCALAPPDATA%\\uv\\cache"),
        ("Poetry 缓存", "%LOCALAPPDATA%\\pypoetry\\Cache"),
        (".conda", "~\\.conda"),
    ] {
        data(c, &mut t, name, tpl);
    }
    for p in [
        "%LOCALAPPDATA%\\pip",
        "%LOCALAPPDATA%\\uv",
        "%APPDATA%\\uv",
        "%LOCALAPPDATA%\\pypoetry",
        "%APPDATA%\\Python",
        "~\\.pyenv",
        "~\\.ipython",
        "~\\.jupyter",
        "~\\.keras",
        "~\\.matplotlib",
        "~\\.virtualenvs",
        "~\\.cache\\pip",
        "~\\.python_history",
    ] {
        f.claim(c, p);
    }
    f.claims.extend(pyenv);
    f.add(t);
}

fn conda_roots(c: &Ctx) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tpl in [
        "%CONDA%",
        "~\\miniconda3",
        "~\\anaconda3",
        "~\\miniforge3",
        "~\\mambaforge",
        "%LOCALAPPDATA%\\miniconda3",
        "%LOCALAPPDATA%\\anaconda3",
        "%ProgramData%\\miniconda3",
        "%ProgramData%\\Anaconda3",
        "C:\\Miniconda",
        "C:\\Miniconda3",
        "C:\\Anaconda3",
        "C:\\tools\\miniconda3",
        "C:\\tools\\Anaconda3",
    ] {
        for p in c.find(tpl) {
            if c.is_dir(&join(&p, "conda-meta")) && !out.iter().any(|q| q.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
    }
    out
}

/// The Python of a conda environment (`conda-meta\python-3.12.7-h….json`).
fn conda_python(c: &Ctx, env: &str) -> Option<String> {
    c.names(&join(env, "conda-meta")).into_iter().find_map(|(n, _)| {
        let v = n.strip_prefix("python-")?.split('-').next()?;
        v.starts_with(|ch: char| ch.is_ascii_digit()).then(|| v.to_owned())
    })
}

/// `[pkg.rust] version = "1.92.0 (ded5c06cf 2025-12-08)"` in a toolchain's channel manifest (a big file,
/// read line by line until found).
fn rust_manifest_version(c: &Ctx, tc: &str) -> Option<String> {
    use std::io::BufRead;
    let p = c.sys.local(&join(tc, r"lib\rustlib\multirust-channel-manifest.toml"))?;
    let f = std::fs::File::open(p).ok()?;
    let mut in_rust = false;
    for line in std::io::BufReader::new(std::io::Read::take(f, 8 << 20)).lines().map_while(Result::ok) {
        let l = line.trim();
        if l.starts_with('[') {
            in_rust = l == "[pkg.rust]";
        } else if in_rust {
            if let Some(v) = toml_str(l, "version") {
                return Some(v);
            }
        }
    }
    None
}

pub fn rust(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("rust", "Rust", Group::Lang);
    t.exes = &["rustc", "cargo"];
    if let Some(home) = c.rustup_home() {
        let tc = join(&home, "toolchains");
        for name in c.dirs(&tc) {
            let p = join(&tc, &name);
            let full = rust_manifest_version(c, &p)
                .or_else(|| c.read(&join(&p, r"lib\rustlib\src\rust\version")).map(|s| s.trim().to_owned()));
            let num = full.as_deref().and_then(leading_version);
            // `stable-x86_64-pc-windows-msvc` → `stable`; `nightly-2026-08-02-…` → `nightly`; `1.85.0-…` → `1.85.0`
            let channel = name.split('-').next().unwrap_or(&name).to_owned();
            let label = match (&num, channel.as_str()) {
                (Some(v), "nightly") => format!("nightly {}", v.split('.').take(2).collect::<Vec<_>>().join(".")),
                (Some(v), ch) if ch.starts_with(|x: char| x.is_ascii_digit()) => v.clone(),
                (Some(v), ch) => format!("{ch} {v}"),
                (None, _) => name
                    .trim_end_matches("-x86_64-pc-windows-msvc")
                    .trim_end_matches("-x86_64-pc-windows-gnu")
                    .to_owned(),
            };
            let version = num.map(|v| if channel == "nightly" { format!("{v}-nightly") } else { v });
            t.ver(label, version, &p, "rustup");
        }
        t.setting = c.rustup_default();
        f.claims.push(home);
    }
    if let Some(cargo) = c.cargo_home() {
        data(c, &mut t, ".cargo\\registry", &join(&cargo, "registry"));
        data(c, &mut t, ".cargo\\git", &join(&cargo, "git"));
        data(c, &mut t, ".cargo\\bin", &join(&cargo, "bin"));
        f.claims.push(cargo);
    }
    f.add(t);
}

pub fn java(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("java", "Java", Group::Lang);
    t.exes = &["java"];
    t.managers_note = true;
    let add = |t: &mut Tool, dir: &str, by: &str| {
        let rel = c.read(&join(dir, "release")).unwrap_or_default();
        let v = kv(&rel, "JAVA_VERSION").or_else(|| {
            let d = digits_from(file_name(dir))?;
            leading_version(&d)
        });
        t.ver(v.clone().unwrap_or_else(|| file_name(dir).to_owned()), v, dir, by);
    };
    let is_jdk = |d: &str| c.is_file(&join(d, r"bin\java.exe")) || c.is_file(&join(d, "release"));
    for tpl in [
        "%ProgramFiles%\\Eclipse Adoptium\\*",
        "%ProgramFiles%\\Java\\*",
        "%ProgramFiles%\\Microsoft\\jdk-*",
        "%ProgramFiles%\\Zulu\\*",
        "%ProgramFiles%\\Amazon Corretto\\*",
        "%ProgramFiles%\\BellSoft\\*",
        "%ProgramFiles%\\Semeru\\*",
        "%ProgramFiles(x86)%\\Java\\*",
        "~\\.jdks\\*",
    ] {
        let by = if tpl.contains(".jdks") { "IntelliJ" } else { INSTALLER };
        for d in c.find(tpl).into_iter().filter(|d| is_jdk(d)) {
            add(&mut t, &d, by);
        }
    }
    for (_, _, p) in scoop_versions(c, "*jdk*").into_iter().chain(scoop_versions(c, "temurin*")) {
        if is_jdk(&p) {
            add(&mut t, &p, "scoop");
        }
    }
    for (_, p) in toolcache_versions(c, "Java_*") {
        if is_jdk(&p) {
            add(&mut t, &p, TOOLCACHE);
        }
    }
    let home = c.expand("%JAVA_HOME%").pop();
    let mut env_homes: Vec<String> = home.iter().cloned().collect();
    env_homes.extend(c.sys.vars_with_prefix("JAVA_HOME_").into_iter().map(|(_, v)| super::sys::norm(v)));
    for h in env_homes {
        let h = c.resolve(&h);
        if c.is_dir(&h) && is_jdk(&h) && !t.versions.iter().any(|v| v.path.eq_ignore_ascii_case(&h)) {
            add(&mut t, &h, "JAVA_HOME");
        }
    }
    t.setting = home.map(|h| c.resolve(&h));
    data(c, &mut t, ".gradle", "%GRADLE_USER_HOME%|~\\.gradle");
    data(c, &mut t, ".m2", "~\\.m2");
    for p in ["~\\.gradle", "~\\.m2", "~\\.jdks", "%LOCALAPPDATA%\\Gradle", "~\\.sbt", "~\\.ivy2"] {
        f.claim(c, p);
    }
    f.add(t);
}

pub fn dotnet(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("dotnet", ".NET", Group::Lang);
    t.exes = &["dotnet"];
    let mut roots: Vec<(String, &str)> = Vec::new();
    for (tpl, by) in [
        ("%DOTNET_ROOT%", INSTALLER),
        ("%ProgramFiles%\\dotnet", INSTALLER),
        ("%ProgramFiles(x86)%\\dotnet", INSTALLER),
        ("~\\.dotnet", "dotnet-install"),
        ("%LOCALAPPDATA%\\Microsoft\\dotnet", "dotnet-install"),
    ] {
        for r in c.find(tpl) {
            if !roots.iter().any(|(q, _)| q.eq_ignore_ascii_case(&r)) {
                roots.push((r, by));
            }
        }
    }
    for (root, by) in &roots {
        let sdk = join(root, "sdk");
        for v in c.dirs(&sdk).into_iter().filter(|v| v.starts_with(|ch: char| ch.is_ascii_digit())) {
            t.ver(&v, Some(v.clone()), &join(&sdk, &v), by);
        }
    }
    data(c, &mut t, ".nuget", "%NUGET_PACKAGES%|~\\.nuget");
    for p in ["~\\.nuget", "~\\.dotnet", "~\\.templateengine", "%LOCALAPPDATA%\\NuGet", "%APPDATA%\\NuGet"] {
        f.claim(c, p);
    }
    f.claims.extend(roots.into_iter().map(|(r, _)| r));
    f.add(t);
}

pub fn go(c: &Ctx, f: &mut Found) {
    let mut t = Tool::new("go", "Go", Group::Lang);
    t.exes = &["go"];
    let version = |dir: &str| {
        c.read(&join(dir, "VERSION"))?
            .lines()
            .next()
            .map(|l| l.trim().trim_start_matches("go").to_owned())
            .filter(|v| !v.is_empty())
    };
    let add = |t: &mut Tool, dir: &str, by: &str| {
        if let Some(v) = version(dir) {
            t.ver(&v, Some(v.clone()), dir, by);
        }
    };
    for tpl in ["%GOROOT%", "%ProgramFiles%\\Go", "C:\\Go", "%LOCALAPPDATA%\\Programs\\Go"] {
        for d in c.find(tpl) {
            add(&mut t, &d, INSTALLER);
        }
    }
    for d in c.find("~\\sdk\\go*") {
        add(&mut t, &d, "go install");
    }
    for (_, _, p) in scoop_versions(c, "go") {
        add(&mut t, &p, "scoop");
    }
    for (_, p) in toolcache_versions(c, "go") {
        add(&mut t, &p, TOOLCACHE);
    }
    t.setting = c.first("%GOROOT%");
    data(c, &mut t, "go\\pkg\\mod", "%GOMODCACHE%|%GOPATH%\\pkg\\mod|~\\go\\pkg\\mod");
    data(c, &mut t, "go-build", "%LOCALAPPDATA%\\go-build");
    for p in ["%GOPATH%|~\\go", "~\\sdk", "%LOCALAPPDATA%\\go-build", "%APPDATA%\\go"] {
        f.claim(c, p);
    }
    f.add(t);
}

/// JetBrains' `product-info.json` (name, version).
pub(crate) fn product_info(c: &Ctx, dir: &str) -> Option<(String, String)> {
    let s = c.read(&join(dir, "product-info.json"))?;
    Some((json_str(&s, "name")?, json_str(&s, "version")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_folder_names() {
        assert_eq!(python_from_folder("Python313").as_deref(), Some("3.13"));
        assert_eq!(python_from_folder("Python39").as_deref(), Some("3.9"));
        assert_eq!(python_from_folder("Python"), None);
    }
}
