//! The MOVE card (`crate::relocate`): what `propose_move` checks before it is a card ([`propose`]), and
//! running it ([`run`]), everything checked once more.

use super::tools::{text, Ctx};
use super::types::{MoveBody, MoveDrive};
use super::{full, resolve, size, user_folder, with_view, Privacy, World, GIB};
use crate::actions::Place;
use crate::clean::inuse::{contains_path, Snapshot};
use crate::error::Error;
use crate::mode::Mode;
use crate::protect::Protect;
use crate::relocate::{self, engine, plan, sys, Facts, Fail, Kind, Known, Moved, Order, Plan, Progress, HOME};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn facts(world: &dyn World) -> Result<Facts, String> {
    let user = user_folder(&world.clean_env()).ok_or("不知道用户文件夹在哪")?;
    Ok(match world.mode() {
        Mode::Sandbox => Facts::sandbox(&user),
        Mode::Real => Facts::real(&user),
    })
}

fn letter(drive: &str) -> char {
    drive.chars().next().unwrap_or('C')
}

fn place(world: &dyn World, drive: &str) -> Result<Place, String> {
    Place::new(world.paths(), letter(drive)).map_err(|e| e.to_string())
}

/// `rel` on disk; None when the folder above it isn't there.
fn at(p: &Place, rel: &str) -> Result<Option<PathBuf>, String> {
    match p.path_of(rel) {
        Ok(p) => Ok(Some(p)),
        Err(Error::Gone(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn private(privacy: &Privacy, path: &str) -> Result<(), String> {
    if privacy.covers(path) || privacy.inside(path) {
        return Err("是隐私文件夹、在它里面，或者装着隐私文件夹：不能搬".into());
    }
    Ok(())
}

pub(super) fn propose(c: &Ctx, a: &Value) -> Result<MoveBody, String> {
    let facts = facts(c.world)?;
    let user = Some(facts.user.as_str());
    let p = a["path"].as_str().unwrap_or("");
    let (drive, rel) = resolve(p, user).ok_or_else(|| format!("看不懂这个路径：{p}"))?;
    let why = c.privacy.scrub(&text(a, "why", 80));
    let here = full(&drive, &rel);
    private(c.privacy, &here)?;
    if [engine::OLD, engine::PART, engine::DEL].iter().any(|s| here.to_lowercase().ends_with(s)) {
        return Err(format!("{here} 是没搬完留下的：在原来那张卡片上点 RETRY"));
    }
    let disk = at(&place(c.world, &drive)?, &rel)?.filter(|p| engine::there(p));
    let Some(disk) = disk else { return Err(format!("{here} 不在盘上（先用 folder / find 看清楚路径）")) };
    if engine::is_link(&disk) {
        return Err(format!("{here} 是个联接，东西不在这里：可能已经搬走了，搬回来要写 backTo"));
    }
    if !place(c.world, &drive)?.is_true_path(&rel).unwrap_or(false) {
        return Err(format!("{here} 不是它真正的位置（中间有联接，或者是短名）：写真正的路径"));
    }
    if !disk.is_dir() {
        return Err("只搬文件夹；单个文件用 propose_command 出 Move-Item".into());
    }
    relocate::find(&place(c.world, &drive)?, &here)?;
    let back = a["backTo"].as_str().filter(|p| !p.trim().is_empty());
    if let Some(to) = back {
        let (hd, hr) = resolve(to, user).ok_or_else(|| format!("看不懂这个路径：{to}"))?;
        let home = full(&hd, &hr);
        private(c.privacy, &home)?;
        if !rel.to_lowercase().starts_with(&format!("{}\\", HOME.to_lowercase())) || rel.matches('\\').count() != 1 {
            return Err(format!(r"搬回来的只能是 <盘>:\{HOME}\ 里的一个文件夹"));
        }
        let (_, plan) = back_plan(c.world, &facts, &home, &here)?;
        let there = at(&place(c.world, &hd)?, &hr)?;
        if there.is_some_and(|p| engine::there(&p) && !engine::is_link(&p) && !empty(&p)) {
            return Err(format!("{home} 那里已经有一个文件夹了，搬不回去"));
        }
        let (files, bytes) = engine::measure(&disk)?;
        fits(c.world, &hd, bytes)?;
        return Ok(body(home, here, plan, (files, bytes), why, Vec::new(), true));
    }
    if rel.to_lowercase().split('\\').next() == Some(&HOME.to_lowercase()) {
        return Err(format!(r"{HOME} 里是搬过来的：先搬回原来的地方（写 backTo），再搬去别的盘"));
    }
    let plan = plan(&facts, &Protect::for_drive(c.world.paths(), &drive), &here, a["app"].as_bool() == Some(true))?;
    let seen = with_view(c.world, &drive, |v| {
        let id = v.tree.find(&rel).filter(|&i| v.tree.is_live(i))?;
        let n = v.tree.node(id);
        Some((id, n.files, n.alloc, v.labels.private(id) || v.labels.holds_private(id), v.tree.path(id)))
    })
    .flatten();
    let (here, held, node) = match seen {
        Some((_, _, _, true, _)) => return Err("装着隐私文件夹：不能搬".into()),
        Some((id, f, b, _, rel)) => (full(&drive, &rel), (f, b), Some(id)),
        None => (here, engine::measure(&disk)?, None),
    };
    let name = here.rsplit('\\').next().unwrap_or("");
    let want = a["drive"].as_str().map(|d| d.trim().trim_end_matches('\\').to_uppercase()).filter(|d| !d.is_empty());
    if let Some(d) = &want {
        fits(c.world, d, held.1)?;
    }
    let mut drives: Vec<MoveDrive> = Vec::new();
    for d in c.world.drives().iter().filter(|d| d.id != drive && !c.privacy.covers(&full(&d.id, ""))) {
        if fits(c.world, &d.id, held.1).is_ok() {
            let to = relocate::free_name(&place(c.world, &d.id)?, name)?;
            let free = d.total_bytes.saturating_sub(d.used_bytes);
            drives.push(MoveDrive { id: d.id.clone(), label: d.label.clone(), free, to });
        }
    }
    drives.sort_by_key(|d| std::cmp::Reverse(d.free));
    let to = match &want {
        Some(w) => drives.iter().find(|d| &d.id == w),
        None => drives.first(),
    };
    let to = to.ok_or_else(|| format!("没有别的盘放得下 {}（要本机的 NTFS 固定盘）", size(held.1)))?.to.clone();
    Ok(MoveBody { node_id: node, ..body(here, to, plan, held, why, drives, false) })
}

fn body(
    from: String,
    to: String,
    plan: Plan,
    (files, bytes): (u64, u64),
    why: String,
    drives: Vec<MoveDrive>,
    back: bool,
) -> MoveBody {
    MoveBody {
        from,
        to,
        node_id: None,
        what: plan.kind,
        link: plan.link(),
        admin: plan.admin,
        files,
        bytes,
        why,
        drives,
        back,
        proposed_back: back,
        resume: false,
        phase: None,
        done_bytes: 0,
        total_bytes: 0,
        detail: None,
    }
}

/// The drive can take `bytes` more (and a gigabyte to spare).
fn fits(world: &dyn World, drive: &str, bytes: u64) -> Result<(), String> {
    let d = world.drives().into_iter().find(|d| d.id.eq_ignore_ascii_case(drive));
    let d = d.ok_or_else(|| format!("没有 {drive} 这块盘"))?;
    if !d.fast {
        return Err(format!("{drive} 不行：只能是本机的 NTFS 固定盘"));
    }
    let free = d.total_bytes.saturating_sub(d.used_bytes);
    if free < bytes + GIB {
        return Err(format!("{drive} 放不下：还空 {}，要 {}（再留 1 GB）", size(free), size(bytes)));
    }
    Ok(())
}

fn empty(p: &std::path::Path) -> bool {
    std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none())
}

/// How what is at `away` goes back to `home`.
fn back_plan(world: &dyn World, facts: &Facts, home: &str, away: &str) -> Result<(Option<Known>, Plan), String> {
    let (hd, hr) = resolve(home, None).ok_or("路径不对")?;
    let (ad, ar) = resolve(away, None).ok_or("路径不对")?;
    if hd == ad {
        return Err("要搬回另一块盘".into());
    }
    let known = facts.known.iter().find(|(_, p)| p.eq_ignore_ascii_case(away)).map(|(k, _)| *k);
    let linked = match (at(&place(world, &hd)?, &hr)?, at(&place(world, &ad)?, &ar)?) {
        (Some(h), Some(a)) => engine::is_link(&h) && sys::points_to(&h, &a),
        _ => false,
    };
    let p = plan(facts, &Protect::for_drive(world.paths(), &hd), home, linked)?;
    Ok(match known {
        Some(k) => (known, Plan { kind: Kind::Known, known: Some(k), admin: false }),
        None => (None, p),
    })
}

fn order(m: &MoveBody) -> Order {
    Order { from: m.from.clone(), to: m.to.clone(), back: m.back, link: m.link }
}

/// The card's folder is in between two places (a run was cut short): only RETRY may touch it.
pub fn half_way(world: &dyn World, m: &MoveBody) -> bool {
    let at = |full: &str| place(world, &full[..full.len().min(2)]).ok();
    match (at(&m.from), at(&m.to)) {
        (Some(a), Some(b)) => relocate::half_way(&order(m), (&a, &b)),
        _ => false,
    }
}

/// Another card took the new place since this one was proposed: the next free name there.
pub fn refresh(world: &dyn World, m: &mut MoveBody) {
    if m.back || half_way(world, m) {
        return;
    }
    let Some((drive, rel)) = resolve(&m.to, None) else { return };
    let Ok(on) = place(world, &drive) else { return };
    if at(&on, &rel).is_ok_and(|p| p.is_some_and(|p| engine::there(&p))) {
        if let Ok(to) = relocate::free_name(&on, m.from.rsplit('\\').next().unwrap_or("")) {
            m.drives.iter_mut().filter(|d| d.to == m.to).for_each(|d| d.to.clone_from(&to));
            m.to = to;
        }
    }
}

/// Runs the card's move, or its way back. The scans drop what left its drive.
pub fn run(
    world: &dyn World,
    privacy: &Privacy,
    m: &MoveBody,
    stop: &AtomicBool,
    on: &mut dyn FnMut(Progress),
) -> Result<Moved, Fail> {
    let facts = facts(world)?;
    let (hd, hr) = resolve(&m.from, None).ok_or_else(|| "路径不对".to_owned())?;
    let (ad, ar) = resolve(&m.to, None).ok_or_else(|| "路径不对".to_owned())?;
    private(privacy, &m.from)?;
    private(privacy, &m.to)?;
    let (known, admin) = if m.back {
        // Windows may have it at either place by now, after an interrupted run
        let known = facts.known.iter().find(|(_, p)| p.eq_ignore_ascii_case(&m.to) || p.eq_ignore_ascii_case(&m.from));
        (known.map(|(k, _)| *k), m.admin)
    } else if m.resume && m.what == Kind::Known {
        // interrupted: Windows may have taken the new place already
        let mine = |p: &str| p.eq_ignore_ascii_case(&m.to) || p.eq_ignore_ascii_case(&m.from);
        (facts.known.iter().find(|(_, p)| mine(p)).map(|(k, _)| *k), false)
    } else {
        let p = plan(&facts, &Protect::for_drive(world.paths(), &hd), &m.from, m.link);
        match p {
            Ok(p) if p.admin == m.admin && p.link() == m.link => (p.known, p.admin),
            Ok(_) => return Err(Fail::Failed("情况和提议时不一样了：叫 Agent 重新提议".into())),
            Err(e) => return Err(e.into()),
        }
    };
    if m.what == Kind::Known && known.is_none() {
        return Err(Fail::Failed("Windows 现在把这个文件夹放在别处了：叫 Agent 重新提议".into()));
    }
    let snap = Snapshot::take(world.mode());
    let holds = |p: &str| snap.procs.iter().find(|x| contains_path(&x.image, p) || contains_path(&x.cmd, p));
    if let Some(p) = holds(&m.from).or_else(|| holds(&m.to)) {
        return Err(Fail::Failed(format!("{} 正用着它：先退出，再点 RETRY", p.name)));
    }
    let order = order(m);
    let real = world.mode() == Mode::Real;
    let moved = if admin && real {
        world.move_admin(&order, stop, on).map_err(|e| match e {
            Error::Cancelled => Fail::Stopped,
            Error::UacDenied => Fail::Failed("没给管理员权限：Windows 弹的窗口里要点「是」".into()),
            Error::Refused(why) => Fail::Failed(why),
            e => Fail::Failed(e.to_string()),
        })?
    } else {
        let goes = if m.back { &hd } else { &ad };
        let free = || world.drives().iter().find(|d| &d.id == goes).map(|d| d.total_bytes.saturating_sub(d.used_bytes));
        let owners = real && crate::scan::helper::is_elevated();
        relocate::run(&order, (&place(world, &hd)?, &place(world, &ad)?), known, &free, owners, stop, on)?
    };
    if m.back {
        world.prune(&ad, &ar);
    } else {
        world.prune(&hd, &hr);
    }
    Ok(moved)
}

#[cfg(test)]
mod tests;
