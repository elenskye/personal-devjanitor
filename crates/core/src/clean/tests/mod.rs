//! CLEAN against the sandbox drives (the design's data) and small temp trees. One file per topic; the fixtures they share are here.

mod admin;
mod big_lists;
mod deleting;
mod duplicates;
mod finding;
mod held;
mod left_behind;
mod privacy;
mod recycle;

use super::inuse::{Proc, Snapshot};
use super::leftovers::Installed;
use super::run::{SkipReason, SkippedItem};
use super::*;
use crate::actions::Place;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::sandbox::spec::Kind;
use crate::sandbox::Manifest;
use crate::scan::engine::{scan_drive, ScanRequest};
use crate::scan::query::{self, MAP_ASK, MAP_AUTO, MAP_CUT, MAP_PRIVATE};
use crate::scan::Source;
use crate::testutil::TempDir;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const GIB: f64 = (1u64 << 30) as f64;

/// A scanned sandbox drive.
struct Drive {
    _t: TempDir,
    paths: Paths,
    root: PathBuf,
    letter: char,
    tree: Tree,
    labels: Labels,
    protect: Protect,
    manifest: Manifest,
    env: Env,
}

impl Drive {
    fn new(letter: char) -> Drive {
        let t = TempDir::new(&format!("clean-{letter}"));
        let paths = Paths::at(t.path(), Mode::Sandbox);
        paths.ensure().unwrap();
        let root = paths.sandbox_drive_root(&letter.to_string()).unwrap();
        let manifest = crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let drive = crate::drives::sandbox().into_iter().find(|d| d.letter.starts_with(letter)).unwrap();
        let req = ScanRequest {
            drive,
            mode: Mode::Sandbox,
            sandbox_root: Some(root.clone()),
            volume_used: None,
            owner_window: None,
        };
        let out = scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let protect = Protect::for_drive(&paths, &format!("{letter}:"));
        let labels = Labels::compute(&out.tree, &protect);
        Drive {
            _t: t,
            paths,
            root,
            letter,
            tree: out.tree,
            labels,
            protect,
            manifest,
            env: Env::for_mode(Mode::Sandbox),
        }
    }

    fn scope<'a>(&'a self, settings: &'a Settings) -> Scope<'a> {
        Scope { letter: self.letter, env: &self.env, settings, agent: &[] }
    }

    fn place(&self) -> Place {
        Place::new(&self.paths, self.letter).unwrap()
    }

    fn id(&self, rel: &str) -> NodeId {
        self.tree.find(rel).unwrap_or_else(|| panic!("{rel} not in the tree"))
    }

    /// Logical bytes of `rel` in the manifest, and how far a scan may be off (half a scale step a file).
    fn logical(&self, rel: &str) -> (u64, u64) {
        let e = self.manifest.entry(rel).unwrap_or_else(|| panic!("{rel} not in the manifest"));
        let below = format!("{rel}\\");
        let files = self
            .manifest
            .entries
            .iter()
            .filter(|x| x.kind == Kind::File && (x.path == rel || x.path.starts_with(&below)))
            .count() as u64;
        (e.logical_bytes, files.max(1) * crate::sandbox::DEFAULT_SCALE / 2)
    }

    /// `run::clean` on this drive.
    fn clean(
        &mut self,
        settings: &Settings,
        snap: &Snapshot,
        ids: &[String],
        progress: &mut dyn FnMut(run::CleanProgress),
    ) -> run::Cleaned {
        let place = self.place();
        let scope = Scope { letter: self.letter, env: &self.env, settings, agent: &[] };
        run::clean(&mut self.tree, &self.labels, &self.protect, &scope, &place, snap, ids, progress)
    }

    /// Marks the labels for `settings` and returns the items.
    fn items(&mut self, settings: &Settings) -> (Vec<Found>, Vec<CleanItem>) {
        let scope = Scope { letter: self.letter, env: &self.env, settings, agent: &[] };
        let found = mark(&self.tree, &mut self.labels, &scope);
        let items = items(&self.tree, &scope, &format!("{}:", self.letter), &found, &Snapshot::take(Mode::Sandbox));
        (found, items)
    }
}

fn find_item<'a>(items: &'a [CleanItem], rule: &str, path: &str) -> &'a CleanItem {
    items
        .iter()
        .find(|i| i.rule == rule && i.path == path)
        .unwrap_or_else(|| panic!("no {rule} item at {path}: {:#?}", items.iter().map(|i| &i.path).collect::<Vec<_>>()))
}

/// Every entry below `root` (relative, `\`-separated), links not followed.
fn on_disk(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            out.insert(crate::sandbox::key(p.strip_prefix(root).unwrap()));
            if std::fs::symlink_metadata(&p).unwrap().is_dir() {
                stack.push(p);
            }
        }
    }
    out
}

/// `days` from now: files written just now are that old.
fn env_in(days: i64) -> Env {
    let now_ms = crate::scan::engine::now_ms() + days * DAY_MS;
    Env { profile: Some(('C', r"Users\me".into())), system: Some('C'), now_ms, msi: None }
}

fn walk_tree(root: &Path) -> Tree {
    let mut entries = Vec::new();
    crate::scan::walk::read(root, 2, &mut |e| entries.push(e), &mut |_| {}).unwrap();
    Tree::build(Source::Walk, 0, entries, None)
}

/// Sets the time of the file or (Windows) folder at `p` to `days` ago.
fn age(p: &Path, days: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    let mut o = std::fs::File::options();
    o.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x0200_0000); // FILE_FLAG_BACKUP_SEMANTICS: folders too
    }
    #[cfg(not(windows))]
    if p.is_dir() {
        o = std::fs::File::options();
        o.read(true);
    }
    o.open(p).unwrap().set_modified(t).unwrap();
}
