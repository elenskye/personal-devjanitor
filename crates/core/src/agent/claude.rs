//! Anthropic's Messages API ([`Claude`]), raw HTTP (there is no official Rust SDK): `POST
//! {base}/v1/messages`, `stream: true`.
//!
//! What differs from DeepSeek (`provider.rs`):
//!
//! - The system prompt is a field of its own; tool results go back as blocks of one user message, failed
//!   ones with `is_error`.
//! - A reply is a list of blocks (thinking, text, tool_use …). While a turn runs they go back exactly as they
//!   came ([`Event::Blocks`] → [`Msg::blocks`]), thinking and its signature included: the API checks that
//!   nothing before a thinking block changed, so a turn's messages are only ever appended to.
//! - Thinking is adaptive (it can't be turned off on Opus and Sonnet); `effort` says how much.
//! - Tool inputs stream unchecked (`eager_input_streaming`): the JSON is parsed here, and a reply cut short
//!   (`max_tokens`, `refusal`) never runs its tools.
//! - A refusal is HTTP 200 with `stop_reason: "refusal"`. Opus and Sonnet ask the API to try its own
//!   fallback model first (`fallbacks: "default"`, beta); Haiku has none.
//! - `cache_control`: each round re-reads the turn so far from the prompt cache.

use super::key::Key;
use super::provider::{
    client, cut, http_error, net_error, odd, retrying, too_large, without_url, Event, Model, Msg, Provider, Request,
    Sse, ToolCall,
};
use super::types::{AgentError, AgentErrorCode};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

pub const CLAUDE_BASE: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Output tokens a reply may take (thinking included).
const MAX_TOKENS: u32 = 32_000;
const WHO: Provider = Provider::Anthropic;

/// Claude with the owner's Key. `Debug` shows no Key ([`Key`] is redacted).
#[derive(Debug)]
pub struct Claude {
    key: Key,
    model: String,
    base: String,
    retries: usize,
}

impl Claude {
    pub fn new(key: Key, model: &str) -> Claude {
        Claude { key, model: model.into(), base: CLAUDE_BASE.into(), retries: 2 }
    }

    /// Another endpoint (tests: a local server), no retries.
    pub fn at(key: Key, model: &str, base: &str) -> Claude {
        Claude { key, model: model.into(), base: base.trim_end_matches('/').into(), retries: 0 }
    }

    fn once(&self, body: &str, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let mut req = client(WHO, &self.base)?
            .post(format!("{}/v1/messages", self.base))
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", VERSION)
            .header("Accept", "text/event-stream")
            .header("Content-Type", "application/json");
        if has_fallback(&self.model) {
            req = req.header("anthropic-beta", FALLBACK_BETA);
        }
        let resp = req.body(body.to_owned()).send().map_err(|e| net_error(WHO, &without_url(&e)))?;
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

impl Model for Claude {
    fn name(&self) -> &str {
        &self.model
    }

    fn stream(&self, req: &Request, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let body = body(&self.model, req).to_string();
        retrying(self.retries, stop, on, &mut |on| self.once(&body, stop, on))
    }
}

fn has_fallback(model: &str) -> bool {
    !model.starts_with("claude-haiku")
}

/// The request body Claude gets.
pub fn body(model: &str, req: &Request) -> Value {
    let mut b = json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "medium" },
        "cache_control": { "type": "ephemeral" },
        "messages": messages(req.messages),
    });
    let system: Vec<&str> = req.messages.iter().filter(|m| m.role == "system").map(|m| m.content.as_str()).collect();
    if !system.is_empty() {
        b["system"] = json!(system.join("\n\n"));
    }
    if !req.tools.is_empty() {
        b["tools"] = req.tools.iter().map(tool).collect();
    }
    if has_fallback(model) {
        b["fallbacks"] = json!("default");
    }
    b
}

/// An OpenAI-style function tool (`tools::schemas`) as Claude takes it.
fn tool(t: &Value) -> Value {
    let f = &t["function"];
    json!({
        "name": f["name"],
        "description": f["description"],
        "input_schema": f["parameters"],
        "eager_input_streaming": true,
    })
}

/// The chat as user / assistant messages of blocks; neighbours of one role become one message (all results
/// of a round belong in a single user message).
fn messages(msgs: &[Msg]) -> Vec<Value> {
    let mut out: Vec<(&str, Vec<Value>)> = Vec::new();
    for m in msgs.iter().filter(|m| m.role != "system") {
        let role = if m.role == "assistant" { "assistant" } else { "user" };
        let blocks = blocks(m);
        match out.last_mut() {
            Some((r, b)) if *r == role => b.extend(blocks),
            _ => out.push((role, blocks)),
        }
    }
    out.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect()
}

fn blocks(m: &Msg) -> Vec<Value> {
    // an empty text block is refused
    let text = |t: &str| json!({ "type": "text", "text": if t.trim().is_empty() { "（空）" } else { t } });
    if let Some(id) = &m.tool_call_id {
        let failed = serde_json::from_str::<Value>(&m.content)
            .is_ok_and(|v| v.get("refused").is_some() || v.get("error").is_some());
        let mut b = json!({ "type": "tool_result", "tool_use_id": id, "content": m.content });
        if failed {
            b["is_error"] = json!(true);
        }
        return vec![b];
    }
    if !m.blocks.is_empty() {
        return m.blocks.clone();
    }
    let mut out = Vec::new();
    if m.tool_calls.is_empty() || !m.content.trim().is_empty() {
        out.push(text(&m.content));
    }
    out.extend(
        m.tool_calls
            .iter()
            .map(|c| json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input(&c.arguments) })),
    );
    out
}

/// A tool call's input as an object (what isn't one goes back named as such; the tool refused it).
fn input(arguments: &str) -> Value {
    if arguments.trim().is_empty() {
        return json!({});
    }
    match serde_json::from_str(arguments) {
        Ok(v @ Value::Object(_)) => v,
        _ => json!({ "INVALID_JSON": arguments }),
    }
}

/// Reads an SSE body to `message_stop` (or a stop) into `on`.
pub fn read_stream(mut r: impl Read, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
    let mut sse = Sse::default();
    let mut p = Parser::default();
    let mut buf = vec![0u8; 16 * 1024];
    while !p.done {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(cut(WHO)),
        };
        for &b in &buf[..n] {
            if let Some(data) = sse.feed(b).map_err(|()| too_large(WHO))? {
                p.event(&data, on)?;
                if p.done {
                    break;
                }
            }
        }
    }
    if !p.done {
        if let Some(data) = sse.end() {
            p.event(&data, on)?;
        }
    }
    if p.done {
        Ok(())
    } else {
        Err(cut(WHO))
    }
}

/// One block being streamed: as it started, and a tool call's input so far.
#[derive(Default)]
struct Block {
    v: Map<String, Value>,
    json: String,
}

impl Block {
    fn kind(&self) -> &str {
        self.v.get("type").and_then(Value::as_str).unwrap_or("")
    }

    fn str(&self, key: &str) -> &str {
        self.v.get(key).and_then(Value::as_str).unwrap_or("")
    }

    fn append(&mut self, key: &str, more: &str) {
        match self.v.get_mut(key) {
            Some(Value::String(s)) => s.push_str(more),
            _ => {
                self.v.insert(key.into(), json!(more));
            }
        }
    }
}

/// Claude's stream events → [`Event`]s.
#[derive(Default)]
struct Parser {
    blocks: Vec<Block>,
    reason: String,
    details: Value,
    prompt: u64,
    completion: u64,
    done: bool,
}

fn bad(message: &str, detail: Option<String>) -> AgentError {
    AgentError { detail, ..AgentError::new(AgentErrorCode::Bad, message) }
}

impl Parser {
    fn event(&mut self, data: &str, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let v: Value = serde_json::from_str(data).map_err(|_| odd(WHO))?;
        let index = v["index"].as_u64().map(|i| i as usize);
        match v["type"].as_str().unwrap_or("") {
            "message_start" => self.usage(&v["message"]["usage"]),
            "content_block_start" => {
                if index != Some(self.blocks.len()) || self.blocks.len() > 256 {
                    return Err(odd(WHO));
                }
                let Value::Object(b) = v["content_block"].clone() else { return Err(odd(WHO)) };
                let b = Block { v: b, json: String::new() };
                if b.kind() == "text" && !b.str("text").is_empty() {
                    on(Event::Text(b.str("text").into()));
                }
                self.blocks.push(b);
            }
            "content_block_delta" => {
                let b = index.and_then(|i| self.blocks.get_mut(i)).ok_or_else(|| odd(WHO))?;
                let d = &v["delta"];
                let s = |k: &str| d[k].as_str().unwrap_or("");
                match s("type") {
                    "text_delta" => {
                        b.append("text", s("text"));
                        if !s("text").is_empty() {
                            on(Event::Text(s("text").into()));
                        }
                    }
                    "thinking_delta" => {
                        b.append("thinking", s("thinking"));
                        if !s("thinking").is_empty() {
                            on(Event::Reasoning(s("thinking").into()));
                        }
                    }
                    "signature_delta" => b.append("signature", s("signature")),
                    "input_json_delta" => b.json.push_str(s("partial_json")),
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.reason = r.into();
                    self.details = v["delta"]["stop_details"].clone();
                }
                self.usage(&v["usage"]);
            }
            "message_stop" => {
                self.done = true;
                return self.end(on);
            }
            "error" => {
                let status = match v["error"]["type"].as_str().unwrap_or("") {
                    "invalid_request_error" => 400,
                    "authentication_error" => 401,
                    "billing_error" => 402,
                    "permission_error" => 403,
                    "not_found_error" => 404,
                    "request_too_large" => 413,
                    "rate_limit_error" => 429,
                    "timeout_error" => 504,
                    "overloaded_error" => 529,
                    _ => 500,
                };
                return Err(http_error(WHO, status, None, data));
            }
            // ping, content_block_stop, and whatever is added later
            _ => {}
        }
        Ok(())
    }

    fn usage(&mut self, u: &Value) {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let prompt = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        if prompt > 0 {
            self.prompt = prompt;
        }
        if n("output_tokens") > 0 {
            self.completion = n("output_tokens");
        }
    }

    /// The whole reply is in: its blocks, its calls, why it stopped.
    fn end(&mut self, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        on(Event::Usage { prompt: self.prompt, completion: self.completion });
        match self.reason.as_str() {
            "refusal" => {
                let why = self.details["category"].as_str().map(|c| format!("refusal: {c}"));
                return Err(bad("Claude 的安全规则拦下了这次回答。换个说法再问，或者在设置里换个模型。", why));
            }
            "model_context_window_exceeded" => return Err(bad("这个对话太长了，点 CLEAR 清空了再问。", None)),
            _ => {}
        }
        // The API switched to its fallback model part-way: what the first model thought and called before
        // that point is void.
        let from = self.blocks.iter().rposition(|b| b.kind() == "fallback").unwrap_or(0);
        let mut raw = Vec::new();
        let mut calls = Vec::new();
        for (i, mut b) in std::mem::take(&mut self.blocks).into_iter().enumerate() {
            match b.kind() {
                "thinking" | "redacted_thinking" | "tool_use" if i < from => continue,
                "text" if b.str("text").trim().is_empty() => continue,
                "tool_use" => {
                    let arguments = if b.json.is_empty() {
                        b.v.get("input").map_or_else(|| "{}".into(), Value::to_string)
                    } else {
                        std::mem::take(&mut b.json)
                    };
                    b.v.insert("input".into(), input(&arguments));
                    calls.push(ToolCall { id: b.str("id").into(), name: b.str("name").into(), arguments });
                }
                _ => {}
            }
            raw.push(Value::Object(b.v));
        }
        if !calls.is_empty() && self.reason != "tool_use" {
            // cut short inside a call: half an input may still parse, so none of it runs
            return Err(bad("回答太长，断在半路了。分开问试试。", Some(format!("stop_reason: {}", self.reason))));
        }
        on(Event::Blocks(raw));
        if !calls.is_empty() {
            on(Event::ToolCalls(calls));
        }
        let done = match self.reason.as_str() {
            "tool_use" => "tool_calls",
            "max_tokens" => "length",
            _ => "stop",
        };
        on(Event::Done(done.into()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn sse(events: &[Value]) -> String {
        events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect()
    }

    fn start(i: usize, b: Value) -> Value {
        json!({ "type": "content_block_start", "index": i, "content_block": b })
    }

    fn delta(i: usize, d: Value) -> Value {
        json!({ "type": "content_block_delta", "index": i, "delta": d })
    }

    fn stopped(reason: &str) -> [Value; 2] {
        [
            json!({ "type": "message_delta", "delta": { "stop_reason": reason }, "usage": { "output_tokens": 30 } }),
            json!({ "type": "message_stop" }),
        ]
    }

    fn run(events: &[Value]) -> (Vec<Event>, Result<(), AgentError>) {
        let mut out = vec![];
        let r = read_stream(sse(events).as_bytes(), &AtomicBool::new(false), &mut |e| out.push(e));
        (out, r)
    }

    fn tool_round() -> Vec<Value> {
        let usage = json!({ "input_tokens": 10, "cache_read_input_tokens": 90 });
        let mut e = vec![
            json!({ "type": "message_start", "message": { "usage": usage } }),
            start(0, json!({ "type": "thinking", "thinking": "", "signature": "" })),
            delta(0, json!({ "type": "signature_delta", "signature": "SIG" })),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "ping" }),
            start(1, json!({ "type": "text", "text": "" })),
            delta(1, json!({ "type": "text_delta", "text": "看看" })),
            delta(1, json!({ "type": "text_delta", "text": "下载。" })),
            start(2, json!({ "type": "tool_use", "id": "toolu_1", "name": "folder", "input": {} })),
            delta(2, json!({ "type": "input_json_delta", "partial_json": "{\"path\":\"C:\\\\Us" })),
            delta(2, json!({ "type": "input_json_delta", "partial_json": "ers\"}" })),
            start(3, json!({ "type": "tool_use", "id": "toolu_2", "name": "scan", "input": {} })),
        ];
        e.extend(stopped("tool_use"));
        e
    }

    #[test]
    fn a_tool_round_comes_whole_and_goes_back_unchanged() {
        let (e, r) = run(&tool_round());
        r.unwrap();
        let blocks = vec![
            json!({ "type": "thinking", "thinking": "", "signature": "SIG" }),
            json!({ "type": "text", "text": "看看下载。" }),
            json!({ "type": "tool_use", "id": "toolu_1", "name": "folder", "input": { "path": "C:\\Users" } }),
            json!({ "type": "tool_use", "id": "toolu_2", "name": "scan", "input": {} }),
        ];
        let calls = vec![
            ToolCall { id: "toolu_1".into(), name: "folder".into(), arguments: r#"{"path":"C:\\Users"}"#.into() },
            ToolCall { id: "toolu_2".into(), name: "scan".into(), arguments: "{}".into() },
        ];
        assert_eq!(
            e,
            [
                Event::Text("看看".into()),
                Event::Text("下载。".into()),
                Event::Usage { prompt: 100, completion: 30 },
                Event::Blocks(blocks.clone()),
                Event::ToolCalls(calls.clone()),
                Event::Done("tool_calls".into()),
            ]
        );

        let msgs = [
            Msg::new("system", "规矩"),
            Msg::new("user", "还能清什么"),
            Msg { role: "assistant".into(), tool_calls: calls, blocks: blocks.clone(), ..Msg::default() },
            Msg::tool("toolu_1", r#"{"items":[]}"#),
            Msg::tool("toolu_2", r#"{"refused":"不行"}"#),
        ];
        let tools = super::super::tools::schemas();
        let b = body("claude-sonnet-5-5", &Request { messages: &msgs, tools: &tools });
        assert_eq!(b["system"], "规矩");
        assert_eq!(b["messages"].as_array().unwrap().len(), 3, "both results in one user message");
        assert_eq!(b["messages"][1], json!({ "role": "assistant", "content": blocks }));
        assert_eq!(
            b["messages"][2]["content"],
            json!([
                { "type": "tool_result", "tool_use_id": "toolu_1", "content": "{\"items\":[]}" },
                { "type": "tool_result", "tool_use_id": "toolu_2", "content": "{\"refused\":\"不行\"}", "is_error": true },
            ])
        );
        assert_eq!(b["tools"].as_array().unwrap().len(), tools.len());
        let t = &b["tools"][0];
        assert!(t["name"].is_string() && t["input_schema"]["type"] == "object" && t["eager_input_streaming"] == true);
        assert_eq!((&b["fallbacks"], &b["thinking"]["type"]), (&json!("default"), &json!("adaptive")));
        for k in ["temperature", "top_p", "top_k", "tool_choice"] {
            assert!(b.get(k).is_none(), "{k}");
        }
        assert!(body("claude-haiku-5-5", &Request { messages: &msgs, tools: &tools }).get("fallbacks").is_none());
    }

    #[test]
    fn cut_replies_and_refusals_run_nothing() {
        let call = |reason: &str| {
            let mut e = vec![
                start(0, json!({ "type": "tool_use", "id": "t", "name": "propose_command", "input": {} })),
                delta(0, json!({ "type": "input_json_delta", "partial_json": "{\"command\":\"x\"}" })),
            ];
            e.extend(stopped(reason));
            run(&e)
        };
        for reason in ["max_tokens", "refusal"] {
            let (e, r) = call(reason);
            assert_eq!(r.unwrap_err().code, AgentErrorCode::Bad, "{reason}");
            assert!(!e.iter().any(|x| matches!(x, Event::ToolCalls(_) | Event::Blocks(_))), "{reason}");
        }
        assert!(call("tool_use").1.is_ok());
        // input that isn't JSON: the raw text reaches the tool (which refuses it), an object goes back
        let mut e = vec![
            start(0, json!({ "type": "tool_use", "id": "t", "name": "folder", "input": {} })),
            delta(0, json!({ "type": "input_json_delta", "partial_json": "{\"path\": oops" })),
        ];
        e.extend(stopped("tool_use"));
        let (e, _) = run(&e);
        assert!(e.iter().any(|x| matches!(x, Event::ToolCalls(c) if c[0].arguments == "{\"path\": oops")));
        assert!(e.iter().any(|x| matches!(x, Event::Blocks(b) if b[0]["input"]["INVALID_JSON"].is_string())));
        // no message_stop: the connection was cut
        let (_, r) = run(&tool_round()[..6]);
        assert_eq!(r.unwrap_err().code, AgentErrorCode::Network);
        let (_, r) =
            run(&[json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } })]);
        let e = r.unwrap_err();
        assert_eq!((e.code, e.detail.as_deref()), (AgentErrorCode::Server, Some("Overloaded")));
    }

    #[test]
    fn after_a_fallback_the_first_models_calls_are_void() {
        let mut e = vec![
            start(0, json!({ "type": "thinking", "thinking": "", "signature": "A" })),
            start(1, json!({ "type": "text", "text": "先看。" })),
            start(2, json!({ "type": "tool_use", "id": "t1", "name": "scan", "input": {} })),
            start(3, json!({ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } })),
            start(4, json!({ "type": "tool_use", "id": "t2", "name": "env", "input": {} })),
        ];
        e.extend(stopped("tool_use"));
        let (e, r) = run(&e);
        r.unwrap();
        let blocks = e.iter().find_map(|x| if let Event::Blocks(b) = x { Some(b) } else { None }).unwrap();
        let kinds: Vec<&str> = blocks.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["text", "fallback", "tool_use"]);
        assert!(e.iter().any(|x| matches!(x, Event::ToolCalls(c) if c.len() == 1 && c[0].id == "t2")));
    }

    /// Answers each connection with the next reply; the request heads it got.
    fn serve(replies: Vec<(&'static str, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for (status, body) in replies {
                let (mut s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut head, mut len) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    let line = line.to_lowercase();
                    if let Some(n) = line.strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                r.read_exact(&mut vec![0; len]).unwrap();
                heads.push(head);
                let n = body.len();
                write!(s, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {n}\r\n\r\n{body}").unwrap();
            }
            heads
        });
        (base, t)
    }

    #[test]
    fn over_http() {
        let mut ok = vec![start(0, json!({ "type": "text", "text": "好" }))];
        ok.extend(stopped("end_turn"));
        let denied = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        let (base, t) = serve(vec![("200 OK", sse(&ok)), ("401 Unauthorized", denied.into())]);
        let c = Claude::at(Key::new("sk-ant-secret").unwrap(), "claude-sonnet-5-5", &base);
        assert!(!format!("{c:?}").contains("secret"));
        let msgs = [Msg::new("user", "在吗")];
        let req = Request { messages: &msgs, tools: &[] };
        let no = AtomicBool::new(false);
        let mut text = String::new();
        c.stream(&req, &no, &mut |e| {
            if let Event::Text(t) = e {
                text.push_str(&t);
            }
        })
        .unwrap();
        assert_eq!(text, "好");
        let e = c.stream(&req, &no, &mut |_| {}).unwrap_err();
        assert_eq!((e.code, e.status), (AgentErrorCode::Auth, Some(401)));
        assert_eq!(e.detail.as_deref(), Some("invalid x-api-key"));
        assert!(e.message.contains("Claude"));
        let h = &t.join().unwrap()[0];
        assert!(h.starts_with("post /v1/messages http/1.1"), "{h}");
        for want in
            ["x-api-key: sk-ant-secret", "anthropic-version: 2026-10-21", "anthropic-beta: server-side-fallback"]
        {
            assert!(h.contains(want), "{want}");
        }
        assert!(!h.contains("authorization:"));
    }
}
