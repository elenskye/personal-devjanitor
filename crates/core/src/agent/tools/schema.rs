//! The tools' names and JSON schemas, snapshot-tested.

use serde_json::{json, Value};

pub(super) const SCAN: &str = "scan";
pub(super) const FOLDER: &str = "folder";
pub(super) const FIND: &str = "find";
pub(super) const ENV: &str = "env";
pub(super) const CLEAN: &str = "clean";
pub(super) const COMMAND: &str = "command";
pub(super) const TALLY: &str = "tally";
pub(super) const PROPOSE_TRASH: &str = "propose_trash";
pub(super) const PROPOSE_COMMAND: &str = "propose_command";
pub(super) const PROPOSE_MOVE: &str = "propose_move";
pub(super) const PROPOSE_RULE: &str = "propose_rule";
pub(super) const ASK_ME: &str = "ask_me";
pub(super) const WEB_SEARCH: &str = "web_search";
pub(super) const WEB_READ: &str = "web_read";

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": description,
        "parameters": { "type": "object", "properties": properties, "required": required } } })
}

/// The tools as DeepSeek gets them (OpenAI-style functions; `claude.rs` reshapes them); `web`: with the two
/// that search through the app.
pub fn schemas(web: bool) -> Vec<Value> {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let n = |d: &str| json!({ "type": "number", "description": d });
    let mut all = vec![
        tool(SCAN, "看扫描结果：每块盘多大、用了多少、扫没扫过，最大的几个文件夹，一键清理现在能清多少。只读。", json!({
            "drive": s("只看这块盘，如 C:；不写就是全部"),
        }), &[]),
        tool(FOLDER, "看一个文件夹里有什么（从扫描结果里取：名字、大小、文件数、改于何时、是否受保护、一键清理清不清）。只读，看不到文件内容。", json!({
            "path": s("完整路径，或用户文件夹下的相对路径（如 Downloads、Projects\\old-experiments）"),
            "sort": { "type": "string", "enum": ["size", "time"], "description": "size 从大到小（默认）；time 最近改的在前" },
            "limit": n("最多列多少项，默认 30，最多 100"),
        }), &["path"]),
        tool(FIND, "在一个文件夹下面按条件找文件（从扫描结果里找）。条件都可选，写了的都要满足。只读。", json!({
            "path": s("在哪找：完整路径或用户文件夹下的相对路径；不写就是用户文件夹"),
            "name": s("名字里有这些字，可用 * 和 ?"),
            "ext": s("扩展名，如 iso；几个用逗号隔开"),
            "minMb": n("至少多少 MB"),
            "olderDays": n("至少这么多天没改过"),
            "dirs": { "type": "boolean", "description": "也找文件夹（默认只找文件）" },
            "limit": n("最多列多少个，默认 30"),
        }), &[]),
        tool(ENV, "看装了的开发环境和工具：版本、位置、大小、谁装的、默认用哪个、是否已停止支持，以及各自的缓存和数据；还有认不出来的大文件夹。只读。", json!({}), &[]),
        tool(CLEAN, "看一键清理现在会清哪些（每项多大、在哪、默认勾不勾、正被谁用着），以及只列出来等用户挑的：大文件、安装包和压缩包、App 残留（没有已装程序认领的文件夹，sizeOnly 的在 Program Files 里）、系统占用（其中 WinSxS 在清理页有 SLIM 按钮：叫用户点它，不用出命令卡片）。只读。", json!({
            "drive": s("哪块盘，默认 C:"),
        }), &[]),
        tool(COMMAND, "跑一条只读命令看情况（不改任何东西），马上拿到输出。只认只读清单里的：dir、where、winget list/show、scoop list/info/cache show、choco list、docker system df / images / ps -a / volume ls / info / version、wsl --list --verbose / --status、npm ls -g / config get cache / cache ls、pnpm store path、pip cache dir / list、conda env list / info、rustup toolchain list / show、dotnet --list-sdks / --list-runtimes / nuget locals all --list、go env、git -C <文件夹> status / count-objects -vH、各语言的 --version、Get-ChildItem（-Recurse 要带 -Depth）、Get-Item、Get-PSDrive、Get-Volume。一条普通命令：不接管道、重定向、变量。会改东西的用 propose_command。", json!({
            "command": s("一条只读命令（不换行）"),
        }), &["command"]),
        tool(TALLY, "记下「一共能腾出多少」和它由哪几块组成（页面上的大数字）。how：clean 一键清理、command 跑命令、card 某张卡片（写 cardId）、bin 进回收站的、note 只是提一句不算数。直接腾出的和进回收站的程序会分开加。", json!({
            "parts": { "type": "array", "items": { "type": "object", "properties": {
                "label": s("这一块叫什么，如「缓存和构建产物」"),
                "bytes": n("多少字节"),
                "how": { "type": "string", "enum": ["clean", "card", "bin", "command", "note"] },
                "note": s("补一句，如「点卡片跑」"),
                "cardId": s("how 是 card 时：哪张卡片"),
            }, "required": ["label", "bytes", "how"] } },
        }), &["parts"]),
        tool(PROPOSE_TRASH, "提议把一些文件或文件夹移到回收站（用户在卡片上勾选、点了才移；回收站里能还原，清空后才腾出空间）。路径要在扫描结果里或盘上。", json!({
            "items": { "type": "array", "items": { "type": "object", "properties": {
                "path": s("完整路径，或用户文件夹下的相对路径"),
                "why": s("为什么能删，短：「系统镜像 · 2026-05-08 下的」"),
            }, "required": ["path", "why"] } },
        }), &["items"]),
        tool(PROPOSE_COMMAND, "提议跑一条会改东西的 PowerShell 命令（一张卡片一条；用户点了才跑，从用户文件夹跑）。要管理员权限的写上 admin: true：用户多确认一次，App 用管理员权限跑。看准了直接提，不用先问。", json!({
            "command": s("一条 PowerShell 命令（不换行）"),
            "what": s("做什么、会删掉什么"),
            "frees": s("大概腾出多少、在哪，如「12.3 GB · 在 Docker 的虚拟磁盘里」"),
            "undo": s("能不能恢复、怎么恢复；不涉及就不写"),
            "risk": { "type": "string", "enum": ["low", "medium", "high"] },
            "admin": { "type": "boolean", "description": "要管理员权限" },
        }), &["command", "what", "risk"]),
        tool(PROPOSE_MOVE, "提议把一个文件夹搬到别的盘（用户在卡片上能换盘，点了才搬）：先复制，逐个文件核对一样，再换过去、删掉原件；放在 <盘>:\\Moved\\ 里。文档、下载、图片这类改 Windows 的「位置」；AppData 里的、装好的程序在老位置留一个联接，程序照旧找得到；别的文件夹老位置什么都不留。搬过去的要搬回来：path 写它现在在哪（D:\\Moved\\X），backTo 写原来的完整路径。", json!({
            "path": s("要搬的文件夹：完整路径，或用户文件夹下的相对路径"),
            "drive": s("搬到哪块盘，如 D:；不写就是空位最多的"),
            "app": { "type": "boolean", "description": "有程序按固定路径用它（游戏库、模型、虚拟机这类）：老位置留联接。AppData、点开头的、Program Files 里的不用写" },
            "why": s("为什么搬它，短：「三个月没动的项目」"),
            "backTo": s("搬回来时：原来的完整路径"),
        }), &["path", "why"]),
        tool(PROPOSE_RULE, "提议给一键清理加一条规则：一类以后每次都能直接删、删了会自己重建的文件夹（某个工具的缓存）。只能在用户文件夹下、至少两层，不能是 Documents、Downloads、Desktop、Pictures、Videos、Music 里的。", json!({
            "name": s("这一类叫什么，如「WebDriverManager 下的驱动」"),
            "pattern": s("用户文件夹下的路径，* 代表一个文件夹，如 .wdm\\*、Projects\\*\\.cache；一键清理已经管的不用加"),
            "rebuild": s("删了怎么回来，如「下次跑浏览器测试自己再下」"),
            "defaultOn": { "type": "boolean", "description": "在一键清理里默认勾上" },
        }), &["name", "pattern", "rebuild"]),
        tool(ASK_ME, "拿不准时问用户：一个问题，几个选项（用户点了，答案会告诉你）。", json!({
            "question": s("问什么，短"),
            "detail": s("为什么问，补一句"),
            "options": { "type": "array", "items": { "type": "object", "properties": {
                "label": s("选项"),
                "hint": s("选了会怎样"),
                "isDefault": { "type": "boolean" },
            }, "required": ["label"] } },
        }), &["question", "options"]),
    ];
    if web {
        all.push(tool(WEB_SEARCH, "上网搜一个认不出来的文件夹是什么程序的、能不能删。回来几条结果：编号、标题、网址、日期、摘要。每一问最多 5 次。", json!({
            "query": s("搜什么：只写文件夹、程序、厂商的名字，如「.wdm folder」。不能有完整路径、用户名、用户自己文件的名字"),
        }), &["query"]));
        all.push(tool(
            WEB_READ,
            "看一个网页的正文。只能看这一问里 web_search 搜出来的网址；摘要够用就不用看。每一问最多 5 个。",
            json!({
                "url": s("web_search 结果里的 url，照抄"),
            }),
            &["url"],
        ));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots/agent_tools.json");

    /// The tool descriptions change only on purpose: `UPDATE_SNAPSHOTS=1 cargo test -p devjanitor-core
    /// tool_schemas` rewrites the snapshot.
    #[test]
    fn tool_schemas_match_the_snapshot() {
        let now = serde_json::to_string_pretty(&schemas(true)).unwrap() + "\n";
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some_and(|v| v == "1") {
            std::fs::create_dir_all(std::path::Path::new(SNAPSHOT).parent().unwrap()).unwrap();
            std::fs::write(SNAPSHOT, &now).unwrap();
        }
        let want = std::fs::read_to_string(SNAPSHOT).expect("snapshot missing: run with UPDATE_SNAPSHOTS=1");
        assert_eq!(now, want.replace("\r\n", "\n"), "tool schemas changed: UPDATE_SNAPSHOTS=1 if on purpose");
        let all = schemas(true);
        assert_eq!(schemas(false)[..], all[..all.len() - 2], "the web tools come last");
        let names: Vec<&str> = all.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                SCAN,
                FOLDER,
                FIND,
                ENV,
                CLEAN,
                COMMAND,
                TALLY,
                PROPOSE_TRASH,
                PROPOSE_COMMAND,
                PROPOSE_MOVE,
                PROPOSE_RULE,
                ASK_ME,
                WEB_SEARCH,
                WEB_READ
            ]
        );
    }
}
