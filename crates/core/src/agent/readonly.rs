//! Read-only commands the Agent runs itself (its `command` tool). One plain command line: first every
//! character that could chain, redirect or expand is refused (`| > < & ; ` $ ( ) { } % ^`, newlines), then
//! the program, its subcommand and its options must be on the list below. Anything else is a COMMAND card
//! for the owner to click.
//!
//! ```text
//! dir · where                                   any options (cmd's own `dir`; listing only)
//! winget list / show / --version                scoop list / info / status / cache show · choco list / info
//! docker system df · images · image ls · ps · container ls · volume ls · builder du · info · version
//! wsl --list / -l [--verbose / -v / --all / --running / --quiet] · --status · --version
//! npm ls / list / root / prefix / outdated / config get / config list / cache ls · pnpm store path / status,
//!   ls, root · yarn cache dir · pip list / show / freeze / cache dir / cache info / cache list ·
//!   conda info / list / env list / config --show · nvm list / current / root · pyenv versions / root
//! rustup show / toolchain list / target list / component list · go version / env (not -w / -u)
//! dotnet --list-sdks / --list-runtimes / --info / nuget locals <name> --list
//! git --version · git -C <folder> status / count-objects (their read-only options)
//! node python py java cargo rustc deno bun ruby php perl dart gradle mvn …: a version option only
//! ollama list / ps · Get-ChildItem (gci, ls; -Recurse only with -Depth) · Get-Item · Get-PSDrive ·
//! Get-Volume · Get-Command
//! ```
//!
//! Never anything that prints a file's contents (`type`, `Get-Content`, `cat`, `more`, `findstr`, `git show`…):
//! not on the list. Real mode: PowerShell cmdlets through `powershell.exe -EncodedCommand`, `dir` through
//! `cmd /d /u /c` (UTF-16 output), the rest through `cmd /d /c` (so `npm.cmd` runs too; nothing can chain:
//! the characters for it were refused); from the user folder, 20 s at most, output capped. Sandbox: not
//! run (`fake::readonly`). Output lines naming a privacy folder are dropped before the model sees them.

use std::time::Duration;

pub const TIMEOUT: Duration = Duration::from_secs(20);
/// What the model gets of one command's output.
pub const MAX_OUT: usize = 12 * 1024;
const BANNED: &[char] = &['|', '>', '<', '&', ';', '`', '$', '(', ')', '{', '}', '%', '^', '\n', '\r'];

/// How the command is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `cmd /d /c` (programs, `.cmd` shims).
    Cmd,
    /// `cmd /d /u /c`: cmd's own `dir`, UTF-16 output.
    CmdBuiltin,
    PowerShell,
}

/// A command that passed: its words, how to start it, the folders it names (privacy check).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// The program as listed (`dir`, `docker`, `get-childitem`), lower-case.
    pub program: String,
    pub words: Vec<String>,
    pub shell: Shell,
    /// Folder arguments as written (relative ones are below the user folder).
    pub paths: Vec<String>,
}

/// The command's words (double or single quotes keep a word together), or why it isn't one plain command.
pub fn words(cmd: &str) -> Result<Vec<String>, String> {
    if cmd.chars().count() > 500 {
        return Err("命令太长".into());
    }
    if let Some(c) = cmd.chars().find(|c| BANNED.contains(c)) {
        let c = if c == '\n' || c == '\r' { "换行".to_string() } else { c.to_string() };
        return Err(format!("有「{c}」：只读命令只能是一条普通的命令（不接管道、重定向、变量）"));
    }
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None::<char>, false);
    for ch in cmd.trim().chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => (quote, any) = (Some(ch), true),
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err("引号没配对".into());
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        return Err("命令是空的".into());
    }
    Ok(out)
}

const VERSION: &[&str] = &["-v", "-V", "--version", "-version", "version", "/?"];

/// The program's list name: lower-case, `.exe` / `.cmd` dropped, aliases folded.
fn program(first: &str) -> Result<String, String> {
    if first.contains(['\\', '/', ':']) {
        return Err("只能写程序名，不能带路径".into());
    }
    let p = first.to_lowercase();
    let p = p.strip_suffix(".exe").or_else(|| p.strip_suffix(".cmd")).unwrap_or(&p).to_owned();
    Ok(match p.as_str() {
        "gci" | "ls" | "get-childitem" => "get-childitem".into(),
        "gi" | "get-item" => "get-item".into(),
        "gdr" | "get-psdrive" => "get-psdrive".into(),
        "gcm" | "get-command" => "get-command".into(),
        _ => p,
    })
}

/// PowerShell parameters: (name, takes a value). Names are matched case-insensitively.
fn ps_params(prog: &str) -> &'static [(&'static str, bool)] {
    match prog {
        "get-childitem" => &[
            ("-path", true),
            ("-literalpath", true),
            ("-filter", true),
            ("-force", false),
            ("-directory", false),
            ("-file", false),
            ("-hidden", false),
            ("-name", false),
            ("-depth", true),
            ("-recurse", false),
        ],
        "get-item" => &[("-path", true), ("-literalpath", true), ("-force", false)],
        "get-psdrive" => &[("-psprovider", true), ("-name", true)],
        "get-volume" => &[("-driveletter", true)],
        "get-command" => &[("-name", true), ("-all", false)],
        _ => &[],
    }
}

/// A PowerShell cmdlet's words checked against its parameters; its folder arguments (positional, `-Path`).
fn check_ps(prog: &str, args: &[String]) -> Result<Vec<String>, String> {
    let params = ps_params(prog);
    let mut paths = Vec::new();
    let mut i = 0;
    let mut seen = Vec::new();
    while i < args.len() {
        let a = args[i].to_lowercase();
        if a.starts_with('-') {
            let (name, inline) = match a.split_once(':') {
                Some((n, v)) => (n.to_owned(), Some(v.to_owned())),
                None => (a.clone(), None),
            };
            let Some(&(p, takes)) = params.iter().find(|(p, _)| *p == name) else {
                return Err(format!("{prog} 的 {} 不在只读清单里", args[i]));
            };
            seen.push(p);
            if takes {
                let v = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        args.get(i).cloned().ok_or_else(|| format!("{p} 后面要有值"))?
                    }
                };
                if matches!(p, "-path" | "-literalpath") {
                    paths.push(v);
                }
            }
        } else if matches!(prog, "get-childitem" | "get-item") {
            paths.push(args[i].clone());
        }
        i += 1;
    }
    if seen.contains(&"-recurse") && !seen.contains(&"-depth") {
        return Err("Get-ChildItem -Recurse 要带 -Depth（不然整个盘都走一遍）".into());
    }
    Ok(paths)
}

/// Why `prog args` isn't on the list (None: it is); folder arguments go into `paths`.
fn refuse(prog: &str, a: &[&str], paths: &mut Vec<String>) -> Option<String> {
    let first = a.first().copied().unwrap_or("");
    let second = a.get(1).copied().unwrap_or("");
    let has = |f: &[&str]| a.iter().any(|w| f.iter().any(|x| w.eq_ignore_ascii_case(x)));
    let only = |f: &[&str]| !a.is_empty() && a.iter().all(|w| f.contains(w));
    let sub = |f: &[&str]| f.iter().any(|x| first.eq_ignore_ascii_case(x));
    let ok = match prog {
        "dir" => {
            paths.extend(a.iter().filter(|w| !w.starts_with('/')).map(|w| w.to_string()));
            true
        }
        "where" => true,
        "winget" => sub(&["list", "show", "--version", "-v", "--info"]),
        "scoop" => sub(&["list", "info", "status", "--version"]) || (first == "cache" && matches!(second, "" | "show")),
        "choco" => sub(&["list", "info", "--version", "-v"]) && !has(&["--force"]),
        "docker" => {
            matches!(
                (first, second),
                ("system", "df") | ("image" | "container" | "volume" | "network", "ls") | ("builder", "du")
            ) || sub(&["images", "ps", "info", "version", "--version", "-v"])
        }
        "wsl" => {
            only(&["--list", "-l", "--verbose", "-v", "--all", "--running", "--quiet", "-q", "--status", "--version"])
        }
        "npm" => {
            sub(&["ls", "list", "ll", "la", "root", "prefix", "outdated", "-v", "--version"])
                || (first == "config" && matches!(second, "get" | "list" | "ls"))
                || (first == "cache" && second == "ls")
        }
        "pnpm" => {
            sub(&["ls", "list", "root", "-v", "--version"]) || (first == "store" && matches!(second, "path" | "status"))
        }
        "yarn" => sub(&["--version", "-v"]) || (first == "cache" && second == "dir"),
        "pip" | "pip3" => {
            sub(&["list", "show", "freeze", "--version", "-V"])
                || (first == "cache" && matches!(second, "dir" | "info" | "list"))
        }
        "conda" | "mamba" => {
            sub(&["info", "list", "--version", "-V"])
                || (first == "env" && second == "list")
                || (first == "config" && has(&["--show", "--show-sources"]))
        }
        "nvm" => sub(&["list", "ls", "current", "root", "version", "v", "--version"]),
        "pyenv" => sub(&["versions", "version", "root", "--version"]),
        "rustup" => {
            sub(&["show", "--version", "-V"]) || (sub(&["toolchain", "target", "component"]) && second == "list")
        }
        "go" => sub(&["version"]) || (first == "env" && !has(&["-w", "-u"])),
        "dotnet" => {
            only(&["--list-sdks", "--list-runtimes", "--info", "--version"])
                || (first == "nuget" && second == "locals" && has(&["--list", "-l"]) && !has(&["--clear", "-c"]))
        }
        "git" => {
            if only(&["--version"]) {
                true
            } else if first == "-C" && a.len() >= 3 {
                paths.push(second.to_owned());
                let rest = &a[3..];
                match a[2] {
                    "status" => rest.iter().all(|w| ["-s", "--short", "-b", "--branch", "--porcelain"].contains(w)),
                    "count-objects" => rest.iter().all(|w| ["-v", "-H", "-vH", "-Hv", "--verbose"].contains(w)),
                    _ => false,
                }
            } else {
                false
            }
        }
        "ollama" => sub(&["list", "ls", "ps", "--version", "-v"]),
        "node" | "python" | "python3" | "py" | "java" | "javac" | "cargo" | "rustc" | "deno" | "bun" | "ruby"
        | "php" | "perl" | "dart" | "flutter" | "gradle" | "mvn" | "kotlin" | "zig" | "cmake" | "gh" | "uv" => {
            only(VERSION)
        }
        _ => return Some(format!("{prog} 不在只读清单里")),
    };
    (!ok).then(|| format!("{prog} 的这种用法不在只读清单里（可能会改东西）"))
}

/// The command if it is on the read-only list, or why not.
pub fn check(cmd: &str) -> Result<Checked, String> {
    let w = words(cmd)?;
    let prog = program(&w[0])?;
    let args = &w[1..];
    let ps = ["get-childitem", "get-item", "get-psdrive", "get-volume", "get-command"];
    if ps.contains(&prog.as_str()) {
        let paths = check_ps(&prog, args)?;
        return Ok(Checked { program: prog, words: w.clone(), shell: Shell::PowerShell, paths });
    }
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut paths = Vec::new();
    if let Some(why) = refuse(&prog, &a, &mut paths) {
        return Err(why);
    }
    let shell = if prog == "dir" { Shell::CmdBuiltin } else { Shell::Cmd };
    Ok(Checked { program: prog, words: w, shell, paths })
}

/// The process for a checked command (real mode), run from `cwd`.
pub fn command(c: &Checked, line: &str, cwd: &std::path::Path) -> std::process::Command {
    let mut cmd = match c.shell {
        Shell::PowerShell => super::proc::powershell(line.trim()),
        Shell::Cmd | Shell::CmdBuiltin => {
            let mut cmd = std::process::Command::new("cmd.exe");
            let unicode = if c.shell == Shell::CmdBuiltin { "/u " } else { "" };
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // verbatim: cmd parses its own line; nothing in it can chain (checked above)
                cmd.raw_arg(format!("/d {unicode}/s /c \"{}\"", line.trim()));
            }
            #[cfg(not(windows))]
            {
                cmd.args(["/d", unicode.trim(), "/s", "/c", line.trim()]);
            }
            cmd
        }
    };
    cmd.current_dir(cwd);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed() {
        for c in [
            "dir",
            r#"dir /a "C:\Users\me\Downloads""#,
            r"dir C:\Users\me\Projects\old-experiments",
            "where node",
            "winget list",
            "winget show Git.Git",
            "scoop list",
            "scoop cache show",
            "choco list",
            "docker system df",
            "docker system df -v",
            "docker images",
            "docker image ls",
            "docker ps -a",
            "docker volume ls",
            "docker builder du",
            "docker info",
            "wsl --list --verbose",
            "wsl -l -v",
            "wsl --status",
            "npm ls -g --depth=0",
            "npm config get cache",
            "npm cache ls",
            "pnpm store path",
            "pip cache dir",
            "pip list",
            "conda env list",
            "conda info",
            "rustup toolchain list",
            "rustup show",
            "cargo --version",
            "dotnet --list-sdks",
            "dotnet --list-runtimes",
            "dotnet nuget locals all --list",
            "go env GOMODCACHE GOPATH",
            "go version",
            "node --version",
            "python --version",
            "py -V",
            r"git -C C:\Users\me\Projects\notes-sync status --short",
            r#"git -C "C:\Users\me\Projects\notes-sync" count-objects -vH"#,
            "git --version",
            r"Get-ChildItem C:\Users\me\Downloads",
            r"gci -Path C:\Users\me -Force -Directory",
            r"Get-ChildItem C:\Users\me\Projects -Recurse -Depth 2 -Filter .turbo -Directory",
            r"Get-Item C:\Users\me\.wdm -Force",
            "Get-PSDrive -PSProvider FileSystem",
            "Get-Volume",
            "Get-Command docker",
            "DOCKER.EXE images",
            "ollama list",
        ] {
            assert!(check(c).is_ok(), "{c}: {:?}", check(c));
        }
        let c = check(r#"dir /a "C:\Users\me\Downloads""#).unwrap();
        assert_eq!((c.shell, c.paths.clone()), (Shell::CmdBuiltin, vec![r"C:\Users\me\Downloads".to_string()]));
        let c = check(r"gci -Path C:\Users\me -Force").unwrap();
        assert_eq!(
            (c.program.as_str(), c.shell, c.paths.clone()),
            ("get-childitem", Shell::PowerShell, vec![r"C:\Users\me".into()])
        );
        assert_eq!(check(r"git -C D:\x status").unwrap().paths, [r"D:\x"]);
        assert_eq!(check("npm ls -g").unwrap().shell, Shell::Cmd);
    }

    #[test]
    fn refused() {
        for c in [
            "dir | findstr iso",
            "dir > out.txt",
            "dir & del x",
            "dir; rm x",
            "dir `whoami`",
            "dir $env:TEMP",
            "dir %TEMP%",
            "echo ^& del",
            "dir (x)",
            "dir {x}",
            "dir\ndel x",
            "dir \"unclosed",
            "",
            "type C:\\Users\\me\\notes.txt",
            "Get-Content C:\\x.txt",
            "cat x",
            "more x",
            "findstr secret C:\\x",
            "del C:\\x",
            "rd /s /q C:\\x",
            "Remove-Item C:\\x",
            "docker system prune",
            "docker image prune -a",
            "docker rm x",
            "docker volume rm v",
            "wsl --unregister Ubuntu",
            "wsl --shutdown",
            "wsl",
            "npm cache clean --force",
            "npm install -g x",
            "pnpm store prune",
            "pip uninstall x",
            "pip cache purge",
            "conda clean --all",
            "conda env remove -n x",
            "rustup toolchain uninstall nightly",
            "go env -w GOPATH=x",
            "go clean -modcache",
            "dotnet nuget locals all --clear",
            "winget uninstall Git.Git",
            "scoop cleanup *",
            "scoop cache rm *",
            "choco uninstall x",
            "git -C x clean -fdx",
            "git -C x status --ignored -f",
            "git show HEAD",
            "git log",
            "node -e x",
            "python -c x",
            "C:\\Windows\\System32\\cmd.exe /c dir",
            "Get-ChildItem C:\\ -Recurse",
            "Get-ChildItem -Exclude x",
            "Get-Item x -Stream *",
            "vssadmin list shadows",
            "powercfg /h off",
            "Optimize-VHD -Path x",
            "format C:",
        ] {
            assert!(check(c).is_err(), "{c:?} should be refused");
        }
        assert!(check("dir | more").unwrap_err().contains("「|」"));
        assert!(check("vssadmin list shadows").unwrap_err().contains("不在只读清单里"));
    }

    #[test]
    fn words_keep_quotes_together() {
        assert_eq!(words(r#"dir "C:\Program Files" /a"#).unwrap(), [r"dir", r"C:\Program Files", "/a"]);
        assert_eq!(words("git -C 'D:\\a b' status").unwrap(), ["git", "-C", "D:\\a b", "status"]);
        assert_eq!(words(r#"x """#).unwrap(), ["x", ""]);
    }
}
