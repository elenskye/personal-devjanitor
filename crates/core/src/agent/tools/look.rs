//! The read-only tools (`scan`, `folder`, `find`, `env`, `clean`, `command`) and `tally`.

use super::{Ctx, Outcome};
use crate::agent::fake::{self, Listed};
use crate::agent::readonly;
use crate::agent::types::*;
use crate::agent::{date, full, resolve, size, with_view, ScanView};
use crate::clean;
use crate::mode::Mode;
use crate::scan::labels::{Cat, CleanMark};
use crate::scan::query::{self, filetime_ms, newest_below, SearchQuery};
use crate::scan::tree::NodeId;
use serde_json::{json, Value};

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

pub(super) fn scan(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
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

pub(super) fn folder(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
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

pub(super) fn find(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let (drive, rel) = locate(c, a["path"].as_str())?;
    let limit = a["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
    let exts: Option<Vec<String>> =
        a["ext"].as_str().map(|e| e.split([',', ' ', ';']).filter(|x| !x.is_empty()).map(str::to_owned).collect());
    let q = SearchQuery {
        text: a["name"].as_str().map(str::to_owned),
        exts,
        min_bytes: a["minMb"].as_f64().map(|m| (m.max(0.0) * crate::settings::MIB as f64) as u64),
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

pub(super) fn env(c: &Ctx) -> Result<(String, Value), String> {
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

pub(super) fn clean_look(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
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

/// Refuses a folder a command would list names of a privacy folder's insides from: it is one or in one, or
/// one is somewhere below and the command goes there (`deep`, a wildcard).
fn private_place(c: &Ctx, path: &str, deep: bool, user: &str) -> Result<(), String> {
    let (drive, rel) = resolve(path, Some(user)).ok_or_else(|| format!("看不懂这个路径：{path}"))?;
    let fixed: Vec<&str> = rel.split('\\').take_while(|s| !s.contains(['*', '['])).collect();
    let deep = deep || fixed.join("\\") != rel;
    let mut places = vec![full(&drive, &fixed.join("\\"))];
    if c.mode() == Mode::Real {
        // through a junction it is somewhere else
        if let Ok(p) = std::fs::canonicalize(&places[0]) {
            let p = p.to_string_lossy();
            places.push(p.strip_prefix(r"\\?\").unwrap_or(&p).to_owned());
        }
    }
    if places.iter().any(|p| c.privacy.covers(p) || deep && c.privacy.inside(p)) {
        return Err("这条命令碰到隐私文件夹，不跑".into());
    }
    Ok(())
}

pub(super) fn command(c: &Ctx, a: &Value) -> Result<(String, Value), String> {
    let line = a["command"].as_str().unwrap_or("").trim().to_owned();
    let checked = readonly::check(&line)?;
    let user = c.user().unwrap_or_default();
    for p in &checked.paths {
        private_place(c, p, checked.deep, &user)?;
    }
    let (code, out) = match c.mode() {
        Mode::Sandbox => fake::readonly(&checked, &|p| listing(c, p), &user),
        Mode::Real => run_readonly_real(c, &checked, &user)?,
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
    let reclaim = crate::agent::mock::docker_reclaimable(&out);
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
fn run_readonly_real(c: &Ctx, checked: &readonly::Checked, user: &str) -> Result<(i32, String), String> {
    if !cfg!(windows) {
        return Err("只读命令只在 Windows 上跑".into());
    }
    let cwd = if user.is_empty() { std::env::temp_dir() } else { std::path::PathBuf::from(user) };
    let cmd = readonly::command(checked, &cwd);
    let mut raw = Vec::new();
    let limits = crate::agent::proc::Limits { total: Some(readonly::TIMEOUT), ..Default::default() };
    let o = crate::agent::proc::run(cmd, limits, c.stop, &mut |b| {
        if raw.len() < 4 * readonly::MAX_OUT {
            raw.extend_from_slice(b)
        }
    })
    .map_err(|e| format!("没跑起来：{e}"))?;
    let mut text = if checked.shell == readonly::Shell::CmdBuiltin {
        crate::agent::proc::text_utf16(&raw)
    } else {
        crate::agent::proc::text(&raw)
    };
    // PowerShell fills its columns up with blanks
    text = text.lines().map(|l| l.trim_end().to_owned() + "\n").collect();
    if o.killed == Some(crate::agent::proc::Killed::Timeout) {
        text.push_str("\n（20 秒没跑完，停了）");
    }
    Ok((o.code.unwrap_or(-1), text))
}

pub(super) fn tally(c: &Ctx, a: &Value) -> Outcome {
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
