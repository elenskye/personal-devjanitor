//! The model behind the Agent: one trait ([`Model`]: stream a chat with tools as [`Event`]s), DeepSeek's
//! OpenAI-style API ([`DeepSeek`]), Claude's in `claude.rs` (it shares the plumbing here: retries, SSE
//! framing, error words) and, in `mock.rs`, the scripted model tests and the sandbox use.
//!
//! DeepSeek (what Pomelo's `provider.rs` learned): `POST {base}/chat/completions`, `stream: true` with
//! `stream_options.include_usage`, thinking on (`"thinking": {"type": "enabled"}`). With tools, every
//! assistant message sent back carries its `reasoning_content` (empty for older ones), else HTTP 400. Tool
//! calls arrive as deltas (`index`, then `id` + `name`, then the arguments in pieces) and are assembled
//! here; now and then the model writes calls into its text instead (`textcalls`): held back and run as
//! calls. Failures map to [`AgentErrorCode`]s: 401/403 auth, 402 balance, 429 rate (`Retry-After`), 5xx
//! server, other 4xx bad, no connection or a cut stream network.
//!
//! Blocking `reqwest` on the Agent's own thread (no async runtime in the core); a stop is checked between
//! chunks, and the turn is marked stopped at once anyway (the thread's later events are dropped).

use super::key::Key;
use super::types::{AgentError, AgentErrorCode};
use super::web::WebAccess;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Whose API a model is on: which Key it takes, and the name errors use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    DeepSeek,
    Anthropic,
}

impl Provider {
    /// Who serves `model` (one of `settings::AGENT_MODELS`).
    pub fn of(model: &str) -> Provider {
        if model.starts_with("claude-") {
            Provider::Anthropic
        } else {
            Provider::DeepSeek
        }
    }

    /// What the page and the error texts call it.
    pub fn name(self) -> &'static str {
        match self {
            Provider::DeepSeek => "DeepSeek",
            Provider::Anthropic => "Claude",
        }
    }
}

/// `model` with the owner's `key`.
pub fn connect(key: Key, model: &str) -> Arc<dyn Model> {
    match Provider::of(model) {
        Provider::DeepSeek => Arc::new(DeepSeek::new(key, model)),
        Provider::Anthropic => Arc::new(super::claude::Claude::new(key, model)),
    }
}

pub const DEEPSEEK_BASE: &str = "https://api.deepseek.com";
/// Output tokens a reply may take (thinking included).
const MAX_TOKENS: u32 = 16_384;
/// One SSE line / event may not grow past this.
const FRAME_LIMIT: usize = 4_000_000;

/// One message of the chat as sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    /// system | user | assistant | tool
    pub role: String,
    pub content: String,
    /// Assistant messages that asked for tools.
    pub tool_calls: Vec<ToolCall>,
    /// Tool messages: the call answered.
    pub tool_call_id: Option<String>,
    /// Assistant messages: their reasoning (sent back as `reasoning_content`).
    pub reasoning: Option<String>,
    /// Assistant messages of Claude: the reply's blocks as they came ([`Event::Blocks`]), sent back as is.
    pub blocks: Vec<Value>,
}

impl Msg {
    pub fn new(role: &str, content: impl Into<String>) -> Msg {
        Msg { role: role.into(), content: content.into(), ..Default::default() }
    }

    pub fn tool(call_id: &str, content: impl Into<String>) -> Msg {
        Msg { role: "tool".into(), content: content.into(), tool_call_id: Some(call_id.into()), ..Default::default() }
    }

    /// The message on the wire; `reasoning`: carry `reasoning_content` on assistant messages (tools on).
    fn wire(&self, reasoning: bool) -> Value {
        let mut v = json!({ "role": self.role, "content": self.content });
        if !self.tool_calls.is_empty() {
            v["tool_calls"] = self
                .tool_calls
                .iter()
                .map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } }))
                .collect();
        }
        if let Some(id) = &self.tool_call_id {
            v["tool_call_id"] = json!(id);
        }
        if reasoning && self.role == "assistant" {
            v["reasoning_content"] = json!(self.reasoning.as_deref().unwrap_or(""));
        }
        v
    }
}

/// A tool call the model asked for (`arguments`: JSON text as written).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Reasoning(String),
    Text(String),
    /// The calls of this reply, whole (before `Done`).
    ToolCalls(Vec<ToolCall>),
    /// Claude: the reply's blocks, to send back with the next round ([`Msg::blocks`]).
    Blocks(Vec<Value>),
    /// Claude searches the web on its side: what for, then (by `id`, maybe a reply later) how many results or
    /// why none.
    Searching {
        id: String,
        query: String,
    },
    Searched {
        id: String,
        found: Result<usize, String>,
    },
    /// Claude: the pages behind the text that just came, as (title, url).
    Cited(Vec<(String, String)>),
    Usage {
        prompt: u64,
        completion: u64,
    },
    /// stop | length | tool_calls | content_filter | pause (Claude: call again with the reply added, nothing else)
    Done(String),
}

/// What one model call is given.
pub struct Request<'a> {
    pub messages: &'a [Msg],
    /// OpenAI-style function tools (`tools::schemas`).
    pub tools: &'a [Value],
}

pub trait Model: Send + Sync {
    /// Who answers (the page's DEEPSEEK / MOCK label is the shell's business; this is for logs).
    fn name(&self) -> &str;
    /// Streams one reply into `on`. `stop` set: return soon (Ok); the caller drops what follows.
    fn stream(&self, req: &Request, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError>;
    /// How it gets to the web. None: neither offered nor told about it.
    fn web(&self) -> WebAccess<'_> {
        WebAccess::None
    }
}

/// The request body DeepSeek gets.
pub fn body(model: &str, req: &Request) -> Value {
    let tools = !req.tools.is_empty();
    let messages: Vec<Value> = req.messages.iter().map(|m| m.wire(tools)).collect();
    let mut b = json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "thinking": { "type": "enabled" },
        "max_tokens": MAX_TOKENS,
    });
    if tools {
        b["tools"] = json!(req.tools);
    }
    b
}

/// DeepSeek's chat API with the owner's Key. `Debug` shows no Key ([`Key`] is redacted).
#[derive(Debug)]
pub struct DeepSeek {
    pub(super) key: Key,
    model: String,
    pub(super) base: String,
    /// Asked again after a rate limit, an outage or no connection, when nothing was shown yet.
    retries: usize,
}

impl DeepSeek {
    pub fn new(key: Key, model: &str) -> DeepSeek {
        DeepSeek { key, model: model.into(), base: DEEPSEEK_BASE.into(), retries: 2 }
    }

    /// Another endpoint (tests: a local server), no retries.
    pub fn at(key: Key, model: &str, base: &str) -> DeepSeek {
        DeepSeek { key, model: model.into(), base: base.trim_end_matches('/').into(), retries: 0 }
    }

    fn once(&self, body: &str, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let resp = client(WHO, &self.base, STREAM_TIMEOUT)?
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(self.key.expose())
            .header("Accept", "text/event-stream")
            .header("Content-Type", "application/json")
            .body(body.to_owned())
            .send()
            .map_err(|e| net_error(WHO, &without_url(&e)))?;
        let status = resp.status().as_u16();
        if status != 200 {
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            let mut text = String::new();
            let _ = resp.take(64 * 1024).read_to_string(&mut text);
            return Err(http_error(WHO, status, retry_after, &text));
        }
        read_stream(resp, stop, on)
    }
}

const WHO: Provider = Provider::DeepSeek;

/// Per read: both keep the stream alive while the model thinks.
pub(super) const STREAM_TIMEOUT: Duration = Duration::from_secs(180);

pub(super) fn client(who: Provider, base: &str, timeout: Duration) -> Result<reqwest::blocking::Client, AgentError> {
    let local = base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost");
    let mut b = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none());
    if local {
        b = b.no_proxy();
    }
    b.build().map_err(|e| net_error(who, &e.to_string()))
}

/// A reqwest error's words without the URL (it holds no Key either way; shorter for the page).
pub(super) fn without_url(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    if let Some(u) = e.url() {
        s = s.replace(&format!(" ({u})"), "").replace(u.as_str(), "");
    }
    s
}

impl Model for DeepSeek {
    fn name(&self) -> &str {
        &self.model
    }

    fn stream(&self, req: &Request, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let body = body(&self.model, req).to_string();
        retrying(self.retries, stop, on, &mut |on| self.once(&body, stop, on))
    }

    fn web(&self) -> WebAccess<'_> {
        WebAccess::Client(self)
    }
}

/// One call of a model, its events handed over.
type Once<'a> = dyn FnMut(&mut dyn FnMut(Event)) -> Result<(), AgentError> + 'a;

/// `once`, asked again (`retries` times) after a rate limit, an outage or no connection, as long as nothing
/// was shown yet.
pub(super) fn retrying(
    retries: usize,
    stop: &AtomicBool,
    on: &mut dyn FnMut(Event),
    once: &mut Once,
) -> Result<(), AgentError> {
    let mut attempt = 0;
    loop {
        let mut shown = false;
        let r = once(&mut |e| {
            shown |= matches!(e, Event::Reasoning(_) | Event::Text(_) | Event::ToolCalls(_) | Event::Searching { .. });
            on(e)
        });
        match r {
            Err(e)
                if !shown
                    && attempt < retries
                    && matches!(e.code, AgentErrorCode::Rate | AgentErrorCode::Server | AgentErrorCode::Network) =>
            {
                let wait = backoff(attempt, e.retry_after_sec);
                let t = std::time::Instant::now();
                while t.elapsed() < wait {
                    if stop.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                attempt += 1;
            }
            r => return r,
        }
    }
}

/// `Retry-After` when given (1..=20 s), else 2 / 5 s.
fn backoff(attempt: usize, retry_after: Option<u64>) -> Duration {
    Duration::from_secs(retry_after.map_or([2, 5][attempt.min(1)], |s| s.clamp(1, 20)))
}

pub(super) fn net_error(who: Provider, detail: &str) -> AgentError {
    AgentError {
        detail: Some(detail.chars().take(300).collect()),
        ..AgentError::new(AgentErrorCode::Network, format!("连不上 {}，看看网络。", who.name()))
    }
}

pub(super) fn cut(who: Provider) -> AgentError {
    AgentError::new(AgentErrorCode::Network, format!("{} 的回复中途断了。", who.name()))
}

/// An HTTP failure (or an error object in the stream, `status` = its code) as the page sees it.
pub fn http_error(who: Provider, status: u16, retry_after: Option<u64>, body: &str) -> AgentError {
    use AgentErrorCode::*;
    let who = who.name();
    let (code, message) = match status {
        401 | 403 => (Auth, format!("{who} 不认这把 Key，去设置里重新填。")),
        402 => (Balance, format!("{who} 账户余额不足，充值后再问。")),
        429 => (Rate, format!("问得太快了，{who} 让等一会儿再问。")),
        400 | 404 | 413 | 422 => (Bad, format!("{who} 拒绝了这次请求。")),
        _ => (Server, format!("{who} 暂时不可用，稍后再试。")),
    };
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let detail = v["error"]["message"].as_str().or(v["message"].as_str()).map(|m| m.chars().take(300).collect());
    AgentError { code, status: Some(status), message, detail, retry_after_sec: retry_after.filter(|_| code == Rate) }
}

/// Reads an SSE body to its end (or `[DONE]`, or a stop) into `on`.
pub fn read_stream(mut r: impl Read, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
    let mut p = Parser::default();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(cut(WHO)),
        };
        for e in p.push(&buf[..n])? {
            on(e);
        }
        if p.done {
            break;
        }
    }
    for e in p.finish()? {
        on(e);
    }
    if p.done || p.saw_finish {
        Ok(())
    } else {
        Err(cut(WHO))
    }
}

/// SSE framing: bytes in, each event's `data` out. Lines split on bytes (a newline never sits inside
/// UTF-8); a blank line ends an event; `data:` lines join with "\n"; comments (`: keep-alive`) and other
/// fields ignored.
#[derive(Default)]
pub(super) struct Sse {
    line: Vec<u8>,
    payload: Vec<String>,
    payload_bytes: usize,
}

impl Sse {
    /// `Err`: a line or event past [`FRAME_LIMIT`].
    pub fn feed(&mut self, b: u8) -> Result<Option<String>, ()> {
        if b != b'\n' {
            self.line.push(b);
            return if self.line.len() > FRAME_LIMIT { Err(()) } else { Ok(None) };
        }
        if self.line.is_empty() || self.line == b"\r" {
            self.line.clear();
            return Ok(self.take());
        }
        self.read();
        if self.payload_bytes > FRAME_LIMIT {
            return Err(());
        }
        Ok(None)
    }

    /// End of body: a last unterminated line / event still counts.
    pub fn end(&mut self) -> Option<String> {
        self.read();
        self.take()
    }

    fn read(&mut self) {
        let line = std::mem::take(&mut self.line);
        let text = String::from_utf8_lossy(&line);
        let Some(data) = text.strip_prefix("data:") else { return };
        let data = data.strip_prefix(' ').unwrap_or(data).trim_end();
        self.payload_bytes += data.len();
        self.payload.push(data.to_owned());
    }

    fn take(&mut self) -> Option<String> {
        self.payload_bytes = 0;
        (!self.payload.is_empty()).then(|| std::mem::take(&mut self.payload).join("\n"))
    }
}

/// DeepSeek's stream (OpenAI-style chunks) → events.
#[derive(Default)]
pub struct Parser {
    sse: Sse,
    pub done: bool,
    saw_finish: bool,
    /// Tool calls being streamed, by `index`.
    calls: Vec<ToolCall>,
    /// Content not shown yet: a tail that may start a call written as text, then that block itself.
    hold: String,
    leak: Option<String>,
    recovered: bool,
}

impl Parser {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Event>, AgentError> {
        let mut out = vec![];
        for &b in bytes {
            if self.done {
                break;
            }
            if let Some(data) = self.sse.feed(b).map_err(|()| too_large(WHO))? {
                out.extend(self.event(&data)?);
            }
        }
        Ok(out)
    }

    /// End of body: a last unterminated line / event still counts.
    pub fn finish(&mut self) -> Result<Vec<Event>, AgentError> {
        if self.done {
            return Ok(vec![]);
        }
        let mut out = match self.sse.end() {
            Some(data) => self.event(&data)?,
            None => vec![],
        };
        out.extend(self.take_calls());
        Ok(out)
    }

    /// A piece of content: shown unless it may begin (or is inside) a tool call written as text.
    fn content(&mut self, t: &str, out: &mut Vec<Event>) {
        if let Some(block) = self.leak.as_mut() {
            block.push_str(t);
            if block.len() > textcalls::LIMIT {
                out.push(Event::Text(std::mem::take(block)));
                self.leak = None;
            }
            return;
        }
        self.hold.push_str(t);
        if let Some(at) = textcalls::start(&self.hold) {
            if at > 0 {
                out.push(Event::Text(self.hold[..at].into()));
            }
            self.leak = Some(self.hold[at..].into());
            self.hold.clear();
            return;
        }
        let cut = self.hold.len() - textcalls::partial(&self.hold);
        if cut > 0 {
            out.push(Event::Text(self.hold.drain(..cut).collect()));
        }
    }

    /// End of the content: what was held back shows; a tool-call block becomes calls (or shows as it was).
    fn settle(&mut self, out: &mut Vec<Event>) {
        if !self.hold.is_empty() {
            out.push(Event::Text(std::mem::take(&mut self.hold)));
        }
        let Some(block) = self.leak.take() else { return };
        match textcalls::parse(&block) {
            Some(calls) if self.calls.iter().all(|c| c.name.is_empty()) => {
                self.calls = calls;
                self.recovered = true;
            }
            _ => out.push(Event::Text(block)),
        }
    }

    /// The finished tool calls, once (unnamed fragments dropped).
    fn take_calls(&mut self) -> Vec<Event> {
        let mut out = vec![];
        self.settle(&mut out);
        let calls: Vec<ToolCall> = std::mem::take(&mut self.calls).into_iter().filter(|c| !c.name.is_empty()).collect();
        if !calls.is_empty() {
            out.push(Event::ToolCalls(calls));
        }
        out
    }

    fn add_call_delta(&mut self, d: &Value) -> Result<(), AgentError> {
        let i = d["index"]
            .as_u64()
            .map_or(self.calls.len().saturating_sub(usize::from(d.get("id").is_none())), |i| i as usize);
        if i > 64 {
            return Err(too_large(WHO));
        }
        if self.calls.len() <= i {
            self.calls.resize(i + 1, ToolCall::default());
        }
        let c = &mut self.calls[i];
        if let Some(id) = d["id"].as_str().filter(|s| !s.is_empty()) {
            c.id = id.into();
        }
        if let Some(n) = d["function"]["name"].as_str() {
            c.name.push_str(n);
        }
        if let Some(a) = d["function"]["arguments"].as_str() {
            c.arguments.push_str(a);
        }
        Ok(())
    }

    fn event(&mut self, text: &str) -> Result<Vec<Event>, AgentError> {
        if text.trim() == "[DONE]" {
            self.done = true;
            return Ok(self.take_calls());
        }
        let v: Value = serde_json::from_str(text).map_err(|_| odd(WHO))?;
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            let code = e["code"].as_u64().or_else(|| e["code"].as_str().and_then(|c| c.parse().ok())).unwrap_or(500);
            return Err(http_error(WHO, code.min(999) as u16, None, &json!({ "error": e }).to_string()));
        }
        let mut out = vec![];
        for c in v["choices"].as_array().into_iter().flatten() {
            if c.get("index").and_then(Value::as_i64).is_some_and(|i| i != 0) {
                continue;
            }
            let reason = c["finish_reason"].as_str();
            if reason.is_some_and(|r| ["error", "aborted", "insufficient_system_resource"].contains(&r)) {
                return Err(AgentError::new(AgentErrorCode::Server, "DeepSeek 这会儿忙不过来，稍后再试。"));
            }
            let d = &c["delta"];
            if let Some(r) = d["reasoning_content"].as_str().filter(|s| !s.is_empty()) {
                out.push(Event::Reasoning(r.into()));
            }
            if let Some(t) = d["content"].as_str().filter(|s| !s.is_empty()) {
                self.content(t, &mut out);
            }
            for call in d["tool_calls"].as_array().into_iter().flatten() {
                self.add_call_delta(call)?;
            }
            if let Some(r) = reason {
                if self.saw_finish {
                    continue;
                }
                if !["stop", "length", "content_filter", "tool_calls"].contains(&r) {
                    return Err(odd(WHO));
                }
                self.saw_finish = true;
                out.extend(self.take_calls());
                out.push(Event::Done(if self.recovered && r == "stop" { "tool_calls" } else { r }.into()));
            }
        }
        let u = &v["usage"];
        if let (Some(p), Some(c)) = (u["prompt_tokens"].as_u64(), u["completion_tokens"].as_u64()) {
            out.push(Event::Usage { prompt: p, completion: c });
        }
        Ok(out)
    }
}

pub(super) fn too_large(who: Provider) -> AgentError {
    AgentError::new(AgentErrorCode::Server, format!("{} 回了一段过大的数据。", who.name()))
}

pub(super) fn odd(who: Provider) -> AgentError {
    AgentError::new(AgentErrorCode::Server, format!("{} 回了看不懂的数据。", who.name()))
}

/// Tool calls DeepSeek wrote into its reply as text: `<|open|>tools<|sep|><|open|>call tool="x" index="1"
/// <|sep|><|open|>argument key="k" type="string"<|sep|>v<|close|>argument…` (bars may be full-width), or the
/// DSML markup (`<｜｜DSML｜｜ invoke name="x">` `<｜｜DSML｜｜ parameter name="k" string="true">v</…>`). Held back
/// from the stream and run as calls; anything that doesn't parse shows as it came. (Pomelo's port.)
mod textcalls {
    use super::ToolCall;
    use serde_json::{json, Map, Value};

    const MARKS: [&str; 2] = ["<|open|>tools", "<｜open｜>tools"];
    /// A block longer than this is not a tool call: it shows.
    pub const LIMIT: usize = 64 * 1024;

    pub fn start(s: &str) -> Option<usize> {
        let dsml =
            s.char_indices().filter(|(_, c)| *c == '<').map(|(i, _)| i).find(|&i| dsml_open(&s[i..]) == Some(true));
        MARKS.iter().filter_map(|m| s.find(m)).chain(dsml).min()
    }

    /// Some(true): `tail` opens a DSML tag; Some(false): it may, once more comes; None: it doesn't.
    fn dsml_open(tail: &str) -> Option<bool> {
        let rest = tail.strip_prefix('<')?.trim_start_matches(['|', '｜']);
        if rest.len() < tail.len() - 1 && rest.starts_with("DSML") {
            return Some(true);
        }
        "DSML".starts_with(rest).then_some(false)
    }

    /// Bytes at the end of `s` that could be the start of a mark (held back until the next piece).
    pub fn partial(s: &str) -> usize {
        let from = s.len().saturating_sub(MARKS[1].len());
        s.char_indices()
            .filter(|(i, c)| *i >= from && *c == '<')
            .map(|(i, _)| &s[i..])
            .find(|tail| MARKS.iter().any(|m| m.starts_with(tail)) || dsml_open(tail).is_some())
            .map_or(0, str::len)
    }

    pub fn parse(block: &str) -> Option<Vec<ToolCall>> {
        if block.contains("DSML") {
            return parse_dsml(block);
        }
        let b = block.replace('｜', "|");
        let mut out = vec![];
        for part in b.split("<|open|>call ").skip(1) {
            let (head, body) = part.split_once("<|sep|>")?;
            let name = attr(head, "tool")?;
            let body = body.split("<|close|>call").next().unwrap_or(body);
            let mut args = Map::new();
            for a in body.split("<|open|>argument ").skip(1) {
                let (head, rest) = a.split_once("<|sep|>")?;
                let (raw, _) = rest.split_once("<|close|>argument")?;
                let value = match attr(head, "type") {
                    None | Some("string") => json!(raw),
                    _ => serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!(raw)),
                };
                args.insert(attr(head, "key")?.into(), value);
            }
            out.push(ToolCall {
                id: format!("txtcall{:02}", out.len() + 1),
                name: name.into(),
                arguments: Value::Object(args).to_string(),
            });
        }
        (!out.is_empty()).then_some(out)
    }

    fn parse_dsml(block: &str) -> Option<Vec<ToolCall>> {
        let mut b = block.replace('｜', "|");
        while b.contains("||") {
            b = b.replace("||", "|");
        }
        while b.contains("|DSML| ") {
            b = b.replace("|DSML| ", "|DSML|");
        }
        let mut out = vec![];
        for part in b.split("<|DSML|invoke ").skip(1) {
            let (head, body) = part.split_once('>')?;
            let name = attr(head, "name")?;
            let body = body.split("</|DSML|invoke>").next().unwrap_or(body);
            let mut args = Map::new();
            for p in body.split("<|DSML|parameter ").skip(1) {
                let (head, rest) = p.split_once('>')?;
                let (raw, _) = rest.split_once("</|DSML|parameter>")?;
                let value = match attr(head, "string") {
                    Some("false") => serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!(raw)),
                    _ => json!(raw),
                };
                args.insert(attr(head, "name")?.into(), value);
            }
            out.push(ToolCall {
                id: format!("txtcall{:02}", out.len() + 1),
                name: name.into(),
                arguments: Value::Object(args).to_string(),
            });
        }
        (!out.is_empty()).then_some(out)
    }

    fn attr<'a>(head: &'a str, key: &str) -> Option<&'a str> {
        let at = head.find(&format!("{key}=\""))? + key.len() + 2;
        let len = head[at..].find('"')?;
        Some(&head[at..at + len]).filter(|v| !v.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// Reads `body` handed over in `pieces` (each a separate read), as a cut-up network stream would.
    struct Pieces(Vec<Vec<u8>>);

    impl Read for Pieces {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let p = &mut self.0[0];
            let n = p.len().min(buf.len());
            buf[..n].copy_from_slice(&p[..n]);
            p.drain(..n);
            if p.is_empty() {
                self.0.remove(0);
            }
            Ok(n)
        }
    }

    fn run(pieces: &[&[u8]]) -> (Vec<Event>, Result<(), AgentError>) {
        let mut out = vec![];
        let r = read_stream(Pieces(pieces.iter().map(|p| p.to_vec()).collect()), &AtomicBool::new(false), &mut |e| {
            out.push(e)
        });
        (out, r)
    }

    fn text(e: &[Event]) -> String {
        e.iter().filter_map(|x| if let Event::Text(t) = x { Some(t.as_str()) } else { None }).collect()
    }

    // Recorded-style fixtures (shape of DeepSeek's stream).
    const TEXT_AND_USAGE: &str = concat!(
        ": keep-alive\n\n",
        "data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\",\"reasoning_content\":\"先看\"}}]}\n\n",
        "data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"扫描结果\"}}]}\n\n",
        "data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"C 盘还能\"}}]}\n\n",
        "data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"腾出 **40 GB**。\"}}]}\n\n",
        "data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":1200,\"completion_tokens\":80,\"prompt_cache_hit_tokens\":1024}}\n\n",
        "data: [DONE]\n\n",
    );

    const TOOL_CALLS: &str = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"看两个文件夹\"}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_0\",\"type\":\"function\",\"function\":{\"name\":\"folder\",\"arguments\":\"\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"path\\\":\\\"C:\\\\\\\\Users\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\\\\\\me\\\\\\\\Downloads\\\"}\"}},{\"index\":1,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"scan\",\"arguments\":\"{}\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}\n\n",
        "data: [DONE]\n\n",
    );

    #[test]
    fn text_reasoning_and_usage_split_anywhere() {
        let bytes = TEXT_AND_USAGE.as_bytes();
        // cut inside a UTF-8 sequence and inside "data:"
        let cut1 = TEXT_AND_USAGE.find("C 盘").unwrap() + 3;
        let cut2 =
            TEXT_AND_USAGE.find("data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"}").unwrap()
                + 2;
        let (e, r) = run(&[&bytes[..cut1], &bytes[cut1..cut2], &bytes[cut2..]]);
        r.unwrap();
        assert_eq!(e[0], Event::Reasoning("先看".into()));
        assert_eq!(e[1], Event::Reasoning("扫描结果".into()));
        assert_eq!(text(&e), "C 盘还能腾出 **40 GB**。");
        assert_eq!(e[e.len() - 2..], [Event::Done("stop".into()), Event::Usage { prompt: 1200, completion: 80 }]);
    }

    #[test]
    fn split_tool_call_deltas_come_whole_before_done() {
        let b = TOOL_CALLS.as_bytes();
        let pieces: Vec<&[u8]> = b.chunks(7).collect();
        let (e, r) = run(&pieces);
        r.unwrap();
        let calls = vec![
            ToolCall {
                id: "call_0".into(),
                name: "folder".into(),
                arguments: r#"{"path":"C:\\Users\\me\\Downloads"}"#.into(),
            },
            ToolCall { id: "call_1".into(), name: "scan".into(), arguments: "{}".into() },
        ];
        assert_eq!(
            e,
            [
                Event::Reasoning("看两个文件夹".into()),
                Event::ToolCalls(calls),
                Event::Done("tool_calls".into()),
                Event::Usage { prompt: 9, completion: 3 }
            ]
        );
        let args: Value = serde_json::from_str(r#"{"path":"C:\\Users\\me\\Downloads"}"#).unwrap();
        assert_eq!(args["path"], r"C:\Users\me\Downloads");
    }

    #[test]
    fn calls_written_as_text_run_as_calls() {
        let t = "我再看看：<|open|>tools<|sep|><|open|>call tool=\"folder\" index=\"1\"<|sep|><|open|>argument key=\"path\" type=\"string\"<|sep|>C:\\Users\\me\\Downloads<|close|>argument<|sep|><|close|>call<|sep|><|close|>tools<|sep|>";
        let cut = t.find("<|op").unwrap() + 3;
        let piece =
            |s: &str| format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": { "content": s } }] }));
        let body = [
            piece(&t[..cut]),
            piece(&t[cut..]),
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into(),
        ];
        let (e, r) = run(&body.iter().map(|b| b.as_bytes()).collect::<Vec<_>>());
        r.unwrap();
        assert_eq!(text(&e), "我再看看：");
        assert_eq!(
            e[e.len() - 2..],
            [
                Event::ToolCalls(vec![ToolCall {
                    id: "txtcall01".into(),
                    name: "folder".into(),
                    arguments: r#"{"path":"C:\\Users\\me\\Downloads"}"#.into()
                }]),
                Event::Done("tool_calls".into())
            ]
        );
        // what doesn't parse shows as it came
        let odd = "看 <|open|>tools<|sep|>什么也没有";
        let (e, _) = run(&[
            piece(odd).as_bytes(),
            b"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        ]);
        assert_eq!(text(&e), odd);
    }

    #[test]
    fn cut_streams_and_errors_in_the_stream() {
        let (_, r) = run(&[b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\n"]);
        assert_eq!(r.unwrap_err().code, AgentErrorCode::Network, "no finish, no [DONE]");
        let (_, r) = run(&[b"data: {\"error\":{\"message\":\"Rate limit reached\",\"code\":429}}\n\n"]);
        let e = r.unwrap_err();
        assert_eq!(
            (e.code, e.status, e.detail.as_deref()),
            (AgentErrorCode::Rate, Some(429), Some("Rate limit reached"))
        );
        let (_, r) = run(&[
            b"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"insufficient_system_resource\"}]}\n\n",
        ]);
        assert_eq!(r.unwrap_err().code, AgentErrorCode::Server);
        let (_, r) = run(&[b"data: not json\n\n"]);
        assert_eq!(r.unwrap_err().code, AgentErrorCode::Server);
        // a stop between chunks ends quietly
        let stop = AtomicBool::new(true);
        assert!(read_stream(Pieces(vec![TEXT_AND_USAGE.as_bytes().to_vec()]), &stop, &mut |_| panic!()).is_ok());
    }

    #[test]
    fn http_errors_map_to_codes() {
        let body = r#"{"error":{"message":"Authentication Fails (no such user)","type":"authentication_error"}}"#;
        let e = http_error(WHO, 401, None, body);
        assert_eq!((e.code, e.status), (AgentErrorCode::Auth, Some(401)));
        assert_eq!(e.detail.as_deref(), Some("Authentication Fails (no such user)"));
        assert_eq!(
            http_error(WHO, 402, None, "{\"error\":{\"message\":\"Insufficient Balance\"}}").code,
            AgentErrorCode::Balance
        );
        let e = http_error(WHO, 429, Some(7), "");
        assert_eq!((e.code, e.retry_after_sec, e.detail), (AgentErrorCode::Rate, Some(7), None));
        assert_eq!(http_error(WHO, 500, Some(7), "").retry_after_sec, None);
        assert_eq!(http_error(WHO, 503, None, "<html>").code, AgentErrorCode::Server);
        assert_eq!(http_error(WHO, 400, None, "{\"error\":{\"message\":\"bad tools\"}}").code, AgentErrorCode::Bad);
        assert_eq!(http_error(WHO, 422, None, "").code, AgentErrorCode::Bad);
        assert_eq!(backoff(0, Some(99)), Duration::from_secs(20));
        assert_eq!(backoff(3, None), Duration::from_secs(5));
    }

    #[test]
    fn body_carries_reasoning_back_with_tools_and_never_the_key() {
        let call = ToolCall { id: "c1".into(), name: "scan".into(), arguments: "{}".into() };
        let msgs = [
            Msg::new("system", "s"),
            Msg::new("user", "旧问题"),
            Msg::new("assistant", "旧回答"),
            Msg::new("user", "q"),
            Msg {
                role: "assistant".into(),
                tool_calls: vec![call],
                reasoning: Some("想".into()),
                ..Default::default()
            },
            Msg::tool("c1", "结果"),
        ];
        let tools = vec![json!({ "type": "function", "function": { "name": "scan" } })];
        let b = body("deepseek-flash", &Request { messages: &msgs, tools: &tools });
        assert_eq!(b["model"], "deepseek-flash");
        assert_eq!(b["thinking"], json!({ "type": "enabled" }));
        assert_eq!(b["stream_options"], json!({ "include_usage": true }));
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m[2]["reasoning_content"], "");
        assert_eq!(m[4]["reasoning_content"], "想");
        assert_eq!(m[4]["tool_calls"][0]["function"]["name"], "scan");
        assert_eq!((m[5]["role"].as_str(), m[5]["tool_call_id"].as_str()), (Some("tool"), Some("c1")));
        assert!(m[1].get("reasoning_content").is_none());
        let plain = body("deepseek-flash", &Request { messages: &msgs[..4], tools: &[] });
        assert!(plain.get("tools").is_none() && plain["messages"][2].get("reasoning_content").is_none());
        let ds = DeepSeek::new(Key::new("sk-very-secret").unwrap(), "deepseek-flash");
        assert!(!format!("{ds:?}").contains("very-secret"));
    }

    /// A one-shot local HTTP server: answers the first request with `status` + `body`, hands back the request.
    fn serve(
        status: &'static str,
        headers: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut b = vec![0u8; len];
            r.read_exact(&mut b).unwrap();
            write!(
                s,
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            head + &String::from_utf8(b).unwrap()
        });
        (base, h)
    }

    #[test]
    fn end_to_end_over_local_http() {
        let (base, h) = serve("200 OK", "Content-Type: text/event-stream\r\n", TEXT_AND_USAGE);
        let ds = DeepSeek::at(Key::new("sk-test-123").unwrap(), "deepseek-v4-pro", &base);
        let msgs = [Msg::new("user", "hi")];
        let mut out = vec![];
        ds.stream(&Request { messages: &msgs, tools: &[] }, &AtomicBool::new(false), &mut |e| out.push(e)).unwrap();
        assert_eq!(text(&out), "C 盘还能腾出 **40 GB**。");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /chat/completions HTTP/1.1"));
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-test-123"));
        assert!(req.contains("\"model\":\"deepseek-v4-pro\""));

        let (base, h) = serve("429 Too Many Requests", "Retry-After: 4\r\n", "{\"error\":{\"message\":\"slow down\"}}");
        let ds = DeepSeek::at(Key::new("sk-test-123").unwrap(), "deepseek-flash", &base);
        let e = ds.stream(&Request { messages: &msgs, tools: &[] }, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        h.join().unwrap();
        assert_eq!(
            (e.code, e.retry_after_sec, e.detail.as_deref()),
            (AgentErrorCode::Rate, Some(4), Some("slow down"))
        );

        // nobody listening: network
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        drop(l);
        let ds = DeepSeek::at(Key::new("sk-test-123").unwrap(), "deepseek-flash", &base);
        let e = ds.stream(&Request { messages: &msgs, tools: &[] }, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert_eq!(e.code, AgentErrorCode::Network);
        assert!(!format!("{e:?}").contains("sk-test-123"));
    }
}
