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

use super::provider::ToolCall;
use super::types::*;
use super::web::{self, Session};
use super::{full, resolve, short, size, user_folder, Privacy, World};
use crate::clean::{self, AgentClean, Scope};
use crate::mode::Mode;
use crate::settings::Settings;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

mod look;
mod propose;
mod schema;

use look::{clean_look, command, env, find, folder, scan, tally};
pub(super) use propose::text;
use propose::{ask_me, propose_command, propose_rule, propose_trash};
pub use schema::schemas;
use schema::*;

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
            let hidden = || json!({ "hidden": "和一个隐私文件夹有关（或者同名），不给看" });
            let result = c.privacy.scrub_json(v).unwrap_or_else(hidden).to_string();
            Outcome::Step { detail: c.privacy.scrub(&detail), ok: true, result }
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
