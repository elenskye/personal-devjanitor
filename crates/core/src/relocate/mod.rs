//! Moving a folder to another drive (the Agent's MOVE card). What may move and how programs find it again:
//!
//! ```text
//! known    Desktop, Documents, Downloads … as Windows has them now    Windows' own location follows, no link
//! app      AppData, dot folders, installed programs, or the Agent says an app uses it
//!                                                                     a junction stays in the old place
//!          in Program Files: by the elevated helper
//! folder   any other folder                                           nothing stays
//! ```
//! It goes to `<drive>:\Moved\<name>` on another local NTFS drive. [`plan`] decides from paths alone; [`run`] and
//! [`admin_here`] check again against the disk. The copying is in [`engine`], Windows' calls in [`sys`].

pub mod engine;
pub mod sys;

pub use engine::{Fail, Moved, Phase, Progress};
pub use sys::Known;

use crate::actions::Place;
use crate::env::sys::within;
use crate::protect::Protect;
use engine::{Commit, Job};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The folder on the target drive everything goes into.
pub const HOME: &str = "Moved";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Known,
    App,
    Folder,
}

/// One approved move: full Windows paths, `from` the folder's own place, `to` the one on the other drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub from: String,
    pub to: String,
    /// `to` → `from`.
    pub back: bool,
    /// A junction at `from` while it is away.
    pub link: bool,
}

/// What [`plan`] looks at beside the path.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// `C:\Users\me`.
    pub user: String,
    /// Where Windows has the known folders now.
    pub known: Vec<(Known, String)>,
    /// Programs of services and drivers (their folders stay).
    pub services: Vec<String>,
    /// Install folders of programs.
    pub programs: Vec<String>,
    /// OneDrive's folders.
    pub one_drive: Vec<String>,
}

impl Facts {
    pub fn real(user: &str) -> Facts {
        let known = sys::KNOWN.iter().filter_map(|&(k, _)| Some((k, sys::known_path(k)?))).collect();
        let (programs, services) = crate::env::sys::program_places();
        let vars = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"];
        let one_drive = vars.iter().filter_map(|v| std::env::var(v).ok()).filter(|p| p.len() > 3).collect();
        Facts { user: user.to_owned(), known, services, programs, one_drive }
    }

    pub fn sandbox(user: &str) -> Facts {
        let known = sys::KNOWN.iter().map(|&(k, n)| (k, format!(r"{user}\{n}"))).collect();
        Facts { user: user.to_owned(), known, ..Facts::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub kind: Kind,
    pub known: Option<Known>,
    pub admin: bool,
}

impl Plan {
    pub fn link(&self) -> bool {
        self.kind == Kind::App
    }
}

/// Names directly below Program Files that are Windows' or Microsoft's own, or shared between programs.
const PF_STAYS: &[&str] = &[
    "common files",
    "windowsapps",
    "modifiablewindowsapps",
    "internet explorer",
    "reference assemblies",
    "msbuild",
    "dotnet",
    "microsoft*",
    "windows*",
    "uninstall information",
    "installshield installation information",
];

fn pf_stays(name: &str) -> bool {
    PF_STAYS.iter().any(|p| match p.strip_suffix('*') {
        Some(pre) => name.starts_with(pre),
        None => name == *p,
    })
}

/// How `full` (`C:\…`, as on disk) would move, or why it can't. `app`: the Agent says a program uses it.
pub fn plan(facts: &Facts, protect: &Protect, full: &str, app: bool) -> Result<Plan, String> {
    let rel = full.get(3..).unwrap_or("");
    let low: Vec<String> = rel.split('\\').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    let segs: Vec<&str> = low.iter().map(String::as_str).collect();
    let Some((&first, &last)) = segs.first().zip(segs.last()) else { return Err("整块盘不能搬".into()) };
    if [engine::OLD, engine::PART, engine::DEL].iter().any(|s| last.ends_with(s)) {
        return Err("这是上次没搬完留下的：在那张卡片上点 RETRY".into());
    }
    if facts.one_drive.iter().any(|o| within(full, o) || within(o, full)) {
        return Err("这是 OneDrive 的文件夹：叫用户在 OneDrive 设置里取消链接、重新选位置".into());
    }
    if let Some(s) = facts.services.iter().find(|s| within(s, full)) {
        return Err(format!("里面有 Windows 服务或驱动在用的程序（{s}）：不能搬，要换盘只能卸了重装"));
    }
    if matches!(first, "program files" | "program files (x86)") {
        return match segs.get(1) {
            None => Err("整个 Program Files 不能搬，只能搬里面一个程序的文件夹".into()),
            Some(n) if *n == "windowsapps" => {
                Err("这是商店 App：用 propose_command 出 Move-AppxPackage 命令，或叫用户在 Windows 设置里搬".into())
            }
            Some(n) if pf_stays(n) => {
                Err("Windows、微软的程序和几个程序共用的文件夹不能搬（Office、Visual Studio 只能卸了重装）".into())
            }
            Some(_) => {
                if protect_own(protect, rel) {
                    return Err("这是 DevJanitor 自己的文件夹".into());
                }
                Ok(Plan { kind: Kind::App, known: None, admin: true })
            }
        };
    }
    if first == "programdata" {
        return Err("ProgramData 里是程序和服务共用的数据，不能搬".into());
    }
    if matches!(first, "windows.old" | "windowsapps" | "wpsystem") || segs.starts_with(&["users", "public"]) {
        return Err("这是 Windows 自己的文件夹，不能搬".into());
    }
    let mut here = facts.known.iter().filter(|(_, p)| p.eq_ignore_ascii_case(full));
    let known = here.next().map(|(k, _)| *k);
    if here.next().is_some() {
        return Err("Windows 有几个文件夹（文档、图片这类）都指着这里：不能一起搬".into());
    }
    if let Some((_, p)) = facts.known.iter().find(|(_, p)| within(p, full) && !p.eq_ignore_ascii_case(full)) {
        return Err(format!("里面有 Windows 的文件夹 {p}：一个一个搬，不能整个搬"));
    }
    if known.is_some() {
        return Ok(Plan { kind: Kind::Known, known, admin: false });
    }
    if protect.is_protected(rel) {
        return Err("是受保护的地方，或者里面有：不能搬".into());
    }
    let mut kind = if app { Kind::App } else { Kind::Folder };
    if within(full, &facts.user) {
        let u = facts.user.get(3..).unwrap_or("").split('\\').filter(|s| !s.is_empty()).count();
        let below = &segs[u.min(segs.len())..];
        match below {
            [] => return Err("整个用户文件夹不能搬，只能搬里面的一个".into()),
            ["appdata"] | ["appdata", _] => return Err("AppData 不能整个搬，只能搬里面一个 App 的文件夹".into()),
            ["appdata", "local", "packages" | "temp" | "microsoft" | "programs", ..] if below.len() == 3 => {
                return Err("这个文件夹是 Windows 和很多 App 共用的，不能整个搬".into());
            }
            ["appdata", "local", "packages", ..] => {
                return Err("这是商店 App 的数据：跟着 App 一起搬（propose_command 出 Move-AppxPackage）".into());
            }
            ["appdata", "local", "temp", ..] => return Err("临时文件不用搬：清掉就行".into()),
            ["appdata", "roaming" | "locallow", "microsoft"] => {
                return Err("这个文件夹是 Windows 和很多 App 共用的，不能整个搬".into());
            }
            ["appdata", "local" | "roaming", "microsoft", n, ..] if n.starts_with("windows") => {
                return Err("这是 Windows 自己的数据，不能搬".into());
            }
            ["appdata", ..] => kind = Kind::App,
            [n, ..] if matches!(*n, "contacts" | "favorites" | "links" | "searches") || n.starts_with("onedrive") => {
                return Err("这是 Windows 自己用的文件夹，不用搬".into());
            }
            [n, ..] if n.starts_with('.') => kind = Kind::App,
            _ => {}
        }
    }
    if facts.programs.iter().any(|p| within(p, full) || within(full, p)) {
        kind = Kind::App;
    }
    Ok(Plan { kind, known: None, admin: false })
}

/// Protected beyond being in Program Files: DevJanitor's own places.
fn protect_own(protect: &Protect, rel: &str) -> bool {
    let base = Protect::base().patterns().len();
    protect.patterns()[base..].iter().any(|p| {
        let names = rel.split('\\').filter(|s| !s.is_empty());
        names.zip(&p.segs).all(|(n, s)| s.matches(n))
    })
}

/// `<drive>:\Moved\<name>`, or `… 2`, `… 3` when that is taken.
pub fn free_name(place: &Place, name: &str) -> Result<String, String> {
    let letter = place.letter();
    for n in 1..100 {
        let rel = if n == 1 { format!(r"{HOME}\{name}") } else { format!(r"{HOME}\{name} {n}") };
        let taken = match place.path_of(&rel) {
            Ok(p) => engine::there(&p) || engine::there(&engine::suffixed(&p, engine::PART)),
            Err(crate::error::Error::Gone(_)) => false, // no `Moved` yet
            Err(e) => return Err(e.to_string()),
        };
        if !taken {
            return Ok(format!(r"{letter}:\{rel}"));
        }
    }
    Err(format!(r"{letter}:\{HOME} 里同名的太多了"))
}

fn split(full: &str) -> Result<(char, &str), String> {
    let letter = full.chars().next().filter(char::is_ascii_alphabetic).ok_or("路径不对")?;
    match full.get(1..3) {
        Some(r":\") if full.len() > 3 && !full.split('\\').any(|s| s == ".." || s == ".") => {
            Ok((letter.to_ascii_uppercase(), &full[3..]))
        }
        _ => Err(format!("路径不对：{full}")),
    }
}

/// The path on disk, its folder's real path (which must be the folder itself: no link above).
fn on_disk(place: &Place, rel: &str, make: bool) -> Result<PathBuf, String> {
    if make {
        let up = rel.rsplit_once('\\').map_or("", |(u, _)| u);
        // one level at a time: `path_of` refuses a way out of a sandbox drive
        let mut at = String::new();
        for seg in up.split('\\').filter(|s| !s.is_empty()) {
            at = if at.is_empty() { seg.to_owned() } else { format!(r"{at}\{seg}") };
            let p = place.path_of(&at).map_err(|e| e.to_string())?;
            if !p.is_dir() {
                std::fs::create_dir(&p).map_err(|e| format!("建不了 {}：{e}", p.display()))?;
            }
        }
    }
    let p = place.path_of(rel).map_err(|e| e.to_string())?;
    let p = crate::clean::run::real_parent(place, &p).map_err(|e| e.to_string())?;
    // `PROGRA~1` is another name for a folder the checks know by its own
    if engine::there(&p) && !engine::is_link(&p) {
        let own = p.canonicalize().map_err(|e| format!("{}：{e}", p.display()))?;
        let low = |p: &Path| p.to_string_lossy().to_lowercase();
        if low(&own) != low(&p) {
            return Err(format!("这是 {} 的短名字：写全", crate::actions::shell_path(&own)));
        }
    }
    Ok(p)
}

/// [`on_disk`] for a proposal: the folder at `full`, as it really is.
pub fn find(place: &Place, full: &str) -> Result<PathBuf, String> {
    on_disk(place, split(full)?.1, false)
}

/// A run in this direction was cut short with the folder in between.
pub fn half_way(order: &Order, places: (&Place, &Place)) -> bool {
    let at = |place: &Place, full: &str| split(full).ok().and_then(|(_, rel)| place.path_of(rel).ok());
    let Some(home) = at(places.0, &order.from) else { return false };
    // no `Moved` folder there yet: nothing was begun
    let Some(away) = at(places.1, &order.to) else { return engine::there(&engine::suffixed(&home, engine::OLD)) };
    if order.back {
        engine::half_way(&away, &home)
    } else {
        engine::half_way(&home, &away)
    }
}

/// Runs an order whose places were checked ([`plan`]). `places`: the drives of `from` and `to`; `known`:
/// Windows' location to change (never in a sandbox); `free`: on the drive it goes to.
pub fn run(
    order: &Order,
    places: (&Place, &Place),
    known: Option<Known>,
    free: &dyn Fn() -> Option<u64>,
    owners: bool,
    stop: &AtomicBool,
    on: &mut dyn FnMut(Progress),
) -> Result<Moved, Fail> {
    let had_home = places.1.path_of(HOME).is_ok_and(|p| engine::there(&p));
    let moved = carry_out(order, places, known, free, owners, stop, on);
    // after a move back, and after a move there that made it, then stopped or failed
    let empty = if order.back { moved.is_ok() } else { moved.is_err() && !had_home };
    if empty {
        drop_home(places.1, &order.to);
    }
    moved
}

/// `Moved` is ours: it goes when nothing is in it (never with what is in it).
fn drop_home(place: &Place, to: &str) {
    if split(to).is_ok_and(|(_, rel)| rel.split_once('\\').is_some_and(|(h, _)| h == HOME)) {
        if let Ok(home) = place.path_of(HOME) {
            engine::drop_empty(&home);
        }
    }
}

fn carry_out(
    order: &Order,
    places: (&Place, &Place),
    known: Option<Known>,
    free: &dyn Fn() -> Option<u64>,
    owners: bool,
    stop: &AtomicBool,
    on: &mut dyn FnMut(Progress),
) -> Result<Moved, Fail> {
    let ((a, home_rel), (b, away_rel)) = (split(&order.from)?, split(&order.to)?);
    if a == b || places.0.letter() != a || places.1.letter() != b {
        return Err(Fail::Failed("要搬到另一块盘".into()));
    }
    let home = on_disk(places.0, home_rel, order.back)?;
    let away = on_disk(places.1, away_rel, !order.back)?;
    if order.back {
        engine::drop_empty(&home);
    }
    let real = places.0.root().is_none();
    let set_known = |path: &str| match known.filter(|_| real) {
        Some(k) => sys::set_known(k, path),
        None => Ok(()),
    };
    let link_made = std::cell::Cell::new(false);
    let make = || -> Result<(), String> {
        if order.back {
            return set_known(&order.from);
        }
        if !order.link {
            return set_known(&order.to);
        }
        if engine::is_link(&home) && sys::points_to(&home, &away) {
            return Ok(());
        }
        sys::make_link(&home, &away).map_err(|e| format!("老位置的联接没建成：{e}"))?;
        link_made.set(true);
        if sys::points_to(&home, &away) && home.join(".").is_dir() {
            Ok(())
        } else {
            Err("老位置的联接不通".into())
        }
    };
    let undo = || {
        if link_made.get() {
            let _ = sys::remove_link(&home);
        }
        let _ = set_known(if order.back { &order.to } else { &order.from });
    };
    let (src, dst): (&Path, &Path) = if order.back { (&away, &home) } else { (&home, &away) };
    let job = Job {
        src,
        dst,
        replace_link: order.back && order.link,
        commit: Commit { make: &make, undo: &undo },
        free,
        owners,
    };
    engine::relocate(&job, stop, on)
}

/// The elevated helper's side: an installed program's folder, checked again here against this process's own
/// look at the machine, whatever the UI says.
pub fn admin_here(order: &Order, stop: &AtomicBool, on: &mut dyn FnMut(Progress)) -> Result<Moved, Fail> {
    admin_allowed(&Facts::real(""), order)?;
    let (a, b) = (split(&order.from)?.0, split(&order.to)?.0);
    let drives = crate::drives::list(crate::mode::Mode::Real);
    for l in [a, b] {
        if !drives.iter().any(|d| d.fast && d.id.starts_with(l)) {
            return Err(Fail::Failed(format!("{l}: 不是本机的 NTFS 固定盘")));
        }
    }
    let free = || crate::clean::run::free_bytes(if order.back { a } else { b });
    let _rights = crate::clean::run::BackupRights::on();
    if !order.back {
        let home = PathBuf::from(format!(r"{b}:\{HOME}"));
        if !engine::there(&home) {
            std::fs::create_dir(&home).map_err(|e| format!("建不了 {}：{e}", home.display()))?;
        }
        if engine::is_link(&home) {
            return Err(Fail::Failed(format!("{} 是个联接", home.display())));
        }
        sys::shut_moved(&home).map_err(|e| {
            engine::drop_empty(&home);
            format!("{}：{e}", home.display())
        })?;
    }
    run(order, (&Place::real(a), &Place::real(b)), None, &free, true, stop, on)
}

fn admin_allowed(facts: &Facts, order: &Order) -> Result<(), String> {
    let p = plan(facts, &Protect::base(), &order.from, true)?;
    if !p.admin || !order.link {
        return Err("管理员只搬 Program Files 里的程序".into());
    }
    let (_, rel) = split(&order.to)?;
    match rel.split_once('\\') {
        Some((h, name)) if h == HOME && !name.is_empty() && !name.contains(['\\', '/', ':']) => Ok(()),
        _ => Err(format!(r"只能搬到 <盘>:\{HOME}\ 里")),
    }
}

#[cfg(test)]
mod tests;
