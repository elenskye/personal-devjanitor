//! The scripted model: the sandbox's Agent (unless `DEVJANITOR_MODEL=live`) and the tests'.
//!
//! [`MockModel::demo`] plays the design's conversation, keyword-driven and deterministic: it reads the
//! last question and the tool results of this turn so far, and asks for the next tool or answers.
//!
//! ```text
//! 腾出 / 多少 / 空间       scan → folder Downloads → folder Projects\old-experiments → docker system df
//!                          → propose_trash (the iso + old-experiments) → tally → the answer
//! 是什么 (+ a folder chip)  folder <path> → what it is; a name it doesn't know: web_search → web_read → what it
//!                          is, with sources (`.wdm`, the folder ENV doesn't recognise; others find nothing)
//! docker / prune / 命令     docker system df → propose_command (docker system prune …) → answer
//! 搬回 / 搬               propose_move (Projects\old-experiments, or its way back) → answer
//! 规则                    propose_rule (.wdm\*) → answer
//! 管理员 / vhd / 压缩       propose_command Optimize-VHD (admin) → answer
//! 问我 / ml-playground     folder Projects\ml-playground\data → ask_me → answer
//! [卡片结果] …             one short sentence
//! anything else            scan → a summary
//! ```
//! [`MockModel::script`] replays given replies round by round (tests). Both search a canned web ([`Web`]).

use super::provider::{Event, Model, Msg, Request, ToolCall};
use super::types::{AgentError, AgentErrorCode};
use super::web::{Hit, Page, Web, WebAccess};
use super::{size, GIB};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub struct MockModel {
    how: How,
    /// Between streamed pieces (the page sees it type); 0 in tests.
    pace: Duration,
    /// Model calls so far.
    pub calls: AtomicUsize,
    /// The last request's messages (tests look at what the model was told).
    pub seen: Mutex<Vec<Msg>>,
}

enum How {
    Demo,
    /// Round `i` of every turn gets `replies[i]` (the last one again past the end).
    Script(Vec<Reply>),
}

/// One scripted reply.
#[derive(Clone, Debug)]
pub enum Reply {
    Text(String),
    Tools(Vec<(String, Value)>),
    Fail(AgentError),
}

impl MockModel {
    pub fn demo(pace: Duration) -> MockModel {
        MockModel { how: How::Demo, pace, calls: AtomicUsize::new(0), seen: Mutex::new(Vec::new()) }
    }

    pub fn script(replies: Vec<Reply>, pace: Duration) -> MockModel {
        MockModel { how: How::Script(replies), pace, calls: AtomicUsize::new(0), seen: Mutex::new(Vec::new()) }
    }

    fn reply(&self, req: &Request) -> Reply {
        match &self.how {
            How::Script(r) => {
                let round = this_turn(req.messages).0;
                r.get(round).or(r.last()).cloned().unwrap_or(Reply::Text(String::new()))
            }
            How::Demo => demo(req.messages),
        }
    }
}

impl Model for MockModel {
    fn name(&self) -> &str {
        "mock"
    }

    fn stream(&self, req: &Request, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = req.messages.to_vec();
        let wait = |n: u32| -> bool {
            for _ in 0..n {
                if stop.load(Ordering::SeqCst) {
                    return false;
                }
                if !self.pace.is_zero() {
                    std::thread::sleep(self.pace);
                }
            }
            !stop.load(Ordering::SeqCst)
        };
        if !wait(8) {
            return Ok(());
        }
        match self.reply(req) {
            Reply::Fail(e) => return Err(e),
            Reply::Text(t) => {
                let chars: Vec<char> = t.chars().collect();
                for piece in chars.chunks(4) {
                    if !wait(1) {
                        return Ok(());
                    }
                    on(Event::Text(piece.iter().collect()));
                }
                on(Event::Usage { prompt: 0, completion: 0 });
                on(Event::Done("stop".into()));
            }
            Reply::Tools(calls) => {
                let round = this_turn(req.messages).0;
                let calls = calls
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, args))| ToolCall {
                        id: format!("call_{round}_{i}"),
                        name,
                        arguments: args.to_string(),
                    })
                    .collect();
                on(Event::ToolCalls(calls));
                on(Event::Done("tool_calls".into()));
            }
        }
        Ok(())
    }

    fn web(&self) -> WebAccess<'_> {
        WebAccess::Client(self)
    }
}

/// What the web says about `.wdm`; nothing about anything else.
impl Web for MockModel {
    fn search(&self, query: &str) -> Result<Vec<Hit>, AgentError> {
        if !query.to_lowercase().contains("wdm") {
            return Ok(Vec::new());
        }
        let hit = |title: &str, url: &str, date: Option<&str>, summary: &str| Hit {
            title: title.into(),
            url: url.into(),
            site: None,
            date: date.map(str::to_owned),
            summary: summary.into(),
        };
        Ok(vec![
            hit(
                "webdriver_manager: manage browser drivers for Selenium",
                WDM_URL,
                Some("2026-04-02"),
                "Python 的 webdriver_manager 把下载的浏览器驱动放在用户文件夹的 .wdm 里。",
            ),
            hit(
                "webdriver-manager · PyPI",
                "https://pypi.org/project/webdriver-manager/",
                None,
                "跑 Selenium 测试时自动下载对应版本的驱动。",
            ),
        ])
    }

    fn read(&self, url: &str) -> Result<Page, AgentError> {
        if url != WDM_URL {
            return Err(AgentError::new(AgentErrorCode::Bad, "这个网页读不到内容。"));
        }
        let text = "驱动缓存在 ~/.wdm，按版本分文件夹。缓存里没有要用的版本时会重新下载。";
        Ok(Page { title: "webdriver_manager".into(), text: text.into() })
    }
}

const WDM_URL: &str = "https://github.com/SergeyPirogov/webdriver_manager";

/// This turn: (rounds so far, the question, the tool results by name in order).
fn this_turn(msgs: &[Msg]) -> (usize, &str, Vec<(String, Value)>) {
    // the program's own reminder is not a new question
    let last_user = msgs
        .iter()
        .rposition(|m| {
            m.role == "user" && ![super::prompt::NUDGE, super::prompt::NUDGE_CLAIM].contains(&m.content.as_str())
        })
        .unwrap_or(0);
    let after = &msgs[last_user + 1..];
    let rounds = after.iter().filter(|m| m.role == "assistant").count();
    let mut results = Vec::new();
    for m in after.iter().filter(|m| m.role == "tool") {
        let name = after
            .iter()
            .flat_map(|a| a.tool_calls.iter())
            .find(|c| Some(&c.id) == m.tool_call_id.as_ref())
            .map_or_else(String::new, |c| c.name.clone());
        results.push((name, serde_json::from_str(&m.content).unwrap_or(Value::String(m.content.clone()))));
    }
    (rounds, msgs.get(last_user).map_or("", |m| m.content.as_str()), results)
}

fn call(name: &str, args: Value) -> Reply {
    Reply::Tools(vec![(name.to_owned(), args)])
}

fn text(s: impl Into<String>) -> Reply {
    Reply::Text(s.into())
}

/// The last result of `name`.
fn result<'a>(results: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    results.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v)
}

const ISO: &str = r"Downloads\ubuntu-26.04-desktop-amd64.iso";
const OLD: &str = r"Projects\old-experiments";
const PRUNE: &str = "docker system prune --all --volumes --force";

/// `9.6GB (67%)` … the RECLAIMABLE column of `docker system df`, summed.
pub fn docker_reclaimable(out: &str) -> u64 {
    let mut total = 0f64;
    for line in out.lines().skip(1) {
        let cols: Vec<&str> = line.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect();
        let Some(col) = cols.get(4) else { continue };
        let v = col.split_whitespace().next().unwrap_or("");
        let (num, unit) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len()));
        let n: f64 = num.parse().unwrap_or(0.0);
        total += n * match unit {
            "GB" => 1e9,
            "MB" => 1e6,
            "kB" | "KB" => 1e3,
            _ => 1.0,
        };
    }
    total as u64
}

fn demo(msgs: &[Msg]) -> Reply {
    let (round, q, results) = this_turn(msgs);
    let ql = q.to_lowercase();
    if q.starts_with("[卡片结果]") {
        return text(card_reply(q));
    }
    let has = |ws: &[&str]| ws.iter().any(|w| ql.contains(w));
    if has(&["管理员", "vhd", "压缩"]) {
        return admin(round);
    }
    if has(&["搬"]) {
        return relocate(round, q, &results);
    }
    if has(&["规则"]) {
        return rule(round, &results);
    }
    if has(&["docker", "prune", "命令"]) {
        return docker(round, &results);
    }
    if has(&["问我", "ml-playground"]) {
        return ask(round, &results);
    }
    if has(&["是什么", "什么东西", "能删吗"]) {
        return what(round, q, &results);
    }
    if has(&["腾出", "多少", "空间"]) {
        return how_much(round, &results);
    }
    match round {
        0 => call("scan", json!({ "drive": "C:" })),
        _ => {
            let d = result(&results, "scan").and_then(|v| v["drives"].get(0)).cloned().unwrap_or(Value::Null);
            if d["scanned"] == true {
                text(format!(
                    "C: 已用 {}，一键清理能清 **{}**。想细看就问我「C 盘还能腾出多少」。",
                    d["used"].as_str().unwrap_or("?"),
                    d["oneClick"]["size"].as_str().unwrap_or("?")
                ))
            } else {
                text("C: 还没扫过。先在磁盘页扫一遍，我再看。")
            }
        }
    }
}

fn how_much(round: usize, results: &[(String, Value)]) -> Reply {
    let scan = result(results, "scan").and_then(|v| v["drives"].get(0)).cloned().unwrap_or(Value::Null);
    if round >= 1 && scan["scanned"] != true {
        return text("C: 还没扫过，算不出来。先在磁盘页扫一遍，我再算。");
    }
    match round {
        0 => call("scan", json!({ "drive": "C:" })),
        1 => call("folder", json!({ "path": "Downloads" })),
        2 => call("folder", json!({ "path": OLD })),
        3 => call("command", json!({ "command": "docker system df" })),
        4 => {
            let old = result(results, "folder").cloned().unwrap_or(Value::Null);
            let months = months_idle(old["newestChange"].as_str().unwrap_or(""));
            let git = if old["hasGit"] == true { "有 .git" } else { "没有 .git" };
            call(
                "propose_trash",
                json!({ "items": [
                    { "path": ISO, "why": "系统镜像 · 2026-05-08 下的" },
                    { "path": OLD, "why": format!("{months} 个月没动 · {git}") },
                ] }),
            )
        }
        5 => {
            let auto = scan["oneClick"]["bytes"].as_u64().unwrap_or(0);
            let card = result(results, "propose_trash").cloned().unwrap_or(Value::Null);
            let docker = docker_bytes(results);
            let mut parts = vec![json!({ "label": "缓存和构建产物", "bytes": auto, "how": "clean" })];
            if let Some(id) = card["card"].as_str() {
                parts.push(json!({ "label": "两样像是用不上了", "bytes": card["bytes"], "how": "card", "cardId": id }));
            }
            if docker > 0 {
                parts.push(json!({ "label": "Docker 的虚拟磁盘里", "bytes": docker, "how": "command", "note": "要跑命令，说一声" }));
            }
            call("tally", json!({ "parts": parts }))
        }
        _ => {
            let t = result(results, "tally").cloned().unwrap_or(Value::Null);
            let auto = scan["oneClick"]["size"].as_str().unwrap_or("?").to_owned();
            let card = result(results, "propose_trash").cloned().unwrap_or(Value::Null);
            let mut s = format!(
                "约 **{}** 能直接腾出，另有 **{}** 进回收站（清空回收站后才腾出）。\n\n- 缓存和构建产物 {auto}：去 CLEAN 一键清。\n",
                t["directSize"].as_str().unwrap_or("?"),
                t["binSize"].as_str().unwrap_or("?"),
            );
            if card["card"].is_string() {
                s += &format!(
                    "- 下载里的 Ubuntu 镜像和很久没动的 `old-experiments` 共 {}：放进下面的卡片了，你点了才移。\n",
                    card["size"].as_str().unwrap_or("?")
                );
            }
            let docker = docker_bytes(results);
            if docker > 0 {
                s += &format!("- Docker 的虚拟磁盘里约 {} 能回收：要跑命令，说一声。\n", size(docker));
            }
            text(s)
        }
    }
}

fn docker_bytes(results: &[(String, Value)]) -> u64 {
    result(results, "command").and_then(|v| v["output"].as_str()).map_or(0, docker_reclaimable)
}

/// Whole months from `2026-05-08` to the sandbox's today (2026-12-07); 0 when unknown.
fn months_idle(date: &str) -> i64 {
    let p: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 {
        return 0;
    }
    let (y, m, _) = crate::sandbox::spec::civil_from_days(crate::sandbox::today_ms() / 86_400_000);
    (i64::from(y) * 12 + i64::from(m)) - (p[0] * 12 + p[1])
}

fn what(round: usize, q: &str, results: &[(String, Value)]) -> Reply {
    // the chip comes as （问的是：LABEL · PATH）
    let path =
        q.split("（问的是：").nth(1).and_then(|r| r.split(" · ").nth(1)).map(|p| p.trim_end_matches('）').trim());
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return text("先在磁盘页选中一个文件夹再问，我看看它是什么。");
    };
    if round == 0 {
        return call("folder", json!({ "path": path }));
    }
    let f = result(results, "folder").cloned().unwrap_or(Value::Null);
    if let Some(e) = f["error"].as_str() {
        return text(format!("看不了：{e}"));
    }
    let name = path.rsplit('\\').next().unwrap_or(path).to_owned();
    let known = match name.to_lowercase().as_str() {
        "node_modules" => "npm / pnpm 装的依赖。删了 `npm install` 会装回来。",
        ".venv" | "venv" => "Python 的虚拟环境。删了要重新装依赖。",
        "target" => "Rust 的构建产物。删了下次 `cargo build` 重新生成。",
        "downloads" => "下载文件夹：大多是安装包和压缩包，装好了一般就用不上了。",
        _ => "",
    };
    let found = result(results, "web_search").map(|v| &v["results"][0]);
    let guess = match found {
        _ if !known.is_empty() => known,
        None => return call("web_search", json!({ "query": format!("{name} folder") })),
        Some(hit) if hit.is_null() => {
            "从名字看不出是哪个工具的，网上也没查到。我只看名字、大小和时间，不看内容；拿不准就先别删。"
        }
        Some(hit) if result(results, "web_read").is_none() => return call("web_read", json!({ "url": hit["url"] })),
        Some(_) => {
            "Python 的 webdriver_manager 下的浏览器驱动，跑 Selenium 测试时下的[1]。\
里面按版本分文件夹，和盘上看到的对得上：删了，下次跑测试会自己再下[1][2]。"
        }
    };
    text(format!(
        "**{name}**：{}，{} 个文件，最近一次改动在 {}。\n\n{guess}",
        f["size"].as_str().unwrap_or("?"),
        f["files"].as_u64().unwrap_or(0),
        f["newestChange"].as_str().filter(|d| !d.is_empty()).unwrap_or("不知道什么时候"),
    ))
}

fn docker(round: usize, results: &[(String, Value)]) -> Reply {
    match round {
        0 => call("command", json!({ "command": "docker system df" })),
        1 => {
            let n = docker_bytes(results);
            call(
                "propose_command",
                json!({ "command": PRUNE, "what": "删停掉的容器、没在用的镜像、卷和构建缓存。",
                    "frees": format!("{} · 在 Docker 的虚拟磁盘里", size(if n > 0 { n } else { (12.3 * GIB as f64) as u64 })),
                    "undo": "不能，卷里的数据回不来", "risk": "high" }),
            )
        }
        _ => text("Docker 的镜像、卷和构建缓存能回收不少：命令放进卡片了。注意卷里的数据删了回不来；空间还在虚拟磁盘里，要压缩后才还给 C 盘。"),
    }
}

fn admin(round: usize) -> Reply {
    match round {
        0 => call(
            "propose_command",
            json!({ "command": r#"Optimize-VHD -Path "C:\Users\me\AppData\Local\Docker\wsl\data\ext4.vhdx" -Mode Full"#,
                "what": "压缩 Docker 的虚拟磁盘，把空出来的还给 C 盘。先退出 Docker。", "frees": "12.3 GB",
                "risk": "medium", "admin": true }),
        ),
        _ => text("压缩虚拟磁盘要管理员权限，你点了再确认一次才跑。先退出 Docker。"),
    }
}

fn relocate(round: usize, q: &str, results: &[(String, Value)]) -> Reply {
    if round == 0 {
        let args = if q.contains("搬回") {
            json!({ "path": r"D:\Moved\old-experiments", "backTo": OLD, "why": "搬回来" })
        } else if q.contains("程序") {
            json!({ "path": r"C:\Program Files\Go", "why": "不常用的程序" })
        } else {
            json!({ "path": OLD, "why": "很久没动的项目" })
        };
        return call("propose_move", args);
    }
    let r = result(results, "propose_move").cloned().unwrap_or(Value::Null);
    match r["to"].as_str() {
        Some(to) => {
            text(format!("放进卡片了：搬到 `{to}`，共 **{}**。点 MOVE 才搬。", r["size"].as_str().unwrap_or("?")))
        }
        None => text(format!("搬不了：{}", r["refused"].as_str().unwrap_or("?"))),
    }
}

fn rule(round: usize, results: &[(String, Value)]) -> Reply {
    match round {
        0 => call(
            "propose_rule",
            json!({ "name": "WebDriverManager 下的驱动", "pattern": r".wdm\*", "rebuild": "下次跑浏览器测试自己再下" }),
        ),
        _ => {
            let r = result(results, "propose_rule").cloned().unwrap_or(Value::Null);
            if r.get("card").is_some() {
                text(format!(
                    "`.wdm` 里是跑浏览器测试时下的驱动，每升一次级多一份，旧的没人删。加进一键清理的话以后一起清（现在 {} 处）。",
                    r["matches"].as_u64().unwrap_or(0)
                ))
            } else {
                text("这条规则加不了。")
            }
        }
    }
}

fn ask(round: usize, results: &[(String, Value)]) -> Reply {
    match round {
        0 => call("folder", json!({ "path": r"Projects\ml-playground\data" })),
        1 => {
            let f = result(results, "folder").cloned().unwrap_or(Value::Null);
            call(
                "ask_me",
                json!({ "question": r"ml-playground\data 能重新下吗",
                    "detail": format!("{}，我只看得到文件名，分不清是下载的还是你做的。", f["size"].as_str().unwrap_or("?")),
                    "options": [
                        { "label": "留着", "hint": "以后不再提它", "isDefault": true },
                        { "label": "能重新下", "hint": "出一张移到回收站的卡片" },
                        { "label": "我自己看看", "hint": "在资源管理器里打开" },
                    ] }),
            )
        }
        _ => text("等你选一个。"),
    }
}

fn card_reply(q: &str) -> String {
    let done = q.contains("：做完了");
    if q.contains("（trash）") {
        if done {
            "移好了，都在回收站里：清空回收站后才真的腾出。".into()
        } else if q.contains("做了一部分") {
            "有的没移成，卡片上写了原因；关掉占着它的程序再 RETRY。".into()
        } else {
            "一项也没移成，看卡片上的原因。".into()
        }
    } else if q.contains("（command）") {
        if done {
            "命令跑完了。".into()
        } else {
            "命令没成，看卡片上的输出。".into()
        }
    } else if q.contains("（move）") {
        if done {
            "搬好了。".into()
        } else {
            "没搬成，东西没动，看卡片上的原因。".into()
        }
    } else if q.contains("（rule）") {
        "加上了：一键清理里多了这一类。".into()
    } else if q.contains("（ask）") {
        if q.contains("用户选了：能重新下") {
            "好，那它可以删；要的话我出一张卡片。".into()
        } else {
            "好，知道了。".into()
        }
    } else {
        "好。".into()
    }
}

/// Fails every call (tests).
pub fn failing(code: AgentErrorCode) -> MockModel {
    MockModel::script(vec![Reply::Fail(AgentError::new(code, "坏了"))], Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_df_reclaimable() {
        let out = "TYPE            TOTAL     ACTIVE    SIZE      RECLAIMABLE\nImages          23        4         14.2GB    9.6GB (67%)\nBuild Cache     118       0         1.4GB     1.4GB\n";
        assert_eq!(docker_reclaimable(out), 11_000_000_000);
    }

    #[test]
    fn card_replies_are_short() {
        assert!(card_reply("[卡片结果] 卡片 c1（trash）：做完了。").contains("回收站"));
        assert!(card_reply("[卡片结果] 卡片 c2（command）：没成。").contains("没成"));
    }
}
