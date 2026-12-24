//! What a click does to a card ([`act`]: the state machine, no side effects) and running the kinds that
//! do something on the computer: TRASH ([`run_trash`], item by item into the Recycle Bin) and COMMAND
//! ([`run_command`], one PowerShell line); MOVE's is `moving`. RULE and ASK need no running: `run` adds / removes the rule.
//!
//! ```text
//! trash    waiting --approve--> running            (no protected item checked)
//!          waiting --approve--> confirm --confirm--> running      confirm --back--> waiting
//!          running → done | partial | failed       partial / failed --retry--> running (the failed ones)
//! command  waiting --approve--> running → done | failed (exit ≠ 0, stopped, 60 s silent)
//!          running --stop-->    failed --retry--> running
//!  admin   waiting --approve--> confirm --confirm--> running (by the elevated helper)   confirm --back--> waiting
//!          failed --retry--> confirm
//! move     waiting / failed --drive--> waiting (another drive)
//!          waiting --approve--> running → done | failed      running --stop--> failed (until the swap)
//!          done --moveBack--> running (back)                 failed --retry--> running (the same way)
//!          failed (back) --back--> done (it stays there)
//!  admin   every --> running goes through confirm            confirm --back--> where it was
//! rule     waiting --approve--> done (ruleId)     done --undo--> waiting
//! ask      waiting --answer-->  done (answer)
//! any      waiting / confirm / failed / partial --skip--> skipped
//! ```
//! Sandbox: TRASH moves the fake drive's items into the sandbox's own Recycle Bin (as `items_recycle`),
//! COMMAND never runs anything (canned output, `fake::card_command`).

use super::fake;
use super::proc::{self, Killed, Limits};
use super::types::*;
use super::{full, grouped, user_folder, with_view, Privacy, World};
use crate::actions::Place;
use crate::clean::inuse::{contains_path, Snapshot, Watch};
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::relocate::Kind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A COMMAND card's process is stopped after this long without output.
const COMMAND_IDLE: Duration = Duration::from_secs(60);
/// The output a COMMAND card keeps (its tail).
const OUTPUT_MAX: usize = 8 * 1024;

/// What the caller does after [`act`] changed the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Nothing more: the card shows its new state (a final state goes to the model).
    Show,
    RunTrash,
    RunCommand,
    RunMove,
    /// Stop the running command or move.
    StopCommand,
    /// RULE approve: add the rule, then the card is done.
    AddRule,
    /// RULE undo: remove this rule, then the card waits again.
    RemoveRule(String),
}

fn busy() -> Error {
    Error::Busy("这张卡片正在跑".into())
}

fn refused(why: &str) -> Error {
    Error::Refused(why.to_owned())
}

/// Applies a click. Errors: `busy` while the card runs (except STOP), `refused` for an action the card's
/// kind or state doesn't take.
pub fn act(card: &mut AgentCard, action: &CardAction) -> Result<Do> {
    use CardAction as A;
    use CardState as S;
    let state = card.state;
    if state == S::Running && !matches!(action, A::Stop) {
        return Err(busy());
    }
    if matches!(action, A::Skip) {
        // a folder that is away stays on its card
        let away = matches!(&card.body, CardBody::Move(m) if m.back != m.proposed_back || m.resume);
        return if matches!(state, S::Waiting | S::Confirm | S::Failed | S::Partial) && !away {
            card.state = S::Skipped;
            Ok(Do::Show)
        } else {
            Err(refused("这张卡片不能跳过"))
        };
    }
    match (&mut card.body, action) {
        (CardBody::Trash(t), A::Approve { items }) if state == S::Waiting => {
            if let Some(ids) = items {
                if let Some(bad) = ids.iter().find(|id| !t.items.iter().any(|i| &i.id == *id)) {
                    return Err(Error::Refused(format!("没有这一项：{bad}")));
                }
                for i in &mut t.items {
                    i.checked = ids.contains(&i.id);
                }
            }
            if !t.items.iter().any(|i| i.checked) {
                return Err(refused("一项也没勾"));
            }
            for i in &mut t.items {
                i.state = if i.checked { ItemState::Waiting } else { ItemState::Skipped };
                i.detail = None;
            }
            if t.items.iter().any(|i| i.checked && i.protected_why.is_some()) {
                card.state = S::Confirm;
                Ok(Do::Show)
            } else {
                card.state = S::Running;
                Ok(Do::RunTrash)
            }
        }
        (CardBody::Trash(_), A::Confirm) if state == S::Confirm => {
            card.state = S::Running;
            Ok(Do::RunTrash)
        }
        (CardBody::Trash(t), A::Back) if state == S::Confirm => {
            for i in &mut t.items {
                i.state = ItemState::Waiting;
            }
            card.state = S::Waiting;
            Ok(Do::Show)
        }
        (CardBody::Trash(t), A::Retry) if matches!(state, S::Partial | S::Failed) => {
            for i in t.items.iter_mut().filter(|i| i.checked && i.state == ItemState::Failed) {
                i.state = ItemState::Waiting;
                i.detail = None;
            }
            card.state = S::Running;
            Ok(Do::RunTrash)
        }
        (CardBody::Command(c), A::Approve { .. }) if state == S::Waiting => {
            if c.admin {
                card.state = S::Confirm;
                return Ok(Do::Show);
            }
            card.state = S::Running;
            Ok(Do::RunCommand)
        }
        (CardBody::Command(_), A::Confirm) if state == S::Confirm => {
            card.state = S::Running;
            Ok(Do::RunCommand)
        }
        (CardBody::Command(_), A::Back) if state == S::Confirm => {
            card.state = S::Waiting;
            Ok(Do::Show)
        }
        (CardBody::Command(c), A::Retry) if state == S::Failed => {
            c.output.clear();
            c.exit_code = None;
            c.took_ms = None;
            if c.admin {
                card.state = S::Confirm;
                return Ok(Do::Show);
            }
            card.state = S::Running;
            Ok(Do::RunCommand)
        }
        (CardBody::Command(_), A::Stop) if state == S::Running => Ok(Do::StopCommand),
        (CardBody::Move(m), A::Drive { drive }) if matches!(state, S::Waiting | S::Failed) && !m.back && !m.resume => {
            let d = m.drives.iter().find(|d| d.id.eq_ignore_ascii_case(drive));
            m.to.clone_from(&d.ok_or_else(|| Error::Refused(format!("不能搬到 {drive}")))?.to);
            m.detail = None;
            card.state = S::Waiting;
            Ok(Do::Show)
        }
        (CardBody::Move(m), A::Approve { .. } | A::Retry | A::MoveBack)
            if match action {
                A::Approve { .. } => state == S::Waiting,
                A::Retry => state == S::Failed,
                _ => state == S::Done && !m.back,
            } =>
        {
            m.back |= matches!(action, A::MoveBack);
            if m.admin {
                card.state = S::Confirm;
                return Ok(Do::Show);
            }
            card.state = S::Running;
            Ok(Do::RunMove)
        }
        (CardBody::Move(_), A::Confirm) if state == S::Confirm => {
            card.state = S::Running;
            Ok(Do::RunMove)
        }
        (CardBody::Move(m), A::Back) if state == S::Confirm => {
            card.state = if m.resume || m.detail.is_some() && m.back == m.proposed_back {
                S::Failed
            } else if m.back != m.proposed_back {
                m.back = m.proposed_back;
                m.detail = None;
                S::Done
            } else {
                S::Waiting
            };
            Ok(Do::Show)
        }
        // the way back failed and nothing changed: it stays where it is
        (CardBody::Move(m), A::Back) if state == S::Failed && m.back && !m.proposed_back && !m.resume => {
            m.back = false;
            m.detail = None;
            card.state = S::Done;
            Ok(Do::Show)
        }
        (CardBody::Move(_), A::Stop) if state == S::Running => Ok(Do::StopCommand),
        (CardBody::Rule(_), A::Approve { .. }) if state == S::Waiting => Ok(Do::AddRule),
        (CardBody::Rule(r), A::Undo) if state == S::Done => {
            r.rule_id.clone().map(Do::RemoveRule).ok_or_else(|| refused("这条规则已经不在了"))
        }
        (CardBody::Ask(a), A::Answer { option }) if state == S::Waiting => {
            if !a.options.iter().any(|o| &o.id == option) {
                return Err(Error::Refused(format!("没有这个选项：{option}")));
            }
            a.answer = Some(option.clone());
            card.state = S::Done;
            Ok(Do::Show)
        }
        (CardBody::Ask(_), A::Approve { .. }) => Err(refused("问题卡片要选一个选项（answer）")),
        (_, A::Stop) if state == S::Running => Err(refused("只有命令和搬家能停")),
        _ => Err(Error::Refused(format!("{} 卡片现在（{:?}）不能这样点", card.kind(), state))),
    }
}

/// One TRASH item's change while it runs.
pub type ItemUpdate<'a> = &'a mut dyn FnMut(&str, ItemState, Option<String>);

/// Moves the card's waiting items into the Recycle Bin one by one, re-checking each first (privacy,
/// protection, in use). An item marked protected (`protected_why`) is moved only because the card went
/// through CONFIRM; one that became protected since is refused. The scans drop what left the disk.
pub fn run_trash(world: &dyn World, privacy: &Privacy, body: &TrashBody, update: ItemUpdate) {
    let mut watch = Watch::new(world.mode());
    for item in body.items.iter().filter(|i| i.checked && i.state == ItemState::Waiting) {
        match trash_one(world, privacy, watch.now(), item, update) {
            Ok(None) => update(&item.id, ItemState::Done, None),
            Ok(Some(note)) => update(&item.id, ItemState::Done, Some(note)),
            Err(why) => update(&item.id, ItemState::Failed, Some(why)),
        }
    }
}

/// The card's state once its items ran: all done → done; some → partial; none → failed.
pub fn trash_result(body: &TrashBody) -> CardState {
    let run: Vec<&TrashItem> = body.items.iter().filter(|i| i.checked).collect();
    let done = run.iter().filter(|i| i.state == ItemState::Done).count();
    if done == run.len() {
        CardState::Done
    } else if done > 0 {
        CardState::Partial
    } else {
        CardState::Failed
    }
}

fn trash_one(
    world: &dyn World,
    privacy: &Privacy,
    snap: &Snapshot,
    item: &TrashItem,
    update: ItemUpdate,
) -> std::result::Result<Option<String>, String> {
    let user = user_folder(&world.clean_env());
    let (drive, rel) = super::resolve(&item.path, user.as_deref()).ok_or("路径不对")?;
    let fullp = full(&drive, &rel);
    if privacy.covers(&fullp) || privacy.inside(&fullp) {
        return Err("是隐私文件夹、在它里面，或者装着隐私文件夹：不动".into());
    }
    if rel.is_empty() || user.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(&fullp)) {
        return Err("不能整个移走".into());
    }
    let letter = drive.chars().next().unwrap_or('C');
    // the scan's say: protected, private inside, how many files
    let seen = with_view(world, &drive, |v| {
        let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i));
        let locked = v.protect.is_protected(&rel) || id.is_some_and(|i| v.labels.lock(i));
        let private = id.is_some_and(|i| v.labels.private(i) || v.labels.holds_private(i));
        let files = id.map_or(0, |i| v.tree.node(i).files);
        (locked, private, files)
    });
    let (locked, private, files) = seen
        .unwrap_or_else(|| (crate::protect::Protect::for_drive(world.paths(), &drive).is_protected(&rel), false, 0));
    if private {
        return Err("里面有隐私文件夹：不动".into());
    }
    if locked && item.protected_why.is_none() {
        return Err("是受保护的地方：不动".into());
    }
    if let Some(p) = snap.procs.iter().find(|p| contains_path(&p.image, &fullp) || contains_path(&p.cmd, &fullp)) {
        let name = rel.rsplit('\\').next().unwrap_or(&rel);
        return Err(format!("{name} 正被 {} 用着", p.name));
    }
    let detail = (files > 1).then(|| format!("正在移 · {} 个文件", grouped(files)));
    update(&item.id, ItemState::Moving, detail);
    let place = Place::new(world.paths(), letter).map_err(|e| e.to_string())?;
    if matches!(place.is_true_path(&rel), Ok(false)) {
        return Err("现在要经过一个联接才到得了它：不动".into());
    }
    match place.recycle(&rel, world.owner_window()) {
        Ok(()) => {
            world.prune(&drive, &rel);
            Ok(None)
        }
        Err(Error::Gone(_)) => {
            world.prune(&drive, &rel);
            Ok(Some("已经不在盘上了".into()))
        }
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            world.prune(&drive, &rel);
            Ok(Some("已经不在盘上了".into()))
        }
        Err(Error::Cancelled) => Err("在 Windows 的提示里取消了".into()),
        Err(Error::Unsupported(_)) => Err("这里移不了（只在 Windows 上）".into()),
        Err(e) => Err(format!("没移成：{e}")),
    }
}

/// The last line of a command's output after the owner's STOP.
const STOPPED: &str = "（停了）";
/// A move card's line after the owner's STOP.
pub const MOVE_STOPPED: &str = "停了，没搬：原来的没动";
/// The same, stopped in a run that went on with a half-done move.
pub const MOVE_STOPPED_HALF_WAY: &str = "停了，还在搬到一半的样子";

/// The owner ended it: STOP while it ran, or SKIP.
pub fn called_off(card: &AgentCard) -> bool {
    match &card.body {
        _ if card.state == CardState::Skipped => true,
        CardBody::Command(c) => card.state == CardState::Failed && c.output.trim_end().ends_with(STOPPED),
        CardBody::Move(m) => {
            card.state == CardState::Failed && matches!(m.detail.as_deref(), Some(MOVE_STOPPED | MOVE_STOPPED_HALF_WAY))
        }
        _ => false,
    }
}

/// How a command card ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub exit_code: Option<i32>,
    pub output: String,
    pub took_ms: u64,
    pub state: CardState,
}

/// Runs a COMMAND card's line: real mode with PowerShell (normal rights, no window, from the user
/// folder, stopped by `stop` or after [`COMMAND_IDLE`] without output, the whole process tree); an admin
/// line goes to the elevated helper ([`World::run_admin`], 15 silent minutes);
/// the sandbox plays canned output, `pace` apart per line. `on_output`: the output so far (its tail).
pub fn run_command(
    world: &dyn World,
    privacy: &Privacy,
    body: &CommandBody,
    stop: &AtomicBool,
    pace: Duration,
    on_output: &mut dyn FnMut(&str),
) -> Ran {
    let t0 = Instant::now();
    let mut out = String::new();
    let (code, killed) = {
        match world.mode() {
            Mode::Sandbox => {
                let (lines, code) = fake::card_command(&body.command);
                let mut stopped = false;
                for l in lines {
                    if !pace.is_zero() {
                        std::thread::sleep(pace);
                    }
                    if stop.load(Ordering::Relaxed) {
                        stopped = true;
                        break;
                    }
                    out.push_str(&l);
                    out.push('\n');
                    on_output(&proc::tail(&privacy.scrub(&out), OUTPUT_MAX));
                }
                if stopped {
                    (None, Some(STOPPED.to_owned()))
                } else {
                    (Some(code), None)
                }
            }
            Mode::Real if cfg!(windows) => {
                let mut raw: Vec<u8> = Vec::new();
                let mut last = Instant::now();
                let mut take = |b: &[u8]| {
                    raw.extend_from_slice(b);
                    // keep memory bounded: only the tail matters
                    if raw.len() > 4 * OUTPUT_MAX {
                        let cut = raw.len() - 2 * OUTPUT_MAX;
                        raw.drain(..cut);
                    }
                    if last.elapsed() >= Duration::from_millis(100) {
                        last = Instant::now();
                        on_output(&proc::tail(&privacy.scrub(&proc::text(&raw)), OUTPUT_MAX));
                    }
                };
                let r = if body.admin {
                    world.run_admin(&body.command, stop, &mut take)
                } else {
                    let mut cmd = proc::powershell(&body.command);
                    if let Some(u) = user_folder(&world.clean_env()) {
                        cmd.current_dir(format!("{u}\\"));
                    }
                    let limits = Limits { idle: Some(COMMAND_IDLE), total: None, wait_children: true };
                    proc::run(cmd, limits, stop, &mut take).map_err(|e| Error::Refused(e.to_string()))
                };
                let silent = if body.admin { "15 分钟" } else { "60 秒" };
                out = proc::text(&raw);
                match r {
                    Ok(o) => match o.killed {
                        None => (o.code, None),
                        Some(Killed::Stopped) => (o.code, Some(STOPPED.to_owned())),
                        Some(Killed::Idle) => (o.code, Some(format!("（{silent}没有输出，停了）"))),
                        Some(Killed::Timeout) => (o.code, Some("（跑太久，停了）".to_owned())),
                    },
                    Err(Error::UacDenied) => {
                        (None, Some("没给管理员权限：Windows 弹的窗口里要点「是」，没跑".to_owned()))
                    }
                    Err(Error::Cancelled) => (None, Some(STOPPED.to_owned())),
                    Err(Error::Refused(e)) => (None, Some(format!("没跑起来：{e}"))),
                    Err(e) => (None, Some(format!("没跑起来：{e}"))),
                }
            }
            Mode::Real => (None, Some("命令只在 Windows 上跑".to_owned())),
        }
    };
    if let Some(k) = &killed {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(k);
        out.push('\n');
    }
    let output = proc::tail(&privacy.scrub(&out), OUTPUT_MAX);
    on_output(&output);
    let state = if killed.is_none() && code == Some(0) { CardState::Done } else { CardState::Failed };
    Ran { exit_code: code, output, took_ms: t0.elapsed().as_millis() as u64, state }
}

/// A finished card in words, for the model (the turn that tells it).
pub fn result_text(card: &AgentCard) -> String {
    let state = match card.state {
        CardState::Done => "做完了",
        CardState::Partial => "做了一部分",
        CardState::Failed => "没成",
        CardState::Skipped => "用户跳过了",
        CardState::Waiting => "还在等用户点",
        CardState::Confirm => "在等用户再确认一次",
        CardState::Running => "正在跑",
    };
    let mut s = format!("[卡片结果] 卡片 {}（{}）：{state}。", card.id, card.kind());
    if card.state == CardState::Failed && called_off(card) {
        s += "是用户点了 STOP 停的。";
    }
    match &card.body {
        CardBody::Trash(t) => {
            let moved: Vec<&TrashItem> = t.items.iter().filter(|i| i.state == ItemState::Done).collect();
            let bytes: u64 = moved.iter().map(|i| i.bytes).sum();
            s += &format!("移到回收站 {} 项，共 {}（清空回收站后才腾出）。", moved.len(), super::size(bytes));
            for i in &t.items {
                let st = match i.state {
                    ItemState::Done => "移走了",
                    ItemState::Failed => "没移成",
                    ItemState::Skipped => "没勾",
                    ItemState::Waiting | ItemState::Moving => "没动",
                };
                s += &format!("\n- {}：{st}", i.path);
                if let Some(d) = &i.detail {
                    s += &format!("（{d}）");
                }
            }
        }
        CardBody::Command(c) => {
            s += &format!("\n命令：{}", c.command);
            if let Some(code) = c.exit_code {
                s += &format!("\n退出码 {code}");
            }
            let tail = proc::tail(&c.output, 1500);
            if !tail.trim().is_empty() {
                s += &format!("\n输出的最后：\n{tail}");
            }
        }
        CardBody::Move(m) => {
            let (a, b) = if m.back { (&m.to, &m.from) } else { (&m.from, &m.to) };
            let way = if m.back { "搬回" } else { "搬" };
            s += &format!("把 {a} {way}到 {b}，{}。", super::size(m.bytes));
            match (card.state, &m.detail) {
                (CardState::Done, left) => {
                    s += match (m.back, m.what) {
                        (true, _) => "已经回到原处。这是用户自己要搬回来的：别再提议搬它，说一句就行。",
                        (_, Kind::Known) => "Windows 的「位置」已经改过去了，老地方不再有它。",
                        (_, Kind::App) => "老位置留了联接，程序照旧找得到。",
                        (_, Kind::Folder) => "老位置不再有它。",
                    };
                    if let Some(l) = left {
                        s += &format!("旧的那份没删干净，还剩 {l}。");
                    }
                }
                (CardState::Failed, Some(why)) if m.resume => {
                    s += &format!("原因：{why}。搬到一半，要在这张卡片上点 RETRY 接着搬，别的命令不要动它。");
                }
                (CardState::Failed, Some(why)) => s += &format!("原因：{why}。东西还在 {a}。"),
                _ => {}
            }
        }
        CardBody::Rule(r) => {
            if card.state == CardState::Done {
                s += &format!(
                    "规则「{}」（{}）加进一键清理了，现在 {} 处、{}。",
                    r.name,
                    r.pattern,
                    r.matches,
                    super::size(r.bytes)
                );
            }
        }
        CardBody::Ask(a) => {
            if let Some(o) = a.answer.as_ref().and_then(|id| a.options.iter().find(|o| &o.id == id)) {
                s += &format!("问：{}\n用户选了：{}", a.question, o.label);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(body: CardBody) -> AgentCard {
        AgentCard { id: "c1".into(), turn_id: "t1".into(), state: CardState::Waiting, at: 0, body }
    }

    fn item(id: &str, protected: bool) -> TrashItem {
        TrashItem {
            id: id.into(),
            path: format!(r"C:\x\{id}"),
            drive_id: Some("C:".into()),
            node_id: None,
            bytes: 1,
            why: String::new(),
            protected_why: protected.then(|| "装好的程序".into()),
            checked: !protected,
            state: ItemState::Waiting,
            detail: None,
        }
    }

    fn command(admin: bool) -> CardBody {
        CardBody::Command(CommandBody {
            command: "docker system prune --all --volumes --force".into(),
            what: "x".into(),
            frees: None,
            undo: None,
            risk: Risk::High,
            admin,
            exit_code: None,
            output: String::new(),
            started_at: None,
            took_ms: None,
        })
    }

    #[test]
    fn trash_transitions() {
        let mut c = card(CardBody::Trash(TrashBody { items: vec![item("i1", false), item("i2", true)] }));
        assert!(act(&mut c, &CardAction::Approve { items: Some(vec![]) }).is_err());
        assert!(act(&mut c, &CardAction::Approve { items: Some(vec!["nope".into()]) }).is_err());
        assert!(act(&mut c, &CardAction::Confirm).is_err());
        // protected one checked → confirm first
        let all = Some(vec!["i1".into(), "i2".into()]);
        assert_eq!(act(&mut c, &CardAction::Approve { items: all.clone() }).unwrap(), Do::Show);
        assert_eq!(c.state, CardState::Confirm);
        assert_eq!(act(&mut c, &CardAction::Back).unwrap(), Do::Show);
        assert_eq!(c.state, CardState::Waiting);
        act(&mut c, &CardAction::Approve { items: all }).unwrap();
        assert_eq!(act(&mut c, &CardAction::Confirm).unwrap(), Do::RunTrash);
        assert_eq!(c.state, CardState::Running);
        assert!(matches!(act(&mut c, &CardAction::Skip), Err(Error::Busy(_))));
        assert!(matches!(act(&mut c, &CardAction::Stop), Err(Error::Refused(_))));
        // one failed → partial → retry runs it again
        let CardBody::Trash(t) = &mut c.body else { unreachable!() };
        t.items[0].state = ItemState::Done;
        t.items[1].state = ItemState::Failed;
        c.state = trash_result(t);
        assert_eq!(c.state, CardState::Partial);
        assert_eq!(act(&mut c, &CardAction::Retry).unwrap(), Do::RunTrash);
        let CardBody::Trash(t) = &c.body else { unreachable!() };
        assert_eq!(t.items[1].state, ItemState::Waiting);
        assert_eq!(t.items[0].state, ItemState::Done);
        // unprotected only → straight to running
        let mut c = card(CardBody::Trash(TrashBody { items: vec![item("i1", false), item("i2", true)] }));
        assert_eq!(act(&mut c, &CardAction::Approve { items: None }).unwrap(), Do::RunTrash);
        let CardBody::Trash(t) = &c.body else { unreachable!() };
        assert_eq!(t.items[1].state, ItemState::Skipped);
    }

    #[test]
    fn command_rule_ask_transitions() {
        let mut admin = card(command(true));
        // admin: never on one click, not on RETRY either
        assert!(act(&mut admin, &CardAction::Confirm).is_err());
        assert_eq!(act(&mut admin, &CardAction::Approve { items: None }).unwrap(), Do::Show);
        assert_eq!(admin.state, CardState::Confirm);
        assert_eq!(act(&mut admin, &CardAction::Back).unwrap(), Do::Show);
        assert_eq!(admin.state, CardState::Waiting);
        act(&mut admin, &CardAction::Approve { items: None }).unwrap();
        assert_eq!(act(&mut admin, &CardAction::Confirm).unwrap(), Do::RunCommand);
        assert_eq!(admin.state, CardState::Running);
        admin.state = CardState::Failed;
        assert_eq!(act(&mut admin, &CardAction::Retry).unwrap(), Do::Show);
        assert_eq!(admin.state, CardState::Confirm);
        assert_eq!(act(&mut admin, &CardAction::Skip).unwrap(), Do::Show);
        assert_eq!(admin.state, CardState::Skipped);

        let mut c = card(command(false));
        assert_eq!(act(&mut c, &CardAction::Approve { items: None }).unwrap(), Do::RunCommand);
        assert_eq!(act(&mut c, &CardAction::Stop).unwrap(), Do::StopCommand);
        assert!(matches!(act(&mut c, &CardAction::Retry), Err(Error::Busy(_))));
        c.state = CardState::Failed;
        assert_eq!(act(&mut c, &CardAction::Retry).unwrap(), Do::RunCommand);

        let mut r = card(CardBody::Rule(RuleBody {
            name: "n".into(),
            pattern: r"a\b".into(),
            rebuild: "r".into(),
            default_on: false,
            matches: 0,
            bytes: 0,
            rule_id: None,
        }));
        assert_eq!(act(&mut r, &CardAction::Approve { items: None }).unwrap(), Do::AddRule);
        r.state = CardState::Done;
        if let CardBody::Rule(b) = &mut r.body {
            b.rule_id = Some("r9".into());
        }
        assert_eq!(act(&mut r, &CardAction::Undo).unwrap(), Do::RemoveRule("r9".into()));

        let opts = vec![
            AskOption { id: "o1".into(), label: "留着".into(), hint: None, is_default: true },
            AskOption { id: "o2".into(), label: "删".into(), hint: None, is_default: false },
        ];
        let mut a = card(CardBody::Ask(AskBody { question: "q".into(), detail: None, options: opts, answer: None }));
        assert!(act(&mut a, &CardAction::Approve { items: None }).is_err());
        assert!(act(&mut a, &CardAction::Answer { option: "o9".into() }).is_err());
        assert_eq!(act(&mut a, &CardAction::Answer { option: "o2".into() }).unwrap(), Do::Show);
        assert_eq!(a.state, CardState::Done);
        assert!(result_text(&a).contains("用户选了：删"));
        assert!(act(&mut a, &CardAction::Answer { option: "o1".into() }).is_err());
    }

    #[test]
    fn numbers_grouped() {
        assert_eq!(grouped(29_827), "29,827");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
    }
}
