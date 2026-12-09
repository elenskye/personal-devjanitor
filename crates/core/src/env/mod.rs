//! ENV (Phase 6): which dev environments and tools are installed — versions, where, how big, who installed
//! them, the default — and big folders nobody recognises (handed to the Agent). Read only.
//!
//! ```text
//! sys      the system view: fake drives / real paths, links, PATH, variables, WSL distros, today
//! ctx      what detectors use: templates, small-file readers, the PATH lookup for defaults
//! pe       a program's version resource (no program is ever run)
//! lang     Node, Python, Rust, Java, .NET, Go
//! apps     package managers, Visual Studio + SDK, Android, JetBrains, VS Code / Cursor, Docker, WSL
//! table    everything else: install and data folders per tool
//! eol      end-of-support dates (OLD)
//! unknown  big folders nobody claims
//! ```
//!
//! Sizes come from each drive's latest scan (allocated bytes); a drive without one gives `null` sizes and
//! is listed in `unscanned`.

mod apps;
mod ctx;
pub mod eol;
mod lang;
pub mod pe;
pub mod sys;
mod table;
mod unknown;

use crate::clean;
use crate::scan::labels::Labels;
use crate::scan::tree::{NodeId, Tree};
use crate::settings::Settings;
use ctx::{ver_key, Ctx, Found, Tool};
use serde::Serialize;
use std::collections::BTreeSet;
use sys::within;
pub use sys::Sys;

/// The ENV page's modules, in page order (`ENV_GROUPS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Lang,
    Pkg,
    Build,
    Vm,
    Ai,
    Db,
    Tools,
}

impl Group {
    pub const ALL: [Group; 7] = [Group::Lang, Group::Pkg, Group::Build, Group::Vm, Group::Ai, Group::Db, Group::Tools];
}

/// Where a path is in a drive's latest scan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvRef {
    pub drive_id: String,
    pub node_id: NodeId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVersion {
    pub label: String,
    pub version: Option<String>,
    pub path: String,
    pub bytes: Option<u64>,
    pub by: Option<String>,
    pub is_default: bool,
    pub old: bool,
    #[serde(rename = "ref")]
    pub node: Option<EnvRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvData {
    pub name: String,
    pub path: String,
    pub bytes: Option<u64>,
    #[serde(rename = "ref")]
    pub node: Option<EnvRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvTool {
    pub id: String,
    pub name: String,
    pub note: Option<String>,
    pub versions: Vec<EnvVersion>,
    pub data: Vec<EnvData>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvGroup {
    pub id: Group,
    pub tools: Vec<EnvTool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvUnknown {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    /// Unix ms, newest change inside.
    pub modified: i64,
    #[serde(rename = "ref")]
    pub node: EnvRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvReport {
    pub groups: Vec<EnvGroup>,
    pub unknown: Vec<EnvUnknown>,
    pub unscanned: Vec<String>,
    pub took_ms: u64,
}

/// One drive's latest scan.
pub struct DriveTree<'a> {
    /// `C:`
    pub drive_id: &'a str,
    pub letter: char,
    pub tree: &'a Tree,
    /// With the privacy marks of the settings (`clean::mark`).
    pub labels: &'a Labels,
}

/// A tool with no install is shown from this much data.
pub const MIN_DATA: u64 = 10 << 20;
/// An unrecognised folder is listed from this size.
pub const UNKNOWN_MIN: u64 = 500 << 20;

/// Every detector, in page order within each group.
fn detect(c: &Ctx, f: &mut Found) {
    lang::node(c, f);
    lang::python(c, f);
    lang::rust(c, f);
    lang::java(c, f);
    lang::dotnet(c, f);
    lang::go(c, f);
    apps::winget(c, f);
    apps::scoop(c, f);
    apps::choco(c, f);
    apps::visual_studio(c, f);
    apps::android(c, f);
    apps::jetbrains(c, f);
    apps::codes(c, f);
    apps::docker(c, f);
    apps::wsl(c, f);
    for e in table::TABLE {
        table::detect(c, f, e.id);
    }
}

/// The ENV page. `drives`: the latest scan of every scanned drive.
pub fn report(sys: &Sys, drives: &[DriveTree], clean_env: &clean::Env, settings: &Settings) -> EnvReport {
    let start = std::time::Instant::now();
    let c = Ctx { sys, drives };
    let mut f = Found::default();
    detect(&c, &mut f);
    let mut unscanned = BTreeSet::new();
    let mut tools: Vec<(Group, EnvTool)> = Vec::new();
    for t in std::mem::take(&mut f.tools) {
        let g = t.group;
        if let Some(t) = finish(&c, t, &settings.privacy, &mut unscanned) {
            tools.push((g, t));
        }
    }
    let groups = Group::ALL
        .iter()
        .map(|&g| EnvGroup { id: g, tools: tools.iter().filter(|(x, _)| *x == g).map(|(_, t)| t.clone()).collect() })
        .filter(|g| !g.tools.is_empty())
        .collect();
    let unknown = unknown::find(&c, &f.claims, clean_env, settings);
    EnvReport {
        groups,
        unknown,
        unscanned: unscanned.into_iter().collect(),
        took_ms: start.elapsed().as_millis() as u64,
    }
}

/// The index of the version `hit` (a folder something runs from) belongs to: the version folder holding
/// it, else the newest version inside it (a dotnet root holds its SDKs).
fn pick(versions: &[ctx::Ver], hit: &str) -> Option<usize> {
    let holding =
        (0..versions.len()).filter(|&i| within(hit, &versions[i].path)).max_by_key(|&i| versions[i].path.len());
    holding.or_else(|| newest((0..versions.len()).filter(|&i| within(&versions[i].path, hit)), versions))
}

fn newest(ids: impl Iterator<Item = usize>, versions: &[ctx::Ver]) -> Option<usize> {
    // first of the newest on ties
    ids.fold(None, |best: Option<usize>, i| match best {
        Some(b)
            if ver_key(versions[b].version.as_deref().unwrap_or(""))
                >= ver_key(versions[i].version.as_deref().unwrap_or("")) =>
        {
            Some(b)
        }
        _ => Some(i),
    })
}

/// A path's size and node in its drive's scan; `scanned` = the drive has a scan.
fn locate(c: &Ctx, path: &str) -> (Option<u64>, Option<EnvRef>, bool) {
    let Some(d) = c.drive_of(path) else { return (None, None, false) };
    let id = d.tree.find(path.get(3..).unwrap_or("")).filter(|&id| d.tree.is_live(id));
    match id {
        Some(id) => (Some(d.tree.node(id).alloc), Some(EnvRef { drive_id: d.drive_id.to_owned(), node_id: id }), true),
        None => (None, None, true),
    }
}

/// Bytes of `path` less the outermost of `inner` inside it (counted elsewhere).
fn net_bytes(c: &Ctx, path: &str, inner: &[&str]) -> (Option<u64>, Option<EnvRef>, bool) {
    let (bytes, node, scanned) = locate(c, path);
    let Some(b) = bytes else { return (bytes, node, scanned) };
    let nested: Vec<&str> =
        inner.iter().copied().filter(|p| !p.eq_ignore_ascii_case(path) && within(p, path)).collect();
    let outer = nested.iter().filter(|p| !nested.iter().any(|q| !q.eq_ignore_ascii_case(p) && within(p, q)));
    let less: u64 = outer.filter_map(|p| locate(c, p).0).sum();
    (Some(b.saturating_sub(less)), node, scanned)
}

fn finish(c: &Ctx, mut t: Tool, privacy: &[String], unscanned: &mut BTreeSet<String>) -> Option<EnvTool> {
    let private = |p: &str| privacy.iter().any(|q| within(p, q));
    t.versions.retain(|v| !private(&v.path));
    t.data.retain(|d| !private(&d.path));
    let mut seen = Vec::new();
    t.versions.retain(|v| {
        let k = v.path.to_lowercase();
        let new = !seen.contains(&k);
        seen.push(k);
        new
    });
    // no double counting: a data folder inside an install is the install's
    let vpaths: Vec<String> = t.versions.iter().map(|v| v.path.clone()).collect();
    t.data.retain(|d| !vpaths.iter().any(|v| within(&d.path, v)));
    let mut seen = Vec::new();
    t.data.retain(|d| {
        let k = d.path.to_lowercase();
        let new = !seen.contains(&k);
        seen.push(k);
        new
    });
    if t.versions.is_empty() && t.data.is_empty() {
        return None;
    }

    if !t.versions.is_empty() && !t.versions.iter().any(|v| v.default) {
        let i = c
            .path_hit(t.exes)
            .and_then(|h| pick(&t.versions, &h))
            .or_else(|| t.setting.as_deref().and_then(|s| pick(&t.versions, s)))
            .or_else(|| newest(0..t.versions.len(), &t.versions));
        if let Some(i) = i {
            t.versions[i].default = true;
        }
    }
    if t.managers_note {
        let mut by: Vec<&str> = t.versions.iter().filter_map(|v| v.by.as_deref()).collect();
        by.sort_unstable();
        by.dedup();
        if by.len() >= 2 {
            t.note = Some(format!("{}个管理器", apps::count_word(by.len())));
        }
    }

    let today = c.sys.today();
    let vrefs: Vec<&str> = vpaths.iter().map(String::as_str).collect();
    let mut versions: Vec<EnvVersion> = t
        .versions
        .iter()
        .map(|v| {
            let (bytes, node, scanned) = net_bytes(c, &v.path, &vrefs);
            if !scanned {
                unscanned.insert(drive_id(&v.path));
            }
            let old = !v.default && v.version.as_deref().is_some_and(|x| eol::is_past(t.id, x, today));
            EnvVersion {
                label: v.label.clone(),
                version: v.version.clone(),
                path: v.path.clone(),
                bytes,
                by: v.by.clone(),
                is_default: v.default,
                old,
                node,
            }
        })
        .collect();
    let mut data: Vec<EnvData> = Vec::new();
    for d in &t.data {
        let (bytes, node, scanned) = net_bytes(c, &d.path, &vrefs);
        if bytes == Some(0) {
            continue;
        }
        if !scanned {
            unscanned.insert(drive_id(&d.path));
        }
        data.push(EnvData { name: d.name.clone(), path: d.path.clone(), bytes, node });
    }
    if versions.is_empty() {
        if data.is_empty() {
            return None;
        }
        let known = data.iter().all(|d| d.bytes.is_some());
        if t.min_data && known && data.iter().filter_map(|d| d.bytes).sum::<u64>() < MIN_DATA {
            return None;
        }
    }
    // the default first, then newest first; data largest first (unknown sizes last)
    versions.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| ver_key(b.version.as_deref().unwrap_or("")).cmp(&ver_key(a.version.as_deref().unwrap_or(""))))
    });
    data.sort_by(|a, b| b.bytes.map(|x| x as i128).unwrap_or(-1).cmp(&a.bytes.map(|x| x as i128).unwrap_or(-1)));
    Some(EnvTool { id: t.id.to_owned(), name: t.name, note: t.note, versions, data })
}

/// `C:\x` → `C:`.
fn drive_id(p: &str) -> String {
    p.get(..2).unwrap_or(p).to_ascii_uppercase()
}

#[cfg(test)]
mod tests;
