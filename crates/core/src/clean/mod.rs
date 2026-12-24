//! CLEAN (Phase 5): one-click cleaning, the lists (big files, installers, system items), duplicates.
//! Everything starts from a drive's scanned tree and its labels; the page passes ids only.
//!
//! ```text
//! rules   the one table of what one-click cleaning knows (proj / dl / app / sys)
//! find    rules → items found in a tree (`Found`); protected, private and empty ones left out
//! mark    the labels' privacy / auto / ask marks (Row.clean, the map's CLEAN colours)
//! inuse   who holds an item now (process snapshot)
//! run     clean_run: re-check, delete for good, prune the tree
//! slim    SLIM: DISM on the component store (WinSxS)
//! lists   BIG / INSTALLERS / SYSTEM
//! leftovers  LEFTOVERS: app folders nothing installed refers to
//! dupes   duplicate files (size → head + tail → whole file)
//! ```

pub mod dupes;
pub mod inuse;
pub mod leftovers;
pub mod lists;
pub mod rules;
pub mod run;
pub mod slim;

use crate::mode::Mode;
use crate::scan::labels::{Cat, CleanMark, Labels};
use crate::scan::query::filetime_ms;
use crate::scan::tree::{NodeId, Tree};
use crate::settings::Settings;
use inuse::Snapshot;
use rules::{name_matches, Age, Base, Find, Group, How, Marker, Rule, NO_DESCEND, PROJECT_MARKERS, RULES};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const DAY_MS: i64 = 86_400_000;

/// Where the user's things are, and what "now" is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Env {
    /// The user profile: its drive and its path below that drive's root (`Users\me`).
    pub profile: Option<(char, String)>,
    /// The Windows drive (admin rules, `pagefile.sys` …).
    pub system: Option<char>,
    /// Unix ms the ages (idle days, `old`) count from. Sandbox: the spec's fixed "today".
    pub now_ms: i64,
    /// Lower-case file names of the packages Windows Installer has on record; none: unknown (then no
    /// `Windows\Installer` file counts as orphaned).
    pub msi: Option<Arc<HashSet<String>>>,
}

/// The packages Windows Installer has on record now (the registry; the sandbox's table).
pub fn msi_known(mode: Mode) -> Option<Arc<HashSet<String>>> {
    let names = match mode {
        Mode::Sandbox => Some(crate::sandbox::spec::MSI_KNOWN.iter().map(|s| (*s).to_owned()).collect()),
        Mode::Real => crate::env::sys::Sys::msi_packages(),
    };
    names.filter(|n: &Vec<String>| !n.is_empty()).map(|n| Arc::new(n.into_iter().collect()))
}

impl Env {
    pub fn for_mode(mode: Mode) -> Env {
        match mode {
            Mode::Sandbox => {
                let profile = Some(('C', r"Users\me".into()));
                Env { profile, system: Some('C'), now_ms: crate::sandbox::today_ms(), msi: msi_known(mode) }
            }
            Mode::Real => {
                Env { msi: msi_known(mode), ..Env::from_vars(|k| std::env::var(k).ok(), crate::scan::engine::now_ms()) }
            }
        }
    }

    /// From `USERPROFILE` and `SystemDrive` (or `SystemRoot`); nothing known of Windows Installer.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>, now_ms: i64) -> Env {
        let profile = var("USERPROFILE")
            .and_then(|p| crate::settings::normalize_folder(&p))
            .and_then(|p| Some((p.chars().next()?, p.get(3..)?.to_owned())))
            .filter(|(_, rel)| !rel.is_empty());
        let system = var("SystemDrive")
            .or_else(|| var("SystemRoot"))
            .and_then(|s| s.chars().next())
            .filter(char::is_ascii_alphabetic)
            .map(|c| c.to_ascii_uppercase());
        Env { profile, system, now_ms, msi: None }
    }
}

/// An Agent rule as one-click cleaning uses it (`rules::agent_rule`).
#[derive(Clone, Copy, Debug)]
pub struct AgentClean {
    pub rule: &'static Rule,
    pub default_on: bool,
}

/// One drive's view: which rules apply here and with which settings.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub letter: char,
    pub env: &'a Env,
    pub settings: &'a Settings,
    /// The Agent's rules (group `agent`), after the table's.
    pub agent: &'a [AgentClean],
}

impl Scope<'_> {
    /// The profile's path on this drive (`Users\me`), if the profile is on it.
    pub fn profile(&self) -> Option<&str> {
        self.env.profile.as_ref().filter(|(l, _)| l.eq_ignore_ascii_case(&self.letter)).map(|(_, r)| r.as_str())
    }

    pub fn is_system(&self) -> bool {
        self.env.system.is_some_and(|s| s.eq_ignore_ascii_case(&self.letter))
    }

    /// The privacy folders on this drive, relative to its root (`""` = the whole drive).
    pub fn privacy_rels(&self) -> Vec<String> {
        self.settings.privacy.iter().filter_map(|p| crate::protect::rel_on_drive(p, &self.letter.to_string())).collect()
    }

    pub fn skipped(&self, rule: &Rule) -> bool {
        self.settings.skip_rules.iter().any(|s| s == rule.id)
    }

    /// The table's rules, then the Agent's.
    pub fn rules(&self) -> impl Iterator<Item = &'static Rule> + '_ {
        RULES.iter().chain(self.agent.iter().map(|a| a.rule))
    }
}

/// What a rule found in one tree: one future `CleanItem`.
#[derive(Clone, Debug)]
pub struct Found {
    pub rule: &'static Rule,
    /// What cleaning deletes (all of them, or their contents: `how`).
    pub targets: Vec<NodeId>,
    pub how: How,
    /// The node the item shows (`CleanItem.nodeId`, `path`).
    pub node: NodeId,
    /// Proj items: the folder holding the project's marker.
    pub project: Option<NodeId>,
    /// Allocated bytes of the targets.
    pub bytes: u64,
    pub idle_days: Option<u32>,
}

impl Found {
    /// `CleanItem.id`: `${rule}:${nodeId}`.
    pub fn id(&self) -> String {
        format!("{}:{}", self.rule.id, self.node)
    }
}

/// A child of `id` by name (ASCII-case-insensitive, no globs).
fn child(tree: &Tree, id: NodeId, name: &str) -> Option<NodeId> {
    tree.children(id).iter().copied().find(|&c| tree.name(c).eq_ignore_ascii_case(name))
}

/// The node at `rel` below `start` (exact names).
pub(crate) fn find_below(tree: &Tree, start: NodeId, rel: &str) -> Option<NodeId> {
    rel.split('\\').filter(|s| !s.is_empty()).try_fold(start, |n, s| child(tree, n, s))
}

/// Every node at `pattern` (segments may hold one `*`) below `start`; never below a privacy folder.
pub(crate) fn expand(tree: &Tree, labels: &Labels, start: NodeId, pattern: &str, out: &mut Vec<NodeId>) {
    let mut cur = vec![start];
    for seg in pattern.split('\\').filter(|s| !s.is_empty()) {
        let mut next = Vec::new();
        for &n in &cur {
            if labels.private(n) {
                continue;
            }
            next.extend(tree.children(n).iter().copied().filter(|&c| name_matches(seg, tree.name(c))));
        }
        cur = next;
    }
    out.extend(cur);
}

/// Nothing at or below `id` (folders' own times count) changed for `days` before `now_ms`.
fn untouched(tree: &Tree, id: NodeId, now_ms: i64, days: u32) -> bool {
    let mut stack = vec![id];
    while let Some(x) = stack.pop() {
        if now_ms - filetime_ms(tree.node(x).modified) < i64::from(days) * DAY_MS {
            return false;
        }
        stack.extend_from_slice(tree.children(x));
    }
    true
}

/// Whether one of `set` is a proper ancestor of `id`.
fn is_below(tree: &Tree, id: NodeId, set: &HashSet<NodeId>) -> bool {
    let mut cur = id;
    while cur != 0 {
        cur = tree.node(cur).parent;
        if set.contains(&cur) {
            return true;
        }
    }
    false
}

/// Every item the rules find in `tree` (skipped rules included; `clean_items` leaves them out).
/// Left out: removed, private or private-holding targets, protected ones (unless the rule is admin or
/// made for a protected place), empty items.
pub fn find(tree: &Tree, labels: &Labels, scope: &Scope) -> Vec<Found> {
    let mut out = Vec::new();
    if tree.is_empty() || labels.private(0) {
        return out;
    }
    for rule in scope.rules() {
        let (base, paths, show): (Base, &[&str], _) = match rule.find {
            Find::Paths { base, paths, show, .. } => (base, paths, show),
            Find::InstallerOrphans if scope.env.msi.is_some() => (Base::System, &[rules::INSTALLER_DIR], None),
            _ => continue,
        };
        let how = rules::how(rule);
        let start = match base {
            Base::Profile => scope.profile().and_then(|p| find_below(tree, 0, p)),
            Base::System => scope.is_system().then_some(0),
            Base::Drive => Some(0),
        };
        let Some(start) = start else { continue };
        let mut targets = Vec::new();
        for p in paths {
            expand(tree, labels, start, p, &mut targets);
        }
        targets.sort_unstable();
        targets.dedup();
        match rule.age {
            Age::Any => {}
            Age::All(days) => targets.retain(|&t| untouched(tree, t, scope.env.now_ms, days)),
            Age::Each(days) => {
                // the places' entries (a place that is a file is its own), never through a privacy folder
                let places = std::mem::take(&mut targets);
                for p in places.into_iter().filter(|&p| !labels.private(p)) {
                    if tree.node(p).is_dir {
                        targets.extend_from_slice(tree.children(p));
                    } else {
                        targets.push(p);
                    }
                }
                targets.retain(|&t| untouched(tree, t, scope.env.now_ms, days));
            }
        }
        if let (Find::InstallerOrphans, Some(msi)) = (rule.find, &scope.env.msi) {
            targets.retain(|&t| {
                let name = tree.name(t);
                !tree.node(t).is_dir && rules::is_package(name) && !msi.contains(&name.to_lowercase())
            });
        }
        targets.retain(|&t| {
            let n = tree.node(t);
            tree.is_live(t)
                && (how == How::Whole || n.is_dir)
                && !labels.private(t)
                && !labels.holds_private(t)
                && (!labels.lock(t) || rule.admin || rule.in_protected)
        });
        let set: HashSet<NodeId> = targets.iter().copied().collect();
        targets.retain(|&t| !is_below(tree, t, &set));
        let bytes: u64 = targets.iter().map(|&t| tree.node(t).alloc).sum();
        if bytes == 0 {
            continue;
        }
        let largest = *targets.iter().max_by_key(|&&t| (tree.node(t).alloc, std::cmp::Reverse(t))).expect("non-empty");
        let node =
            show.and_then(|s| find_below(tree, start, s)).filter(|&n| !labels.private(n)).unwrap_or(match rule.age {
                // entry by entry: the place they are in
                Age::Each(_) => tree.node(largest).parent,
                _ if tree.node(largest).is_dir => largest,
                _ => tree.node(largest).parent,
            });
        out.push(Found { rule, targets, how, node, project: None, bytes, idle_days: None });
    }
    find_projects(tree, labels, scope, &mut out);
    find_squirrel(tree, labels, scope, &mut out);
    out
}

/// `app-1.2.3` → its version numbers; not an `app-` folder → none.
fn app_version(name: &str) -> Option<Vec<u64>> {
    let v = name.get(..4).filter(|p| p.eq_ignore_ascii_case("app-")).map(|_| &name[4..])?;
    v.split('.').map(|x| x.parse().ok()).collect::<Option<Vec<u64>>>().filter(|v| !v.is_empty())
}

/// Squirrel apps below `AppData\Local`: every `app-<version>` but the newest, and `packages\*.nupkg`.
fn find_squirrel(tree: &Tree, labels: &Labels, scope: &Scope, out: &mut Vec<Found>) {
    let Some(rule) = scope.rules().find(|r| matches!(r.find, Find::Squirrel)) else { return };
    let Some(local) =
        scope.profile().and_then(|p| find_below(tree, 0, p)).and_then(|h| find_below(tree, h, r"AppData\Local"))
    else {
        return;
    };
    for &app in tree.children(local) {
        if !tree.node(app).is_dir || labels.private(app) || labels.lock(app) || labels.holds_private(app) {
            continue;
        }
        if child(tree, app, "Update.exe").is_none_or(|u| tree.node(u).is_dir) {
            continue;
        }
        let mut versions: Vec<(Vec<u64>, NodeId)> = tree
            .children(app)
            .iter()
            .filter(|&&c| tree.node(c).is_dir)
            .filter_map(|&c| app_version(tree.name(c)).map(|v| (v, c)))
            .collect();
        versions.sort();
        versions.pop(); // the newest stays
        let mut targets: Vec<NodeId> = versions.into_iter().map(|(_, c)| c).collect();
        if let Some(pk) = child(tree, app, "packages") {
            targets.extend(
                tree.children(pk)
                    .iter()
                    .copied()
                    .filter(|&c| !tree.node(c).is_dir && name_matches("*.nupkg", tree.name(c))),
            );
        }
        targets.retain(|&t| tree.is_live(t) && !labels.private(t) && !labels.lock(t));
        let bytes: u64 = targets.iter().map(|&t| tree.node(t).alloc).sum();
        if bytes == 0 {
            continue;
        }
        out.push(Found { rule, targets, how: How::Whole, node: app, project: Some(app), bytes, idle_days: None });
    }
}

fn any_match(pats: &[&str], names: &[&str]) -> bool {
    names.iter().any(|n| pats.iter().any(|p| name_matches(p, n)))
}

/// Proj rules: one walk over the owner's folders (not `Users\*\AppData`, not app / system / cache places,
/// not into dependency folders), projects tracked on the way down.
fn find_projects(tree: &Tree, labels: &Labels, scope: &Scope, out: &mut Vec<Found>) {
    let first = out.len();
    let proj_rules: Vec<&'static Rule> = RULES.iter().filter(|r| r.group == Group::Proj).collect();
    // (rule id, project) → index in `out`, for merging rules
    let mut merged: HashMap<(&str, NodeId), usize> = HashMap::new();
    let mut stack: Vec<(NodeId, Option<NodeId>, u32)> = vec![(0, None, 0)];
    let mut names: Vec<&str> = Vec::new();
    while let Some((dir, project, depth)) = stack.pop() {
        let kids = tree.children(dir);
        names.clear();
        names.extend(kids.iter().map(|&c| tree.name(c)));
        let project = if any_match(PROJECT_MARKERS, &names) { Some(dir) } else { project };
        let in_user = depth == 2 && {
            let p = tree.node(dir).parent;
            tree.node(p).parent == 0 && p != 0 && tree.name(p).eq_ignore_ascii_case("Users")
        };
        for &c in kids {
            let n = tree.node(c);
            if !n.is_dir || labels.private(c) {
                continue;
            }
            let name = tree.name(c);
            let hit = proj_rules.iter().copied().find(|r| {
                let Find::Proj { names: rn, marker, .. } = r.find else { return false };
                rn.iter().any(|x| x.eq_ignore_ascii_case(name))
                    && match marker {
                        Marker::Sibling(p) => any_match(p, &names),
                        Marker::Inside(p) => {
                            tree.children(c).iter().any(|&k| p.iter().any(|x| name_matches(x, tree.name(k))))
                        }
                        Marker::InProject(p) => project.is_some() && any_match(p, &names),
                    }
            });
            if let Some(rule) = hit {
                let Find::Proj { marker, merge, .. } = rule.find else { unreachable!() };
                let owner = match marker {
                    Marker::InProject(_) => project.unwrap_or(dir),
                    _ => dir,
                };
                if n.alloc > 0 && !labels.lock(c) && !labels.holds_private(c) {
                    let slot = merge.then(|| merged.get(&(rule.id, owner)).copied()).flatten();
                    match slot {
                        Some(i) => {
                            let f = &mut out[i];
                            f.targets.push(c);
                            f.bytes += n.alloc;
                            if n.alloc > tree.node(f.node).alloc {
                                f.node = c;
                            }
                        }
                        None => {
                            if merge {
                                merged.insert((rule.id, owner), out.len());
                            }
                            out.push(Found {
                                rule,
                                targets: vec![c],
                                how: How::Whole,
                                node: c,
                                project: Some(owner),
                                bytes: n.alloc,
                                idle_days: None,
                            });
                        }
                    }
                }
                continue;
            }
            if NO_DESCEND.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                continue;
            }
            if in_user && name.eq_ignore_ascii_case("AppData") {
                continue;
            }
            if matches!(labels.cat(c), Cat::App | Cat::Sys | Cat::Cache) {
                continue;
            }
            stack.push((c, project, depth + 1));
        }
    }

    // idle days: the newest file of each project outside its items and tool folders
    let skip: HashSet<NodeId> = out[first..].iter().flat_map(|f| f.targets.iter().copied()).collect();
    let mut idle: HashMap<NodeId, Option<u32>> = HashMap::new();
    for f in &mut out[first..] {
        let p = f.project.expect("proj items have a project");
        f.idle_days = *idle.entry(p).or_insert_with(|| {
            let newest = newest_file(tree, labels, p, &skip);
            let t = if newest > 0 { newest } else { tree.node(p).modified };
            let ms = filetime_ms(t);
            (ms > 0).then(|| ((scope.env.now_ms - ms).max(0) / DAY_MS) as u32)
        });
    }
}

/// The newest `modified` (FILETIME) of the files below `p`, not counting `skip` subtrees and tool folders.
fn newest_file(tree: &Tree, labels: &Labels, p: NodeId, skip: &HashSet<NodeId>) -> u64 {
    let mut best = 0;
    let mut stack = vec![p];
    while let Some(x) = stack.pop() {
        for &c in tree.children(x) {
            let n = tree.node(c);
            if skip.contains(&c) || labels.private(c) {
                continue;
            }
            if n.is_dir {
                if !NO_DESCEND.iter().any(|x| x.eq_ignore_ascii_case(tree.name(c))) {
                    stack.push(c);
                }
            } else {
                best = best.max(n.modified);
            }
        }
    }
    best
}

/// Sets the labels' privacy and clean marks for `scope`'s settings. Auto: inside an item of a rule in
/// one-click cleaning; ask: admin items off by default, system items, big files, installers / archives. Returns what
/// the rules found (all rules).
pub fn mark(tree: &Tree, labels: &mut Labels, scope: &Scope) -> Vec<Found> {
    labels.clear_marks();
    labels.mark_private(tree, &scope.privacy_rels());
    let found = find(tree, labels, scope);
    for f in &found {
        let mark = if scope.skipped(f.rule) {
            continue;
        } else if f.rule.admin && !f.rule.default_on {
            CleanMark::Ask
        } else {
            CleanMark::Auto
        };
        for &t in &f.targets {
            labels.mark_tree(tree, t, mark);
        }
    }
    for s in lists::system_nodes(tree, labels, scope) {
        labels.mark_tree(tree, s.1, CleanMark::Ask);
    }
    for id in lists::big_files(tree, labels, scope.settings.big_min_bytes) {
        labels.mark_tree(tree, id, CleanMark::Ask);
    }
    for id in lists::pack_files(tree, labels, scope) {
        labels.mark_tree(tree, id, CleanMark::Ask);
    }
    found
}

/// One thing one-click cleaning would delete (`CleanItem`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanItem {
    pub id: String,
    pub rule: String,
    pub group: Group,
    /// Rule name, or the project's folder name for proj items.
    pub name: String,
    /// Proj items: what is deleted inside the project (`target`); else none.
    pub item: Option<String>,
    pub drive_id: String,
    pub node_id: NodeId,
    pub path: String,
    pub bytes: u64,
    pub idle_days: Option<u32>,
    pub default_on: bool,
    pub in_use: Option<String>,
    pub admin: bool,
    /// Why it is this big and what stops it ([`rules::note`]).
    pub note: Option<&'static str>,
}

/// The project's full path (what a process mentioning it holds).
pub fn project_path(tree: &Tree, letter: char, f: &Found) -> Option<String> {
    f.project.map(|p| crate::scan::engine::full_path(letter, &tree.path(p)))
}

/// Who holds `f` now (none for admin and system items).
pub fn holder(tree: &Tree, letter: char, f: &Found, snap: &Snapshot) -> Option<String> {
    if f.rule.admin {
        return None;
    }
    snap.holder(f.rule, project_path(tree, letter, f).as_deref())
}

/// The page's items: skipped rules left out; group order, then largest first.
pub fn items(tree: &Tree, scope: &Scope, drive_id: &str, found: &[Found], snap: &Snapshot) -> Vec<CleanItem> {
    let mut out: Vec<CleanItem> = found
        .iter()
        .filter(|f| !scope.skipped(f.rule))
        .map(|f| {
            let proj = f.rule.group == Group::Proj;
            let item = proj.then(|| match f.rule.find {
                Find::Proj { merge: true, .. } => f.rule.name.to_owned(),
                _ => tree.name(f.targets[0]).to_owned(),
            });
            let name = match f.project {
                Some(p) if proj => tree.name(p).to_owned(),
                Some(p) if matches!(f.rule.find, Find::Squirrel) => format!("{} {}", tree.name(p), f.rule.name),
                _ => f.rule.name.to_owned(),
            };
            let default_on = match f.rule.group {
                Group::Dl => true,
                Group::Proj => f.idle_days.is_some_and(|d| d >= scope.settings.idle_days),
                Group::Agent => scope.agent.iter().any(|a| std::ptr::eq(a.rule, f.rule) && a.default_on),
                _ => f.rule.default_on,
            };
            CleanItem {
                id: f.id(),
                rule: f.rule.id.to_owned(),
                group: f.rule.group,
                name,
                item,
                drive_id: drive_id.to_owned(),
                node_id: f.node,
                path: crate::scan::engine::full_path(scope.letter, &tree.path(f.node)),
                bytes: f.bytes,
                idle_days: f.idle_days,
                default_on,
                in_use: holder(tree, scope.letter, f, snap),
                admin: f.rule.admin,
                note: rules::note(f.rule.id, f.bytes),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let g = |x: &CleanItem| Group::ALL.iter().position(|&g| g == x.group);
        g(a).cmp(&g(b)).then(b.bytes.cmp(&a.bytes)).then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[cfg(test)]
mod tests;
