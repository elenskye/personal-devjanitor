//! The proposals (`propose_trash`, `propose_command`, `propose_rule`, `ask_me`): checked here before they
//! become cards. `propose_move` is in `agent::moving`.

use super::Ctx;
use crate::agent::types::*;
use crate::agent::{full, readonly, resolve, with_view, Privacy};
use crate::clean::{self, AgentClean, Scope};
use crate::mode::Mode;
use crate::scan::tree::NodeId;
use serde_json::Value;

/// Folders below the user folder a rule may never cover (the owner's own things).
const PERSONAL: &[&str] = &["Documents", "Downloads", "Desktop", "Pictures", "Videos", "Music", "OneDrive"];

/// What a protected place is, for the TRASH card's line.
fn protected_why(rel: &str) -> String {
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

pub(in crate::agent) fn text(a: &Value, k: &str, max: usize) -> String {
    a[k].as_str().unwrap_or("").trim().chars().take(max).collect()
}

pub(super) fn propose_trash(c: &Ctx, a: &Value) -> Result<TrashBody, String> {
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
        if c.privacy.covers(&fullp) || c.privacy.inside(&fullp) {
            return Err("有一项是隐私文件夹、在它里面，或者装着隐私文件夹：不能提议".into());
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
                if !place.is_true_path(&rel).unwrap_or(false) {
                    return Err(format!("{fullp} 不是它真正的位置（中间有联接，或者是短名）：写真正的路径"));
                }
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
fn needs_admin(cmd: &str) -> bool {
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

pub(super) fn propose_command(c: &Ctx, a: &Value) -> Result<CommandBody, String> {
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
        crate::agent::syntax::check(&command, c.stop)?;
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
fn check_pattern(pattern: &str, user: Option<&str>, privacy: &Privacy) -> Result<String, String> {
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
fn rule_matches(c: &Ctx, name: &str, pattern: &str) -> (u64, u64) {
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
fn rule_overlap(c: &Ctx, pattern: &str) -> Option<&'static str> {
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

pub(super) fn propose_rule(c: &Ctx, a: &Value) -> Result<RuleBody, String> {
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

pub(super) fn ask_me(a: &Value) -> Result<AskBody, String> {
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
    use crate::settings::Settings;
    use serde_json::json;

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
