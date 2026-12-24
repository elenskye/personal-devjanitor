//! The page's click on a card, and the threads that run what was approved.

use super::{lock, Agent, St};
use crate::agent::cards::{self, Do};
use crate::agent::store;
use crate::agent::types::*;
use crate::agent::Privacy;
use crate::error::{Error, Result};
use crate::now_ms;
use crate::relocate::Fail;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::Instant;

impl Agent {
    /// A click on a card. `busy` while it runs (but STOP); `refused` for what the card doesn't take.
    pub fn card(&self, card_id: &str, action: CardAction) -> Result<AgentCard> {
        let mut st = lock(&self.sh.st);
        let mut card = st
            .cards
            .iter()
            .find(|c| c.id == card_id)
            .cloned()
            .ok_or_else(|| Error::Refused(format!("no card {card_id}")))?;
        let todo = cards::act(&mut card, &action)?;
        let epoch = st.epoch;
        match &todo {
            Do::StopCommand => {
                if let Some(s) = st.cmd_stops.get(card_id) {
                    s.store(true, Ordering::SeqCst);
                }
                return Ok(card);
            }
            Do::AddRule => {
                let CardBody::Rule(r) = &mut card.body else { unreachable!("act: rule cards only") };
                let at = now_ms();
                let mut id = format!("r{at}");
                while st.rules.iter().any(|x| x.id == id) {
                    id = format!("r{at}-{}", st.next);
                    st.next += 1;
                }
                let rule = AgentRule {
                    id: id.clone(),
                    name: r.name.clone(),
                    pattern: r.pattern.clone(),
                    rebuild: r.rebuild.clone(),
                    default_on: r.default_on,
                    added_at: at,
                };
                store::add_rule(&lock(&self.sh.db), &rule)?;
                st.rules.push(rule);
                r.rule_id = Some(id);
                card.state = CardState::Done;
                self.sh.world.rules_changed(&store::cleans(&st.rules));
            }
            Do::RemoveRule(id) => {
                store::remove_rule(&lock(&self.sh.db), id)?;
                st.rules.retain(|r| &r.id != id);
                if let CardBody::Rule(r) = &mut card.body {
                    r.rule_id = None;
                }
                card.state = CardState::Waiting;
                self.sh.world.rules_changed(&store::cleans(&st.rules));
            }
            Do::RunCommand => {
                if let CardBody::Command(c) = &mut card.body {
                    c.started_at = Some(now_ms());
                    c.output.clear();
                    c.exit_code = None;
                    c.took_ms = None;
                }
            }
            Do::RunMove => {
                let moving = |c: &AgentCard| c.state == CardState::Running && matches!(c.body, CardBody::Move(_));
                if st.cards.iter().any(moving) {
                    return Err(Error::Busy("一次只搬一个：等另一张卡片搬完".into()));
                }
                if let CardBody::Move(m) = &mut card.body {
                    crate::agent::moving::refresh(self.sh.world.as_ref(), m);
                    (m.phase, m.done_bytes, m.total_bytes, m.detail) = (None, 0, 0, None);
                }
            }
            Do::Show | Do::RunTrash => {}
        }
        *st.card_mut(card_id).expect("found above") = card.clone();
        self.save_card(&card);
        // a rule card's result goes to the model when added; an undo doesn't
        let tell = card.state.is_final() && card.state != CardState::Skipped;
        let next = if tell { self.tell(&mut st, card_id) } else { None };
        match todo {
            Do::RunTrash => self.spawn_trash(epoch, card_id),
            Do::RunCommand => self.spawn_command(&mut st, epoch, card_id),
            Do::RunMove => self.spawn_move(&mut st, epoch, card_id),
            _ => {}
        }
        drop(st);
        self.sh.sink.card(&card);
        if let Some(t) = next {
            self.sh.sink.turn(&t);
        }
        Ok(card)
    }

    /// Changes card `id` of conversation `epoch`; a snapshot.
    fn with_card(&self, epoch: u64, id: &str, f: impl FnOnce(&mut AgentCard)) -> Option<AgentCard> {
        let mut st = lock(&self.sh.st);
        if st.epoch != epoch {
            return None;
        }
        let c = st.card_mut(id)?;
        f(c);
        Some(c.clone())
    }

    /// The card ran to its end: saved, shown, told to the model.
    fn card_done(&self, epoch: u64, id: &str, f: impl FnOnce(&mut AgentCard)) {
        let mut st = lock(&self.sh.st);
        if st.epoch != epoch {
            return;
        }
        st.cmd_stops.remove(id);
        let Some(c) = st.card_mut(id) else { return };
        f(c);
        let card = c.clone();
        self.save_card(&card);
        let next = self.tell(&mut st, id);
        drop(st);
        self.sh.sink.card(&card);
        if let Some(t) = next {
            self.sh.sink.turn(&t);
        }
    }

    fn spawn_trash(&self, epoch: u64, card_id: &str) {
        let me = self.clone();
        let id = card_id.to_owned();
        std::thread::Builder::new()
            .name("agent-trash".into())
            .spawn(move || {
                let Some(card) = me.with_card(epoch, &id, |_| {}) else { return };
                let CardBody::Trash(body) = &card.body else { return };
                let privacy = Privacy::new(&me.sh.world.settings());
                cards::run_trash(me.sh.world.as_ref(), &privacy, body, &mut |item, state, detail| {
                    let snap = me.with_card(epoch, &id, |c| {
                        if let CardBody::Trash(t) = &mut c.body {
                            if let Some(i) = t.items.iter_mut().find(|i| i.id == item) {
                                i.state = state;
                                i.detail = detail;
                            }
                        }
                    });
                    if let Some(c) = snap {
                        me.sh.sink.card(&c);
                    }
                });
                me.card_done(epoch, &id, |c| {
                    if let CardBody::Trash(t) = &c.body {
                        c.state = cards::trash_result(t);
                    }
                });
            })
            .expect("spawn agent trash");
    }

    fn spawn_command(&self, st: &mut MutexGuard<'_, St>, epoch: u64, card_id: &str) {
        let stop = Arc::new(AtomicBool::new(false));
        st.cmd_stops.insert(card_id.to_owned(), stop.clone());
        let me = self.clone();
        let id = card_id.to_owned();
        std::thread::Builder::new()
            .name("agent-command".into())
            .spawn(move || {
                let Some(card) = me.with_card(epoch, &id, |_| {}) else { return };
                let CardBody::Command(body) = &card.body else { return };
                let privacy = Privacy::new(&me.sh.world.settings());
                let started = Instant::now();
                let ran =
                    cards::run_command(me.sh.world.as_ref(), &privacy, body, &stop, me.sh.opts.pace * 8, &mut |out| {
                        let snap = me.with_card(epoch, &id, |c| {
                            if let CardBody::Command(b) = &mut c.body {
                                b.output = out.to_owned();
                                b.took_ms = Some(started.elapsed().as_millis() as u64);
                            }
                        });
                        if let Some(c) = snap {
                            me.sh.sink.card(&c);
                        }
                    });
                me.card_done(epoch, &id, |c| {
                    if let CardBody::Command(b) = &mut c.body {
                        b.exit_code = ran.exit_code;
                        b.output = ran.output;
                        b.took_ms = Some(ran.took_ms);
                    }
                    c.state = ran.state;
                });
            })
            .expect("spawn agent command");
    }

    fn spawn_move(&self, st: &mut MutexGuard<'_, St>, epoch: u64, card_id: &str) {
        let stop = Arc::new(AtomicBool::new(false));
        st.cmd_stops.insert(card_id.to_owned(), stop.clone());
        let me = self.clone();
        let id = card_id.to_owned();
        std::thread::Builder::new()
            .name("agent-move".into())
            .spawn(move || {
                let Some(card) = me.with_card(epoch, &id, |_| {}) else { return };
                let CardBody::Move(body) = &card.body else { return };
                let privacy = Privacy::new(&me.sh.world.settings());
                let moved = crate::agent::moving::run(me.sh.world.as_ref(), &privacy, body, &stop, &mut |p| {
                    let snap = me.with_card(epoch, &id, |c| {
                        if let CardBody::Move(m) = &mut c.body {
                            (m.phase, m.done_bytes, m.total_bytes) = (Some(p.phase), p.done, p.total);
                        }
                    });
                    if let Some(c) = snap {
                        me.sh.sink.card(&c);
                    }
                });
                me.card_done(epoch, &id, |c| {
                    let CardBody::Move(m) = &mut c.body else { return };
                    m.resume = moved.is_err() && crate::agent::moving::half_way(me.sh.world.as_ref(), m);
                    c.state = if moved.is_ok() { CardState::Done } else { CardState::Failed };
                    m.detail = match moved {
                        Ok(m) => m.left,
                        Err(Fail::Stopped) if m.resume => Some(cards::MOVE_STOPPED_HALF_WAY.into()),
                        Err(Fail::Stopped) => Some(cards::MOVE_STOPPED.into()),
                        Err(Fail::Failed(why)) => Some(why),
                    };
                });
            })
            .expect("spawn agent move");
    }
}
