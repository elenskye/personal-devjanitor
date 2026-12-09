//! The sandbox never runs anything: read-only commands and COMMAND cards get made-up output here. `dir` /
//! `Get-ChildItem` list the fake drive from its scan; the rest is a small table in the spirit of the fake C:
//! (Docker's 12.3 GB reclaimable like the design); anything else a plausible generic answer.

use super::readonly::Checked;
use super::{civil, grouped};

/// One entry a listing shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub is_dir: bool,
    pub bytes: u64,
    /// Unix ms; 0 = unknown.
    pub modified: i64,
}

/// `YYYY/MM/DD  HH:MM` (UTC) as cmd's `dir` writes it.
fn stamp(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = civil(days);
    let mins = ms.rem_euclid(86_400_000) / 60_000;
    format!("{y:04}/{m:02}/{d:02}  {:02}:{:02}", mins / 60, mins % 60)
}

/// cmd's `dir` of `path` (`C:\Users\me\Downloads`).
pub fn dir_listing(path: &str, entries: &[Listed]) -> String {
    let mut out = format!(" 驱动器 {} 中的卷是 Windows\n\n {path} 的目录\n\n", &path[..2.min(path.len())]);
    let (mut files, mut dirs, mut bytes) = (0u64, 0u64, 0u64);
    for e in entries {
        if e.is_dir {
            dirs += 1;
            out.push_str(&format!("{}    <DIR>          {}\n", stamp(e.modified), e.name));
        } else {
            files += 1;
            bytes += e.bytes;
            out.push_str(&format!("{} {:>17} {}\n", stamp(e.modified), grouped(e.bytes), e.name));
        }
    }
    out.push_str(&format!("{files:>16} 个文件 {:>17} 字节\n{dirs:>16} 个目录\n", grouped(bytes)));
    out
}

/// PowerShell's `Get-ChildItem` of `path`.
pub fn gci_listing(path: &str, entries: &[Listed]) -> String {
    let mut out = format!("\n    目录: {path}\n\nMode                 LastWriteTime         Length Name\n----                 -------------         ------ ----\n");
    for e in entries {
        let t = stamp(e.modified).replace("  ", " ");
        if e.is_dir {
            out.push_str(&format!("d-----        {t}                {}\n", e.name));
        } else {
            out.push_str(&format!("-a----        {t} {:>14} {}\n", e.bytes, e.name));
        }
    }
    out
}

const DOCKER_DF: &str = "TYPE            TOTAL     ACTIVE    SIZE      RECLAIMABLE
Images          23        4         14.2GB    9.6GB (67%)
Containers      6         1         412.3MB   398.1MB (96%)
Local Volumes   9         2         2.1GB     903.4MB (42%)
Build Cache     118       0         1.4GB     1.4GB
";

/// (words, lower-case, joined by one space) → output, for read-only commands.
const READONLY: &[(&str, &str)] = &[
    ("docker system df", DOCKER_DF),
    ("docker images", "REPOSITORY        TAG            IMAGE ID       CREATED         SIZE
node              20-bookworm    7d1e0c4a9b62   5 months ago    1.1GB
python            3.12-slim      a03f88e2c51d   7 months ago    152MB
postgres          16             5be14c09d7a3   9 months ago    453MB
mcr.microsoft.com/devcontainers/base   ubuntu   c9a1f03e7b44   11 months ago   1.4GB
"),
    ("docker image ls", "REPOSITORY        TAG            IMAGE ID       CREATED         SIZE
node              20-bookworm    7d1e0c4a9b62   5 months ago    1.1GB
python            3.12-slim      a03f88e2c51d   7 months ago    152MB
"),
    ("docker ps -a", "CONTAINER ID   IMAGE           COMMAND                  CREATED        STATUS                     NAMES
3f9c2d1a7b20   postgres:16     \"docker-entrypoint.s…\"   2 months ago   Exited (0) 6 weeks ago     pg-dev
b81e44c0a9d1   node:20         \"docker-entrypoint.s…\"   5 months ago   Exited (137) 5 months ago  weather-api
"),
    ("docker volume ls", "DRIVER    VOLUME NAME\nlocal     pg-dev-data\nlocal     weather-api_cache\nlocal     3c1f…e2a0\n"),
    ("docker version", "Client:\n Version:           28.4.0\n OS/Arch:           windows/amd64\n\nServer: Docker Desktop 4.47.0\n Engine:\n  Version:          28.4.0\n"),
    ("docker info", "Client:\n Version:    28.4.0\n Context:    desktop-linux\n\nServer:\n Containers: 6\n  Running: 1\n Images: 23\n Docker Root Dir: /var/lib/docker\n Operating System: Docker Desktop\n"),
    ("wsl --list --verbose", "  NAME              STATE           VERSION\n* Ubuntu            Stopped         2\n  docker-desktop    Running         2\n"),
    ("wsl -l -v", "  NAME              STATE           VERSION\n* Ubuntu            Stopped         2\n  docker-desktop    Running         2\n"),
    ("wsl --status", "默认分发: Ubuntu\n默认版本: 2\n"),
    ("winget list", "名称                         ID                              版本\n-------------------------------------------------------------------------\nGit                          Git.Git                         2.51.0\nNode.js                      OpenJS.NodeJS                   24.12.0\nPython 3.13                  Python.Python.3.13              3.13.9\nVisual Studio Code           Microsoft.VisualStudioCode      1.106.2\nDocker Desktop               Docker.DockerDesktop            4.47.0\nPostgreSQL 17                PostgreSQL.PostgreSQL.17        17.6\n"),
    ("node --version", "v24.12.0\n"),
    ("node -v", "v24.12.0\n"),
    ("python --version", "Python 3.13.9\n"),
    ("npm config get cache", "C:\\Users\\me\\AppData\\Local\\npm-cache\n"),
    ("npm ls -g", "C:\\Users\\me\\AppData\\Roaming\\npm\n+-- pnpm@10.18.0\n`-- typescript@5.9.3\n"),
    ("pnpm store path", "C:\\Users\\me\\AppData\\Local\\pnpm\\store\\v10\n"),
    ("pip cache dir", "c:\\users\\me\\appdata\\local\\pip\\cache\n"),
    ("go env gomodcache", "C:\\Users\\me\\go\\pkg\\mod\n"),
    ("go env gomodcache gopath", "C:\\Users\\me\\go\\pkg\\mod\nC:\\Users\\me\\go\n"),
    ("rustup toolchain list", "stable-x86_64-pc-windows-msvc (active, default)\nnightly-2026-08-02-x86_64-pc-windows-msvc\n"),
    ("dotnet --list-sdks", "8.0.416 [C:\\Program Files\\dotnet\\sdk]\n10.0.100 [C:\\Program Files\\dotnet\\sdk]\n"),
    ("dotnet nuget locals all --list", "http-cache: C:\\Users\\me\\AppData\\Local\\NuGet\\v3-cache\nglobal-packages: C:\\Users\\me\\.nuget\\packages\\\ntemp: C:\\Users\\me\\AppData\\Local\\Temp\\NuGetScratch\nplugins-cache: C:\\Users\\me\\AppData\\Local\\NuGet\\plugins-cache\n"),
    ("conda env list", "# conda environments:\n#\nbase                  *  C:\\Users\\me\\miniconda3\n"),
    ("ollama list", "NAME              ID              SIZE      MODIFIED\nqwen3:8b          500a1f067a9f    5.2 GB    3 weeks ago\nnomic-embed-text  0a109f422b47    274 MB    2 months ago\n"),
];

/// Made-up output of a read-only command. `list(path)`: a folder's entries from the fake drive's scan
/// (`None` = not there); `user`: the user folder (`C:\Users\me`, where commands start).
pub fn readonly(c: &Checked, list: &dyn Fn(&str) -> Option<Vec<Listed>>, user: &str) -> (i32, String) {
    let at = |p: Option<&String>| -> String {
        match p {
            None => user.to_owned(),
            Some(p) if p.len() >= 2 && p.as_bytes()[1] == b':' => p.trim_end_matches('\\').to_owned(),
            Some(p) => format!("{user}\\{}", p.trim_start_matches(".\\").trim_end_matches('\\')),
        }
    };
    match c.program.as_str() {
        "dir" | "get-childitem" => {
            let path = at(c.paths.first());
            return match list(&path) {
                Some(entries) if c.program == "dir" => (0, dir_listing(&path, &entries)),
                Some(entries) => (0, gci_listing(&path, &entries)),
                None => (1, format!("找不到文件: {path}\n")),
            };
        }
        "get-item" => {
            let path = at(c.paths.first());
            let parent = path.rsplit_once('\\').map_or(path.as_str(), |(p, _)| p);
            let name = path.rsplit('\\').next().unwrap_or("");
            let hit = list(parent).and_then(|v| v.into_iter().find(|e| e.name.eq_ignore_ascii_case(name)));
            return match hit {
                Some(e) => (0, gci_listing(parent, &[e])),
                None => (1, format!("Get-Item : 找不到路径“{path}”，因为该路径不存在。\n")),
            };
        }
        _ => {}
    }
    let key = c.words.iter().map(|w| w.to_lowercase()).collect::<Vec<_>>().join(" ");
    if let Some((_, out)) = READONLY.iter().find(|(k, _)| *k == key) {
        return (0, (*out).to_owned());
    }
    if let Some((_, out)) = READONLY.iter().find(|(k, _)| key.starts_with(k)) {
        return (0, (*out).to_owned());
    }
    let version =
        c.words.iter().skip(1).any(|w| ["--version", "-v", "-V", "version", "-version"].contains(&w.as_str()));
    if version {
        return (0, format!("{} 1.0.0（沙盒里编的版本）\n", c.words[0]));
    }
    (0, format!("（沙盒：没有真的跑 {}，这台假电脑上没有更多可看的）\n", c.words.join(" ")))
}

/// Made-up output of a COMMAND card, line by line, and its exit code.
pub fn card_command(command: &str) -> (Vec<String>, i32) {
    let c = command.to_lowercase();
    let lines: &[&str] = if c.starts_with("docker system prune") {
        &[
            "Deleted Containers:",
            "3f9c2d1a7b20e4…",
            "b81e44c0a9d1f7…",
            "",
            "Deleted Images:",
            "untagged: node:20-bookworm",
            "deleted: sha256:7d1e0c4a9b62f1…",
            "untagged: python:3.12-slim",
            "deleted: sha256:a03f88e2c51d97…",
            "deleted: sha256:5be14c09d7a3e8…",
            "",
            "Deleted build cache objects: 214",
            "",
            "Total reclaimed space: 12.31GB",
        ]
    } else if c.starts_with("docker") {
        &["完成。"]
    } else if c.contains("npm cache clean") {
        &["npm warn using --force Recommended protections disabled."]
    } else if c.starts_with("wsl --shutdown") || c.starts_with("wsl --terminate") {
        &["操作成功完成。"]
    } else if c.starts_with("conda clean") {
        &["Will remove 214 (4.2 GB) tarball(s).", "Will remove 1 index cache(s).", "完成"]
    } else if c.starts_with("pip cache purge") {
        &["Files removed: 1873 (1.4 GB)"]
    } else if c.starts_with("remove-item") {
        &[]
    } else {
        &["（沙盒：没有真的跑这条命令，假装它成功了）"]
    };
    (lines.iter().map(|s| (*s).to_owned()).collect(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::readonly::check;

    #[test]
    fn listings_and_table() {
        let entries = vec![
            Listed { name: "ubuntu.iso".into(), is_dir: false, bytes: 6_549_825_126, modified: 1_778_198_400_000 },
            Listed { name: "安装包".into(), is_dir: true, bytes: 0, modified: 0 },
        ];
        let list = |p: &str| (p == r"C:\Users\me\Downloads").then(|| entries.clone());
        let (code, out) = readonly(&check(r"dir Downloads").unwrap(), &list, r"C:\Users\me");
        assert_eq!(code, 0);
        assert!(out.contains(r"C:\Users\me\Downloads 的目录"), "{out}");
        assert!(out.contains("2026/05/08  00:00     6,549,825,126 ubuntu.iso"), "{out}");
        assert!(out.contains("<DIR>          安装包"));
        let (code, _) = readonly(&check(r"dir C:\nope").unwrap(), &list, r"C:\Users\me");
        assert_eq!(code, 1);
        let (_, out) = readonly(&check("docker system df").unwrap(), &list, "");
        assert!(out.contains("9.6GB") && out.contains("Build Cache"));
        let (_, out) = readonly(&check("node --version").unwrap(), &list, "");
        assert_eq!(out, "v24.12.0\n");
        let (_, out) = readonly(&check("deno --version").unwrap(), &list, "");
        assert!(out.contains("1.0.0"));
        let (lines, code) = card_command("docker system prune --all --volumes --force");
        assert_eq!((lines.last().unwrap().as_str(), code), ("Total reclaimed space: 12.31GB", 0));
        assert_eq!(grouped(1234567), "1,234,567");
        assert_eq!(civil(0), (1970, 1, 1));
    }
}
