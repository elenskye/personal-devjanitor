//! A [`World`] over freshly made and scanned sandbox drives, without the app: the Agent's tests and
//! `examples/agentcheck.rs`. The shell has its own (over its scan state).

use super::{ScanView, World};
use crate::clean::{self, AgentClean, Env, Scope};
use crate::drives::Drive;
use crate::env::EnvReport;
use crate::mode::Mode;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::scan::engine::{scan_drive, ScanRequest};
use crate::scan::labels::Labels;
use crate::scan::tree::Tree;
use crate::settings::Settings;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

struct Scanned {
    id: String,
    letter: char,
    tree: Tree,
    labels: Labels,
    protect: Protect,
}

pub struct DevWorld {
    paths: Paths,
    env: Env,
    settings: Mutex<Settings>,
    drives: Vec<Drive>,
    scans: Mutex<Vec<Scanned>>,
    agent: Mutex<Vec<AgentClean>>,
}

impl DevWorld {
    /// Makes the sandbox drives `letters` under `base` (a data dir of its own) and scans them.
    pub fn new(base: &Path, letters: &[char]) -> crate::Result<DevWorld> {
        let paths = Paths::at(base, Mode::Sandbox);
        paths.ensure()?;
        let mut drives = Vec::new();
        let mut scans = Vec::new();
        for &letter in letters {
            let root = paths.sandbox_drive_root(&letter.to_string()).ok_or(crate::Error::NoDataDir)?;
            crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE)?;
            let Some(drive) = crate::drives::sandbox().into_iter().find(|d| d.letter.starts_with(letter)) else {
                continue;
            };
            let req = ScanRequest {
                drive: drive.clone(),
                mode: Mode::Sandbox,
                sandbox_root: Some(root),
                volume_used: None,
                owner_window: None,
            };
            let out = scan_drive(&req, &mut None, &AtomicBool::new(false), &mut |_| {})?;
            let protect = Protect::for_drive(&paths, &drive.id);
            let labels = Labels::compute(&out.tree, &protect);
            scans.push(Scanned { id: drive.id.clone(), letter, tree: out.tree, labels, protect });
            drives.push(drive);
        }
        let w = DevWorld {
            paths,
            env: Env::for_mode(Mode::Sandbox),
            settings: Mutex::new(Settings::default()),
            drives,
            scans: Mutex::new(scans),
            agent: Mutex::new(Vec::new()),
        };
        w.remark();
        Ok(w)
    }

    pub fn set_settings(&self, s: Settings) {
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = s;
        self.remark();
    }

    /// The privacy and clean marks again (as the shell does after a settings or rules change).
    fn remark(&self) {
        let settings = self.settings();
        let agent = self.agent_rules();
        let mut scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        for s in scans.iter_mut() {
            let scope = Scope { letter: s.letter, env: &self.env, settings: &settings, agent: &agent };
            clean::mark(&s.tree, &mut s.labels, &scope);
        }
    }

    pub fn agent_rules(&self) -> Vec<AgentClean> {
        self.agent.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether `rel` is still in drive `id`'s tree.
    pub fn has(&self, id: &str, rel: &str) -> bool {
        let scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        scans
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.tree.find(rel))
            .is_some_and(|n| scans.iter().find(|s| s.id == id).is_some_and(|s| s.tree.is_live(n)))
    }

    /// The one-click items of drive `id` with the Agent's rules.
    pub fn clean_items(&self, id: &str) -> Vec<clean::CleanItem> {
        let settings = self.settings();
        let agent = self.agent_rules();
        let scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = scans.iter().find(|s| s.id == id) else { return Vec::new() };
        let scope = Scope { letter: s.letter, env: &self.env, settings: &settings, agent: &agent };
        let found = clean::find(&s.tree, &s.labels, &scope);
        clean::items(&s.tree, &scope, &s.id, &found, &clean::inuse::Snapshot::take(Mode::Sandbox))
    }
}

impl World for DevWorld {
    fn mode(&self) -> Mode {
        Mode::Sandbox
    }

    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn clean_env(&self) -> Env {
        self.env.clone()
    }

    fn drives(&self) -> Vec<Drive> {
        self.drives.clone()
    }

    fn scanned(&self) -> Vec<String> {
        self.scans.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|s| s.id.clone()).collect()
    }

    fn view(&self, drive_id: &str, f: &mut dyn FnMut(&ScanView)) -> bool {
        let scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = scans.iter().find(|s| s.id.eq_ignore_ascii_case(drive_id)) else { return false };
        f(&ScanView { drive_id: &s.id, letter: s.letter, tree: &s.tree, labels: &s.labels, protect: &s.protect });
        true
    }

    fn prune(&self, drive_id: &str, rel: &str) -> u64 {
        let mut scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = scans.iter_mut().find(|s| s.id.eq_ignore_ascii_case(drive_id)) else { return 0 };
        match s.tree.find(rel).filter(|&n| n != 0 && s.tree.is_live(n)) {
            Some(n) => s.tree.remove(n).map_or(0, |r| r.alloc),
            None => 0,
        }
    }

    fn env_report(&self) -> Option<EnvReport> {
        let scans = self.scans.lock().unwrap_or_else(PoisonError::into_inner);
        let drives: Vec<crate::env::DriveTree> = scans
            .iter()
            .map(|s| crate::env::DriveTree { drive_id: &s.id, letter: s.letter, tree: &s.tree, labels: &s.labels })
            .collect();
        let sys = crate::env::Sys::for_mode(Mode::Sandbox, &self.paths);
        Some(crate::env::report(&sys, &drives, &self.env, &self.settings()))
    }

    fn rules_changed(&self, rules: &[AgentClean]) {
        *self.agent.lock().unwrap_or_else(PoisonError::into_inner) = rules.to_vec();
        self.remark();
    }
}
