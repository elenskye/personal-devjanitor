//! MOVE cards over the fake C: and D:.

use super::super::cards::{act, Do};
use super::super::devworld::DevWorld;
use super::super::key::MemoryStore;
use super::super::run::{Agent, Brain, Options, Sink};
use super::super::types::*;
use super::*;
use crate::settings::Settings;
use crate::testutil::TempDir;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const OLD: &str = r"C:\Users\me\Projects\old-experiments";

struct Fix {
    world: DevWorld,
    /// Last: dropped after what may hold files in it open.
    _t: TempDir,
}

fn world(tag: &str, letters: &[char]) -> Fix {
    let t = TempDir::new(tag);
    let world = DevWorld::new(&t.path().join("data"), letters).unwrap();
    Fix { _t: t, world }
}

impl Fix {
    fn ask(&self, a: Value) -> Result<MoveBody, String> {
        let (settings, env) = (self.world.settings(), self.world.clean_env());
        let (privacy, stop) = (Privacy::new(&settings), AtomicBool::new(false));
        let c = Ctx {
            world: &self.world,
            settings: &settings,
            env: &env,
            agent: &[],
            privacy: &privacy,
            stop: &stop,
            cards: &[],
            web: None,
        };
        propose(&c, &a)
    }

    fn go(&self, m: &MoveBody) -> Result<Moved, Fail> {
        run(&self.world, &Privacy::new(&self.world.settings()), m, &AtomicBool::new(false), &mut |_| {})
    }

    fn disk(&self, full: &str) -> PathBuf {
        place(&self.world, &full[..2]).unwrap().root().unwrap().join(full[3..].replace('\\', "/"))
    }
}

#[test]
fn what_is_proposed_and_what_is_refused() {
    let f = world("moving-propose", &['C', 'D', 'E']);
    let m = f.ask(json!({ "path": r"Projects\OLD-experiments", "why": "旧" })).unwrap();
    assert_eq!((m.from.as_str(), m.to.as_str()), (OLD, r"D:\Moved\old-experiments"));
    assert_eq!((m.what, m.link, m.admin, m.back), (Kind::Folder, false, false, false));
    assert!(m.bytes > GIB && m.files > 0);
    assert_eq!(m.drives.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["D:"], "exFAT and C: are out");
    let m = f.ask(json!({ "path": "Documents", "drive": "d:", "why": "x" })).unwrap();
    assert_eq!((m.what, m.link), (Kind::Known, false));
    let no = |a: Value, why: &str| {
        let e = f.ask(a.clone()).unwrap_err();
        assert!(e.contains(why), "{a}: {e}");
    };
    no(json!({ "path": "nope", "why": "x" }), "不在盘上");
    no(json!({ "path": r"C:\Windows", "why": "x" }), "受保护");
    no(json!({ "path": r"C:\Users\me", "why": "x" }), "里面有 Windows 的文件夹");
    no(json!({ "path": OLD, "drive": "E:", "why": "x" }), "NTFS");
    no(json!({ "path": OLD, "drive": "Z:", "why": "x" }), "没有 Z:");
    no(json!({ "path": OLD, "drive": "C:", "why": "x" }), "没有别的盘");
    no(json!({ "path": r"Downloads\ubuntu-26.04-desktop-amd64.iso", "why": "x" }), "只搬文件夹");
    no(json!({ "path": OLD, "backTo": r"D:\x", "why": "x" }), "搬回来的只能是");
    // privacy: itself, in it, around it
    for p in [OLD.to_owned(), r"C:\Users\me\Projects".into(), format!(r"{OLD}\x")] {
        f.world.set_settings(Settings { privacy: vec![p.clone()], ..Settings::default() });
        assert!(f.ask(json!({ "path": OLD, "why": "x" })).is_err(), "{p}");
    }
}

#[test]
fn there_and_back_again() {
    let f = world("moving-run", &['C', 'D']);
    let m = f.ask(json!({ "path": OLD, "why": "旧" })).unwrap();
    let moved = f.go(&m).unwrap();
    assert!(moved.files > 0 && moved.left.is_none());
    assert!(f.disk(&m.to).is_dir() && !engine::there(&f.disk(OLD)));
    assert!(!f.world.has("C:", r"Users\me\Projects\old-experiments"), "the scan drops it");
    // a second one of the same name gets its own
    std::fs::create_dir(f.disk(OLD)).unwrap();
    std::fs::write(f.disk(OLD).join("x"), b"x").unwrap();
    assert_eq!(f.ask(json!({ "path": OLD, "why": "旧" })).unwrap().to, r"D:\Moved\old-experiments 2");
    let back = json!({ "path": m.to, "backTo": OLD, "why": "回" });
    assert!(f.ask(back.clone()).unwrap_err().contains("已经有"));
    assert!(matches!(f.go(&MoveBody { back: true, ..m.clone() }), Err(Fail::Failed(_))));
    std::fs::remove_file(f.disk(OLD).join("x")).unwrap();
    // an empty folder some program made again is no obstacle
    let b = f.ask(back).unwrap();
    assert!(b.back && b.proposed_back && b.drives.is_empty() && (b.from.as_str(), b.to.as_str()) == (OLD, &m.to));
    f.go(&b).unwrap();
    assert!(f.disk(OLD).is_dir() && !engine::there(&f.disk(&m.to)));

    // a program's folder keeps its old path working; the way back knows it by the link
    let app = r"C:\Users\me\AppData\Local\Docker";
    let m = f.ask(json!({ "path": app, "why": "大" })).unwrap();
    assert_eq!((m.what, m.link, m.admin), (Kind::App, true, false));
    f.go(&m).unwrap();
    assert!(engine::is_link(&f.disk(app)) && f.disk(app).join("wsl").is_dir());
    assert!(f.ask(json!({ "path": app, "why": "x" })).unwrap_err().contains("联接"));
    assert!(f.ask(json!({ "path": m.to, "why": "x" })).unwrap_err().contains("backTo"));
    let b = f.ask(json!({ "path": m.to, "backTo": app, "why": "回" })).unwrap();
    assert!(b.link && b.what == Kind::App);
    f.go(&b).unwrap();
    assert!(f.disk(app).is_dir() && !engine::is_link(&f.disk(app)));
}

/// Two cards for one new place: the second takes the next name. Cut short: it keeps its place, and the card
/// says so.
#[test]
fn a_taken_place_and_a_half_done_move() {
    let f = world("moving-taken", &['C', 'D']);
    let mut m = f.ask(json!({ "path": OLD, "why": "x" })).unwrap();
    assert!(!half_way(&f.world, &m));
    std::fs::create_dir_all(f.disk(&m.to)).unwrap();
    refresh(&f.world, &mut m);
    assert_eq!((m.to.as_str(), m.drives[0].to.as_str()), (r"D:\Moved\old-experiments 2", m.to.as_str()));
    let old = engine::suffixed(&f.disk(OLD), engine::OLD);
    std::fs::rename(f.disk(OLD), &old).unwrap();
    assert!(half_way(&f.world, &m));
    assert!(f.ask(json!({ "path": format!("{OLD}.dj-old"), "why": "x" })).unwrap_err().contains("没搬完"));
    m.resume = true;
    f.go(&m).unwrap();
    assert!(f.disk(&m.to).is_dir() && !engine::there(&old) && !half_way(&f.world, &m));
}

fn card(admin: bool, back: bool) -> AgentCard {
    let d = |id: &str| MoveDrive { id: id.into(), label: String::new(), free: 9, to: format!(r"{id}\Moved\x") };
    let plan = Plan { kind: Kind::App, known: None, admin };
    let body = body(r"C:\x".into(), r"D:\Moved\x".into(), plan, (1, 2), "w".into(), vec![d("D:"), d("F:")], back);
    AgentCard { id: "c1".into(), turn_id: "t1".into(), state: CardState::Waiting, at: 0, body: CardBody::Move(body) }
}

fn of(c: &mut AgentCard) -> &mut MoveBody {
    let CardBody::Move(m) = &mut c.body else { panic!("a move card") };
    m
}

#[test]
fn clicks() {
    use CardAction as A;
    use CardState as S;
    let approve = A::Approve { items: None };
    let mut c = card(false, false);
    act(&mut c, &A::Drive { drive: "f:".into() }).unwrap();
    assert_eq!(of(&mut c).to, r"F:\Moved\x");
    assert!(act(&mut c, &A::Drive { drive: "G:".into() }).is_err() && act(&mut c, &A::MoveBack).is_err());
    assert_eq!(act(&mut c, &approve).unwrap(), Do::RunMove);
    assert_eq!(act(&mut c, &A::Stop).unwrap(), Do::StopCommand);
    assert!(matches!(act(&mut c, &A::Drive { drive: "D:".into() }), Err(Error::Busy(_))));
    // failed: again, or somewhere else; interrupted: only again
    c.state = S::Failed;
    of(&mut c).detail = Some("满".into());
    of(&mut c).resume = true;
    assert!(act(&mut c, &A::Drive { drive: "D:".into() }).is_err());
    of(&mut c).resume = false;
    act(&mut c, &A::Drive { drive: "D:".into() }).unwrap();
    assert_eq!((c.state, of(&mut c).detail.clone()), (S::Waiting, None));
    // done: back, once; what is away can't be skipped
    c.state = S::Done;
    assert_eq!(act(&mut c, &A::MoveBack).unwrap(), Do::RunMove);
    c.state = S::Failed;
    assert!(act(&mut c, &A::Skip).is_err());
    let mut stays = c.clone();
    act(&mut stays, &A::Back).unwrap();
    assert_eq!((stays.state, of(&mut stays).back), (S::Done, false));
    assert_eq!(act(&mut c, &A::Retry).unwrap(), Do::RunMove);
    assert!(of(&mut c).back);
    c.state = S::Done;
    assert!(act(&mut c, &A::MoveBack).is_err());

    // admin: one more click each time
    let mut c = card(true, false);
    assert_eq!(act(&mut c, &approve).unwrap(), Do::Show);
    assert_eq!(c.state, S::Confirm);
    act(&mut c, &A::Back).unwrap();
    assert_eq!(c.state, S::Waiting);
    act(&mut c, &approve).unwrap();
    assert_eq!(act(&mut c, &A::Confirm).unwrap(), Do::RunMove);
    c.state = S::Done;
    assert_eq!(act(&mut c, &A::MoveBack).unwrap(), Do::Show);
    assert_eq!(c.state, S::Confirm);
    assert!(act(&mut c, &A::Skip).is_err(), "it is away");
    act(&mut c, &A::Back).unwrap();
    assert_eq!((c.state, of(&mut c).back), (S::Done, false));
    c.state = S::Failed;
    of(&mut c).detail = Some("没给".into());
    act(&mut c, &A::Retry).unwrap();
    act(&mut c, &A::Back).unwrap();
    assert_eq!(c.state, S::Failed);

    let mut c = card(false, true);
    assert!(act(&mut c, &A::Drive { drive: "F:".into() }).is_err());
    assert_eq!(act(&mut c, &approve).unwrap(), Do::RunMove);
    c.state = S::Done;
    assert!(act(&mut c, &A::MoveBack).is_err());
}

#[derive(Default)]
struct Rec(Mutex<Vec<AgentCard>>);

impl Sink for Rec {
    fn turn(&self, _: &AgentTurn) {}
    fn card(&self, c: &AgentCard) {
        self.0.lock().unwrap().push(c.clone());
    }
}

/// Asked, clicked, moved, told, moved back; CLEAR; back again from a fresh card.
#[test]
fn the_whole_way_in_the_agent() {
    let t = TempDir::new("moving-agent");
    let world = Arc::new(DevWorld::new(&t.path().join("data"), &['C', 'D']).unwrap());
    let (rec, db) = (Arc::new(Rec::default()), crate::db::open(&t.path().join("app.db")).unwrap());
    let opts = Options { brain: Brain::Mock, pace: Duration::ZERO, model: None };
    let a = Agent::new(world.clone(), rec.clone(), db, Box::new(MemoryStore::default()), opts).unwrap();
    let wait = || {
        let t0 = Instant::now();
        while !a.idle() {
            assert!(t0.elapsed() < Duration::from_secs(20), "never went idle");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let last = || a.state().cards.last().cloned().unwrap();
    a.ask("把旧项目搬走", None).unwrap();
    wait();
    let c = last();
    assert_eq!((c.kind(), c.state), ("move", CardState::Waiting));
    a.card(&c.id, CardAction::Approve { items: None }).unwrap();
    wait();
    let c = last();
    assert_eq!(c.state, CardState::Done, "{c:?}");
    assert!(world.has("D:", "") && !world.has("C:", r"Users\me\Projects\old-experiments"));
    assert!(a.state().turns.last().unwrap().answer.contains("搬好了"));
    assert!(rec.0.lock().unwrap().iter().any(|c| matches!(&c.body, CardBody::Move(m) if m.phase.is_some())));
    a.card(&c.id, CardAction::MoveBack).unwrap();
    wait();
    assert_eq!(last().state, CardState::Done);
    a.ask("再搬一次", None).unwrap();
    wait();
    a.card(&last().id, CardAction::Approve { items: None }).unwrap();
    wait();
    assert_eq!(last().state, CardState::Done, "{:?}", last());
    // cut short in between: CLEAR would lose the card that can finish it
    let on = |d: &str, rel: &str| place(world.as_ref(), d).unwrap().path_of(rel).unwrap();
    let (to, old) = (on("D:", r"Moved\old-experiments"), engine::suffixed(&on("C:", &OLD[3..]), engine::OLD));
    std::fs::rename(&to, &old).unwrap();
    assert!(matches!(a.fresh(), Err(Error::Busy(_))));
    std::fs::rename(&old, &to).unwrap();
    assert!(a.fresh().unwrap().cards.is_empty());
    a.ask("搬回来", None).unwrap();
    wait();
    let c = last();
    assert!(matches!(&c.body, CardBody::Move(m) if m.proposed_back), "{:?}", a.state().turns);
    a.card(&c.id, CardAction::Approve { items: None }).unwrap();
    wait();
    assert_eq!(last().state, CardState::Done);
    assert!(place(world.as_ref(), "C:").unwrap().path_of(&OLD[3..]).unwrap().is_dir());
}
