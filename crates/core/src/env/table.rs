//! The rest of the catalog as one table: per tool, its install folders (version rows) and its data
//! folders. A tool with no install shows only from 10 MiB of data.

use super::apps::file_key;
use super::ctx::{digits_from, Ctx, Found, Tool};
use super::lang::{data, scoop_versions, toolcache_versions, INSTALLER, TOOLCACHE};
use super::pe::leading_version;
use super::sys::{file_name, join};
use super::Group;

/// An install folder. `at` may hold `*` segments (one row per match) and `|` alternatives.
#[derive(Clone, Copy)]
pub(crate) struct V {
    pub at: &'static str,
    pub by: &'static str,
    /// Programs (relative to the folder) whose version resource gives the version.
    pub exe: &'static [&'static str],
    /// A small file (relative) and the key in it (`""`: its first line).
    pub key: Option<(&'static str, &'static str)>,
    /// The newest name in this subfolder is the version (Claude Code's `versions`).
    pub newest_in: Option<&'static str>,
    /// Fall back to the folder name's numbers.
    pub from_name: bool,
}

const V0: V = V { at: "", by: INSTALLER, exe: &[], key: None, newest_in: None, from_name: false };

pub(crate) enum Item {
    V(V),
    /// A data folder (name, where).
    D(&'static str, &'static str),
    /// Scoop apps (globs): one row per installed version.
    Scoop(&'static str),
    /// Tool cache tool (globs).
    Cache(&'static str),
    /// A place that is the tool's but not shown (claimed, so it is never "unknown").
    Claim(&'static str),
}

use Item::{Cache, Claim, Scoop, D};

pub(crate) struct Entry {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub note: Option<&'static str>,
    pub exes: &'static [&'static str],
    pub items: &'static [Item],
}

const fn v(at: &'static str, exe: &'static [&'static str]) -> Item {
    Item::V(V { at, exe, from_name: true, ..V0 })
}

#[rustfmt::skip]
pub(crate) const TABLE: &[Entry] = &[
    // ---- lang
    Entry { id: "bun", name: "Bun", group: Group::Lang, note: None, exes: &["bun"], items: &[
        Item::V(V { at: "%BUN_INSTALL%\\bin|~\\.bun\\bin", exe: &["bun.exe"], ..V0 }),
        Scoop("bun"),
        D("install\\cache", "%BUN_INSTALL%\\install\\cache|~\\.bun\\install\\cache"),
        Claim("~\\.bun"),
    ] },
    Entry { id: "deno", name: "Deno", group: Group::Lang, note: None, exes: &["deno"], items: &[
        Item::V(V { at: "~\\.deno\\bin", exe: &["deno.exe"], ..V0 }),
        Scoop("deno"),
        D("deno 缓存", "%DENO_DIR%|%LOCALAPPDATA%\\deno"),
        Claim("~\\.deno"),
    ] },
    Entry { id: "ruby", name: "Ruby", group: Group::Lang, note: None, exes: &["ruby"], items: &[
        v("C:\\Ruby*", &["bin\\ruby.exe"]),
        Scoop("ruby"),
        Cache("Ruby"),
        D(".gem", "~\\.gem"),
        Claim("~\\.bundle"),
    ] },
    Entry { id: "php", name: "PHP", group: Group::Lang, note: None, exes: &["php"], items: &[
        v("C:\\php*", &["php.exe"]),
        v("C:\\tools\\php*", &["php.exe"]),
        Scoop("php*"),
        D("Composer", "%APPDATA%\\Composer"),
        D("Composer 缓存", "%LOCALAPPDATA%\\Composer"),
    ] },
    Entry { id: "kotlin", name: "Kotlin", group: Group::Lang, note: None, exes: &["kotlinc"], items: &[
        Scoop("kotlin"),
        D(".konan", "~\\.konan"),
        D("kotlin 守护进程", "%LOCALAPPDATA%\\kotlin"),
    ] },
    Entry { id: "haskell", name: "Haskell", group: Group::Lang, note: None, exes: &["ghc"], items: &[
        D("ghcup", "C:\\ghcup"),
        D("stack", "%APPDATA%\\stack"),
        D("cabal", "%APPDATA%\\cabal"),
        D(".stack", "~\\.stack"),
    ] },
    Entry { id: "julia", name: "Julia", group: Group::Lang, note: None, exes: &["julia"], items: &[
        v("%LOCALAPPDATA%\\Programs\\Julia*", &["bin\\julia.exe"]),
        D(".julia", "~\\.julia"),
    ] },
    Entry { id: "perl", name: "Perl", group: Group::Lang, note: None, exes: &["perl"], items: &[
        v("C:\\Strawberry", &["perl\\bin\\perl.exe"]),
        Scoop("perl"),
    ] },
    Entry { id: "zig", name: "Zig", group: Group::Lang, note: None, exes: &["zig"], items: &[
        Scoop("zig"),
        D("zig 缓存", "%LOCALAPPDATA%\\zig"),
    ] },
    Entry { id: "r", name: "R", group: Group::Lang, note: None, exes: &["R", "Rscript"], items: &[
        v("%ProgramFiles%\\R\\R-*", &["bin\\R.exe"]),
        D("R 的包", "%LOCALAPPDATA%\\R"),
    ] },
    Entry { id: "erlang", name: "Erlang / Elixir", group: Group::Lang, note: None, exes: &["erl", "elixir"], items: &[
        v("%ProgramFiles%\\Erlang OTP", &["bin\\erl.exe"]),
        v("%ProgramFiles(x86)%\\Elixir", &[]),
        Scoop("erlang"),
        Scoop("elixir"),
        D(".mix", "~\\.mix"),
        D(".hex", "~\\.hex"),
    ] },
    Entry { id: "dart", name: "Dart / Flutter", group: Group::Lang, note: None, exes: &["flutter", "dart"], items: &[
        Item::V(V { at: "C:\\flutter|~\\flutter", key: Some(("version", "")), ..V0 }),
        Item::V(V { at: "C:\\src\\flutter", key: Some(("version", "")), ..V0 }),
        Item::V(V { at: "C:\\tools\\dart-sdk", key: Some(("version", "")), ..V0 }),
        Scoop("flutter"),
        Scoop("dart"),
        D("Pub 缓存", "%LOCALAPPDATA%\\Pub\\Cache"),
        D(".pub-cache", "~\\.pub-cache"),
        Claim("~\\.dartServer"),
        Claim("~\\.flutter-devtools"),
    ] },
    // ---- pkg
    Entry { id: "vcpkg", name: "vcpkg", group: Group::Pkg, note: None, exes: &["vcpkg"], items: &[
        Item::V(V { at: "%VCPKG_ROOT%|%VCPKG_INSTALLATION_ROOT%|C:\\vcpkg", ..V0 }),
        Item::V(V { at: "C:\\src\\vcpkg", ..V0 }),
        D("vcpkg 二进制缓存", "%LOCALAPPDATA%\\vcpkg"),
    ] },
    Entry { id: "pipx", name: "pipx", group: Group::Pkg, note: None, exes: &["pipx"], items: &[
        D("pipx", "%PIPX_HOME%|~\\pipx"),
        D(".local\\pipx", "~\\.local\\pipx"),
    ] },
    Entry { id: "msys2", name: "MSYS2", group: Group::Pkg, note: None, exes: &[], items: &[
        Item::V(V { at: "C:\\msys64", ..V0 }),
        Scoop("msys2"),
    ] },
    // ---- build
    Entry { id: "eclipse", name: "Eclipse", group: Group::Build, note: None, exes: &[], items: &[
        Item::V(V { at: "~\\eclipse\\*\\eclipse", key: Some((".eclipseproduct", "version")), ..V0 }),
        // not `Eclipse*`: that is also Eclipse Adoptium's JDKs
        Item::V(V { at: "%ProgramFiles%\\eclipse", key: Some((".eclipseproduct", "version")), ..V0 }),
        Item::V(V { at: "%SystemDrive%\\eclipse", key: Some((".eclipseproduct", "version")), ..V0 }),
        D(".p2", "~\\.p2"),
        D(".eclipse", "~\\.eclipse"),
    ] },
    Entry { id: "sublime", name: "Sublime Text", group: Group::Build, note: None, exes: &["subl"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Sublime Text*", ..V0 }),
        D("Sublime Text", "%APPDATA%\\Sublime Text"),
    ] },
    Entry { id: "unity", name: "Unity", group: Group::Build, note: None, exes: &[], items: &[
        Item::V(V { at: "%ProgramFiles%\\Unity\\Hub\\Editor\\*", from_name: true, ..V0 }),
        Item::V(V { at: "%ProgramFiles%\\Unity Hub", exe: &["Unity Hub.exe"], ..V0 }),
        D("Unity 缓存", "%LOCALAPPDATA%\\Unity"),
        D("Roaming\\Unity", "%APPDATA%\\Unity"),
    ] },
    Entry { id: "unreal", name: "Unreal Engine", group: Group::Build, note: None, exes: &[], items: &[
        Item::V(V { at: "%ProgramFiles%\\Epic Games\\UE_*", from_name: true, ..V0 }),
        D("UnrealEngine", "%LOCALAPPDATA%\\UnrealEngine"),
    ] },
    Entry { id: "godot", name: "Godot", group: Group::Build, note: None, exes: &["godot"], items: &[
        Scoop("godot"),
        D("Godot", "%APPDATA%\\Godot"),
        D("Local\\Godot", "%LOCALAPPDATA%\\Godot"),
    ] },
    // ---- vm
    Entry { id: "podman", name: "Podman", group: Group::Vm, note: None, exes: &["podman"], items: &[
        v("%ProgramFiles%\\RedHat\\Podman", &["podman.exe"]),
        D("containers", "~\\.local\\share\\containers"),
        Claim("~\\.config\\containers"),
    ] },
    Entry { id: "virtualbox", name: "VirtualBox", group: Group::Vm, note: None, exes: &[], items: &[
        Item::V(V { at: "%ProgramFiles%\\Oracle\\VirtualBox", exe: &["VirtualBox.exe", "VBoxManage.exe"], ..V0 }),
        D("VirtualBox VMs", "~\\VirtualBox VMs"),
        D(".VirtualBox", "~\\.VirtualBox"),
    ] },
    Entry { id: "vmware", name: "VMware Workstation", group: Group::Vm, note: None, exes: &[], items: &[
        Item::V(V { at: "%ProgramFiles(x86)%\\VMware\\VMware Workstation", exe: &["vmware.exe"], ..V0 }),
        Item::V(V { at: "%ProgramFiles%\\VMware\\VMware Workstation", exe: &["vmware.exe"], ..V0 }),
        D("Virtual Machines", "~\\Documents\\Virtual Machines"),
    ] },
    Entry { id: "hyperv", name: "Hyper-V", group: Group::Vm, note: None, exes: &[], items: &[
        D("Virtual Hard Disks", "%ProgramData%\\Microsoft\\Windows\\Virtual Hard Disks"),
        D("Public\\Hyper-V", "C:\\Users\\Public\\Documents\\Hyper-V"),
    ] },
    Entry { id: "vagrant", name: "Vagrant", group: Group::Vm, note: None, exes: &["vagrant"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Vagrant|%ProgramFiles%\\HashiCorp\\Vagrant", exe: &["bin\\vagrant.exe"], ..V0 }),
        D(".vagrant.d", "~\\.vagrant.d"),
    ] },
    Entry { id: "kubernetes", name: "Kubernetes", group: Group::Vm, note: None, exes: &["kubectl", "minikube", "kind"], items: &[
        D(".minikube", "~\\.minikube"),
        D(".kind", "~\\.kind"),
        D(".kube", "~\\.kube"),
    ] },
    // ---- ai
    Entry { id: "ollama", name: "Ollama", group: Group::Ai, note: Some("模型都在用户文件夹"), exes: &["ollama"], items: &[
        Item::V(V { at: "%LOCALAPPDATA%\\Programs\\Ollama", exe: &["ollama.exe", "ollama app.exe"], ..V0 }),
        D(".ollama\\models", "%OLLAMA_MODELS%|~\\.ollama\\models"),
        Claim("~\\.ollama"),
        Claim("%LOCALAPPDATA%\\Ollama"),
    ] },
    Entry { id: "lmstudio", name: "LM Studio", group: Group::Ai, note: None, exes: &["lms"], items: &[
        Item::V(V { at: "%LOCALAPPDATA%\\Programs\\LM Studio|%LOCALAPPDATA%\\Programs\\lm-studio", exe: &["LM Studio.exe"], ..V0 }),
        D(".lmstudio", "~\\.lmstudio"),
        D(".cache\\lm-studio", "~\\.cache\\lm-studio"),
        Claim("%APPDATA%\\LM Studio"),
    ] },
    Entry { id: "huggingface", name: "Hugging Face", group: Group::Ai, note: None, exes: &[], items: &[
        D("hub", "%HF_HUB_CACHE%|%HF_HOME%\\hub|~\\.cache\\huggingface\\hub"),
        D("datasets", "%HF_HOME%\\datasets|~\\.cache\\huggingface\\datasets"),
        D("xet", "%HF_HOME%\\xet|~\\.cache\\huggingface\\xet"),
        Claim("%HF_HOME%|~\\.cache\\huggingface"),
    ] },
    Entry { id: "torch", name: "PyTorch", group: Group::Ai, note: None, exes: &[], items: &[
        D(".cache\\torch", "~\\.cache\\torch"),
    ] },
    Entry { id: "whisper", name: "Whisper", group: Group::Ai, note: None, exes: &[], items: &[
        D(".cache\\whisper", "~\\.cache\\whisper"),
    ] },
    Entry { id: "claude", name: "Claude Code", group: Group::Ai, note: None, exes: &["claude"], items: &[
        Item::V(V { at: "~\\.local\\share\\claude", newest_in: Some("versions"), ..V0 }),
        D(".claude", "~\\.claude"),
        Claim("~\\.claude.json"),
        Claim("%APPDATA%\\Claude"),
        Claim("%LOCALAPPDATA%\\AnthropicClaude"),
    ] },
    Entry { id: "codex", name: "Codex", group: Group::Ai, note: None, exes: &["codex"], items: &[
        D(".codex", "~\\.codex"),
    ] },
    Entry { id: "gemini", name: "Gemini CLI", group: Group::Ai, note: None, exes: &["gemini"], items: &[
        D(".gemini", "~\\.gemini"),
    ] },
    Entry { id: "copilot", name: "Copilot", group: Group::Ai, note: None, exes: &[], items: &[
        D(".copilot", "~\\.copilot"),
        D("github-copilot", "%LOCALAPPDATA%\\github-copilot"),
    ] },
    // ---- db
    Entry { id: "mysql", name: "MySQL", group: Group::Db, note: None, exes: &["mysql", "mysqld"], items: &[
        v("%ProgramFiles%\\MySQL\\MySQL Server*", &["bin\\mysqld.exe"]),
        D("ProgramData\\MySQL", "%ProgramData%\\MySQL"),
    ] },
    Entry { id: "postgres", name: "PostgreSQL", group: Group::Db, note: None, exes: &["psql", "postgres"], items: &[
        v("%ProgramFiles%\\PostgreSQL\\*", &["bin\\postgres.exe", "bin\\psql.exe"]),
        Claim("%APPDATA%\\postgresql"),
    ] },
    Entry { id: "mongodb", name: "MongoDB", group: Group::Db, note: None, exes: &["mongod", "mongosh"], items: &[
        v("%ProgramFiles%\\MongoDB\\Server\\*", &["bin\\mongod.exe"]),
        D("C:\\data\\db", "C:\\data\\db"),
    ] },
    Entry { id: "redis", name: "Redis", group: Group::Db, note: None, exes: &["redis-server"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Redis", exe: &["redis-server.exe"], ..V0 }),
        Item::V(V { at: "%ProgramFiles%\\Memurai", exe: &["memurai.exe"], ..V0 }),
    ] },
    Entry { id: "sqlserver", name: "SQL Server", group: Group::Db, note: None, exes: &["sqlcmd"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Microsoft SQL Server\\MSSQL*", ..V0 }),
    ] },
    Entry { id: "dbeaver", name: "DBeaver", group: Group::Db, note: None, exes: &["dbeaver"], items: &[
        Item::V(V { at: "%ProgramFiles%\\DBeaver", key: Some((".eclipseproduct", "version")), exe: &["dbeaver.exe"], ..V0 }),
        Item::V(V { at: "%LOCALAPPDATA%\\DBeaver", key: Some((".eclipseproduct", "version")), exe: &["dbeaver.exe"], ..V0 }),
        D("DBeaverData", "%APPDATA%\\DBeaverData"),
    ] },
    // ---- tools
    Entry { id: "git", name: "Git", group: Group::Tools, note: None, exes: &["git"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Git", exe: &["cmd\\git.exe", "bin\\git.exe", "mingw64\\bin\\git.exe"], ..V0 }),
        Item::V(V { at: "%LOCALAPPDATA%\\Programs\\Git", exe: &["cmd\\git.exe", "bin\\git.exe"], ..V0 }),
        Scoop("git"),
        Claim("~\\.gitconfig"),
    ] },
    Entry { id: "gh", name: "GitHub CLI", group: Group::Tools, note: None, exes: &["gh"], items: &[
        Item::V(V { at: "%ProgramFiles%\\GitHub CLI", exe: &["gh.exe"], ..V0 }),
        Scoop("gh"),
        D("GitHub CLI", "%APPDATA%\\GitHub CLI"),
    ] },
    Entry { id: "gcloud", name: "Google Cloud CLI", group: Group::Tools, note: None, exes: &["gcloud"], items: &[
        Item::V(V { at: "%LOCALAPPDATA%\\Google\\Cloud SDK\\google-cloud-sdk|%ProgramFiles(x86)%\\Google\\Cloud SDK\\google-cloud-sdk", key: Some(("VERSION", "")), ..V0 }),
        D("gcloud", "%APPDATA%\\gcloud"),
    ] },
    Entry { id: "aws", name: "AWS CLI", group: Group::Tools, note: None, exes: &["aws"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Amazon\\AWSCLIV2", exe: &["aws.exe"], ..V0 }),
        D(".aws", "~\\.aws"),
    ] },
    Entry { id: "azure", name: "Azure CLI", group: Group::Tools, note: None, exes: &["az"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Microsoft SDKs\\Azure\\CLI2|%ProgramFiles(x86)%\\Microsoft SDKs\\Azure\\CLI2", ..V0 }),
        D(".azure", "~\\.azure"),
    ] },
    Entry { id: "postman", name: "Postman", group: Group::Tools, note: None, exes: &[], items: &[
        Item::V(V { at: "%LOCALAPPDATA%\\Postman\\app-*", from_name: true, ..V0 }),
        D("Roaming\\Postman", "%APPDATA%\\Postman"),
        Claim("%LOCALAPPDATA%\\Postman"),
    ] },
    Entry { id: "tex", name: "TeX", group: Group::Tools, note: None, exes: &["tex", "pdflatex", "xelatex"], items: &[
        Item::V(V { at: "C:\\texlive\\*", from_name: true, by: "TeX Live", ..V0 }),
        Item::V(V { at: "%ProgramFiles%\\MiKTeX|%LOCALAPPDATA%\\Programs\\MiKTeX", by: "MiKTeX", ..V0 }),
        D("MiKTeX", "%LOCALAPPDATA%\\MiKTeX"),
    ] },
    Entry { id: "arduino", name: "Arduino / PlatformIO", group: Group::Tools, note: None, exes: &["arduino-cli", "pio"], items: &[
        Item::V(V { at: "%ProgramFiles%\\Arduino IDE|%LOCALAPPDATA%\\Programs\\Arduino IDE", exe: &["Arduino IDE.exe"], ..V0 }),
        D("Arduino15", "%LOCALAPPDATA%\\Arduino15"),
        D(".platformio", "~\\.platformio"),
        D(".espressif", "~\\.espressif"),
        D(".arduinoIDE", "~\\.arduinoIDE"),
    ] },
    Entry { id: "cmake", name: "CMake", group: Group::Tools, note: None, exes: &["cmake"], items: &[
        Item::V(V { at: "%ProgramFiles%\\CMake", exe: &["bin\\cmake.exe"], ..V0 }),
        Scoop("cmake"),
    ] },
    Entry { id: "llvm", name: "LLVM", group: Group::Tools, note: None, exes: &["clang"], items: &[
        Item::V(V { at: "%ProgramFiles%\\LLVM", exe: &["bin\\clang.exe"], ..V0 }),
        Scoop("llvm"),
    ] },
];

/// The version of an install folder, as its entry says.
fn version_of(c: &Ctx, dir: &str, it: &V) -> Option<String> {
    if let Some(sub) = it.newest_in {
        let names = c.names(&join(dir, sub));
        return names
            .into_iter()
            .map(|(n, _)| n)
            .filter(|n| n.starts_with(|ch: char| ch.is_ascii_digit()))
            .max_by_key(|n| super::ctx::ver_key(n));
    }
    if let Some((file, key)) = it.key {
        if let Some(v) = file_key(c, dir, file, key).and_then(|s| leading_version(&s)) {
            return Some(v);
        }
    }
    // a full version in the folder's name (`R-4.6.2`) beats the exe's resource (R.exe says 3.0.0)
    let named = it.from_name.then(|| digits_from(file_name(dir)).and_then(|d| leading_version(&d))).flatten();
    if let Some(v) = named.filter(|v| v.contains('.')) {
        return Some(v);
    }
    if let Some(v) = c.exes_version(dir, it.exe) {
        return Some(v);
    }
    if it.from_name {
        return digits_from(file_name(dir)).and_then(|d| leading_version(&d));
    }
    None
}

pub fn detect(c: &Ctx, f: &mut Found, id: &str) {
    let Some(e) = TABLE.iter().find(|e| e.id == id) else { return };
    let mut t = Tool::new(e.id, e.name, e.group);
    t.note = e.note.map(str::to_owned);
    t.exes = e.exes;
    t.min_data = true;
    for it in e.items {
        match it {
            Item::V(v) => {
                for dir in c.find(v.at) {
                    let ver = version_of(c, &dir, v);
                    t.ver(ver.clone().unwrap_or_else(|| file_name(&dir).to_owned()), ver, &dir, v.by);
                }
            }
            Item::D(name, at) => data(c, &mut t, name, at),
            Item::Scoop(app) => {
                for (_, ver, p) in scoop_versions(c, app) {
                    t.ver(&ver, Some(ver.clone()), &p, "scoop");
                }
            }
            Item::Cache(tool) => {
                for (ver, p) in toolcache_versions(c, tool) {
                    t.ver(&ver, Some(ver.clone()), &p, TOOLCACHE);
                }
            }
            Item::Claim(at) => f.claim(c, at),
        }
        if let Item::V(v) = it {
            f.claim(c, v.at);
        }
        if let Item::D(_, at) = it {
            f.claim(c, at);
        }
    }
    f.add(t);
}
