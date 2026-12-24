//! Dev check, not run by CI: the Agent against a REAL model API on the sandbox's fake drives.
//!
//! ```text
//! DEVJANITOR_KEY=<key> cargo run -p devjanitor-core --example agentcheck -- [MODEL] [QUESTION]
//! ```
//!
//! MODEL (`settings::AGENT_MODELS`) defaults to `deepseek-flash`; KEY is its provider's; QUESTION to 「C 盘还能腾出多少」. Makes and scans the fake drives in
//! a temp folder, asks, prints every step / the streamed answer / the tally / the cards as they come, then
//! approves a TRASH card if one appeared (the sandbox's own Recycle Bin) so the card's result goes back to
//! the model too, and prints calls, tokens and time. The Key comes from the environment here only (a dev
//! tool); the app reads it from Windows Credential Manager and never from the environment. It is never
//! printed.
//!
//! Exit: 0 every turn done, 1 a turn failed, 2 usage / setup error.

use devjanitor_core::agent::devworld::DevWorld;
use devjanitor_core::agent::key::{Key, KeyStore, MemoryStore};
use devjanitor_core::agent::provider::{connect, Event, Model, Provider, Request};
use devjanitor_core::agent::run::{Agent, Brain, Options, Sink};
use devjanitor_core::agent::web::WebAccess;
use devjanitor_core::agent::{
    size, AgentCard, AgentError, AgentTurn, CardAction, CardBody, CardState, StepState, TurnState,
};
use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The model, counting calls and tokens.
struct Counting {
    inner: Arc<dyn Model>,
    calls: AtomicU64,
    prompt: AtomicU64,
    completion: AtomicU64,
    reasoning_chars: AtomicU64,
}

impl Model for Counting {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn stream(&self, req: &Request, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.stream(req, stop, &mut |e| {
            match &e {
                Event::Usage { prompt, completion } => {
                    self.prompt.fetch_add(*prompt, Ordering::SeqCst);
                    self.completion.fetch_add(*completion, Ordering::SeqCst);
                }
                Event::Reasoning(r) => {
                    self.reasoning_chars.fetch_add(r.chars().count() as u64, Ordering::SeqCst);
                }
                _ => {}
            }
            on(e)
        })
    }

    fn web(&self) -> WebAccess<'_> {
        self.inner.web()
    }
}

/// Prints what the page would show, as it changes.
#[derive(Default)]
struct Print {
    /// turn id → (answer bytes printed, steps printed as started, steps printed as finished, tally shown)
    turns: Mutex<HashMap<String, (usize, usize, usize, bool)>>,
    /// card id → last state printed
    cards: Mutex<HashMap<String, (CardState, usize)>>,
}

fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

impl Sink for Print {
    fn turn(&self, t: &AgentTurn) {
        let mut seen = self.turns.lock().unwrap();
        let s = seen.entry(t.id.clone()).or_insert_with(|| {
            match (&t.ask, &t.from_card) {
                (Some(q), _) => out(&format!("\n== turn {} › {q}\n", t.id)),
                (None, Some(c)) => out(&format!("\n== turn {} (result of card {c})\n", t.id)),
                _ => out(&format!("\n== turn {}\n", t.id)),
            }
            (0, 0, 0, false)
        });
        for st in &t.steps[s.1.min(t.steps.len())..] {
            out(&format!("  · {} {}\n", st.title, st.code.as_deref().unwrap_or("")));
        }
        s.1 = t.steps.len();
        while s.2 < t.steps.len() && t.steps[s.2].state != StepState::Running {
            let st = &t.steps[s.2];
            out(&format!("    {:?} {} ms · {}\n", st.state, st.ms, st.detail));
            s.2 += 1;
        }
        if t.answer.len() > s.0 {
            if s.0 == 0 {
                out("  answer: ");
            }
            out(&t.answer[s.0..]);
            s.0 = t.answer.len();
        }
        if let (Some(tally), false) = (&t.tally, s.3) {
            out(&format!("\n  tally: direct {} · bin {}\n", size(tally.direct), size(tally.bin)));
            for p in &tally.parts {
                out(&format!(
                    "    - {} {} ({:?}){}\n",
                    p.label,
                    size(p.bytes),
                    p.how,
                    p.note.as_deref().map(|n| format!(" · {n}")).unwrap_or_default()
                ));
            }
            s.3 = true;
        }
        if t.state != TurnState::Running {
            out(&format!(
                "\n== turn {} {:?} · {} steps · {:.1} s",
                t.id,
                t.state,
                t.steps.len(),
                t.took_ms as f64 / 1000.0
            ));
            for w in &t.sources {
                out(&format!("\n  [{}] {} · {}", w.n, w.title, w.url));
            }
            if let Some(e) = &t.error {
                out(&format!(" · error {:?} {} {}", e.code, e.message, e.detail.as_deref().unwrap_or("")));
            }
            out("\n");
        }
    }

    fn card(&self, c: &AgentCard) {
        let mut seen = self.cards.lock().unwrap();
        let progress = match &c.body {
            CardBody::Trash(t) => {
                t.items.iter().filter(|i| i.state != devjanitor_core::agent::ItemState::Waiting).count()
            }
            CardBody::Command(cmd) => cmd.output.len(),
            _ => 0,
        };
        if seen.get(&c.id) == Some(&(c.state, progress)) {
            return;
        }
        let first = !seen.contains_key(&c.id);
        seen.insert(c.id.clone(), (c.state, progress));
        if first || c.state != CardState::Running {
            out(&format!("\n  [card {} {} {:?}]\n", c.id, c.kind(), c.state));
            match &c.body {
                CardBody::Trash(t) => {
                    for i in &t.items {
                        out(&format!(
                            "    {} {} {} · {:?}{}{}\n",
                            if i.checked { "[x]" } else { "[ ]" },
                            i.path,
                            size(i.bytes),
                            i.state,
                            if i.why.is_empty() { String::new() } else { format!(" · {}", i.why) },
                            i.protected_why.as_deref().map(|p| format!(" · 受保护：{p}")).unwrap_or_default()
                        ));
                    }
                }
                CardBody::Command(cmd) => out(&format!(
                    "    › {}\n    {} · {:?}{}\n",
                    cmd.command,
                    cmd.what,
                    cmd.risk,
                    if cmd.admin { " · ADMIN" } else { "" }
                )),
                CardBody::Move(m) => out(&format!(
                    "    {} → {} · {} · {:?}{}\n",
                    if m.back { &m.to } else { &m.from },
                    if m.back { &m.from } else { &m.to },
                    size(m.bytes),
                    m.what,
                    if m.admin { " · ADMIN" } else { "" }
                )),
                CardBody::Rule(r) => {
                    out(&format!("    {} · {} · {} 处 {}\n", r.name, r.pattern, r.matches, size(r.bytes)))
                }
                CardBody::Ask(a) => {
                    out(&format!("    {}\n", a.question));
                    for o in &a.options {
                        out(&format!("    ({}) {}\n", o.id, o.label));
                    }
                }
            }
        }
    }
}

fn wait(agent: &Agent, limit: Duration) -> bool {
    let t0 = Instant::now();
    while !agent.idle() {
        if t0.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let model = args.first().cloned().unwrap_or_else(|| "deepseek-flash".into());
    let question = args.get(1).cloned().unwrap_or_else(|| "C 盘还能腾出多少".into());
    let Some(key) = std::env::var("DEVJANITOR_KEY").ok().and_then(|k| Key::new(&k).ok()) else {
        eprintln!("usage: DEVJANITOR_KEY=<key> agentcheck [MODEL] [QUESTION]");
        std::process::exit(2);
    };
    let dir = std::env::temp_dir().join(format!("devjanitor-agentcheck-{}", std::process::id()));
    let t0 = Instant::now();
    let letters: Vec<char> =
        devjanitor_core::drives::sandbox().iter().filter_map(|d| d.letter.chars().next()).collect();
    let world = match DevWorld::new(&dir.join("data"), &letters) {
        Ok(w) => Arc::new(w),
        Err(e) => {
            eprintln!("agentcheck: sandbox drives: {e}");
            std::process::exit(2);
        }
    };
    out(&format!(
        "fake drives {:?} made and scanned in {:.1} s · model {model}\n",
        letters,
        t0.elapsed().as_secs_f64()
    ));
    let counting = Arc::new(Counting {
        inner: connect(key.clone(), &model),
        calls: AtomicU64::new(0),
        prompt: AtomicU64::new(0),
        completion: AtomicU64::new(0),
        reasoning_chars: AtomicU64::new(0),
    });
    let keys = MemoryStore::default();
    keys.set(Provider::of(&model), &key).expect("memory store");
    let db = devjanitor_core::db::open(&dir.join("app.db")).expect("app.db");
    let opts = Options { brain: Brain::Live, pace: Duration::ZERO, model: Some(counting.clone()) };
    let agent = Agent::new(world, Arc::new(Print::default()), db, Box::new(keys), opts).expect("agent");

    let t1 = Instant::now();
    if let Err(e) = agent.ask(&question, None) {
        eprintln!("agentcheck: ask: {e}");
        std::process::exit(2);
    }
    let limit = Duration::from_secs(600);
    if !wait(&agent, limit) {
        eprintln!("agentcheck: no answer in {limit:?}");
        agent.stop();
    }
    // approve the first waiting TRASH card (its checked items), so its result goes back to the model
    let trash =
        agent.state().cards.into_iter().find(|c| c.state == CardState::Waiting && matches!(c.body, CardBody::Trash(_)));
    if let Some(c) = trash {
        out(&format!("\n>> APPROVE card {}\n", c.id));
        match agent.card(&c.id, CardAction::Approve { items: None }) {
            Ok(c) if c.state == CardState::Confirm => {
                let _ = agent.card(&c.id, CardAction::Confirm);
            }
            Ok(_) => {}
            Err(e) => out(&format!("approve refused: {e}\n")),
        }
        if !wait(&agent, limit) {
            eprintln!("agentcheck: the card's turn didn't end in {limit:?}");
            agent.stop();
        }
    }

    let st = agent.state();
    let failed = st.turns.iter().filter(|t| t.state != TurnState::Done).count();
    out(&format!(
        "\n-- {} turns ({} not done) · {} cards · {} model calls · tokens {} in / {} out · reasoning {} chars · {:.1} s\n",
        st.turns.len(),
        failed,
        st.cards.len(),
        counting.calls.load(Ordering::SeqCst),
        counting.prompt.load(Ordering::SeqCst),
        counting.completion.load(Ordering::SeqCst),
        counting.reasoning_chars.load(Ordering::SeqCst),
        t1.elapsed().as_secs_f64()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::process::exit(i32::from(failed > 0));
}
