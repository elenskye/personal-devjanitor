//! The Agent's part of the page contract (`src/api/types.ts`, Phase 7): serde shapes only, camelCase.
//! `AgentCard` is tagged by `kind` (its base fields flattened beside the kind's), `CardAction` by `act`.

use crate::relocate::{Kind, Phase};
use serde::{Deserialize, Serialize};

/// What a question is about: the chip in the prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContext {
    pub label: String,
    pub path: Option<String>,
    pub drive_id: Option<String>,
    pub node_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Scan,
    Folder,
    Find,
    Env,
    Clean,
    Command,
    /// A web search, or a page read (its host is `code`).
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Running,
    Ok,
    Failed,
}

/// A read-only tool call, shown as a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStep {
    pub id: String,
    pub kind: StepKind,
    /// '看了扫描结果' · '看了' · '跑了' (the path / command is `code`).
    pub title: String,
    pub code: Option<String>,
    pub detail: String,
    pub state: StepState,
    pub ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TallyHow {
    Clean,
    Card,
    Bin,
    Command,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TallyPart {
    pub label: String,
    pub bytes: u64,
    pub how: TallyHow,
    pub note: Option<String>,
}

/// The big number and its parts. `direct` and `bin` are summed by Rust (`tools::tally`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTally {
    pub direct: u64,
    pub bin: u64,
    pub parts: Vec<TallyPart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentErrorCode {
    Network,
    Auth,
    Balance,
    Rate,
    Server,
    Bad,
    Rounds,
    NoKey,
}

/// A failed model call (or a turn that ran out of tool rounds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentError {
    pub code: AgentErrorCode,
    pub status: Option<u16>,
    /// For the page (Chinese, short).
    pub message: String,
    /// The service's own words, when it gave some (never the Key: it is not in any response).
    pub detail: Option<String>,
    pub retry_after_sec: Option<u64>,
}

impl AgentError {
    pub fn new(code: AgentErrorCode, message: impl Into<String>) -> AgentError {
        AgentError { code, status: None, message: message.into(), detail: None, retry_after_sec: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// A web page the answer cites as `[n]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSource {
    pub n: u32,
    pub title: String,
    /// http(s), checked (`web::page_url`).
    pub url: String,
}

/// One question (or one card result) and the Agent's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurn {
    pub id: String,
    pub ask: Option<String>,
    pub context: Option<AgentContext>,
    pub from_card: Option<String>,
    pub at: i64,
    pub steps: Vec<AgentStep>,
    pub answer: String,
    /// The pages behind the `[n]` in the answer (turns stored before v1.0.5 have none).
    #[serde(default)]
    pub sources: Vec<WebSource>,
    pub tally: Option<AgentTally>,
    pub card_ids: Vec<String>,
    pub state: TurnState,
    pub error: Option<AgentError>,
    pub took_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardState {
    Waiting,
    Confirm,
    Running,
    Done,
    Partial,
    Failed,
    Skipped,
}

impl CardState {
    /// Finished one way or another (no more actions but `undo` / `retry`).
    pub fn is_final(self) -> bool {
        matches!(self, CardState::Done | CardState::Partial | CardState::Failed | CardState::Skipped)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    Waiting,
    Moving,
    Done,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub path: String,
    pub drive_id: Option<String>,
    pub node_id: Option<u32>,
    pub bytes: u64,
    pub why: String,
    pub protected_why: Option<String>,
    pub checked: bool,
    pub state: ItemState,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashBody {
    pub items: Vec<TrashItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandBody {
    pub command: String,
    pub what: String,
    pub frees: Option<String>,
    pub undo: Option<String>,
    pub risk: Risk,
    pub admin: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub started_at: Option<i64>,
    pub took_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleBody {
    pub name: String,
    pub pattern: String,
    pub rebuild: String,
    pub default_on: bool,
    pub matches: u64,
    pub bytes: u64,
    pub rule_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskOption {
    pub id: String,
    pub label: String,
    pub hint: Option<String>,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskBody {
    pub question: String,
    pub detail: Option<String>,
    pub options: Vec<AskOption>,
    pub answer: Option<String>,
}

/// A drive a MOVE card can go to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveDrive {
    pub id: String,
    pub label: String,
    pub free: u64,
    /// Where the folder would be there (`D:\Moved\Projects`).
    pub to: String,
}

/// A folder to another drive, or back (`crate::relocate`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveBody {
    /// Its own place.
    pub from: String,
    /// Its place on the other drive.
    pub to: String,
    /// `from` in the scan.
    pub node_id: Option<u32>,
    pub what: Kind,
    /// A junction stays at `from`.
    pub link: bool,
    pub admin: bool,
    pub files: u64,
    pub bytes: u64,
    pub why: String,
    /// Drives to pick from while it waits; empty on a way back.
    pub drives: Vec<MoveDrive>,
    /// The way back: what a run does now, or did last.
    pub back: bool,
    /// Proposed as a way back.
    pub proposed_back: bool,
    /// The app went away in the middle: RETRY picks it up, the drive is fixed.
    #[serde(default)]
    pub resume: bool,
    pub phase: Option<Phase>,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// failed: why; done: what of the old copy couldn't be deleted.
    pub detail: Option<String>,
}

/// What a card is, tagged by `kind`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CardBody {
    Trash(TrashBody),
    Command(CommandBody),
    Move(MoveBody),
    Rule(RuleBody),
    Ask(AskBody),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCard {
    pub id: String,
    pub turn_id: String,
    pub state: CardState,
    pub at: i64,
    #[serde(flatten)]
    pub body: CardBody,
}

impl AgentCard {
    pub fn kind(&self) -> &'static str {
        match self.body {
            CardBody::Trash(_) => "trash",
            CardBody::Command(_) => "command",
            CardBody::Move(_) => "move",
            CardBody::Rule(_) => "rule",
            CardBody::Ask(_) => "ask",
        }
    }
}

/// A rule the Agent added (RULE card ADD).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub rebuild: String,
    pub default_on: bool,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSkill {
    pub text: String,
    pub is_default: bool,
    pub default_text: String,
    pub fixed: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentKeys {
    pub deepseek: bool,
    pub anthropic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    /// The chosen model's Key is there.
    pub key_set: bool,
    /// Which Keys are there.
    pub keys: AgentKeys,
    pub model: String,
    pub turns: Vec<AgentTurn>,
    pub cards: Vec<AgentCard>,
    pub busy: bool,
}

/// A click on a card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "camelCase")]
pub enum CardAction {
    Approve {
        #[serde(default)]
        items: Option<Vec<String>>,
    },
    Confirm,
    Back,
    Answer {
        option: String,
    },
    Skip,
    Retry,
    Stop,
    Undo,
    /// MOVE waiting: to this drive instead.
    Drive {
        drive: String,
    },
    /// MOVE done: back where it was.
    MoveBack,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cards_are_tagged_by_kind_with_flat_base_fields() {
        let c = AgentCard {
            id: "c1".into(),
            turn_id: "t1".into(),
            state: CardState::Waiting,
            at: 5,
            body: CardBody::Rule(RuleBody {
                name: "n".into(),
                pattern: r"Projects\*\.turbo".into(),
                rebuild: "r".into(),
                default_on: false,
                matches: 3,
                bytes: 9,
                rule_id: None,
            }),
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            json!({ "id": "c1", "turnId": "t1", "state": "waiting", "at": 5, "kind": "rule", "name": "n",
                "pattern": r"Projects\*\.turbo", "rebuild": "r", "defaultOn": false, "matches": 3, "bytes": 9, "ruleId": null })
        );
        assert_eq!(serde_json::from_value::<AgentCard>(v).unwrap(), c);
        let cmd = CommandBody {
            command: "x".into(),
            what: "w".into(),
            frees: None,
            undo: None,
            risk: Risk::High,
            admin: true,
            exit_code: None,
            output: String::new(),
            started_at: None,
            took_ms: None,
        };
        let v = serde_json::to_value(CardBody::Command(cmd)).unwrap();
        assert_eq!(
            (v["kind"].as_str(), v["risk"].as_str(), v["exitCode"].is_null()),
            (Some("command"), Some("high"), true)
        );
    }

    #[test]
    fn actions_and_errors_match_the_contract() {
        let a: CardAction = serde_json::from_value(json!({ "act": "approve", "items": ["i1"] })).unwrap();
        assert_eq!(a, CardAction::Approve { items: Some(vec!["i1".into()]) });
        let a: CardAction = serde_json::from_value(json!({ "act": "approve" })).unwrap();
        assert_eq!(a, CardAction::Approve { items: None });
        let a: CardAction = serde_json::from_value(json!({ "act": "answer", "option": "o2" })).unwrap();
        assert_eq!(a, CardAction::Answer { option: "o2".into() });
        for (s, want) in [("confirm", CardAction::Confirm), ("undo", CardAction::Undo), ("stop", CardAction::Stop)] {
            assert_eq!(serde_json::from_value::<CardAction>(json!({ "act": s })).unwrap(), want);
        }
        let a: CardAction = serde_json::from_value(json!({ "act": "drive", "drive": "D:" })).unwrap();
        assert_eq!(a, CardAction::Drive { drive: "D:".into() });
        assert_eq!(serde_json::from_value::<CardAction>(json!({ "act": "moveBack" })).unwrap(), CardAction::MoveBack);
        let e =
            AgentError { retry_after_sec: Some(3), status: Some(429), ..AgentError::new(AgentErrorCode::NoKey, "m") };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            json!({ "code": "noKey", "status": 429, "message": "m", "detail": null, "retryAfterSec": 3 })
        );
        let ctx: AgentContext =
            serde_json::from_value(json!({ "label": "DOWNLOADS", "path": null, "driveId": "C:", "nodeId": 4 }))
                .unwrap();
        assert_eq!(ctx.node_id, Some(4));
    }
}
