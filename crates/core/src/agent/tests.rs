//! The Agent end to end on the fake C: (mock model): look → propose → click → run → tell the model.

use super::devworld::DevWorld;
use super::key::MemoryStore;
use super::mock::{MockModel, Reply};
use super::provider::{Event, Model, Msg, Provider, Request, ToolCall};
use super::run::{Agent, Brain, Options, Sink, MAX_ROUNDS};
use super::types::*;
use super::web::WebAccess;
use crate::error::Error;
use crate::settings::Settings;
use crate::testutil::TempDir;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ISO: &str = r"Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso";
const OLD: &str = r"Users\me\Projects\old-experiments";

#[derive(Default)]
struct Rec {
    turns: Mutex<Vec<AgentTurn>>,
    cards: Mutex<Vec<AgentCard>>,
}

impl Sink for Rec {
    fn turn(&self, t: &AgentTurn) {
        self.turns.lock().unwrap().push(t.clone());
    }
    fn card(&self, c: &AgentCard) {
        self.cards.lock().unwrap().push(c.clone());
    }
}

struct Fix {
    world: Arc<DevWorld>,
    rec: Arc<Rec>,
    agent: Agent,
    /// Last: dropped after the database in it is closed.
    t: TempDir,
}

impl Fix {
    fn new(model: Option<Arc<dyn Model>>) -> Fix {
        Fix::with(model, Brain::Mock, Settings::default())
    }

    fn with(model: Option<Arc<dyn Model>>, brain: Brain, settings: Settings) -> Fix {
        Fix::paced(model, brain, settings, Duration::ZERO)
    }

    /// `pace`: between the lines of a sandbox command's output.
    fn paced(model: Option<Arc<dyn Model>>, brain: Brain, settings: Settings, pace: Duration) -> Fix {
        let t = TempDir::new("agent");
        let world = Arc::new(DevWorld::new(&t.path().join("data"), &['C']).unwrap());
        world.set_settings(settings);
        let rec = Arc::new(Rec::default());
        let db = crate::db::open(&t.path().join("app.db")).unwrap();
        let opts = Options { brain, pace, model };
        let agent = Agent::new(world.clone(), rec.clone(), db, Box::new(MemoryStore::default()), opts).unwrap();
        Fix { t, world, rec, agent }
    }

    fn wait(&self) {
        let t0 = Instant::now();
        while !self.agent.idle() {
            assert!(t0.elapsed() < Duration::from_secs(20), "agent never went idle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn turn(&self, id: &str) -> AgentTurn {
        self.agent.state().turns.into_iter().find(|t| t.id == id).unwrap()
    }

    fn card(&self, id: &str) -> AgentCard {
        self.agent.state().cards.into_iter().find(|c| c.id == id).unwrap()
    }

    fn ask(&self, q: &str) -> AgentTurn {
        let t = self.agent.ask(q, None).unwrap();
        assert_eq!(t.state, TurnState::Running);
        self.wait();
        self.turn(&t.id)
    }

    fn recycled(&self) -> bool {
        let bin = self.world_paths().sandbox_recycle_dir().unwrap();
        std::fs::read_dir(bin).is_ok_and(|mut d| d.next().is_some())
    }

    fn world_paths(&self) -> &crate::paths::Paths {
        use super::World;
        self.world.paths()
    }

    fn on_disk(&self, rel: &str) -> bool {
        let root = self.world_paths().sandbox_drive_root("C").unwrap();
        root.join(rel.replace('\\', "/")).exists()
    }
}

fn script(replies: Vec<Reply>) -> Arc<MockModel> {
    Arc::new(MockModel::script(replies, Duration::ZERO))
}

fn tools(calls: &[(&str, serde_json::Value)]) -> Reply {
    Reply::Tools(calls.iter().map(|(n, a)| ((*n).to_owned(), a.clone())).collect())
}

/// The design's conversation: 查 → 提议 → 我点 → 执行 → 告诉模型.
#[test]
fn how_much_then_trash_card_runs_and_model_is_told() {
    let f = Fix::new(None);
    assert_eq!(f.agent.state().model, "mock");
    let t = f.ask("C 盘还能腾出多少");
    assert_eq!(t.state, TurnState::Done, "{:?}", t.error);
    let steps: Vec<(StepKind, &str, Option<&str>)> =
        t.steps.iter().map(|s| (s.kind, s.title.as_str(), s.code.as_deref())).collect();
    assert_eq!(
        steps,
        [
            (StepKind::Scan, "看了扫描结果", None),
            (StepKind::Folder, "看了", Some("Downloads")),
            (StepKind::Folder, "看了", Some(r"Projects\old-experiments")),
            (StepKind::Command, "跑了", Some("docker system df")),
        ]
    );
    assert!(t.steps.iter().all(|s| s.state == StepState::Ok), "{:?}", t.steps);
    assert!(t.steps[0].detail.starts_with("C: 已用"), "{}", t.steps[0].detail);
    assert!(t.steps[1].detail.contains("ubuntu-26.04-desktop-amd64.iso"), "{}", t.steps[1].detail);
    assert!(t.steps[2].detail.contains("没有 .git"), "{}", t.steps[2].detail);
    let tally = t.tally.clone().unwrap();
    assert!(tally.direct > 0 && tally.bin > 0, "{tally:?}");
    assert_eq!(
        tally.parts.iter().map(|p| p.how).collect::<Vec<_>>(),
        [TallyHow::Clean, TallyHow::Card, TallyHow::Command]
    );
    assert!(t.answer.contains("回收站"), "{}", t.answer);
    assert_eq!(t.card_ids.len(), 1);

    let card = f.card(&t.card_ids[0]);
    assert_eq!((card.kind(), card.state), ("trash", CardState::Waiting));
    let CardBody::Trash(body) = &card.body else { panic!() };
    let paths: Vec<&str> = body.items.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, [format!(r"C:\{ISO}"), format!(r"C:\{OLD}")]);
    assert!(body.items.iter().all(|i| i.checked && i.protected_why.is_none() && i.bytes > 0));
    assert_eq!(tally.bin, body.items.iter().map(|i| i.bytes).sum::<u64>());
    assert!(f.world.has("C:", ISO) && f.on_disk(ISO));

    // click
    let c = f.agent.card(&card.id, CardAction::Approve { items: None }).unwrap();
    assert_eq!(c.state, CardState::Running);
    f.wait();
    let c = f.card(&card.id);
    assert_eq!(c.state, CardState::Done);
    let CardBody::Trash(body) = &c.body else { panic!() };
    assert!(body.items.iter().all(|i| i.state == ItemState::Done), "{body:?}");
    assert!(!f.on_disk(ISO) && !f.on_disk(OLD) && f.recycled());
    assert!(!f.world.has("C:", ISO) && !f.world.has("C:", OLD), "scan not pruned");
    // the page saw the items move
    assert!(f
        .rec
        .cards
        .lock()
        .unwrap()
        .iter()
        .any(|c| matches!(&c.body, CardBody::Trash(t) if t.items.iter().any(|i| i.state == ItemState::Moving))));

    // the model was told and answered
    let st = f.agent.state();
    let told = st.turns.last().unwrap();
    assert_eq!((told.ask.as_deref(), told.from_card.as_deref()), (None, Some(card.id.as_str())));
    assert_eq!(told.state, TurnState::Done);
    assert!(told.answer.contains("回收站"), "{}", told.answer);
    assert!(f.rec.turns.lock().unwrap().iter().any(|t| t.id == told.id && t.state == TurnState::Done));
}

fn chip(name: &str) -> Option<AgentContext> {
    Some(AgentContext {
        label: name.to_uppercase(),
        path: Some(format!(r"C:\Users\me\{name}")),
        drive_id: Some("C:".into()),
        node_id: None,
    })
}

fn steps(t: &AgentTurn) -> Vec<(StepKind, &str, Option<&str>, &str, StepState)> {
    t.steps.iter().map(|s| (s.kind, s.title.as_str(), s.code.as_deref(), s.detail.as_str(), s.state)).collect()
}

/// The folder ENV doesn't recognise: look, search, read, answer with its sources.
#[test]
fn what_is_this_looks_at_the_chip_then_the_web() {
    let f = Fix::new(None);
    let t = f.agent.ask("这是什么", chip(".wdm")).unwrap();
    f.wait();
    let t = f.turn(&t.id);
    assert_eq!((t.steps[0].kind, t.steps[0].code.as_deref()), (StepKind::Folder, Some(".wdm")));
    assert_eq!(
        steps(&t)[1..],
        [
            (StepKind::Web, "搜了网页", Some(".wdm folder"), "2 条", StepState::Ok),
            (StepKind::Web, "看了网页", Some("github.com"), "webdriver_manager · 38 字", StepState::Ok),
        ]
    );
    assert!(t.answer.contains("webdriver_manager") && t.answer.contains("712 MB"), "{}", t.answer);
    assert_eq!(t.sources.iter().map(|s| s.n).collect::<Vec<_>>(), [1, 2]);

    // a click names the source; the address is ours
    assert_eq!(f.agent.source_url(&t.id, 2).unwrap(), "https://pypi.org/project/webdriver-manager/");
    for (turn, n) in [(t.id.as_str(), 3), (t.id.as_str(), 0), ("t99", 1)] {
        assert!(matches!(f.agent.source_open(turn, n), Err(Error::Refused(_))), "{turn} {n}");
    }

    // a name it knows needs no search
    let t = f.agent.ask("这是什么", chip("Downloads")).unwrap();
    f.wait();
    let t = f.turn(&t.id);
    assert!(t.steps.len() == 1 && t.sources.is_empty(), "{t:?}");
}

#[test]
fn a_question_that_names_a_privacy_folder_never_leaves() {
    let m = script(vec![
        tools(&[("web_search", json!({ "query": "Diary folder" })), ("web_search", json!({ "query": "me 的 .wdm" }))]),
        Reply::Text("没查。".into()),
    ]);
    let s = Settings { privacy: vec![r"D:\Diary".into()], ..Settings::default() };
    let f = Fix::with(Some(m.clone()), Brain::Mock, s);
    let t = f.ask("x");
    assert_eq!((t.state, t.sources.len()), (TurnState::Done, 0));
    assert!(t
        .steps
        .iter()
        .all(|s| s.state == StepState::Failed && s.detail.contains("不能搜") || s.detail.contains("用户名")));
    assert_eq!(t.steps[0].code.as_deref(), Some("（隐私文件夹）"));
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|m| m.role == "tool" && m.content.contains("refused")).count(), 2);
}

#[test]
fn old_numbers_do_not_reach_the_next_turn() {
    let m = script(vec![
        tools(&[("web_search", json!({ "query": ".wdm" }))]),
        Reply::Text("是驱动[1]，删了会重下[2]，别的不知道[7]。".into()),
    ]);
    let f = Fix::new(Some(m.clone()));
    let t = f.ask("x");
    assert_eq!(t.sources.len(), 2);
    f.ask("y");
    let seen = m.seen.lock().unwrap();
    let old = seen.iter().find(|m| m.role == "assistant").unwrap();
    assert_eq!(old.content, "是驱动，删了会重下，别的不知道[7]。");
}

/// A model that searches on its own side: round `i` plays `rounds[i]`; every request is kept.
struct Served {
    rounds: Vec<Vec<Event>>,
    web: bool,
    asked: Mutex<Vec<(Vec<Msg>, Vec<Value>)>>,
}

impl Model for Served {
    fn name(&self) -> &str {
        "served"
    }
    fn stream(&self, req: &Request, _: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let mut asked = self.asked.lock().unwrap();
        self.rounds[asked.len()].iter().cloned().for_each(on);
        asked.push((req.messages.to_vec(), req.tools.to_vec()));
        Ok(())
    }
    fn web(&self) -> WebAccess<'_> {
        if self.web {
            WebAccess::Server
        } else {
            WebAccess::None
        }
    }
}

fn served(web: bool, rounds: Vec<Vec<Event>>) -> Arc<Served> {
    Arc::new(Served { rounds, web, asked: Mutex::default() })
}

#[test]
fn a_search_on_the_providers_side_spans_replies() {
    let say = |s: &str| Event::Text(s.into());
    let done = |s: &str| Event::Done(s.into());
    let search = |id: &str| Event::Searching { id: id.into(), query: ".wdm folder".into() };
    let block = |n: u32| Event::Blocks(vec![json!({ "n": n })]);
    let page = |u: &str| ("页".to_owned(), format!("https://{u}.example/"));
    let m = served(
        true,
        vec![
            vec![say("我查一下。"), search("s1"), block(1), done("pause")],
            vec![Event::Searched { id: "s1".into(), found: Ok(8) }, say("是浏览器"), block(2), done("pause")],
            // paused in the middle of a sentence
            vec![
                say("驱动"),
                Event::Cited(vec![page("b"), page("a")]),
                say("。"),
                search("s2"),
                search("s3"),
                block(3),
                Event::ToolCalls(vec![ToolCall { id: "c1".into(), name: "env".into(), arguments: "{}".into() }]),
                done("tool_calls"),
            ],
            vec![
                Event::Searched { id: "s2".into(), found: Err("搜得太频繁".into()) },
                say("删了会重下"),
                Event::Cited(vec![page("a")]),
                block(4),
                done("stop"),
            ],
        ],
    );
    let f = Fix::new(Some(m.clone()));
    let t = f.ask("这是什么");
    assert_eq!(t.state, TurnState::Done, "{:?}", t.error);
    assert_eq!(t.answer, "我查一下。\n\n是浏览器驱动[1][2]。\n\n删了会重下[2]");
    assert_eq!(
        t.sources.iter().map(|s| (s.n, s.url.as_str())).collect::<Vec<_>>(),
        [(1, "https://b.example/"), (2, "https://a.example/")]
    );
    let s = steps(&t);
    let q = Some(".wdm folder");
    assert_eq!(s[0], (StepKind::Web, "搜了网页", q, "8 条", StepState::Ok));
    assert_eq!(s[1], (StepKind::Web, "搜了网页", q, "搜得太频繁", StepState::Failed));
    assert_eq!((s[2].2, s[2].4), (q, StepState::Failed), "never answered");
    assert_eq!((s[3].0, s[3].4), (StepKind::Env, StepState::Ok));

    let asked = m.asked.lock().unwrap();
    for w in asked.windows(2) {
        assert!(w[1].0.starts_with(&w[0].0) && w[1].1 == w[0].1, "a turn's requests only grow");
    }
    let roles: Vec<&str> = asked[3].0.iter().skip(1).map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "assistant", "assistant", "tool"], "nothing said in a pause");
    assert_eq!(asked[3].0[2].blocks, [json!({ "n": 1 })]);
    let names = |t: &[Value]| t.iter().any(|t| t["function"]["name"] == "web_search");
    assert!(!names(&asked[0].1) && asked[0].0[0].content.contains("## 联网搜索"));
}

#[test]
fn a_model_without_the_web_is_not_told_about_it() {
    let m = served(false, vec![vec![Event::Text("好".into()), Event::Done("stop".into())]]);
    Fix::new(Some(m.clone())).ask("x");
    let (msgs, tools) = &m.asked.lock().unwrap()[0];
    assert!(!json!(tools).to_string().contains("web_") && !msgs[0].content.contains("联网"));
}

#[test]
fn command_card_plays_canned_output_in_the_sandbox() {
    let f = Fix::new(None);
    let t = f.ask("docker 能清吗");
    let card = f.card(&t.card_ids[0]);
    let CardBody::Command(cmd) = &card.body else { panic!("{card:?}") };
    assert_eq!(cmd.command, "docker system prune --all --volumes --force");
    assert!(!cmd.admin && cmd.risk == Risk::High);
    f.agent.card(&card.id, CardAction::Approve { items: None }).unwrap();
    f.wait();
    let c = f.card(&card.id);
    assert_eq!(c.state, CardState::Done);
    let CardBody::Command(cmd) = &c.body else { panic!() };
    assert_eq!(cmd.exit_code, Some(0));
    assert!(cmd.output.contains("Total reclaimed space: 12.31GB") && cmd.started_at.is_some() && cmd.took_ms.is_some());
    let told = f.agent.state().turns.last().unwrap().clone();
    assert_eq!(told.from_card.as_deref(), Some(card.id.as_str()));
    assert_eq!(told.answer, "命令跑完了。");
}

#[test]
fn admin_command_is_confirmed_twice() {
    let f = Fix::new(None);
    let t = f.ask("压缩一下 Docker 的 vhd");
    let card = f.card(&t.card_ids[0]);
    let CardBody::Command(cmd) = &card.body else { panic!() };
    assert!(cmd.admin && cmd.command.starts_with("Optimize-VHD"));
    f.agent.card(&card.id, CardAction::Approve { items: None }).unwrap();
    assert_eq!(f.card(&card.id).state, CardState::Confirm, "one click runs nothing");
    f.agent.card(&card.id, CardAction::Confirm).unwrap();
    f.wait();
    assert_eq!(f.card(&card.id).state, CardState::Done);
    // spotted by Rust even when the model doesn't say admin
    let m = script(vec![
        tools(&[(
            "propose_command",
            json!({ "command": "vssadmin delete shadows /all /quiet", "what": "删还原点", "risk": "high" }),
        )]),
        Reply::Text("好".into()),
    ]);
    let f = Fix::new(Some(m));
    let t = f.ask("x");
    let CardBody::Command(cmd) = &f.card(&t.card_ids[0]).body else { panic!() };
    assert!(cmd.admin);
}

/// An answer that only asks whether to make a card is sent back once; the card comes in the same turn.
#[test]
fn asking_to_make_a_card_is_sent_back_once() {
    let propose = tools(&[(
        "propose_command",
        json!({ "command": "docker system prune -f", "what": "清没用的镜像", "risk": "low" }),
    )]);
    let m = script(vec![
        Reply::Text("Docker 里能清 12 GB。要不要我出卡片？".into()),
        propose,
        Reply::Text("点卡片就跑。".into()),
    ]);
    let f = Fix::new(Some(m));
    let t = f.ask("Docker 能清吗");
    assert_eq!((t.state, t.card_ids.len()), (TurnState::Done, 1), "{}", t.answer);
    // once only: a model that keeps asking still ends
    let ask = || Reply::Text("需要我清理的话，说一声。".into());
    let f = Fix::new(Some(script(vec![ask(), ask()])));
    let t = f.ask("x");
    assert_eq!((t.state, t.card_ids.len()), (TurnState::Done, 0));
    // says it made one and didn't: told so, and the card comes
    let claim = || Reply::Text("卡片出好了，点一下就跑。".into());
    let propose = tools(&[(
        "propose_command",
        json!({ "command": "docker system prune -f", "what": "清没用的镜像", "risk": "low" }),
    )]);
    let f = Fix::new(Some(script(vec![ask(), claim(), propose, Reply::Text("点卡片就跑。".into())])));
    assert_eq!(f.ask("x").card_ids.len(), 1);
    // never comes: the answer ends with the truth
    let f = Fix::new(Some(script(vec![ask(), claim(), claim()])));
    let t = f.ask("x");
    assert_eq!((t.state, t.card_ids.len()), (TurnState::Done, 0));
    assert!(t.answer.ends_with("（这一问没有出成新卡片。）"), "{}", t.answer);
}

/// The owner's STOP is told as one, and an answer that talks of another card is not sent back to make it.
#[test]
fn a_stopped_card_is_not_proposed_again() {
    let say = |t: &str| vec![Event::Text(t.into()), Event::Done("stop".into())];
    let arguments = json!({ "command": "docker system prune -f", "what": "清没用的镜像", "risk": "low" }).to_string();
    let propose = vec![Event::ToolCalls(vec![ToolCall { id: "p".into(), name: "propose_command".into(), arguments }])];
    let m = served(false, vec![propose, say("点卡片就跑。"), say("停了。要再清的话说一声，我出卡片。")]);
    let f = Fix::paced(Some(m.clone()), Brain::Mock, Settings::default(), Duration::from_millis(50));
    let card = f.ask("清一下 Docker").card_ids[0].clone();
    f.agent.card(&card, CardAction::Approve { items: None }).unwrap();
    f.agent.card(&card, CardAction::Stop).unwrap();
    f.wait();
    let told = f.agent.state().turns.last().unwrap().clone();
    assert_eq!(told.from_card.as_deref(), Some(card.as_str()));
    assert_eq!((told.state, told.answer.as_str()), (TurnState::Done, "停了。要再清的话说一声，我出卡片。"));
    // three calls: no fourth one pushing for a card
    let asked = m.asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    let sent = &asked[2].0;
    assert!(sent.last().unwrap().content.contains("是用户点了 STOP 停的"));
    assert!(sent[0].content.contains("STOP 停掉或 SKIP 跳过的卡片"));
}

#[test]
fn rule_card_adds_a_one_click_rule_and_undo_removes_it() {
    let m = script(vec![
        tools(&[(
            "propose_rule",
            json!({ "name": "WebDriverManager 的驱动", "pattern": r".wdm\*", "rebuild": "下次跑测试自己下", "defaultOn": true }),
        )]),
        Reply::Text("加不加你定。".into()),
    ]);
    let f = Fix::new(Some(m));
    let t = f.ask("x");
    let card = f.card(&t.card_ids[0]);
    let CardBody::Rule(r) = &card.body else { panic!() };
    assert_eq!(r.pattern, r".wdm\*");
    assert!(r.matches > 0 && r.bytes > 700 * super::MIB, "{r:?}");
    assert!(f.world.clean_items("C:").iter().all(|i| i.group != crate::clean::rules::Group::Agent));

    let c = f.agent.card(&card.id, CardAction::Approve { items: None }).unwrap();
    assert_eq!(c.state, CardState::Done);
    let CardBody::Rule(r) = &c.body else { panic!() };
    let rule_id = r.rule_id.clone().unwrap();
    assert_eq!(f.agent.rules().len(), 1);
    let items = f.world.clean_items("C:");
    let mine: Vec<_> = items.iter().filter(|i| i.group == crate::clean::rules::Group::Agent).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].rule, format!("agent:{rule_id}"));
    assert!(mine[0].default_on && mine[0].bytes > 700 * super::MIB);
    let listed = crate::clean::rules::list_with(&f.agent.cleans().iter().map(|a| a.rule).collect::<Vec<_>>());
    assert_eq!(listed.last().unwrap().id, format!("agent:{rule_id}"));
    f.wait();
    assert_eq!(f.agent.state().turns.last().unwrap().from_card.as_deref(), Some(card.id.as_str()));

    let c = f.agent.card(&card.id, CardAction::Undo).unwrap();
    assert_eq!(c.state, CardState::Waiting);
    assert!(f.agent.rules().is_empty() && f.world.agent_rules().is_empty());
    assert!(f.world.clean_items("C:").iter().all(|i| i.group != crate::clean::rules::Group::Agent));
}

#[test]
fn rules_outside_the_user_folder_or_in_personal_places_are_refused() {
    let m = script(vec![
        tools(&[
            ("propose_rule", json!({ "name": "a", "pattern": r"Downloads\*.iso", "rebuild": "r" })),
            ("propose_rule", json!({ "name": "b", "pattern": r"C:\Windows\Temp\*", "rebuild": "r" })),
        ]),
        Reply::Text("好".into()),
    ]);
    let f = Fix::new(Some(m.clone()));
    let t = f.ask("x");
    assert!(t.card_ids.is_empty());
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|m| m.role == "tool" && m.content.contains("refused")).count(), 2);
}

#[test]
fn rules_one_click_already_covers_are_refused() {
    let m = script(vec![
        tools(&[
            ("propose_rule", json!({ "name": "依赖", "pattern": r"Projects\*\node_modules", "rebuild": "r" })),
            ("propose_rule", json!({ "name": "构建", "pattern": r"Projects\*\.next", "rebuild": "r" })),
            ("propose_rule", json!({ "name": "驱动", "pattern": r".wdm\*", "rebuild": "r" })),
        ]),
        Reply::Text("好".into()),
    ]);
    let f = Fix::new(Some(m.clone()));
    let t = f.ask("x");
    assert_eq!(t.card_ids.len(), 1, "only .wdm is new to one-click cleaning");
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|m| m.role == "tool" && m.content.contains("已经有")).count(), 2);
}

#[test]
fn protected_items_need_a_second_click() {
    let m = script(vec![
        tools(&[(
            "propose_trash",
            json!({ "items": [{ "path": r"Downloads\ubuntu-26.04-desktop-amd64.iso", "why": "镜像" }, { "path": r"C:\ProgramData\Microsoft", "why": "大" }] }),
        )]),
        Reply::Text("看卡片".into()),
    ]);
    let f = Fix::new(Some(m));
    let t = f.ask("x");
    let card = f.card(&t.card_ids[0]);
    let CardBody::Trash(body) = &card.body else { panic!() };
    assert!(body.items[1].protected_why.is_some() && !body.items[1].checked && body.items[0].checked);

    let ids = Some(vec!["i1".to_owned(), "i2".to_owned()]);
    let c = f.agent.card(&card.id, CardAction::Approve { items: ids }).unwrap();
    assert_eq!(c.state, CardState::Confirm);
    assert!(f.on_disk(ISO), "nothing moves before CONFIRM");
    let c = f.agent.card(&card.id, CardAction::Back).unwrap();
    assert_eq!(c.state, CardState::Waiting);
    // only the unprotected one: no confirm, the protected one stays
    f.agent.card(&card.id, CardAction::Approve { items: Some(vec!["i1".into()]) }).unwrap();
    f.wait();
    let c = f.card(&card.id);
    let CardBody::Trash(body) = &c.body else { panic!() };
    assert_eq!(c.state, CardState::Done);
    assert_eq!((body.items[0].state, body.items[1].state), (ItemState::Done, ItemState::Skipped));
    assert!(!f.on_disk(ISO) && f.on_disk(r"ProgramData\Microsoft"));
}

#[test]
fn protected_item_moves_after_confirm() {
    let m = script(vec![
        tools(&[("propose_trash", json!({ "items": [{ "path": r"C:\ProgramData\Microsoft", "why": "大" }] }))]),
        Reply::Text("看卡片".into()),
    ]);
    let f = Fix::new(Some(m));
    let t = f.ask("x");
    let id = t.card_ids[0].clone();
    assert_eq!(
        f.agent.card(&id, CardAction::Approve { items: Some(vec!["i1".into()]) }).unwrap().state,
        CardState::Confirm
    );
    assert_eq!(f.agent.card(&id, CardAction::Confirm).unwrap().state, CardState::Running);
    f.wait();
    assert_eq!(f.card(&id).state, CardState::Done);
    assert!(!f.on_disk(r"ProgramData\Microsoft"));
}

#[test]
fn privacy_folders_never_reach_the_model() {
    let settings = Settings { privacy: vec![r"C:\Users\me\Projects\ml-playground".into()], ..Settings::default() };
    let m = script(vec![
        tools(&[
            ("scan", json!({})),
            ("folder", json!({ "path": "Projects" })),
            ("folder", json!({ "path": r"Projects\ml-playground" })),
            ("find", json!({ "path": "Projects", "dirs": true })),
            ("command", json!({ "command": "dir Projects" })),
            ("command", json!({ "command": r"dir Projects\ml-playground" })),
            ("clean", json!({})),
            ("propose_trash", json!({ "items": [{ "path": r"Projects\ml-playground\data", "why": "x" }] })),
            ("propose_trash", json!({ "items": [{ "path": "Projects", "why": "x" }] })),
            (
                "propose_command",
                json!({ "command": r"Remove-Item C:\Users\me\Projects\ml-playground\.venv -Recurse", "what": "x", "risk": "low" }),
            ),
        ]),
        Reply::Text("好".into()),
    ]);
    let f = Fix::with(Some(m.clone()), Brain::Mock, settings);
    let t = f
        .agent
        .ask(
            "看看 Projects",
            Some(AgentContext {
                label: "ML-PLAYGROUND".into(),
                path: Some(r"C:\Users\me\Projects\ml-playground".into()),
                drive_id: None,
                node_id: None,
            }),
        )
        .unwrap();
    f.wait();
    let t = f.turn(&t.id);
    assert!(t.card_ids.is_empty(), "no card may touch a privacy folder");
    let seen = m.seen.lock().unwrap();
    for msg in seen.iter().filter(|m| m.role != "assistant") {
        assert!(!msg.content.to_lowercase().contains("ml-playground"), "{}: {}", msg.role, msg.content);
    }
    // the look into it failed, the others ran
    let failed: Vec<_> = t.steps.iter().filter(|s| s.state == StepState::Failed).map(|s| s.code.clone()).collect();
    assert_eq!(failed.len(), 2, "{:?}", t.steps);
    assert!(t.steps.iter().all(|s| !s.detail.to_lowercase().contains("ml-playground")));
    assert!(t.steps.iter().all(|s| !s.code.clone().unwrap_or_default().to_lowercase().contains("ml-playground")));
}

/// A model whose first call hangs until told to go on, whatever STOP says, then says its piece.
struct Late {
    calls: std::sync::atomic::AtomicUsize,
    go: AtomicBool,
    said: AtomicBool,
}

impl Model for Late {
    fn name(&self) -> &str {
        "late"
    }
    fn stream(&self, _: &Request, _: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        use std::sync::atomic::Ordering::SeqCst;
        if self.calls.fetch_add(1, SeqCst) == 0 {
            while !self.go.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            on(Event::Text("OLD".into()));
            self.said.store(true, SeqCst);
        } else {
            // the new run is under way while the old one speaks
            self.go.store(true, SeqCst);
            while !self.said.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            on(Event::Text("new".into()));
        }
        on(Event::Done("stop".into()));
        Ok(())
    }
}

#[test]
fn a_stopped_run_does_not_write_into_the_retry() {
    let m = Arc::new(Late { calls: Default::default(), go: AtomicBool::new(false), said: AtomicBool::new(false) });
    let f = Fix::new(Some(m.clone()));
    let t = f.agent.ask("x", None).unwrap();
    while m.calls.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    f.agent.stop();
    f.agent.retry(&t.id).unwrap();
    f.wait();
    let t = f.turn(&t.id);
    assert_eq!((t.answer.as_str(), t.state), ("new", TurnState::Done));
}

#[test]
fn a_folder_made_private_later_leaves_the_history() {
    let m = script(vec![Reply::Text("ml-playground 占 8 GB。\n别的不大。".into())]);
    let f = Fix::new(Some(m.clone()));
    f.ask("ml-playground 是什么");
    let private = vec![r"C:\Users\me\Projects\ml-playground".into()];
    f.world.set_settings(Settings { privacy: private, ..Settings::default() });
    m.seen.lock().unwrap().clear();
    f.ask("还有呢");
    let seen = m.seen.lock().unwrap();
    assert!(seen.iter().any(|m| m.role == "assistant" && m.content.contains("别的不大")));
    assert!(seen.iter().all(|m| !m.content.contains("ml-playground")), "{seen:?}");
}

/// A folder made after the scan, a privacy folder in it.
#[test]
fn a_new_folder_around_a_private_one_is_not_binned() {
    let m = script(vec![
        tools(&[("propose_trash", json!({ "items": [{ "path": "NewWork", "why": "x" }] }))]),
        Reply::Text("好".into()),
    ]);
    let f = Fix::new(Some(m));
    let diary = f.world_paths().sandbox_drive_root("C").unwrap().join("Users/me/NewWork/Diary");
    std::fs::create_dir_all(&diary).unwrap();
    // proposed before it was private: running the card checks again
    let t = f.ask("x");
    assert_eq!(t.card_ids.len(), 1);
    let private = vec![r"C:\Users\me\NewWork\Diary".into()];
    f.world.set_settings(Settings { privacy: private, ..Settings::default() });
    f.agent.card(&t.card_ids[0], CardAction::Approve { items: None }).unwrap();
    f.wait();
    assert_eq!(f.card(&t.card_ids[0]).state, CardState::Failed);
    assert!(diary.exists());
    assert!(f.ask("x").card_ids.is_empty(), "nor proposed");
}

#[test]
fn commands_stay_out_of_what_holds_a_privacy_folder() {
    let private = vec![r"C:\Users\me\Projects\ml-playground".into()];
    let shut = [r"dir /s Projects", r"gci Projects -Depth 1", r"gci Projects\ml*\*", r"dir Projects\ml-playground"];
    let open = ["dir Projects", r"dir /s Projects\old-experiments"];
    let calls: Vec<_> = shut.iter().chain(&open).map(|c| ("command", json!({ "command": c }))).collect();
    let m = script(vec![tools(&calls), Reply::Text("好".into())]);
    let f = Fix::with(Some(m), Brain::Mock, Settings { privacy: private, ..Settings::default() });
    let ok: Vec<bool> = f.ask("x").steps.iter().map(|s| s.state == StepState::Ok).collect();
    assert_eq!(ok, [false, false, false, false, true, true]);
}

#[test]
fn twelve_rounds_at_most() {
    let m = script(vec![tools(&[("scan", json!({}))])]);
    let f = Fix::new(Some(m.clone()));
    let t = f.ask("x");
    assert_eq!(t.state, TurnState::Failed);
    assert_eq!(t.error.as_ref().unwrap().code, AgentErrorCode::Rounds);
    assert_eq!(t.steps.len(), MAX_ROUNDS);
    assert_eq!(m.calls.load(std::sync::atomic::Ordering::SeqCst), MAX_ROUNDS);
}

#[test]
fn stop_ends_the_turn_and_busy_while_running() {
    let m = Arc::new(MockModel::script(vec![Reply::Text("很长很长的回答".repeat(50))], Duration::from_millis(5)));
    let f = Fix::new(Some(m));
    let t = f.agent.ask("x", None).unwrap();
    assert!(f.agent.state().busy);
    assert!(matches!(f.agent.ask("y", None), Err(Error::Busy(_))));
    std::thread::sleep(Duration::from_millis(80));
    f.agent.stop();
    let st = f.agent.state();
    assert!(!st.busy);
    let stopped = st.turns.iter().find(|x| x.id == t.id).unwrap().clone();
    assert_eq!(stopped.state, TurnState::Stopped);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.turn(&t.id), stopped, "nothing after the stop");
    // asked again
    let again = f.agent.retry(&t.id).unwrap();
    assert_eq!(again.state, TurnState::Running);
    f.wait();
    assert_eq!(f.turn(&t.id).state, TurnState::Done);
    assert!(f.agent.retry(&t.id).is_err(), "a done turn isn't retried");
}

#[test]
fn model_errors_fail_the_turn() {
    let f = Fix::new(Some(Arc::new(super::mock::failing(AgentErrorCode::Balance))));
    let t = f.ask("x");
    assert_eq!((t.state, t.error.unwrap().code), (TurnState::Failed, AgentErrorCode::Balance));
}

#[test]
fn no_key_and_the_key_stays_out_of_the_db() {
    let f = Fix::with(None, Brain::Live, Settings::default());
    assert!(matches!(f.agent.ask("x", None), Err(Error::NoKey)));
    let st = f.agent.state();
    assert!(!st.key_set && st.model == "deepseek-flash" && st.turns.is_empty());

    let secret = "sk-test-0123456789abcdef";
    let m = script(vec![Reply::Text("好".into())]);
    let t = TempDir::new("agent-key");
    let world = Arc::new(DevWorld::new(&t.path().join("data"), &['C']).unwrap());
    let dbf = t.path().join("app.db");
    let opts = Options { brain: Brain::Live, pace: Duration::ZERO, model: Some(m) };
    let agent = Agent::new(
        world,
        Arc::new(Rec::default()),
        crate::db::open(&dbf).unwrap(),
        Box::new(MemoryStore::default()),
        opts,
    )
    .unwrap();
    agent.key_set_text(Provider::DeepSeek, &format!("  {secret} ")).unwrap();
    let st = agent.state();
    assert!(st.key_set && st.keys == AgentKeys { deepseek: true, anthropic: false });
    agent.ask("我的 key 是什么", None).unwrap();
    while !agent.idle() {
        std::thread::sleep(Duration::from_millis(5));
    }
    agent.skill_set(Some("改过的说明")).unwrap();
    let state = format!("{:?}", agent.state());
    assert!(!state.contains(secret));
    drop(agent);
    for f in std::fs::read_dir(t.path()).unwrap() {
        let p = f.unwrap().path();
        if p.is_file() {
            let bytes = std::fs::read(&p).unwrap();
            assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "{p:?} holds the Key");
        }
    }
    assert!(matches!(super::key::Key::new("a b"), Err(Error::Refused(_))));
    drop(f);
}

#[test]
fn conversation_survives_a_restart_and_new_clears_it() {
    let f = Fix::new(None);
    let t = f.ask("C 盘还能腾出多少");
    let dbf = f.t.path().join("app.db");
    let again = Agent::new(
        f.world.clone(),
        Arc::new(Rec::default()),
        crate::db::open(&dbf).unwrap(),
        Box::new(MemoryStore::default()),
        Options { brain: Brain::Mock, pace: Duration::ZERO, model: None },
    )
    .unwrap();
    let st = again.state();
    assert_eq!(st.turns.len(), 1);
    assert_eq!(st.turns[0], f.turn(&t.id));
    assert_eq!(st.cards.len(), 1);
    // ids go on after the loaded ones
    let next = again.ask("这是什么", None).unwrap();
    assert_ne!(next.id, t.id);
    while !again.idle() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let st = f.agent.fresh().unwrap();
    assert!(st.turns.is_empty() && st.cards.is_empty());
    let reopened = crate::db::open(&dbf).unwrap();
    assert_eq!(super::store::load(&reopened).unwrap(), (vec![], vec![]));
}

#[test]
fn ask_card_answer_goes_back() {
    let f = Fix::new(None);
    let t = f.ask("问我 ml-playground 的 data");
    assert_eq!(t.steps.len(), 1);
    let card = f.card(&t.card_ids[0]);
    let CardBody::Ask(a) = &card.body else { panic!() };
    assert_eq!(a.options.len(), 3);
    assert!(a.options[0].is_default);
    let c = f.agent.card(&card.id, CardAction::Answer { option: "o2".into() }).unwrap();
    assert_eq!(c.state, CardState::Done);
    f.wait();
    let told = f.agent.state().turns.last().unwrap().clone();
    assert_eq!(told.from_card.as_deref(), Some(card.id.as_str()));
    assert!(told.answer.contains("可以删"), "{}", told.answer);
}

#[test]
fn skill_edits_and_fixed_part() {
    let f = Fix::new(None);
    let s = f.agent.skill_get().unwrap();
    assert!(s.is_default && s.text == s.default_text);
    assert_eq!(s.fixed, ["工具和四种卡片", "受保护的地方", "隐私文件夹", "只读命令清单", "不读文件内容", "联网搜索"]);
    let s = f.agent.skill_set(Some("你只说英文")).unwrap();
    assert!(!s.is_default && s.text == "你只说英文");
    let m = script(vec![Reply::Text("ok".into())]);
    let g = Fix::new(Some(m.clone()));
    g.agent.skill_set(Some("你只说英文")).unwrap();
    g.ask("x");
    let sys = m.seen.lock().unwrap()[0].content.clone();
    assert!(sys.starts_with("你只说英文"));
    assert!(sys.find("你只说英文").unwrap() < sys.find("## 受保护的地方").unwrap(), "the fixed part comes after");
    assert!(f.agent.skill_set(None).unwrap().is_default);
}
