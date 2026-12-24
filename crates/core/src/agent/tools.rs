//! The Agent's tools: their JSON schemas ([`schemas`], snapshot-tested) and what a call does ([`run`]).
//!
//! - Read-only, run at once and shown as steps: `scan` (drives, scans, what one-click cleaning finds),
//!   `folder` (a folder's children from the scan), `find` (by name / extension / size / age below a
//!   folder), `env` (ENV), `clean` (one-click items and the lists), `command` (one read-only command,
//!   `readonly`). `tally` sets the big number (Rust sums `direct` and `bin`).
//! - `web_search`, `web_read` (`web.rs`): steps too, only for a model that searches through the app.
//! - Proposals, checked here before they become cards: `propose_trash`, `propose_command`, `propose_move`,
//!   `propose_rule`, `ask_me`. A refused proposal goes back to the model with the reason; no card.
//!
//! Only names, paths, sizes and times reach the model; never a file's contents. Privacy folders are left
//! out of every result (their insides and their names), command output included (`Privacy::scrub`).

use super::fake::{self, Listed};
use super::provider::ToolCall;
use super::readonly;
use super::types::*;
use super::web::{self, Session};
use super::{date, full, resolve, short, size, user_folder, with_view, Privacy, ScanView, World};
use crate::clean::{self, AgentClean, Scope};
use crate::mode::Mode;
use crate::scan::labels::{Cat, CleanMark};
use crate::scan::query::{self, filetime_ms, SearchQuery};
use crate::scan::tree::{NodeId, Tree};
use crate::settings::Settings;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

pub const SCAN: &str = "scan";
pub const FOLDER: &str = "folder";
pub const FIND: &str = "find";
pub const ENV: &str = "env";
pub const CLEAN: &str = "clean";
pub const COMMAND: &str = "command";
pub const TALLY: &str = "tally";
pub const PROPOSE_TRASH: &str = "propose_trash";
pub const PROPOSE_COMMAND: &str = "propose_command";
pub const PROPOSE_MOVE: &str = "propose_move";
pub const PROPOSE_RULE: &str = "propose_rule";
pub const ASK_ME: &str = "ask_me";
pub const WEB_SEARCH: &str = "web_search";
pub const WEB_READ: &str = "web_read";

/// Folders below the user folder a rule may never cover (the owner's own things).
pub const PERSONAL: &[&str] = &["Documents", "Downloads", "Desktop", "Pictures", "Videos", "Music", "OneDrive"];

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

/// What a tool call needs.
pub struct Ctx<'a> {
    pub world: &'a dyn World,
    pub settings: &'a Settings,
    pub env: &'a clean::Env,
    pub agent: &'a [AgentClean],
    pub privacy: &'a Privacy,
    pub stop: &'a AtomicBool,
    /// The cards so far (tally's `cardId`).
    pub cards: &'a [AgentCard],
    /// This turn's web, when the model searches through the app.
    pub web: Option<&'a Session<'a>>,
}

impl Ctx<'_> {
    fn user(&self) -> Option<String> {
        user_folder(self.env)
    }

    fn scope(&self, letter: char) -> Scope<'_> {
        Scope { letter, env: self.env, settings: self.settings, agent: self.agent }
    }

    fn mode(&self) -> Mode {
        self.world.mode()
    }
}

/// What a call did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A read-only look: a step; `result` goes to the model.
    Step {
        detail: String,
        ok: bool,
        result: String,
    },
    Tally {
        tally: AgentTally,
        result: String,
    },
    /// A checked proposal; the caller gives it an id and tells the model ([`proposed`]).
    Card(CardBody),
    /// Refused or bad arguments: back to the model, no step, no card.
    Refused(String),
}

/// A web search's step, whoever runs it.
pub const SEARCHED: &str = "搜了网页";

/// The step a read-only call shows while it runs: (kind, title, code). None: not a step.
pub fn describe(call: &ToolCall, user: Option<&str>) -> Option<(StepKind, String, Option<String>)> {
    let a: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    let path = |k: &str| -> Option<String> {
        let p = a[k].as_str().filter(|p| !p.trim().is_empty())?;
        Some(match resolve(p, user) {
            Some((d, rel)) => short(&full(&d, &rel), user),
            None => p.to_owned(),
        })
    };
    Some(match call.name.as_str() {
        SCAN => (StepKind::Scan, "看了扫描结果".into(), None),
        FOLDER => (StepKind::Folder, "看了".into(), path("path")),
        FIND => (StepKind::Find, "找了".into(), path("path").or(Some("用户文件夹".into()))),
        ENV => (StepKind::Env, "看了开发环境".into(), None),
        CLEAN => (StepKind::Clean, "看了一键清理".into(), None),
        COMMAND => (StepKind::Command, "跑了".into(), a["command"].as_str().map(|c| c.trim().to_owned())),
        WEB_SEARCH => (StepKind::Web, SEARCHED.into(), a["query"].as_str().map(|q| web::one_line(q, 200))),
        WEB_READ => (StepKind::Web, "看了网页".into(), a["url"].as_str().map(web::host)),
        _ => return None,
    })
}

/// Runs one call.
pub fn run(c: &Ctx, call: &ToolCall) -> Outcome {
    let args: Value = match serde_json::from_str(if call.arguments.trim().is_empty() { "{}" } else { &call.arguments })
    {
        Ok(v @ Value::Object(_)) => v,
        _ => return Outcome::Refused("参数不是 JSON 对象".into()),
    };
    let step = |r: Result<(String, Value), String>| match r {
        Ok((detail, v)) => {
            Outcome::Step { detail: c.privacy.scrub(&detail), ok: true, result: c.privacy.scrub(&v.to_string()) }
        }
        Err(e) => Outcome::Step { detail: e.clone(), ok: false, result: json!({ "error": e }).to_string() },
    };
    match call.name.as_str() {
        SCAN => step(scan(c, &args)),
        FOLDER => step(folder(c, &args)),
        FIND => step(find(c, &args)),
        ENV => step(env(c)),
        CLEAN => step(clean_look(c, &args)),
        COMMAND => step(command(c, &args)),
        TALLY => tally(c, &args),
        PROPOSE_TRASH => propose_trash(c, &args).map_or_else(Outcome::Refused, |b| Outcome::Card(CardBody::Trash(b))),
        PROPOSE_COMMAND => {
            propose_command(c, &args).map_or_else(Outcome::Refused, |b| Outcome::Card(CardBody::Command(b)))
        }
        PROPOSE_RULE => propose_rule(c, &args).map_or_else(Outcome::Refused, |b| Outcome::Card(CardBody::Rule(b))),
        PROPOSE_MOVE => {
            super::moving::propose(c, &args).map_or_else(Outcome::Refused, |b| Outcome::Card(CardBody::Move(b)))
        }
        ASK_ME => ask_me(&args).map_or_else(Outcome::Refused, |b| Outcome::Card(CardBody::Ask(b))),
        name => match (name, c.web) {
            // not scrubbed: what the web says is not the owner's
            (WEB_SEARCH, Some(w)) => w.search(c.privacy, &args),
            (WEB_READ, Some(w)) => w.read(&args),
            _ => Outcome::Refused(format!("没有 {name} 这个工具")),
        },
    }
}

/// What the model hears about a card it proposed.
pub fn proposed(card: &AgentCard) -> String {
    let mut v = json!({ "card": card.id, "kind": card.kind() });
    let what = match &card.body {
        CardBody::Trash(t) => {
            let bytes: u64 = t.items.iter().filter(|i| i.checked).map(|i| i.bytes).sum();
            let locked = t.items.iter().filter(|i| i.protected_why.is_some()).count();
            v["items"] = json!(t.items.len());
            v["bytes"] = json!(bytes);
            v["size"] = json!(size(bytes));
            if locked > 0 {
                v["protected"] = json!(locked);
            }
            format!(
                "移到回收站 · {} 项 · {}{}",
                t.items.len(),
                size(bytes),
                if locked > 0 { "（有受保护的，默认不勾，用户要再确认一次）" } else { "" }
            )
        }
        CardBody::Command(cmd) => {
            v["admin"] = json!(cmd.admin);
            if cmd.admin {
                "跑命令（要管理员：用户点了再确认一次，App 用管理员权限跑）".into()
            } else {
                "跑命令".into()
            }
        }
        CardBody::Rule(r) => {
            v["matches"] = json!(r.matches);
            v["bytes"] = json!(r.bytes);
            format!("加进一键清理 · {}（现在 {} 处，{}）", r.name, r.matches, size(r.bytes))
        }
        CardBody::Move(m) => {
            let (a, b) = if m.back { (&m.to, &m.from) } else { (&m.from, &m.to) };
            v["bytes"] = json!(m.bytes);
            v["size"] = json!(size(m.bytes));
            v["to"] = json!(b);
            v["admin"] = json!(m.admin);
            format!(
                "搬家 · {a} → {b} · {}{}{}",
                size(m.bytes),
                if m.link && !m.back { "，老位置留联接" } else { "" },
                if m.admin { "（要管理员：用户点了再确认一次）" } else { "" }
            )
        }
        CardBody::Ask(_) => "问用户".into(),
    };
    v["note"] = json!(format!("放进卡片了：{what}。等用户在卡片上点，结果会告诉你；回答里不用重复卡片上的路径。"));
    v.to_string()
}

// ---- read-only ----

fn scanned_ids(c: &Ctx) -> Vec<String> {
    let mut ids = c.world.scanned();
    ids.sort();
    ids.dedup();
    ids
}

/// One-click items of a scanned drive (the table's rules and the Agent's).
fn one_click(c: &Ctx, v: &ScanView) -> Vec<clean::CleanItem> {
    let scope = c.scope(v.letter);
    let found = clean::find(v.tree, v.labels, &scope);
    let snap = clean::inuse::Snapshot::take(c.mode());
    clean::items(v.tree, &scope, v.drive_id, &found, &snap)
}

fn scan(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let want = a["drive"].as_str().map(|d| d.trim().trim_end_matches('\\').to_uppercase());
    let scanned = scanned_ids(c);
    let mut drives = Vec::new();
    let mut detail = None;
    for d in c.world.drives() {
        if want.as_ref().is_some_and(|w| !d.id.eq_ignore_ascii_case(w)) {
            continue;
        }
        let mut o = json!({ "drive": d.id, "label": d.label, "fs": d.fs, "total": size(d.total_bytes),
            "used": size(d.used_bytes), "usedBytes": d.used_bytes, "free": size(d.total_bytes.saturating_sub(d.used_bytes)) });
        if !c.privacy.covers(&full(&d.id, "")) && scanned.contains(&d.id) {
            let user = c.user();
            let info = with_view(c.world, &d.id, |v| {
                let items: Vec<clean::CleanItem> = one_click(c, v);
                let auto: u64 = items.iter().map(|i| i.bytes).sum();
                let on: u64 = items.iter().filter(|i| i.default_on).map(|i| i.bytes).sum();
                let top = top_folders(c, v, 0, 8);
                let profile = user.as_deref().and_then(|u| crate::protect::rel_on_drive(u, &d.id));
                let in_user = profile.and_then(|p| v.tree.find(&p)).map(|p| top_folders(c, v, p, 8));
                (auto, on, items.len(), top, in_user)
            });
            if let Some((auto, on, n, top, in_user)) = info {
                o["scanned"] = json!(true);
                o["top"] = json!(top);
                if let Some(u) = in_user {
                    o["topInUserFolder"] = json!(u);
                }
                o["oneClick"] = json!({ "bytes": auto, "size": size(auto), "items": n, "checkedByDefault": size(on) });
                detail.get_or_insert(format!("{} 已用 {}，一键能清 {}", d.id, size(d.used_bytes), size(auto)));
            }
        } else {
            o["scanned"] = json!(false);
        }
        drives.push(o);
    }
    if drives.is_empty() {
        return Err(format!("没有 {} 这块盘", want.unwrap_or_default()));
    }
    let detail = detail.unwrap_or_else(|| "还没扫过盘：大小只有盘的已用".into());
    Ok((detail, json!({ "today": date(c.env.now_ms), "userFolder": c.user(), "drives": drives })))
}

/// The largest children of `id` (privacy folders left out).
fn top_folders(c: &Ctx, v: &ScanView, id: NodeId, n: usize) -> Vec<Value> {
    v.tree
        .children(id)
        .iter()
        .copied()
        .filter(|&k| v.tree.is_live(k) && !v.labels.private(k))
        .take(n)
        .map(|k| {
            let b = v.tree.node(k).alloc;
            let p = full(v.drive_id, &v.tree.path(k));
            let _ = c;
            json!({ "path": p, "size": size(b), "bytes": b })
        })
        .collect()
}

/// The scan's node at a model-given path: (drive, rel, node), or why not.
fn locate(c: &Ctx, path: Option<&str>) -> Result<(String, String), String> {
    let user = c.user();
    let p = path.filter(|p| !p.trim().is_empty()).map_or_else(|| user.clone().unwrap_or_default(), str::to_owned);
    let (drive, rel) = resolve(&p, user.as_deref()).ok_or_else(|| format!("看不懂这个路径：{p}"))?;
    if c.privacy.covers(&full(&drive, &rel)) {
        return Err("这是隐私文件夹（或在里面），不能看".into());
    }
    if !scanned_ids(c).contains(&drive) {
        return Err(format!("{drive} 还没扫过：请用户先在磁盘页扫一遍"));
    }
    Ok((drive, rel))
}

fn mark_word(m: Option<CleanMark>) -> Option<&'static str> {
    match m {
        Some(CleanMark::Auto) => Some("auto"),
        Some(CleanMark::Ask) => Some("ask"),
        None => None,
    }
}

/// The newest file time (Unix ms) below `id`, looking at most `cap` nodes.
fn newest_below(tree: &Tree, id: NodeId, cap: usize) -> i64 {
    let mut best = 0u64;
    let mut stack = vec![id];
    let mut seen = 0;
    while let Some(x) = stack.pop() {
        for &k in tree.children(x) {
            seen += 1;
            if seen > cap {
                return filetime_ms(best);
            }
            let n = tree.node(k);
            if n.is_dir {
                stack.push(k);
            } else {
                best = best.max(n.modified);
            }
        }
    }
    if best == 0 {
        best = tree.node(id).modified;
    }
    filetime_ms(best)
}

/// Installers and archives below `id` (files, by extension; privacy folders left out): their bytes and the
/// largest, looking at most `cap` nodes.
fn pack_files_below(v: &ScanView, id: NodeId, cap: usize) -> (u64, Option<NodeId>) {
    let mut total = 0;
    let mut best: Option<NodeId> = None;
    let mut stack = vec![id];
    let mut seen = 0;
    while let Some(x) = stack.pop() {
        for &k in v.tree.children(x) {
            seen += 1;
            if seen > cap {
                return (total, best);
            }
            if !v.tree.is_live(k) || v.labels.private(k) {
                continue;
            }
            let n = v.tree.node(k);
            if n.is_dir {
                stack.push(k);
            } else if crate::scan::labels::ext_cat(v.tree.name(k)) == Cat::Pack {
                total += n.alloc;
                if best.is_none_or(|b| v.tree.node(b).alloc < n.alloc) {
                    best = Some(k);
                }
            }
        }
    }
    (total, best)
}

fn folder(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let (drive, rel) = locate(c, a["path"].as_str())?;
    let limit = a["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
    let by_time = a["sort"].as_str() == Some("time");
    let now = c.env.now_ms;
    with_view(c.world, &drive, |v| {
        let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i)).ok_or_else(|| format!("扫描结果里没有 {}", full(&drive, &rel)))?;
        if v.labels.private(id) {
            return Err("这是隐私文件夹（或在里面），不能看".to_string());
        }
        let n = v.tree.node(id);
        if !n.is_dir {
            return Err(format!("{} 是文件，不是文件夹", full(&drive, &rel)));
        }
        let mut kids: Vec<NodeId> =
            v.tree.children(id).iter().copied().filter(|&k| v.tree.is_live(k) && !v.labels.private(k)).collect();
        if by_time {
            kids.sort_by_key(|&k| std::cmp::Reverse(v.tree.node(k).modified));
        }
        let more = kids.len().saturating_sub(limit);
        let items: Vec<Value> = kids
            .iter()
            .take(limit)
            .map(|&k| {
                let kn = v.tree.node(k);
                let mut o = json!({ "name": v.tree.name(k), "dir": kn.is_dir, "size": size(kn.alloc), "bytes": kn.alloc,
                    "modified": date(filetime_ms(kn.modified)) });
                if kn.is_dir {
                    o["files"] = json!(kn.files);
                }
                if v.labels.lock(k) {
                    o["protected"] = json!(true);
                }
                if let Some(m) = mark_word(v.labels.clean(k)) {
                    o["clean"] = json!(m);
                }
                o
            })
            .collect();
        let newest = newest_below(v.tree, id, 200_000);
        let has_git = v.tree.children(id).iter().any(|&k| v.tree.name(k).eq_ignore_ascii_case(".git"));
        let path = full(&drive, &rel);
        let result = json!({ "path": path, "size": size(n.alloc), "bytes": n.alloc, "files": n.files, "dirs": n.dirs,
            "newestChange": date(newest), "protected": v.labels.lock(id), "hasGit": has_git, "items": items, "more": more });
        // the step's line: installers / archives, or how long nobody touched it, or the largest item
        let (packs, biggest) = pack_files_below(v, id, 200_000);
        let largest = kids.first().filter(|_| !by_time).or(kids.iter().max_by_key(|&&k| v.tree.node(k).alloc));
        let months = if newest > 0 { (now - newest) / (30 * 86_400_000) } else { 0 };
        let detail = if packs > n.alloc / 3 && packs > 0 {
            format!("安装包和压缩包 {}，最大的是 {}", size(packs), biggest.map_or("", |b| v.tree.name(b)))
        } else if months >= 2 {
            format!("{months} 个月没动{}", if has_git { "，里面有 .git" } else { "，里面没有 .git" })
        } else {
            match largest {
                Some(&l) => format!("{} 项 · {}，最大的是 {}（{}）", kids.len(), size(n.alloc), v.tree.name(l), size(v.tree.node(l).alloc)),
                None => format!("空的 · {}", size(n.alloc)),
            }
        };
        Ok((detail, result))
    })
    .unwrap_or_else(|| Err(format!("{drive} 还没扫过")))
}

fn find(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let (drive, rel) = locate(c, a["path"].as_str())?;
    let limit = a["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
    let exts: Option<Vec<String>> =
        a["ext"].as_str().map(|e| e.split([',', ' ', ';']).filter(|x| !x.is_empty()).map(str::to_owned).collect());
    let q = SearchQuery {
        text: a["name"].as_str().map(str::to_owned),
        exts,
        min_bytes: a["minMb"].as_f64().map(|m| (m.max(0.0) * super::MIB as f64) as u64),
        older_days: a["olderDays"].as_f64(),
        dirs: a["dirs"].as_bool(),
        ..SearchQuery::default()
    };
    let now = c.env.now_ms;
    with_view(c.world, &drive, |v| {
        let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i)).ok_or_else(|| format!("扫描结果里没有 {}", full(&drive, &rel)))?;
        let r = query::search(v.tree, v.labels, v.letter, id, &q, limit, now).map_err(|e| e.to_string())?;
        let rows: Vec<Value> = r
            .rows
            .iter()
            .filter(|row| !row.row.private && !c.privacy.covers(&row.parent_path))
            .map(|row| {
                json!({ "path": format!("{}\\{}", row.parent_path.trim_end_matches('\\'), row.row.name), "dir": row.row.is_dir,
                    "size": size(row.row.alloc), "bytes": row.row.alloc, "modified": date(row.row.modified) })
            })
            .collect();
        let detail = match r.rows.first() {
            Some(b) => format!("找到 {} 个，共 {}，最大的是 {}", r.total, size(r.total_bytes), b.row.name),
            None => "一个也没找到".into(),
        };
        Ok((detail, json!({ "in": full(&drive, &rel), "total": r.total, "totalSize": size(r.total_bytes), "totalBytes": r.total_bytes, "rows": rows })))
    })
    .unwrap_or_else(|| Err(format!("{drive} 还没扫过")))
}

fn env(c: &Ctx) -> Result<(String, Value), String> {
    let r = c.world.env_report().ok_or("开发环境现在认不出来")?;
    let opt = |b: Option<u64>| b.map_or_else(|| "—".to_string(), size);
    let mut tools = Vec::new();
    let mut n = 0;
    for g in &r.groups {
        for t in &g.tools {
            n += 1;
            let versions: Vec<Value> = t
                .versions
                .iter()
                .filter(|x| !c.privacy.covers(&x.path))
                .map(|x| {
                    json!({ "label": x.label, "path": x.path, "size": opt(x.bytes), "bytes": x.bytes, "by": x.by,
                        "default": x.is_default, "old": x.old })
                })
                .collect();
            let data: Vec<Value> = t
                .data
                .iter()
                .filter(|x| !c.privacy.covers(&x.path))
                .map(|x| json!({ "name": x.name, "path": x.path, "size": opt(x.bytes), "bytes": x.bytes }))
                .collect();
            tools.push(json!({ "group": g.id, "id": t.id, "name": t.name, "note": t.note, "versions": versions, "data": data }));
        }
    }
    let unknown: Vec<Value> = r
        .unknown
        .iter()
        .filter(|u| !c.privacy.covers(&u.path))
        .map(|u| json!({ "path": u.path, "size": size(u.bytes), "bytes": u.bytes, "newestChange": date(u.modified) }))
        .collect();
    let detail = format!("{n} 个工具，认不出来的大文件夹 {} 个", unknown.len());
    Ok((detail, json!({ "tools": tools, "unknownBigFolders": unknown, "unscannedDrives": r.unscanned })))
}

fn clean_look(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let drive =
        a["drive"].as_str().map_or_else(|| "C:".to_string(), |d| d.trim().trim_end_matches('\\').to_uppercase());
    if !scanned_ids(c).contains(&drive) {
        return Err(format!("{drive} 还没扫过：请用户先在磁盘页扫一遍"));
    }
    with_view(c.world, &drive, |v| {
        let scope = c.scope(v.letter);
        let items = one_click(c, v);
        let auto: u64 = items.iter().map(|i| i.bytes).sum();
        let rows: Vec<Value> = items
            .iter()
            .map(|i| {
                json!({ "rule": i.rule, "group": i.group, "name": i.name, "item": i.item, "path": i.path, "size": size(i.bytes),
                    "bytes": i.bytes, "idleDays": i.idle_days, "checkedByDefault": i.default_on, "inUse": i.in_use,
                    "admin": i.admin })
            })
            .collect();
        let list = |r: clean::lists::ListResult| -> Value {
            let rows: Vec<Value> = r
                .rows
                .iter()
                .filter(|x| !c.privacy.covers(&x.path))
                .map(|x| json!({ "path": x.path, "size": size(x.row.alloc), "bytes": x.row.alloc, "modified": date(x.row.modified), "old": x.old }))
                .collect();
            json!({ "total": r.total, "totalSize": size(r.total_bytes), "rows": rows })
        };
        let big = list(clean::lists::big(v.tree, v.labels, &scope, v.drive_id, 15));
        let packs = list(clean::lists::packs(v.tree, v.labels, &scope, v.drive_id, 15));
        let installed = clean::leftovers::Installed::now(c.mode());
        let system: Vec<Value> = clean::lists::system(v.tree, v.labels, &scope, v.drive_id)
            .iter()
            .map(|s| json!({ "name": s.name, "path": s.path, "size": size(s.bytes), "bytes": s.bytes }))
            .collect();
        let leftovers: Vec<Value> = clean::leftovers::leftovers(v.tree, v.labels, &scope, &installed, v.drive_id)
            .iter()
            .filter(|x| !c.privacy.covers(&x.path))
            .take(30)
            .map(|x| json!({ "path": x.path, "size": size(x.bytes), "bytes": x.bytes, "idleDays": x.idle_days,
                "sizeOnly": x.protected }))
            .collect();
        let detail = format!("一键能清 {}（{} 项）", size(auto), items.len());
        Ok((detail, json!({ "drive": drive, "oneClick": { "bytes": auto, "size": size(auto), "items": rows },
            "bigFiles": big, "installersAndArchives": packs, "systemSizeOnly": system, "appLeftovers": leftovers })))
    })
    .unwrap_or_else(|| Err(format!("{drive} 还没扫过")))
}

/// A folder's entries for the sandbox's `dir` (from the scan; privacy folders left out).
fn listing(c: &Ctx, path: &str) -> Option<Vec<Listed>> {
    let user = c.user();
    let (drive, rel) = resolve(path, user.as_deref())?;
    if c.privacy.covers(&full(&drive, &rel)) {
        return None;
    }
    with_view(c.world, &drive, |v| {
        let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i) && v.tree.node(i).is_dir && !v.labels.private(i))?;
        let mut kids: Vec<NodeId> =
            v.tree.children(id).iter().copied().filter(|&k| v.tree.is_live(k) && !v.labels.private(k)).collect();
        kids.sort_by(|&a, &b| crate::scan::tree::cmp_ci(v.tree.name(a), v.tree.name(b)));
        Some(
            kids.into_iter()
                .map(|k| {
                    let n = v.tree.node(k);
                    Listed {
                        name: v.tree.name(k).to_owned(),
                        is_dir: n.is_dir,
                        bytes: n.len,
                        modified: filetime_ms(n.modified),
                    }
                })
                .collect(),
        )
    })
    .flatten()
}

fn command(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let line = a["command"].as_str().unwrap_or("").trim().to_owned();
    let checked = readonly::check(&line)?;
    let user = c.user().unwrap_or_default();
    for p in &checked.paths {
        let fullp = resolve(p, Some(&user)).map(|(d, r)| full(&d, &r)).unwrap_or_else(|| p.clone());
        if c.privacy.covers(&fullp) {
            return Err("这条命令碰到隐私文件夹，不跑".into());
        }
    }
    let (code, out) = match c.mode() {
        Mode::Sandbox => fake::readonly(&checked, &|p| listing(c, p), &user),
        Mode::Real => run_readonly_real(c, &checked, &line, &user)?,
    };
    let out = c.privacy.scrub(&out);
    let total = out.len();
    let shown = if total > readonly::MAX_OUT {
        let mut at = readonly::MAX_OUT;
        while !out.is_char_boundary(at) {
            at -= 1;
        }
        format!("{}\n…（输出太长，后面 {} 字节没给）", &out[..at], total - at)
    } else {
        out.clone()
    };
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let first = lines.first().copied().unwrap_or("没有输出");
    let reclaim = super::mock::docker_reclaimable(&out);
    let detail = if code == 0 && checked.words.join(" ").eq_ignore_ascii_case("docker system df") && reclaim > 0 {
        format!("镜像、容器、卷和构建缓存里约 {} 能回收", size(reclaim))
    } else if code == 0 && lines.len() > 1 {
        format!("{} 行 · {}", lines.len(), first.chars().take(90).collect::<String>())
    } else if code == 0 {
        first.chars().take(100).collect()
    } else {
        format!("退出码 {code} · {}", first.chars().take(80).collect::<String>())
    };
    Ok((detail, json!({ "exitCode": code, "output": shown })))
}

/// Runs a checked read-only command for real (Windows), from the user folder.
fn run_readonly_real(c: &Ctx, checked: &readonly::Checked, line: &str, user: &str) -> Result<(i32, String), String> {
    if !cfg!(windows) {
        return Err("只读命令只在 Windows 上跑".into());
    }
    let cwd = if user.is_empty() { std::env::temp_dir() } else { std::path::PathBuf::from(user) };
    let cmd = readonly::command(checked, line, &cwd);
    let mut raw = Vec::new();
    let limits = super::proc::Limits { total: Some(readonly::TIMEOUT), ..Default::default() };
    let o = super::proc::run(cmd, limits, c.stop, &mut |b| {
        if raw.len() < 4 * readonly::MAX_OUT {
            raw.extend_from_slice(b)
        }
    })
    .map_err(|e| format!("没跑起来：{e}"))?;
    let mut text = if checked.shell == readonly::Shell::CmdBuiltin {
        super::proc::text_utf16(&raw)
    } else {
        super::proc::text(&raw)
    };
    if o.killed == Some(super::proc::Killed::Timeout) {
        text.push_str("\n（20 秒没跑完，停了）");
    }
    Ok((o.code.unwrap_or(-1), text))
}

fn tally(c: &Ctx, a: &Value) -> Outcome {
    let Some(parts) = a["parts"].as_array().filter(|p| !p.is_empty()) else {
        return Outcome::Refused("parts 是空的".into());
    };
    let mut t = AgentTally::default();
    for p in parts.iter().take(12) {
        let label: String = p["label"].as_str().unwrap_or("").trim().chars().take(40).collect();
        let how = match p["how"].as_str() {
            Some("clean") => TallyHow::Clean,
            Some("card") => TallyHow::Card,
            Some("bin") => TallyHow::Bin,
            Some("command") => TallyHow::Command,
            Some("note") => TallyHow::Note,
            _ => return Outcome::Refused(format!("「{label}」的 how 要是 clean / card / bin / command / note")),
        };
        let mut bytes = p["bytes"].as_f64().filter(|b| b.is_finite() && *b >= 0.0).unwrap_or(0.0) as u64;
        let card = p["cardId"].as_str().and_then(|id| c.cards.iter().find(|k| k.id == id));
        if how == TallyHow::Card && p["cardId"].as_str().is_some() && card.is_none() {
            return Outcome::Refused("cardId 不对：没有这张卡片".into());
        }
        // a card's bytes come from the card; trash goes to the Recycle Bin
        let mut to_bin = matches!(how, TallyHow::Bin);
        if how == TallyHow::Card {
            match card.map(|k| &k.body) {
                Some(CardBody::Trash(tb)) => {
                    bytes = tb.items.iter().filter(|i| i.checked).map(|i| i.bytes).sum();
                    to_bin = true;
                }
                Some(CardBody::Rule(r)) => bytes = r.bytes,
                Some(CardBody::Move(m)) => bytes = m.bytes,
                Some(_) => {}
                None => to_bin = true,
            }
        }
        match how {
            TallyHow::Note => {}
            _ if to_bin => t.bin += bytes,
            _ => t.direct += bytes,
        }
        let note = p["note"].as_str().map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty());
        t.parts.push(TallyPart { label: c.privacy.scrub(&label), bytes, how, note });
    }
    let result = json!({ "direct": t.direct, "directSize": size(t.direct), "bin": t.bin, "binSize": size(t.bin),
        "note": "记下了。回答时直接腾出的和进回收站的分开说，进回收站的要提醒清空回收站后才腾出。" })
    .to_string();
    Outcome::Tally { tally: t, result }
}

// ---- proposals ----

/// What a protected place is, for the TRASH card's line.
pub fn protected_why(rel: &str) -> String {
    let r = rel.to_lowercase();
    let has = |p: &str| r == p || r.starts_with(&format!("{p}\\"));
    if has("windows\\installer") {
        "安装程序修复、卸载时要用".into()
    } else if has("windows") {
        "Windows 自己的文件".into()
    } else if has("program files") || has("program files (x86)") {
        "装好的程序".into()
    } else if has("programdata") {
        "程序共用的数据".into()
    } else if r.contains("\\appdata\\roaming\\microsoft\\") || r.contains("\\appdata\\local\\microsoft\\") {
        "Windows 存的凭据和系统数据".into()
    } else if r.starts_with('$') || r == "system volume information" || r.ends_with(".sys") {
        "系统文件".into()
    } else {
        "受保护的地方".into()
    }
}

pub(super) fn text(a: &Value, k: &str, max: usize) -> String {
    a[k].as_str().unwrap_or("").trim().chars().take(max).collect()
}

fn propose_trash(c: &Ctx, a: &Value) -> Result<TrashBody, String> {
    let list = a["items"].as_array().filter(|l| !l.is_empty()).ok_or("items 是空的")?;
    if list.len() > 30 {
        return Err("一张卡片最多 30 项".into());
    }
    let user = c.user();
    let mut items: Vec<TrashItem> = Vec::new();
    for it in list {
        let p = it["path"].as_str().unwrap_or("");
        let (drive, rel) = resolve(p, user.as_deref()).ok_or_else(|| format!("看不懂这个路径：{p}"))?;
        let fullp = full(&drive, &rel);
        if c.privacy.covers(&fullp) {
            return Err("有一项是隐私文件夹或在它里面：不能提议".into());
        }
        if rel.is_empty() || user.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(&fullp)) {
            return Err(format!("{fullp} 不能整个移到回收站"));
        }
        if items.iter().any(|i| i.path.eq_ignore_ascii_case(&fullp)) {
            continue;
        }
        let in_scan = with_view(c.world, &drive, |v| {
            let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i))?;
            let private = v.labels.private(id) || v.labels.holds_private(id);
            let locked = v.labels.lock(id) || v.protect.is_protected(&rel);
            Some((id, v.tree.node(id).alloc, private, locked, v.tree.path(id)))
        })
        .flatten();
        let (node, bytes, locked, fullp) = match in_scan {
            Some((_, _, true, _, _)) => return Err("有一项是隐私文件夹或装着隐私文件夹：不能提议".into()),
            Some((id, b, _, locked, real_rel)) => (Some(id), b, locked, full(&drive, &real_rel)),
            None => {
                let place = crate::actions::Place::new(c.world.paths(), drive.chars().next().unwrap_or('C'))
                    .map_err(|e| e.to_string())?;
                let on_disk = place.path_of(&rel).ok().and_then(|p| std::fs::symlink_metadata(p).ok());
                let Some(md) = on_disk else {
                    return Err(format!("{fullp} 不在扫描结果里，盘上也没有（先用 folder / find 看清楚路径）"));
                };
                let locked = crate::protect::Protect::for_drive(c.world.paths(), &drive).is_protected(&rel);
                (None, if md.is_file() { md.len() } else { 0 }, locked, fullp)
            }
        };
        let why: String = text(it, "why", 80);
        items.push(TrashItem {
            id: format!("i{}", items.len() + 1),
            path: fullp,
            drive_id: Some(drive.clone()),
            node_id: node,
            bytes,
            why: c.privacy.scrub(&why),
            protected_why: locked.then(|| protected_why(&rel)),
            checked: !locked,
            state: ItemState::Waiting,
            detail: None,
        });
    }
    // an item inside another one goes with it
    let all = items.clone();
    items.retain(|i| {
        !all.iter().any(|o| o.id != i.id && i.path.to_lowercase().starts_with(&format!("{}\\", o.path.to_lowercase())))
    });
    if items.is_empty() {
        return Err("items 是空的".into());
    }
    Ok(TrashBody { items })
}

/// Commands that need an administrator (confirmed twice, run by the elevated helper).
pub fn needs_admin(cmd: &str) -> bool {
    let c = cmd.to_lowercase();
    let words: Vec<&str> =
        c.split(|ch: char| ch.is_whitespace() || ";|&(){}\"'".contains(ch)).filter(|w| !w.is_empty()).collect();
    const PROGRAMS: &[&str] = &[
        "optimize-vhd",
        "mount-vhd",
        "dismount-vhd",
        "resize-vhd",
        "dism",
        "dism.exe",
        "vssadmin",
        "vssadmin.exe",
        "powercfg",
        "powercfg.exe",
        "bcdedit",
        "sfc",
        "chkdsk",
        "diskpart",
        "fsutil",
        "takeown",
        "icacls",
        "reagentc",
        "net",
        "sc",
        "sc.exe",
        "stop-service",
        "restart-service",
        "set-service",
        "remove-windowspackage",
        "disable-computerrestore",
        "checkpoint-computer",
    ];
    let compact_os = words.iter().any(|w| *w == "compact" || *w == "compact.exe") && c.contains("/compactos");
    let runas = c.contains("-verb runas") || c.contains("-verb:runas");
    let system_paths = [
        "c:\\windows",
        "$env:windir",
        "%windir%",
        "$env:systemroot",
        "c:\\program files",
        "c:\\programdata",
        "$env:programfiles",
        "$env:programdata",
    ];
    words.iter().any(|w| PROGRAMS.contains(w)) || compact_os || runas || system_paths.iter().any(|p| c.contains(p))
}

fn propose_command(c: &Ctx, a: &Value) -> Result<CommandBody, String> {
    let command = a["command"].as_str().unwrap_or("").trim().to_owned();
    if command.is_empty() {
        return Err("command 是空的".into());
    }
    if command.contains(['\n', '\r']) {
        return Err("一张卡片一条命令：不要换行（要几条就提几张）".into());
    }
    if command.chars().count() > 2000 {
        return Err("命令太长了".into());
    }
    if readonly::check(&command).is_ok() {
        return Err("这是只读命令：直接用 command 跑、看输出，不用提议卡片".into());
    }
    if c.privacy.mentions(&command) {
        return Err("这条命令碰到隐私文件夹：不能提议".into());
    }
    let what = text(a, "what", 300);
    if what.is_empty() {
        return Err("要写 what（做什么、会删掉什么）".into());
    }
    let risk = match a["risk"].as_str() {
        Some("low") => Risk::Low,
        Some("medium") => Risk::Medium,
        Some("high") => Risk::High,
        _ => return Err("risk 要是 low / medium / high".into()),
    };
    if c.mode() == Mode::Real {
        super::syntax::check(&command, c.stop)?;
    }
    let opt = |k: &str, max: usize| Some(text(a, k, max)).filter(|s| !s.is_empty());
    Ok(CommandBody {
        // an app running as administrator hands its rights to whatever it starts
        admin: a["admin"].as_bool() == Some(true)
            || needs_admin(&command)
            || (c.mode() == Mode::Real && crate::scan::helper::is_elevated()),
        command,
        what,
        frees: opt("frees", 80),
        undo: opt("undo", 120),
        risk,
        exit_code: None,
        output: String::new(),
        started_at: None,
        took_ms: None,
    })
}

/// A rule's pattern, normalised below the user folder (`Projects\*\.turbo`), or why not.
pub fn check_pattern(pattern: &str, user: Option<&str>, privacy: &Privacy) -> Result<String, String> {
    let user = user.ok_or("不知道用户文件夹在哪")?;
    let p = pattern.trim().replace('/', "\\");
    let lower = p.to_lowercase();
    let rel = if lower.starts_with(&format!("{}\\", user.to_lowercase())) {
        p[user.len() + 1..].to_owned()
    } else if p.len() >= 2 && p.as_bytes()[1] == b':' {
        return Err("规则只能在用户文件夹下".into());
    } else {
        ["%userprofile%\\", "$env:userprofile\\", "~\\"]
            .iter()
            .find_map(|pre| lower.starts_with(pre).then(|| p[pre.len()..].to_owned()))
            .unwrap_or(p)
    };
    let segs: Vec<&str> = rel.split('\\').filter(|s| !s.is_empty()).collect();
    if segs.len() < 2 {
        return Err("规则至少要两层（如 Projects\\*\\.turbo），不能是用户文件夹下面一整层".into());
    }
    for s in &segs {
        if *s == "." || *s == ".." || s.matches('*').count() > 1 || s.contains(['?', '<', '>', '"', '|', ':']) {
            return Err(format!("「{s}」不行：一层里最多一个 *，不能有 .. 和特殊字符"));
        }
    }
    if segs[0].contains('*') {
        return Err("第一层要写名字，不能用 *".into());
    }
    if PERSONAL.iter().any(|x| x.eq_ignore_ascii_case(segs[0])) {
        return Err(format!("{} 里是用户自己的东西：不能加规则", segs[0]));
    }
    let rel = segs.join("\\");
    // the fixed part (before the first `*`) must not be protected or private
    let fixed: Vec<&str> = segs.iter().take_while(|s| !s.contains('*')).copied().collect();
    let profile_rel = crate::protect::rel_on_drive(user, &user[..2]).unwrap_or_default();
    let fixed_rel = format!("{profile_rel}\\{}", fixed.join("\\"));
    if crate::protect::is_protected(&fixed_rel) && !segs.iter().all(|s| !s.contains('*')) {
        // only a fully protected prefix matters; Users\me itself contains protected places
    }
    if fixed.len() == segs.len() && crate::protect::is_protected(&fixed_rel) {
        return Err("这是受保护的地方：不能加规则".into());
    }
    if crate::protect::is_protected(&fixed_rel) && fixed.len() >= 2 {
        return Err("这在受保护的地方里：不能加规则".into());
    }
    if privacy.covers(&format!("{user}\\{}", fixed.join("\\"))) || privacy.mentions(&rel) {
        return Err("碰到隐私文件夹：不能加规则".into());
    }
    Ok(rel)
}

/// A rule's matches in the user folder's drive scan now: (count, bytes). Protected and private matches
/// are left out (as one-click cleaning leaves them out).
pub fn rule_matches(c: &Ctx, name: &str, pattern: &str) -> (u64, u64) {
    let Some((letter, _)) = c.env.profile.clone() else { return (0, 0) };
    let rule = clean::rules::agent_rule("probe", name, pattern);
    let probe = [AgentClean { rule, default_on: false }];
    let scope = Scope { letter, env: c.env, settings: c.settings, agent: &probe };
    with_view(c.world, &format!("{letter}:"), |v| {
        let found = clean::find(v.tree, v.labels, &scope);
        found
            .iter()
            .filter(|f| std::ptr::eq(f.rule, rule))
            .fold((0, 0), |(n, b), f| (n + f.targets.len() as u64, b + f.bytes))
    })
    .unwrap_or((0, 0))
}

/// The built-in rule one-click cleaning already uses for some of this pattern's matches (at, above or below
/// them), if any: an Agent rule there would list the same bytes twice.
pub fn rule_overlap(c: &Ctx, pattern: &str) -> Option<&'static str> {
    let (letter, _) = c.env.profile.clone()?;
    let rule = clean::rules::agent_rule("probe", "probe", pattern);
    let probe = [AgentClean { rule, default_on: false }];
    let scope = Scope { letter, env: c.env, settings: c.settings, agent: &probe };
    with_view(c.world, &format!("{letter}:"), |v| {
        let found = clean::find(v.tree, v.labels, &scope);
        let mine: Vec<NodeId> =
            found.iter().filter(|f| std::ptr::eq(f.rule, rule)).flat_map(|f| f.targets.iter().copied()).collect();
        let up = |mut t: NodeId, set: &[NodeId]| loop {
            if set.contains(&t) {
                return true;
            }
            if t == 0 {
                return false;
            }
            t = v.tree.node(t).parent;
        };
        found.iter().filter(|f| !std::ptr::eq(f.rule, rule)).find_map(|f| {
            let hit = mine.iter().any(|&t| up(t, &f.targets)) || f.targets.iter().any(|&t| up(t, &mine));
            hit.then_some(f.rule.name)
        })
    })
    .flatten()
}

fn propose_rule(c: &Ctx, a: &Value) -> Result<RuleBody, String> {
    let name = text(a, "name", 40);
    if name.is_empty() {
        return Err("要写 name".into());
    }
    let user = c.user();
    let pattern = check_pattern(a["pattern"].as_str().unwrap_or(""), user.as_deref(), c.privacy)?;
    let rebuild = text(a, "rebuild", 80);
    if rebuild.is_empty() {
        return Err("要写 rebuild（删了怎么回来）".into());
    }
    if let Some(have) = rule_overlap(c, &pattern) {
        return Err(format!("一键清理已经有「{have}」管着这些，不用再加规则"));
    }
    let (matches, bytes) = rule_matches(c, &name, &pattern);
    Ok(RuleBody {
        name,
        pattern,
        rebuild,
        default_on: a["defaultOn"].as_bool() == Some(true),
        matches,
        bytes,
        rule_id: None,
    })
}

fn ask_me(a: &Value) -> Result<AskBody, String> {
    let question = text(a, "question", 120);
    if question.is_empty() {
        return Err("要写 question".into());
    }
    let opts = a["options"].as_array().ok_or("要有 options")?;
    if !(2..=5).contains(&opts.len()) {
        return Err("选项要 2 到 5 个".into());
    }
    let mut options: Vec<AskOption> = opts
        .iter()
        .enumerate()
        .map(|(i, o)| AskOption {
            id: format!("o{}", i + 1),
            label: text(o, "label", 40),
            hint: Some(text(o, "hint", 80)).filter(|h| !h.is_empty()),
            is_default: o["isDefault"].as_bool() == Some(true),
        })
        .collect();
    if options.iter().any(|o| o.label.is_empty()) {
        return Err("每个选项都要有 label".into());
    }
    // one default at most
    let mut seen = false;
    for o in &mut options {
        o.is_default &= !seen;
        seen |= o.is_default;
    }
    Ok(AskBody { question, detail: Some(text(a, "detail", 200)).filter(|d| !d.is_empty()), options, answer: None })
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

    #[test]
    fn admin_commands_are_spotted() {
        for c in [
            r#"Optimize-VHD -Path "C:\Users\me\AppData\Local\Docker\wsl\data\ext4.vhdx" -Mode Full"#,
            "DISM /Online /Cleanup-Image /StartComponentCleanup",
            "vssadmin delete shadows /all",
            "powercfg /h off",
            "compact /compactos:always",
            r"Remove-Item C:\Windows\Temp\* -Recurse",
            r"Remove-Item $env:windir\Temp\*",
            "Start-Process cleanmgr -Verb RunAs",
            "net stop wuauserv",
        ] {
            assert!(needs_admin(c), "{c}");
        }
        for c in [
            "docker system prune --all --volumes --force",
            "npm cache clean --force",
            "wsl --shutdown",
            "compact /c x",
            "conda clean --all -y",
        ] {
            assert!(!needs_admin(c), "{c}");
        }
    }

    #[test]
    fn rule_patterns() {
        let p = Privacy::new(&Settings { privacy: vec![r"C:\Users\me\Projects\secret".into()], ..Settings::default() });
        let u = Some(r"C:\Users\me");
        assert_eq!(check_pattern(r"Projects\*\.turbo", u, &p).unwrap(), r"Projects\*\.turbo");
        assert_eq!(check_pattern(r"C:\Users\me\Projects\*\.turbo", u, &p).unwrap(), r"Projects\*\.turbo");
        assert_eq!(check_pattern("~/.cache/whisper", u, &p).unwrap(), r".cache\whisper");
        assert_eq!(check_pattern(r"AppData\Local\Foo\Cache", u, &p).unwrap(), r"AppData\Local\Foo\Cache");
        for bad in [
            ".turbo",
            r"*\.turbo",
            r"Downloads\*.iso",
            r"documents\x",
            r"Desktop\a\b",
            r"D:\Projects\*\.turbo",
            r"Projects\..\Windows",
            r"Projects\**\x",
            r"AppData\Roaming\Microsoft\Credentials",
            r"AppData\Roaming\Microsoft\Protect\x",
            r"Projects\secret\cache",
            "",
        ] {
            assert!(check_pattern(bad, u, &p).is_err(), "{bad}");
        }
    }

    #[test]
    fn asks_have_one_default() {
        let a = json!({ "question": "q", "options": [{ "label": "a", "isDefault": true }, { "label": "b", "isDefault": true }] });
        let b = ask_me(&a).unwrap();
        assert_eq!(b.options.iter().map(|o| o.is_default).collect::<Vec<_>>(), [true, false]);
        assert_eq!(b.options[1].id, "o2");
        assert!(ask_me(&json!({ "question": "q", "options": [{ "label": "a" }] })).is_err());
    }
}
