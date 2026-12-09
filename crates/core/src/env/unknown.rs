//! Big folders nobody recognises (for the Agent to work out): the user folder's dot-folders, each folder
//! one level under `AppData\Local`, `Roaming`, `LocalLow`, and the system drive's own root folders. A
//! folder's size here is what is left after taking out what something claims inside it: the ENV page's
//! tools, one-click cleaning (items, rule places, the apps' folders), the lists' places, protected and
//! privacy folders, and Windows' own places below.

use super::ctx::Ctx;
use super::{EnvRef, EnvUnknown, UNKNOWN_MIN};
use crate::clean::rules::{Base, Find, RULES};
use crate::clean::{self, expand, find_below, Scope};
use crate::scan::query::filetime_ms;
use crate::scan::tree::NodeId;
use crate::settings::Settings;
use std::collections::HashSet;

/// Known places that are neither a tool nor something to clean.
const KNOWN: &[&str] = &[
    "%LOCALAPPDATA%\\Packages",
    "%LOCALAPPDATA%\\Programs",
    "%LOCALAPPDATA%\\Microsoft",
    "%LOCALAPPDATA%\\D3DSCache",
    "%LOCALAPPDATA%\\Temp",
    "%LOCALAPPDATA%\\CrashDumps",
    "%LOCALAPPDATA%\\ConnectedDevicesPlatform",
    "%LOCALAPPDATA%\\Comms",
    "%LOCALAPPDATA%\\PackageManagement",
    "%LOCALAPPDATA%\\Publishers",
    "%APPDATA%\\Microsoft",
    "~\\AppData\\LocalLow\\Microsoft",
    "~\\OneDrive*",
];

/// Root folders of the system drive that are Windows' own.
const ROOT_SKIP: &[&str] = &[
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "Users",
    "System Volume Information",
    "Recovery",
    "PerfLogs",
    "Boot",
    "Config.Msi",
    "Documents and Settings",
    "MSOCache",
    "Windows.old",
    "OneDriveTemp",
    "inetpub",
];

pub(crate) fn find(c: &Ctx, claims: &[String], clean_env: &clean::Env, settings: &Settings) -> Vec<EnvUnknown> {
    let mut out = Vec::new();
    for d in c.drives {
        let (tree, labels) = (d.tree, d.labels);
        if tree.is_empty() {
            continue;
        }
        let scope = Scope { letter: d.letter, env: clean_env, settings, agent: &[] };
        let mut claimed: HashSet<NodeId> = HashSet::new();
        let on_drive = |full: &str, claimed: &mut HashSet<NodeId>| {
            let Some(rel) = crate::protect::rel_on_drive(full, &d.letter.to_string()) else { return };
            let mut ids = Vec::new();
            expand(tree, labels, 0, &rel, &mut ids);
            claimed.extend(ids);
        };
        let known = KNOWN.iter().flat_map(|k| c.expand(k));
        for p in claims
            .iter()
            .cloned()
            .chain(c.sys.known().iter().cloned())
            .chain(settings.privacy.iter().cloned())
            .chain(known)
        {
            on_drive(&p, &mut claimed);
        }
        for rule in RULES {
            let Find::Paths { base, paths, show, .. } = rule.find else { continue };
            let start = match base {
                Base::Profile => scope.profile().and_then(|p| find_below(tree, 0, p)),
                Base::System => scope.is_system().then_some(0),
                Base::Drive => Some(0),
            };
            let Some(start) = start else { continue };
            let mut ids = Vec::new();
            for p in paths {
                expand(tree, labels, start, p, &mut ids);
            }
            claimed.extend(ids);
            claimed.extend(show.and_then(|s| find_below(tree, start, s)));
        }
        for f in clean::find(tree, labels, &scope) {
            claimed.extend(f.targets.iter().copied());
            claimed.insert(f.node);
        }
        let profile = scope.profile().and_then(|p| find_below(tree, 0, p));
        if let Some(p) = profile {
            for dir in clean::lists::PACK_DIRS {
                let mut ids = Vec::new();
                expand(tree, labels, p, dir, &mut ids);
                claimed.extend(ids);
            }
        }
        claimed.remove(&0);

        // candidates
        let dirs = |id: NodeId| tree.children(id).iter().copied().filter(|&k| tree.is_live(k) && tree.node(k).is_dir);
        let mut cands: Vec<NodeId> = Vec::new();
        if let Some(p) = profile {
            cands.extend(dirs(p).filter(|&k| tree.name(k).starts_with('.')));
            for sub in ["Local", "Roaming", "LocalLow"] {
                if let Some(a) = find_below(tree, p, &format!("AppData\\{sub}")) {
                    cands.extend(dirs(a));
                }
            }
        }
        if scope.is_system() {
            cands.extend(dirs(0).filter(|&k| {
                let n = tree.name(k);
                !n.starts_with('$') && !ROOT_SKIP.iter().any(|s| s.eq_ignore_ascii_case(n))
            }));
        }
        let cand_set: HashSet<NodeId> = cands.iter().copied().collect();

        // claimed bytes inside each candidate (outermost claims only)
        let mut inside: std::collections::HashMap<NodeId, u64> = Default::default();
        for &n in &claimed {
            let mut cur = n;
            let mut owner = None;
            while cur != 0 {
                cur = tree.node(cur).parent;
                if claimed.contains(&cur) {
                    owner = None;
                    break;
                }
                if owner.is_none() && cand_set.contains(&cur) {
                    owner = Some(cur);
                }
            }
            if let Some(o) = owner {
                *inside.entry(o).or_default() += tree.node(n).alloc;
            }
        }
        let under_claim = |id: NodeId| {
            let mut cur = id;
            loop {
                if claimed.contains(&cur) {
                    return true;
                }
                if cur == 0 {
                    return false;
                }
                cur = tree.node(cur).parent;
            }
        };
        for k in cands {
            if labels.lock(k) || labels.private(k) || under_claim(k) {
                continue;
            }
            let bytes = tree.node(k).alloc.saturating_sub(inside.get(&k).copied().unwrap_or(0));
            if bytes < UNKNOWN_MIN {
                continue;
            }
            out.push(EnvUnknown {
                name: tree.name(k).to_owned(),
                path: crate::scan::engine::full_path(d.letter, &tree.path(k)),
                bytes,
                modified: newest(tree, k),
                node: EnvRef { drive_id: d.drive_id.to_owned(), node_id: k },
            });
        }
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    out
}

/// Unix ms of the newest file below `id` (the folder's own time if it holds none).
fn newest(tree: &crate::scan::tree::Tree, id: NodeId) -> i64 {
    let mut best = 0;
    let mut stack = vec![id];
    while let Some(x) = stack.pop() {
        for &k in tree.children(x) {
            let n = tree.node(k);
            if n.is_dir {
                stack.push(k);
            } else {
                best = best.max(n.modified);
            }
        }
    }
    filetime_ms(if best > 0 { best } else { tree.node(id).modified })
}
