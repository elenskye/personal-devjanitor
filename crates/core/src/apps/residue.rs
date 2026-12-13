//! What an uninstalled app left on disk: its own folder, and folders with its name in `AppData`, `ProgramData`
//! (there also one level down, `Tencent\WeChat`). Read from the disk, not the scan: the scan is older than the
//! uninstall.
//!
//! `sure` (checked on the page): the app's own folder, or exactly its name. Anything only like it, anything an
//! installed program shares the name with, and a game's data (`saves`: that is where games keep them), is listed
//! unchecked. Never listed: what something installed or
//! running lives in, links, privacy folders, protected places. An own folder in Program Files is the one
//! exception to the protection there; Windows asks for an administrator when it is moved.
//!
//! The page names leftovers by id only; before anything moves the search runs again and must still find them.

use super::{flat, names_of, package_data, shared_place, telling, App, How, Kind};
use crate::actions::{recycle_many, shell_path, Place};
use crate::clean::leftovers::{Installed, ALWAYS};
use crate::env::sys::{file_name, join, norm as norm_path, within, Sys};
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use crate::protect::{rel_on_drive, Protect};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Residue {
    /// The path, lower case: one folder is one leftover, whichever app it is found for.
    pub id: String,
    /// The app it is from.
    pub app: String,
    pub app_name: String,
    pub path: String,
    pub bytes: u64,
    /// Unix ms of the newest file.
    pub modified: i64,
    pub sure: bool,
    /// A game's data folder: its saves may be in it.
    pub saves: bool,
}

/// What is on the machine besides the uninstalled app.
pub struct Around<'a> {
    pub paths: &'a Paths,
    pub sys: &'a Sys,
    /// What is still installed or running.
    pub others: &'a Installed,
    pub privacy: &'a [String],
}

struct Cand {
    path: String,
    sure: bool,
    /// The app's own folder (what it or its uninstaller said), or a Store app's data.
    own: bool,
}

/// Long enough that one name inside another means something.
fn long(n: &str) -> bool {
    let len = n.chars().count();
    len >= 5 || (len >= 3 && !n.is_ascii())
}

/// One begins with the other and isn't much longer: `DBeaverData`, `IntelliJIdea2025.3`.
fn alike(a: &str, b: &str) -> bool {
    let (short, longer) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long(short) && longer.starts_with(short) && short.len() * 2 >= longer.len()
}

fn dirs(sys: &Sys, at: &str) -> Vec<String> {
    let Some(Ok(list)) = sys.local(at).map(std::fs::read_dir) else { return Vec::new() };
    list.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// The app's leftovers: the sure ones first, then by size.
pub fn find(app: &App, around: &Around) -> Vec<Residue> {
    let mut c = candidates(app, around.sys);
    c.retain(|c| allowed(c, around));
    // only its uninstaller is known to be gone: with its folder still there, the program may well work
    let works = app.broken && c.iter().any(|x| x.own);
    for x in &mut c {
        let low = x.path.to_lowercase();
        // in another program's folder (Steam keeps its games in its own), or under a name something installed has
        // too: the owner decides
        let inside = !low.contains(r"\steamapps\common\") && around.others.paths.iter().any(|p| within(&low, p));
        let named = !x.own && around.others.claims(&low, file_name(&low));
        x.sure &= !inside && !named && !works && !saves(app, x);
    }
    let mut out: Vec<Residue> = c
        .iter()
        .filter(|x| !c.iter().any(|o| covers(o, x)))
        .filter_map(|x| {
            let (bytes, files, modified) = measure(&around.sys.local(&x.path)?);
            (files > 0).then(|| Residue {
                id: x.path.to_lowercase(),
                app: app.id.clone(),
                app_name: app.name.clone(),
                path: x.path.clone(),
                bytes,
                modified,
                sure: x.sure,
                saves: saves(app, x),
            })
        })
        .collect();
    out.sort_by(|a, b| b.sure.cmp(&a.sure).then(b.bytes.cmp(&a.bytes)).then_with(|| a.path.cmp(&b.path)));
    out
}

fn saves(app: &App, c: &Cand) -> bool {
    app.kind == Kind::Game && !(c.own && matches!(app.how, How::Entry { .. }))
}

/// Of two folders one in the other, only one is listed: the outer, unless only the inner one is sure.
fn covers(o: &Cand, x: &Cand) -> bool {
    if o.path.eq_ignore_ascii_case(&x.path) {
        false
    } else if within(&x.path, &o.path) {
        o.sure || !x.sure
    } else {
        within(&o.path, &x.path) && o.sure && !x.sure
    }
}

fn candidates(app: &App, sys: &Sys) -> Vec<Cand> {
    let mut out: Vec<Cand> = Vec::new();
    let mut add =
        |path: String, sure: bool, own: bool| match out.iter_mut().find(|c| c.path.eq_ignore_ascii_case(&path)) {
            Some(c) => {
                c.sure |= sure;
                c.own |= own;
            }
            None => out.push(Cand { path, sure, own }),
        };
    if let How::Package { family, .. } = &app.how {
        // Windows removes the program itself; only its data could stay
        if let Some(d) = package_data(sys, family) {
            add(d, true, true);
        }
    } else if let Some(p) = &app.path {
        add(p.clone(), app.sure, true);
    }
    let names = names_of(app);
    let publisher = app.publisher.as_deref().map(flat).unwrap_or_default();
    let mut roots: Vec<String> =
        ["LOCALAPPDATA", "APPDATA", "PROGRAMDATA"].iter().filter_map(|v| sys.var(v)).map(norm_path).collect();
    roots.extend(sys.var("USERPROFILE").map(|p| join(p, r"AppData\LocalLow")));
    roots.extend(sys.var("LOCALAPPDATA").map(|p| join(p, "Programs")));
    // (exactly the app's name, at least like it)
    let hit = |n: &str| {
        let exact = names.iter().any(|x| x == n);
        (exact, exact || app.stem.as_deref() == Some(n) || names.iter().any(|x| alike(x, n)))
    };
    for root in roots {
        for name in dirs(sys, &root) {
            if ALWAYS.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            let (path, n) = (join(&root, &name), flat(&name));
            if !telling(&n) {
                continue;
            }
            let (exact, like) = hit(&n);
            if like {
                add(path.clone(), exact, false);
            }
            // the publisher's folder: what is in it may be this app's
            let house = n.chars().count() >= 4
                && telling(&publisher)
                && (publisher.starts_with(&n) || n.starts_with(&publisher));
            for sub in dirs(sys, &path) {
                let s = flat(&sub);
                if !telling(&s) {
                    continue;
                }
                let (exact, like) = hit(&s);
                if exact || (house && like) {
                    add(join(&path, &sub), exact && house, false);
                }
            }
        }
    }
    out
}

/// Whether the place may be offered at all.
fn allowed(c: &Cand, around: &Around) -> bool {
    let p = &c.path;
    let low = p.to_lowercase();
    let Some(letter) = p.chars().next().filter(char::is_ascii_alphabetic) else { return false };
    let Some(rel) = rel_on_drive(p, &letter.to_string()).filter(|r| !r.is_empty()) else { return false };
    if shared_place(p) || around.privacy.iter().any(|q| within(p, q) || within(q, p)) {
        return false;
    }
    // something installed or running is in it
    if around.others.paths.iter().any(|o| within(o, &low)) {
        return false;
    }
    // DevJanitor's own places stay protected whatever the app says its folder is
    let own_places = around.paths.mode() == Mode::Real
        && [Some(around.paths.data_dir()), around.paths.program_dir()].into_iter().flatten().any(|d| {
            let d = norm_path(&d.to_string_lossy());
            within(&d, p) || within(p, &d)
        });
    if own_places {
        return false;
    }
    if Protect::for_drive(around.paths, &letter.to_string()).is_protected(&rel) {
        let first = rel.split('\\').next().unwrap_or("").to_lowercase();
        // (a Store app's data is below AppData: never here)
        if !(c.own && ["program files", "program files (x86)"].contains(&first.as_str())) {
            return false;
        }
    }
    let Some(local) = around.sys.local(p) else { return false };
    std::fs::symlink_metadata(&local).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        && straight(&local, around)
}

/// The path is the folder's real one (nothing above it is a link). Sandbox: `Place` checks that.
fn straight(local: &Path, around: &Around) -> bool {
    around.paths.mode() == Mode::Sandbox
        || local.canonicalize().is_ok_and(|r| shell_path(&r).eq_ignore_ascii_case(&shell_path(local)))
}

/// (bytes, files, newest change) below a folder; links are not followed.
fn measure(dir: &Path) -> (u64, u64, i64) {
    let (mut bytes, mut files, mut newest) = (0, 0, 0);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
                continue;
            }
            bytes += md.len();
            files += 1;
            let at = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            newest = newest.max(at.map_or(0, |d| d.as_millis() as i64));
        }
    }
    (bytes, files, newest)
}

/// Moves leftovers to the Recycle Bin. `fresh`: what [`find`] says now; an id it doesn't know is gone or no
/// longer anyone's to move. One result per id, in order.
pub fn recycle(paths: &Paths, fresh: &[Residue], ids: &[String], owner: Option<isize>) -> Vec<Result<()>> {
    let jobs: Vec<Result<(Place, String)>> = ids
        .iter()
        .map(|id| {
            let r = fresh.iter().find(|r| r.id == *id).ok_or_else(|| Error::Gone(id.clone()))?;
            let letter = r.path.chars().next().unwrap_or('C');
            let rel = rel_on_drive(&r.path, &letter.to_string())
                .ok_or_else(|| Error::Refused(format!("not on a drive: {}", r.path)))?;
            Ok((Place::new(paths, letter)?, rel))
        })
        .collect();
    let ok: Vec<(Place, String)> = jobs.iter().filter_map(|j| j.as_ref().ok().cloned()).collect();
    let mut done = recycle_many(&ok, owner).into_iter();
    jobs.into_iter()
        .map(|j| j.and_then(|_| done.next().unwrap_or_else(|| Err(Error::Refused("not handled".into())))))
        .collect()
}
