//! The Agent's side of the shell: its [`agent::World`] over the scan state, its events, its commands.

use crate::env::env_now;
use crate::scan::sandbox_drives;
use crate::state::{AppState, ScanState};
use crate::{blocking, owner_window, read, CmdResult};
use devjanitor_core::agent::provider::Provider;
use devjanitor_core::agent::{self, AgentCard, AgentContext, AgentRule, AgentSkill, AgentState, AgentTurn, CardAction};
use devjanitor_core::clean::{AgentClean, Env};
use devjanitor_core::env::EnvReport;
use devjanitor_core::relocate::{Moved, Order, Progress as MoveProgress};
use devjanitor_core::settings::Settings;
use devjanitor_core::{drives, Mode, Paths};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, State};

/// What the Agent reads and changes: the scan state above.
pub(crate) struct ShellWorld {
    pub(crate) mode: Mode,
    pub(crate) paths: Paths,
    pub(crate) scan: Arc<ScanState>,
    pub(crate) handle: Arc<OnceLock<AppHandle>>,
}

impl agent::World for ShellWorld {
    fn mode(&self) -> Mode {
        self.mode
    }

    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn settings(&self) -> Settings {
        read(&self.scan.ctx).settings.clone()
    }

    fn clean_env(&self) -> Env {
        self.scan.ctx().env
    }

    fn drives(&self) -> Vec<drives::Drive> {
        match self.mode {
            Mode::Sandbox => sandbox_drives(&self.paths),
            Mode::Real => drives::list(self.mode),
        }
    }

    fn scanned(&self) -> Vec<String> {
        self.scan.scanned(&self.paths)
    }

    fn view(&self, drive_id: &str, f: &mut dyn FnMut(&agent::ScanView)) -> bool {
        let Ok(Some(d)) = self.scan.get(&self.paths, drive_id) else { return false };
        let s = read(&d);
        f(&agent::ScanView {
            drive_id: &s.meta.drive,
            letter: s.letter,
            tree: &s.tree,
            labels: &s.labels,
            protect: &s.protect,
        });
        true
    }

    fn prune(&self, drive_id: &str, rel: &str) -> u64 {
        self.scan.drop_rel(&self.paths, drive_id, rel).unwrap_or(0)
    }

    fn env_report(&self) -> Option<EnvReport> {
        env_now(&self.scan, &self.paths).ok()
    }

    fn owner_window(&self) -> Option<isize> {
        self.handle.get().and_then(owner_window)
    }

    fn run_admin(
        &self,
        script: &str,
        stop: &AtomicBool,
        on: &mut dyn FnMut(&[u8]),
    ) -> devjanitor_core::Result<devjanitor_core::agent::proc::Outcome> {
        self.scan.run_admin(self.owner_window(), script, stop, on)
    }

    fn move_admin(
        &self,
        order: &Order,
        stop: &AtomicBool,
        on: &mut dyn FnMut(MoveProgress),
    ) -> devjanitor_core::Result<Moved> {
        self.scan.move_admin(self.owner_window(), order, stop, on)
    }

    fn rules_changed(&self, rules: &[AgentClean]) {
        self.scan.set_agent_rules(rules.to_vec());
    }
}

/// `agent://turn` and `agent://card`.
pub(crate) struct ShellSink(pub(crate) Arc<OnceLock<AppHandle>>);

impl agent::Sink for ShellSink {
    fn turn(&self, turn: &AgentTurn) {
        if let Some(app) = self.0.get() {
            let _ = app.emit("agent://turn", turn);
        }
    }

    fn card(&self, card: &AgentCard) {
        if let Some(app) = self.0.get() {
            let _ = app.emit("agent://card", card);
        }
    }
}

#[tauri::command]
pub async fn agent_state(state: State<'_, AppState>) -> CmdResult<AgentState> {
    let a = state.agent()?;
    blocking(move || Ok(a.state())).await
}

/// Errors: noKey (the chosen model has none), busy (a turn runs); then `agent://turn`.
#[tauri::command]
pub async fn agent_ask(
    state: State<'_, AppState>,
    text: String,
    context: Option<AgentContext>,
) -> CmdResult<AgentTurn> {
    let a = state.agent()?;
    blocking(move || Ok(a.ask(&text, context)?)).await
}

#[tauri::command]
pub async fn agent_stop(state: State<'_, AppState>) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || {
        a.stop();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn agent_retry(state: State<'_, AppState>, turn_id: String) -> CmdResult<AgentTurn> {
    let a = state.agent()?;
    blocking(move || Ok(a.retry(&turn_id)?)).await
}

#[tauri::command]
pub async fn agent_new(state: State<'_, AppState>) -> CmdResult<AgentState> {
    let a = state.agent()?;
    blocking(move || Ok(a.fresh()?)).await
}

#[tauri::command]
pub async fn agent_card(state: State<'_, AppState>, card_id: String, action: CardAction) -> CmdResult<AgentCard> {
    let a = state.agent()?;
    blocking(move || Ok(a.card(&card_id, action)?)).await
}

/// A provider's Key goes to Windows Credential Manager only (never app.db, logs, events or errors).
#[tauri::command]
pub async fn agent_key_set(state: State<'_, AppState>, provider: Provider, key: String) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.key_set_text(provider, &key)?)).await
}

#[tauri::command]
pub async fn agent_key_clear(state: State<'_, AppState>, provider: Provider) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.key_clear(provider)?)).await
}

#[tauri::command]
pub async fn agent_skill_get(state: State<'_, AppState>) -> CmdResult<AgentSkill> {
    let a = state.agent()?;
    blocking(move || Ok(a.skill_get()?)).await
}

#[tauri::command]
pub async fn agent_skill_set(state: State<'_, AppState>, text: Option<String>) -> CmdResult<AgentSkill> {
    let a = state.agent()?;
    blocking(move || Ok(a.skill_set(text.as_deref())?)).await
}

#[tauri::command]
pub async fn agent_rules(state: State<'_, AppState>) -> CmdResult<Vec<AgentRule>> {
    Ok(state.agent()?.rules())
}

#[tauri::command]
pub async fn agent_rule_remove(state: State<'_, AppState>, id: String) -> CmdResult<Vec<AgentRule>> {
    let a = state.agent()?;
    blocking(move || Ok(a.rule_remove(&id)?)).await
}

/// Source `n` of a turn's answer in the default browser (the address is the stored turn's, http(s) only).
#[tauri::command]
pub async fn agent_source_open(state: State<'_, AppState>, turn_id: String, n: u32) -> CmdResult<()> {
    let a = state.agent()?;
    blocking(move || Ok(a.source_open(&turn_id, n)?)).await
}
