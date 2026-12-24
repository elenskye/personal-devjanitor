//! One turn on its thread: the model is called, read-only tool calls run at once as steps, proposals become
//! cards, and the results go back to it, at most [`MAX_ROUNDS`] times.

use super::{lock, Agent, EMIT_EVERY, HISTORY, MAX_ROUNDS};
use crate::agent::cards;
use crate::agent::prompt::{answer_text, system_prompt, user_text};
use crate::agent::prompt::{claims_a_card, offers_a_card, talks_of_a_card, DEFAULT_SKILL, NO_CARD, NUDGE, NUDGE_CLAIM};
use crate::agent::provider::{Event, Model, Msg, Request, ToolCall};
use crate::agent::store;
use crate::agent::tools::{self, Ctx, Outcome};
use crate::agent::types::*;
use crate::agent::web::{self, Session, WebAccess};
use crate::agent::{user_folder, Privacy};
use crate::clean::AgentClean;
use crate::now_ms;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// In place of a step's words that name a privacy folder.
const HIDDEN: &str = "（隐私文件夹）";

impl Agent {
    pub(super) fn run_turn(&self, id: &str, run: u64, stop: &AtomicBool, model: &dyn Model) {
        let world = self.sh.world.as_ref();
        let settings = world.settings();
        let env = world.clean_env();
        let privacy = Privacy::new(&settings);
        let user = user_folder(&env);
        let access = model.web();
        let web = match &access {
            WebAccess::Client(api) => Some(Session::new(*api, user.as_deref())),
            _ => None,
        };
        let (mut msgs, agent, called_off) = {
            let st = lock(&self.sh.st);
            let skill = store::skill(&lock(&self.sh.db)).ok().flatten().unwrap_or_else(|| DEFAULT_SKILL.to_owned());
            let system = system_prompt(&skill, world, &settings, &env, &st.rules, &privacy, &access);
            let mut msgs = vec![Msg::new("system", system)];
            let Some(pos) = st.turns.iter().position(|t| t.id == id) else { return };
            let from = pos.saturating_sub(HISTORY);
            for (i, t) in st.turns[from..pos].iter().enumerate() {
                // a card says how it is now: what it said before is no longer known
                let later = |x: &AgentTurn| x.from_card.is_some() && x.from_card == t.from_card;
                // what was fine to say then may be about a folder made private since
                let old = |s: String| match privacy.scrub(&s) {
                    s if s.trim().is_empty() => HIDDEN.to_owned(),
                    s => s,
                };
                let said = if st.turns[from + i + 1..=pos].iter().any(later) {
                    format!(
                        "（卡片 {} 跑过一次，你当时的回答在下面；后来又跑了，以后面的为准）",
                        t.from_card.as_deref().unwrap_or("")
                    )
                } else {
                    old(user_text(t, &st.cards, &privacy, user.as_deref()))
                };
                msgs.push(Msg::new("user", said));
                msgs.push(Msg::new("assistant", old(answer_text(t, &st.cards))));
            }
            msgs.push(Msg::new("user", user_text(&st.turns[pos], &st.cards, &privacy, user.as_deref())));
            let card = st.turns[pos].from_card.as_ref().and_then(|c| st.cards.iter().find(|k| &k.id == c));
            (msgs, store::cleans(&st.rules), card.is_some_and(cards::called_off))
        };
        let schemas = tools::schemas(web.is_some());
        let t0 = Instant::now();
        let mut nudges = 0;
        // Claude's searches still out: its id, our step's, since when (the result may come a reply later)
        let mut searches: Vec<(String, String, Instant)> = Vec::new();
        let mut paused = false;
        // the text that comes next is a paragraph of its own
        let mut sep = false;
        for round in 0..MAX_ROUNDS {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let mut text = String::new();
            let mut reasoning = String::new();
            let mut calls: Vec<ToolCall> = Vec::new();
            let mut blocks = Vec::new();
            let mut last = Instant::now();
            let mut pending = false;
            let mut cut = false;
            // a paused reply goes on where it was, maybe mid-sentence
            sep |= round > 0 && !paused;
            paused = false;
            let r = model.stream(&Request { messages: &msgs, tools: &schemas }, stop, &mut |e| match e {
                Event::Text(t) => {
                    text.push_str(&t);
                    let snap = self.with_turn(run, id, |turn| {
                        if sep && !turn.answer.is_empty() && !turn.answer.ends_with("\n\n") {
                            turn.answer.push_str("\n\n");
                        }
                        turn.answer.push_str(&t);
                        if let Some(w) = &web {
                            turn.sources = w.cited(&turn.answer);
                        }
                        turn.took_ms = t0.elapsed().as_millis() as u64;
                    });
                    sep = false;
                    pending = true;
                    if last.elapsed() >= EMIT_EVERY {
                        last = Instant::now();
                        pending = false;
                        self.emit_turn(snap, false);
                    }
                }
                Event::Reasoning(r) => reasoning.push_str(&r),
                Event::ToolCalls(c) => calls.extend(c),
                Event::Blocks(b) => blocks = b,
                Event::Searching { id: sid, query } => {
                    sep = true;
                    let code = if privacy.mentions(&query) { HIDDEN.into() } else { web::one_line(&query, 200) };
                    if let Some((snap, step)) =
                        self.step_new(run, id, StepKind::Web, tools::SEARCHED.into(), Some(code))
                    {
                        searches.push((sid, step, Instant::now()));
                        self.emit_turn(Some(snap), false);
                    }
                }
                Event::Searched { id: sid, found } => {
                    let Some(i) = searches.iter().position(|s| s.0 == sid) else { return };
                    let (_, step, since) = searches.swap_remove(i);
                    let ok = found.is_ok();
                    let detail = match found {
                        Ok(0) => "没搜到".into(),
                        Ok(n) => format!("{n} 条"),
                        Err(why) => why,
                    };
                    let snap = self.step_end(run, id, &step, detail, ok, since.elapsed().as_millis() as u64);
                    self.emit_turn(snap, false);
                }
                Event::Cited(pages) => {
                    self.with_turn(run, id, |turn| web::cite(turn, &pages));
                    pending = true;
                }
                Event::Done(why) => (cut, paused) = (why == "length", why == "pause"),
                Event::Usage { .. } => {}
            });
            if stop.load(Ordering::SeqCst) {
                return;
            }
            if pending {
                self.emit_turn(self.with_turn(run, id, |_| {}), false);
            }
            if let Err(e) = r {
                self.finish(run, id, Some(e));
                return;
            }
            if paused && calls.is_empty() {
                // the reply isn't over: it goes back as it came, nothing after it
                msgs.push(Msg { role: "assistant".into(), content: text, blocks, ..Msg::default() });
                continue;
            }
            // an answer that asks whether to make a card (or says one is there) and made none: once more;
            // one that says so again without making it: a last time, then the answer itself says there is none.
            // After the owner's STOP nothing is pushed to propose.
            let bare = calls.is_empty() && self.with_turn(run, id, |_| {}).is_some_and(|t| t.card_ids.is_empty());
            let claims = bare && claims_a_card(&text);
            let nudge = !called_off
                && round + 1 < MAX_ROUNDS
                && calls.is_empty()
                && match nudges {
                    0 => offers_a_card(&text) || (bare && talks_of_a_card(&text)),
                    1 => claims,
                    _ => false,
                };
            if claims && !nudge {
                self.with_turn(run, id, |t| t.answer.push_str(NO_CARD));
            }
            if calls.is_empty() && cut {
                let e = AgentError::new(AgentErrorCode::Bad, "回答太长，断在半路了。分开问试试。".to_owned());
                self.finish(run, id, Some(e));
                return;
            }
            if calls.is_empty() && !nudge {
                self.finish(run, id, None);
                return;
            }
            msgs.push(Msg {
                role: "assistant".into(),
                content: text,
                tool_calls: calls.clone(),
                tool_call_id: None,
                reasoning: Some(reasoning),
                blocks,
            });
            if nudge {
                nudges += 1;
                msgs.push(Msg::new("user", if claims { NUDGE_CLAIM } else { NUDGE }));
                continue;
            }
            for call in &calls {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let result = self.run_call(run, id, call, &settings, &env, &agent, &privacy, web.as_ref(), stop);
                let Some(result) = result else { return };
                msgs.push(Msg::tool(&call.id, result));
            }
            self.emit_turn(self.with_turn(run, id, |t| t.took_ms = t0.elapsed().as_millis() as u64), true);
        }
        let mut e = AgentError::new(AgentErrorCode::Rounds, format!("查了 {MAX_ROUNDS} 轮还没说完，先停在这里。"));
        e.detail = Some(format!("{MAX_ROUNDS} tool rounds"));
        self.finish(run, id, Some(e));
    }

    /// A new running step: the turn with it, its id. None when the turn is gone.
    fn step_new(
        &self,
        run: u64,
        id: &str,
        kind: StepKind,
        title: String,
        code: Option<String>,
    ) -> Option<(AgentTurn, String)> {
        let mut sid = String::new();
        let snap = self.with_turn(run, id, |t| {
            sid = format!("{id}.s{}", t.steps.len() + 1);
            let state = StepState::Running;
            t.steps.push(AgentStep { id: sid.clone(), kind, title, code, detail: String::new(), state, ms: 0 });
        })?;
        Some((snap, sid))
    }

    fn step_end(&self, run: u64, id: &str, step: &str, detail: String, ok: bool, ms: u64) -> Option<AgentTurn> {
        self.with_turn(run, id, |t| {
            if let Some(s) = t.steps.iter_mut().find(|s| s.id == step) {
                s.detail = detail;
                s.state = if ok { StepState::Ok } else { StepState::Failed };
                s.ms = ms;
            }
        })
    }

    /// One tool call: a step (read-only), the tally or a card. The result for the model; None when the
    /// turn is gone.
    #[allow(clippy::too_many_arguments)]
    fn run_call(
        &self,
        run: u64,
        id: &str,
        call: &ToolCall,
        settings: &crate::settings::Settings,
        env: &crate::clean::Env,
        agent: &[AgentClean],
        privacy: &Privacy,
        web: Option<&Session>,
        stop: &AtomicBool,
    ) -> Option<String> {
        let user = user_folder(env);
        let step = tools::describe(call, user.as_deref()).map(|(kind, title, code)| {
            let code = code.map(|c| if privacy.mentions(&c) { HIDDEN.to_owned() } else { c });
            (kind, title, code)
        });
        let mut step_id = None;
        if let Some((kind, title, code)) = step {
            let (snap, sid) = self.step_new(run, id, kind, title, code)?;
            step_id = Some(sid);
            self.emit_turn(Some(snap), false);
        }
        let cards_now = lock(&self.sh.st).cards.clone();
        let ctx = Ctx { world: self.sh.world.as_ref(), settings, env, agent, privacy, stop, cards: &cards_now, web };
        let t0 = Instant::now();
        let out = tools::run(&ctx, call);
        let ms = t0.elapsed().as_millis() as u64;
        match out {
            Outcome::Step { detail, ok, result } => {
                let snap = self.step_end(run, id, step_id.as_deref().unwrap_or(""), detail, ok, ms);
                snap.as_ref()?;
                self.emit_turn(snap, false);
                Some(result)
            }
            Outcome::Tally { tally, result } => {
                let snap = self.with_turn(run, id, |t| t.tally = Some(tally));
                snap.as_ref()?;
                self.emit_turn(snap, false);
                Some(result)
            }
            Outcome::Card(body) => {
                let mut st = lock(&self.sh.st);
                if st.running.as_ref().is_none_or(|r| r.no != run) {
                    return None;
                }
                let card_id = st.id("c");
                let card = AgentCard {
                    id: card_id.clone(),
                    turn_id: id.to_owned(),
                    state: CardState::Waiting,
                    at: now_ms(),
                    body,
                };
                st.cards.push(card.clone());
                let t = st.turn_mut(id).map(|t| {
                    t.card_ids.push(card_id);
                    t.clone()
                });
                drop(st);
                self.save_card(&card);
                self.sh.sink.card(&card);
                self.emit_turn(t, true);
                Some(tools::proposed(&card))
            }
            Outcome::Refused(why) => {
                if let Some(sid) = &step_id {
                    // a read-only call refused before running (bad arguments): the step says so
                    self.emit_turn(self.step_end(run, id, sid, why.clone(), false, 0), false);
                }
                Some(serde_json::json!({ "refused": why }).to_string())
            }
        }
    }
}
