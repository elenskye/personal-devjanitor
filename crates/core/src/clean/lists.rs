//! The lists the owner picks from (`list_big`, `list_packs`) and the size-only system items
//! (`list_system`). Files of the drive's latest scan; privacy folders never looked into.

use super::{expand, find_below, rules::name_matches, Scope, DAY_MS};
use crate::scan::engine::full_path;
use crate::scan::labels::{ext_of, Labels};
use crate::scan::query::{row, Row};
use crate::scan::tree::{NodeId, Tree};
use serde::Serialize;
use std::collections::HashSet;

/// A file of the BIG / INSTALLERS lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRow {
    #[serde(flatten)]
    pub row: Row,
    pub path: String,
    pub drive_id: String,
    /// Unchanged for at least `bigOldDays`.
    pub old: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListResult {
    pub total: u64,
    pub total_bytes: u64,
    pub rows: Vec<ListRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SystemKind {
    Pagefile,
    Hiberfil,
    Swapfile,
    Winsxs,
    Restore,
    WindowsOld,
    Wsl,
    Docker,
    /// `Windows\Installer` packages and patches Windows Installer no longer knows.
    InstallerOrphans,
    /// Dell SupportAssist's system snapshots.
    DellSnapshots,
    /// `Users\Public\Documents\Downloaded Installations`: installers vendor tools unpacked.
    DownloadedInstallations,
}

impl SystemKind {
    pub fn name(self) -> &'static str {
        match self {
            SystemKind::Pagefile => "pagefile.sys",
            SystemKind::Hiberfil => "hiberfil.sys",
            SystemKind::Swapfile => "swapfile.sys",
            SystemKind::Winsxs => "WinSxS",
            SystemKind::Restore => "还原点",
            SystemKind::WindowsOld => "Windows.old",
            SystemKind::Wsl => "WSL 虚拟磁盘",
            SystemKind::Docker => "Docker 虚拟磁盘",
            SystemKind::InstallerOrphans => "没人用的安装包",
            SystemKind::DellSnapshots => "Dell SupportAssist 快照",
            SystemKind::DownloadedInstallations => "下载的安装文件",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemItem {
    pub kind: SystemKind,
    pub name: &'static str,
    pub path: String,
    pub bytes: u64,
    pub drive_id: String,
    pub node_id: Option<NodeId>,
}

/// Installer and archive extensions (INSTALLERS).
pub const PACK_EXTS: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "appx",
    "appxbundle",
    "iso",
    "img",
    "zip",
    "7z",
    "rar",
    "tar",
    "gz",
    "tgz",
    "xz",
    "zst",
    "bz2",
    "cab",
    "dmg",
];

/// Folders below the profile INSTALLERS looks in.
pub(crate) const PACK_DIRS: &[&str] = &["Downloads", "Desktop", r"OneDrive*\Desktop"];

/// Live nodes of the drive, privacy folders' insides excluded.
fn live_files<'a>(tree: &'a Tree, labels: &'a Labels) -> impl Iterator<Item = NodeId> + 'a {
    let labels_ok = move |id: NodeId| !labels.private(id);
    tree.ids().filter(move |&id| tree.is_live(id) && !tree.node(id).is_dir && !tree.node(id).link_dup && labels_ok(id))
}

/// Files of at least `min` allocated bytes.
pub fn big_files(tree: &Tree, labels: &Labels, min: u64) -> Vec<NodeId> {
    live_files(tree, labels).filter(|&id| tree.node(id).alloc >= min).collect()
}

/// Installers and archives under the profile's Downloads and Desktop (OneDrive's Desktop too).
pub fn pack_files(tree: &Tree, labels: &Labels, scope: &Scope) -> Vec<NodeId> {
    let Some(start) = scope.profile().and_then(|p| find_below(tree, 0, p)) else { return Vec::new() };
    let mut roots = Vec::new();
    for d in PACK_DIRS {
        expand(tree, labels, start, d, &mut roots);
    }
    roots.sort_unstable();
    roots.dedup();
    let mut out = Vec::new();
    let mut stack = roots;
    while let Some(x) = stack.pop() {
        if labels.private(x) {
            continue;
        }
        let n = tree.node(x);
        if n.is_dir {
            stack.extend_from_slice(tree.children(x));
        } else if !n.link_dup
            && ext_of(tree.name(x)).is_some_and(|e| PACK_EXTS.iter().any(|p| p.eq_ignore_ascii_case(e)))
        {
            out.push(x);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// (kind, node) of every system item on the drive that exists.
pub fn system_nodes(tree: &Tree, labels: &Labels, scope: &Scope) -> Vec<(SystemKind, NodeId)> {
    let mut out = Vec::new();
    let at = |kind, rel: &str, out: &mut Vec<(SystemKind, NodeId)>| {
        if let Some(n) = find_below(tree, 0, rel) {
            out.push((kind, n));
        }
    };
    at(SystemKind::Pagefile, "pagefile.sys", &mut out);
    at(SystemKind::Hiberfil, "hiberfil.sys", &mut out);
    at(SystemKind::Swapfile, "swapfile.sys", &mut out);
    at(SystemKind::Winsxs, r"Windows\WinSxS", &mut out);
    at(SystemKind::Restore, "System Volume Information", &mut out);
    at(SystemKind::WindowsOld, "Windows.old", &mut out);
    if scope.is_system() {
        at(SystemKind::DellSnapshots, r"ProgramData\Dell\SARemediation\SystemRepair\Snapshots", &mut out);
        at(SystemKind::DownloadedInstallations, r"Users\Public\Documents\Downloaded Installations", &mut out);
    }
    if let Some(home) = scope.profile().and_then(|p| find_below(tree, 0, p)) {
        let mut wsl = Vec::new();
        for p in [r"AppData\Local\Packages\*\LocalState\*.vhdx", r"AppData\Local\Packages\*\*.vhdx"] {
            expand(tree, labels, home, p, &mut wsl);
        }
        out.extend(wsl.into_iter().map(|n| (SystemKind::Wsl, n)));
        // Docker: any .vhdx below its wsl folder
        if let Some(docker) = find_below(tree, home, r"AppData\Local\Docker\wsl") {
            let mut stack = vec![docker];
            while let Some(x) = stack.pop() {
                for &c in tree.children(x) {
                    if tree.node(c).is_dir {
                        stack.push(c);
                    } else if name_matches("*.vhdx", tree.name(c)) {
                        out.push((SystemKind::Docker, c));
                    }
                }
            }
        }
    }
    out.retain(|&(_, n)| tree.is_live(n) && !labels.private(n));
    let mut seen = HashSet::new();
    out.retain(|&(_, n)| seen.insert(n));
    out
}

fn list_row(tree: &Tree, labels: &Labels, scope: &Scope, drive_id: &str, id: NodeId) -> ListRow {
    let r = row(tree, labels, id);
    let ms = r.modified;
    let old = ms > 0 && scope.env.now_ms - ms >= scope.settings.big_old_days as i64 * DAY_MS;
    ListRow { row: r, path: full_path(scope.letter, &tree.path(id)), drive_id: drive_id.to_owned(), old }
}

fn result(
    tree: &Tree,
    labels: &Labels,
    scope: &Scope,
    drive_id: &str,
    mut ids: Vec<NodeId>,
    limit: usize,
) -> ListResult {
    ids.sort_by(|&a, &b| tree.node(b).alloc.cmp(&tree.node(a).alloc).then(a.cmp(&b)));
    ListResult {
        total: ids.len() as u64,
        total_bytes: ids.iter().map(|&i| tree.node(i).alloc).sum(),
        rows: ids.iter().take(limit).map(|&i| list_row(tree, labels, scope, drive_id, i)).collect(),
    }
}

/// BIG: files of at least `bigMinBytes`, largest first (the system items are listed apart).
pub fn big(tree: &Tree, labels: &Labels, scope: &Scope, drive_id: &str, limit: usize) -> ListResult {
    let sys: HashSet<NodeId> = system_nodes(tree, labels, scope).into_iter().map(|(_, n)| n).collect();
    // inside a system item (the vendor installers' folder …): size only there, no button here either
    let in_sys = |mut id: NodeId| loop {
        if sys.contains(&id) {
            return true;
        }
        if id == 0 {
            return false;
        }
        id = tree.node(id).parent;
    };
    // One-click items are cleaned anyway: their files would show the same bytes twice.
    let ids = big_files(tree, labels, scope.settings.big_min_bytes)
        .into_iter()
        .filter(|&i| !in_sys(i) && labels.clean(i) != Some(crate::scan::labels::CleanMark::Auto))
        .collect();
    result(tree, labels, scope, drive_id, ids, limit)
}

/// INSTALLERS: installers and archives under Downloads and Desktop, largest first.
pub fn packs(tree: &Tree, labels: &Labels, scope: &Scope, drive_id: &str, limit: usize) -> ListResult {
    result(tree, labels, scope, drive_id, pack_files(tree, labels, scope), limit)
}

/// SYSTEM: the size-only items, largest first (`installed`: for Windows Installer's orphans).
pub fn system(
    tree: &Tree,
    labels: &Labels,
    scope: &Scope,
    installed: &super::leftovers::Installed,
    drive_id: &str,
) -> Vec<SystemItem> {
    let mut out: Vec<SystemItem> = system_nodes(tree, labels, scope)
        .into_iter()
        .map(|(kind, n)| SystemItem {
            kind,
            name: kind.name(),
            path: full_path(scope.letter, &tree.path(n)),
            bytes: tree.node(n).alloc,
            drive_id: drive_id.to_owned(),
            node_id: Some(n),
        })
        .collect();
    if let Some((dir, bytes)) = super::leftovers::installer_orphans(tree, scope, installed) {
        let kind = SystemKind::InstallerOrphans;
        let path = full_path(scope.letter, &tree.path(dir));
        out.push(SystemItem {
            kind,
            name: kind.name(),
            path,
            bytes,
            drive_id: drive_id.to_owned(),
            node_id: Some(dir),
        });
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    out
}
