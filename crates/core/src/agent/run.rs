//! The Agent: the one conversation, its turns and cards.
//!
//! A turn runs on its own thread: the model is called with the system prompt (the SKILL, then the fixed
//! part, then the situation), the conversation so far and the question; read-only tool calls run at once
//! (steps), proposals become cards, and the results go back, at most [`MAX_ROUNDS`] model calls a turn.
//! The page gets the whole turn (`agent://turn`, at most every [`EMIT_EVERY`] while text streams) and
//! every card change (`agent://card`). A card's click runs on its own thread too; when the card is
//! finished its result goes to the model as a turn of its own (`fromCard`), queued while a turn runs.
//! A skipped card is not told at once: the next turn's history shows it.
//! Within a turn the request only grows (same system prompt and tools, messages appended): Claude checks it.

use super::key::{Key, KeyStore};
use super::mock::MockModel;
use super::prompt::{DEFAULT_SKILL, FIXED};
use super::provider::{self, Model, Provider};
use super::store;
use super::types::*;
use super::World;
use crate::clean::AgentClean;
use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::now_ms;
use rusqlite::Connection;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

mod card;
mod rounds;

/// Model calls a turn may make (each but the last asking for tools); then the turn fails `rounds`.
pub const MAX_ROUNDS: usize = 12;

/// Whole-turn snapshots while text streams: at most this often.
const EMIT_EVERY: Duration = Duration::from_millis(50);

/// Earlier turns sent with a question.
const HISTORY: usize = 20;

/// What the page hears.
pub trait Sink: Send + Sync {
    fn turn(&self, turn: &AgentTurn);
    fn card(&self, card: &AgentCard);
}

/// Who answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brain {
    /// The scripted model (sandbox).
    Mock,
    /// The model in the settings, with the owner's Key.
    Live,
}

impl Brain {
    /// Real mode: live. Sandbox: the mock, unless `DEVJANITOR_MODEL=live` (the real API against the fake
    /// drives).
    pub fn choose(mode: Mode, model_env: Option<&str>) -> Brain {
        match (mode, model_env.map(str::trim)) {
            (Mode::Real, _) => Brain::Live,
            (Mode::Sandbox, Some(m)) if m.eq_ignore_ascii_case("live") => Brain::Live,
            (Mode::Sandbox, _) => Brain::Mock,
        }
    }

    pub fn from_env(mode: Mode) -> Brain {
        Brain::choose(mode, std::env::var("DEVJANITOR_MODEL").ok().as_deref())
    }
}

/// How an [`Agent`] is made.
pub struct Options {
    pub brain: Brain,
    /// The mock's typing pace and the sandbox's command output pace (0 in tests).
    pub pace: Duration,
    /// Tests: this model answers, whatever the brain.
    pub model: Option<Arc<dyn Model>>,
}

impl Options {
    pub fn app(mode: Mode) -> Options {
        Options { brain: Brain::from_env(mode), pace: Duration::from_millis(15), model: None }
    }
}

#[derive(Clone)]
pub struct Agent {
    sh: Arc<Shared>,
}

struct Shared {
    world: Arc<dyn World>,
    sink: Arc<dyn Sink>,
    db: Mutex<Connection>,
    keys: Box<dyn KeyStore>,
    opts: Options,
    st: Mutex<St>,
}

struct Running {
    turn_id: String,
    /// Which run of a turn this is: one asked again keeps its id, and the old run's thread may still write.
    no: u64,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct St {
    turns: Vec<AgentTurn>,
    cards: Vec<AgentCard>,
    rules: Vec<AgentRule>,
    running: Option<Running>,
    /// Finished cards whose result waits for the running turn to end.
    queue: VecDeque<String>,
    /// Running COMMAND and MOVE cards' stop flags.
    cmd_stops: HashMap<String, Arc<AtomicBool>>,
    /// Bumped by CLEAR: the old conversation's cards drop what they still write.
    epoch: u64,
    /// Of the last [`Running`].
    runs: u64,
    next: u64,
}

impl St {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    fn turn_mut(&mut self, id: &str) -> Option<&mut AgentTurn> {
        self.turns.iter_mut().find(|t| t.id == id)
    }

    fn card_mut(&mut self, id: &str) -> Option<&mut AgentCard> {
        self.cards.iter_mut().find(|c| c.id == id)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The number at the end of `t12` / `c3`.
fn serial(id: &str) -> u64 {
    id.trim_start_matches(|c: char| c.is_ascii_alphabetic()).parse().unwrap_or(0)
}

impl Agent {
    /// The conversation and rules from `db` (its own connection to app.db); the rules go to the world.
    pub fn new(
        world: Arc<dyn World>,
        sink: Arc<dyn Sink>,
        db: Connection,
        keys: Box<dyn KeyStore>,
        opts: Options,
    ) -> Result<Agent> {
        let (turns, cards) = store::load(&db)?;
        let rules = store::rules(&db)?;
        let next = turns.iter().map(|t| serial(&t.id)).chain(cards.iter().map(|c| serial(&c.id))).max().unwrap_or(0);
        world.rules_changed(&store::cleans(&rules));
        let st = St { turns, cards, rules, next, ..St::default() };
        Ok(Agent { sh: Arc::new(Shared { world, sink, db: Mutex::new(db), keys, opts, st: Mutex::new(st) }) })
    }

    /// The Agent's rules as one-click cleaning takes them.
    pub fn cleans(&self) -> Vec<AgentClean> {
        store::cleans(&lock(&self.sh.st).rules)
    }

    pub fn state(&self) -> AgentState {
        let st = lock(&self.sh.st);
        AgentState {
            key_set: self.has_key(Provider::of(&self.sh.world.settings().agent_model)),
            keys: AgentKeys {
                deepseek: self.has_key(Provider::DeepSeek),
                anthropic: self.has_key(Provider::Anthropic),
            },
            model: self.model_label(),
            turns: st.turns.clone(),
            cards: st.cards.clone(),
            busy: st.running.is_some(),
        }
    }

    fn has_key(&self, who: Provider) -> bool {
        matches!(self.sh.keys.get(who), Ok(Some(_)))
    }

    /// 'mock' for the scripted model, else the model in the settings.
    fn model_label(&self) -> String {
        match self.sh.opts.brain {
            Brain::Mock => "mock".into(),
            Brain::Live => self.sh.world.settings().agent_model,
        }
    }

    fn model(&self) -> Result<Arc<dyn Model>> {
        if let Some(m) = &self.sh.opts.model {
            return Ok(m.clone());
        }
        match self.sh.opts.brain {
            Brain::Mock => Ok(Arc::new(MockModel::demo(self.sh.opts.pace))),
            Brain::Live => {
                let model = self.sh.world.settings().agent_model;
                let key = self.sh.keys.get(Provider::of(&model))?.ok_or(Error::NoKey)?;
                Ok(provider::connect(key, &model))
            }
        }
    }

    /// A question. `busy` while a turn runs; `noKey` without a Key for the chosen model.
    pub fn ask(&self, text: &str, context: Option<AgentContext>) -> Result<AgentTurn> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Refused("empty question".into()));
        }
        let mut st = lock(&self.sh.st);
        if st.running.is_some() {
            return Err(Error::Busy("a turn is running".into()));
        }
        let model = self.model()?;
        let id = st.id("t");
        let turn = AgentTurn {
            id,
            ask: Some(text.chars().take(4000).collect()),
            context,
            from_card: None,
            at: now_ms(),
            steps: Vec::new(),
            answer: String::new(),
            sources: Vec::new(),
            tally: None,
            card_ids: Vec::new(),
            state: TurnState::Running,
            error: None,
            took_ms: 0,
        };
        st.turns.push(turn.clone());
        self.launch(&mut st, &turn, model);
        Ok(turn)
    }

    /// Stops the running turn (it ends `stopped` now; the model's late words are dropped).
    pub fn stop(&self) {
        let mut st = lock(&self.sh.st);
        let Some(run) = st.running.take() else { return };
        run.stop.store(true, Ordering::SeqCst);
        let snap = st.turn_mut(&run.turn_id).map(|t| {
            t.state = TurnState::Stopped;
            give_up_steps(t);
            t.took_ms = (now_ms() - t.at).max(0) as u64;
            t.clone()
        });
        if let Some(t) = &snap {
            self.save_turn(t);
        }
        let next = self.next_queued(&mut st);
        drop(st);
        if let Some(t) = snap {
            self.sh.sink.turn(&t);
        }
        if let Some(n) = next {
            self.sh.sink.turn(&n);
        }
    }

    /// A failed / stopped turn again, in place (same question; its cards stay).
    pub fn retry(&self, turn_id: &str) -> Result<AgentTurn> {
        let mut st = lock(&self.sh.st);
        if st.running.is_some() {
            return Err(Error::Busy("a turn is running".into()));
        }
        let t =
            st.turns.iter().find(|t| t.id == turn_id).ok_or_else(|| Error::Refused(format!("no turn {turn_id}")))?;
        if !matches!(t.state, TurnState::Failed | TurnState::Stopped) {
            return Err(Error::Refused("only a failed or stopped turn is asked again".into()));
        }
        let model = self.model()?;
        let t = st.turn_mut(turn_id).expect("found above");
        t.steps.clear();
        t.answer.clear();
        t.sources.clear();
        t.tally = None;
        t.error = None;
        t.state = TurnState::Running;
        t.took_ms = 0;
        t.at = now_ms();
        let turn = t.clone();
        self.launch(&mut st, &turn, model);
        Ok(turn)
    }

    /// CLEAR: the old conversation is gone (running turn and commands stopped, waiting cards dropped).
    /// `busy` while a move runs.
    pub fn fresh(&self) -> Result<AgentState> {
        {
            let mut st = lock(&self.sh.st);
            // its card is the only place that says where the folder went
            for c in &st.cards {
                let CardBody::Move(m) = &c.body else { continue };
                if c.state == CardState::Running {
                    return Err(Error::Busy("正在搬文件夹：搬完或点 STOP 再清".into()));
                }
                if super::moving::half_way(self.sh.world.as_ref(), m) {
                    return Err(Error::Busy("有一个文件夹搬到一半：先在它的卡片上点 RETRY，搬完再清".into()));
                }
            }
            if let Some(run) = st.running.take() {
                run.stop.store(true, Ordering::SeqCst);
            }
            for s in st.cmd_stops.values() {
                s.store(true, Ordering::SeqCst);
            }
            st.cmd_stops.clear();
            st.queue.clear();
            st.turns.clear();
            st.cards.clear();
            st.epoch += 1;
            store::clear(&lock(&self.sh.db))?;
        }
        Ok(self.state())
    }

    /// Where source `n` of a turn's answer is. The page names a source, never an address.
    pub fn source_url(&self, turn_id: &str, n: u32) -> Result<String> {
        let st = lock(&self.sh.st);
        let source = st.turns.iter().find(|t| t.id == turn_id).and_then(|t| t.sources.iter().find(|s| s.n == n));
        source.map(|s| s.url.clone()).ok_or_else(|| Error::Refused(format!("no source {n} in turn {turn_id}")))
    }

    /// Opens it in the default browser.
    pub fn source_open(&self, turn_id: &str, n: u32) -> Result<()> {
        crate::actions::open_web(&self.source_url(turn_id, n)?)
    }

    pub fn key_set_text(&self, who: Provider, text: &str) -> Result<()> {
        self.sh.keys.set(who, &Key::new(text)?)
    }

    pub fn key_clear(&self, who: Provider) -> Result<()> {
        self.sh.keys.clear(who)
    }

    pub fn skill_get(&self) -> Result<AgentSkill> {
        let text = store::skill(&lock(&self.sh.db))?;
        Ok(AgentSkill {
            is_default: text.is_none(),
            text: text.unwrap_or_else(|| DEFAULT_SKILL.to_owned()),
            default_text: DEFAULT_SKILL.to_owned(),
            fixed: FIXED.iter().map(|s| (*s).to_owned()).collect(),
        })
    }

    /// The edited SKILL; None (or the default's text, or empty) = back to the default.
    pub fn skill_set(&self, text: Option<&str>) -> Result<AgentSkill> {
        let text = text.filter(|t| !t.trim().is_empty() && t.trim() != DEFAULT_SKILL.trim());
        if text.is_some_and(|t| t.len() > 64 * 1024) {
            return Err(Error::Refused("SKILL too long".into()));
        }
        store::set_skill(&lock(&self.sh.db), text)?;
        self.skill_get()
    }

    pub fn rules(&self) -> Vec<AgentRule> {
        lock(&self.sh.st).rules.clone()
    }

    /// Removes an Agent rule (SET); its rule card waits again.
    pub fn rule_remove(&self, id: &str) -> Result<Vec<AgentRule>> {
        let mut st = lock(&self.sh.st);
        store::remove_rule(&lock(&self.sh.db), id)?;
        st.rules.retain(|r| r.id != id);
        let mut changed = Vec::new();
        for c in &mut st.cards {
            if let CardBody::Rule(r) = &mut c.body {
                if r.rule_id.as_deref() == Some(id) {
                    r.rule_id = None;
                    c.state = CardState::Waiting;
                    changed.push(c.clone());
                }
            }
        }
        for c in &changed {
            self.save_card(c);
        }
        self.sh.world.rules_changed(&store::cleans(&st.rules));
        let rules = st.rules.clone();
        drop(st);
        for c in &changed {
            self.sh.sink.card(c);
        }
        Ok(rules)
    }

    /// No turn running and no card running (tests wait on this).
    pub fn idle(&self) -> bool {
        let st = lock(&self.sh.st);
        st.running.is_none() && st.queue.is_empty() && !st.cards.iter().any(|c| c.state == CardState::Running)
    }

    fn save_turn(&self, t: &AgentTurn) {
        let _ = store::save_turn(&lock(&self.sh.db), t);
    }

    fn save_card(&self, c: &AgentCard) {
        let _ = store::save_card(&lock(&self.sh.db), c);
    }

    /// Marks `turn` (in `st.turns`) running, saves it and starts its thread.
    fn launch(&self, st: &mut St, turn: &AgentTurn, model: Arc<dyn Model>) {
        let stop = Arc::new(AtomicBool::new(false));
        st.runs += 1;
        let run = st.runs;
        st.running = Some(Running { turn_id: turn.id.clone(), no: run, stop: stop.clone() });
        self.save_turn(turn);
        let me = self.clone();
        let id = turn.id.clone();
        std::thread::Builder::new()
            .name("agent-turn".into())
            .spawn(move || me.run_turn(&id, run, &stop, model.as_ref()))
            .expect("spawn agent turn");
    }

    /// A finished card's result: a turn now, or queued behind the running one. Returns the turn started.
    fn tell(&self, st: &mut MutexGuard<'_, St>, card_id: &str) -> Option<AgentTurn> {
        if st.running.is_some() {
            if !st.queue.iter().any(|c| c == card_id) {
                st.queue.push_back(card_id.to_owned());
            }
            return None;
        }
        self.card_turn(st, card_id)
    }

    /// Starts the next queued card result, if any (the running turn just ended).
    fn next_queued(&self, st: &mut MutexGuard<'_, St>) -> Option<AgentTurn> {
        while let Some(id) = st.queue.pop_front() {
            if let Some(t) = self.card_turn(st, &id) {
                return Some(t);
            }
        }
        None
    }

    fn card_turn(&self, st: &mut MutexGuard<'_, St>, card_id: &str) -> Option<AgentTurn> {
        st.cards.iter().find(|c| c.id == card_id)?;
        let id = st.id("t");
        let mut turn = AgentTurn {
            id,
            ask: None,
            context: None,
            from_card: Some(card_id.to_owned()),
            at: now_ms(),
            steps: Vec::new(),
            answer: String::new(),
            sources: Vec::new(),
            tally: None,
            card_ids: Vec::new(),
            state: TurnState::Running,
            error: None,
            took_ms: 0,
        };
        match self.model() {
            Ok(model) => {
                st.turns.push(turn.clone());
                self.launch(st, &turn, model);
                Some(turn)
            }
            Err(_) => {
                // no Key: the result can't reach the model; the turn says so
                turn.state = TurnState::Failed;
                let who = Provider::of(&self.sh.world.settings().agent_model).name();
                turn.error = Some(AgentError::new(
                    AgentErrorCode::NoKey,
                    format!("没有 {who} 的 Key：卡片的结果没告诉 Agent。"),
                ));
                st.turns.push(turn.clone());
                self.save_turn(&turn);
                Some(turn)
            }
        }
    }

    /// Changes the turn `id` in its run `run` (dropped when that was stopped or CLEAR came), returning a
    /// snapshot.
    fn with_turn(&self, run: u64, id: &str, f: impl FnOnce(&mut AgentTurn)) -> Option<AgentTurn> {
        let mut st = lock(&self.sh.st);
        if st.running.as_ref().is_none_or(|r| r.no != run) {
            return None;
        }
        let t = st.turn_mut(id)?;
        f(t);
        Some(t.clone())
    }

    fn emit_turn(&self, t: Option<AgentTurn>, save: bool) {
        if let Some(t) = t {
            if save {
                self.save_turn(&t);
            }
            self.sh.sink.turn(&t);
        }
    }

    /// Ends the turn (done / failed) and starts the next queued card result.
    fn finish(&self, run: u64, id: &str, error: Option<AgentError>) {
        let mut st = lock(&self.sh.st);
        if st.running.as_ref().is_none_or(|r| r.no != run) {
            return;
        }
        st.running = None;
        let snap = st.turn_mut(id).map(|t| {
            t.state = if error.is_some() { TurnState::Failed } else { TurnState::Done };
            give_up_steps(t);
            t.error = error;
            t.took_ms = (now_ms() - t.at).max(0) as u64;
            t.clone()
        });
        if let Some(t) = &snap {
            self.save_turn(t);
        }
        let next = self.next_queued(&mut st);
        drop(st);
        for t in [snap, next].into_iter().flatten() {
            self.sh.sink.turn(&t);
        }
    }
}

/// The turn is over: what still runs won't come.
fn give_up_steps(t: &mut AgentTurn) {
    for s in t.steps.iter_mut().filter(|s| s.state == StepState::Running) {
        s.state = StepState::Failed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brain_by_mode() {
        assert_eq!(Brain::choose(Mode::Real, None), Brain::Live);
        assert_eq!(Brain::choose(Mode::Sandbox, None), Brain::Mock);
        assert_eq!(Brain::choose(Mode::Sandbox, Some("live")), Brain::Live);
        assert_eq!(Brain::choose(Mode::Sandbox, Some("mock")), Brain::Mock);
    }
}
