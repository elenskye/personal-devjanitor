//! Anthropic's Messages API ([`Claude`]): `POST {base}/v1/messages`, `stream: true`. Raw HTTP on purpose (an
//! official Rust SDK exists): one plumbing for both providers, blocking, no async runtime.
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
//! - The web: the server tool `web_search` runs on their side. Its call (`server_tool_use`) and its result are
//!   blocks of the reply and go back like the others, `encrypted_content` and citations included. The result
//!   may come at the start of a later reply (after `pause_turn`, or when our tools were called beside it).
//!   An organisation with web search off answers 400: asked again without it.

use super::key::Key;
use super::provider::STREAM_TIMEOUT;
use super::provider::{
    client, cut, http_error, net_error, odd, retrying, too_large, without_url, Event, Model, Msg, Provider, Request,
    Sse, ToolCall,
};
use super::types::{AgentError, AgentErrorCode};
use super::web::{WebAccess, MAX_CALLS};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

pub const CLAUDE_BASE: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const SEARCH_TOOL: &str = "web_search_20260318";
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
    /// The organisation has web search off. One instance answers one turn, so within it the tools stay the same.
    no_search: AtomicBool,
}

impl Claude {
    pub fn new(key: Key, model: &str) -> Claude {
        Claude { retries: 2, ..Claude::at(key, model, CLAUDE_BASE) }
    }

    /// Another endpoint (tests: a local server), no retries.
    pub fn at(key: Key, model: &str, base: &str) -> Claude {
        let base = base.trim_end_matches('/').into();
        Claude { key, model: model.into(), base, retries: 0, no_search: AtomicBool::new(false) }
    }

    fn once(&self, body: &str, stop: &AtomicBool, on: &mut dyn FnMut(Event)) -> Result<(), AgentError> {
        let mut req = client(WHO, &self.base, STREAM_TIMEOUT)?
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
        let search = !self.no_search.load(Ordering::SeqCst);
        let mut ask = |search: bool| {
            let body = body(&self.model, req, search).to_string();
            retrying(self.retries, stop, on, &mut |on| self.once(&body, stop, on))
        };
        match ask(search) {
            // only on a turn's first request: later the tools are part of what was signed
            Err(e) if search && search_is_off(&e) && req.messages.iter().all(|m| m.blocks.is_empty()) => {
                self.no_search.store(true, Ordering::SeqCst);
                ask(false)
            }
            r => r,
        }
    }

    fn web(&self) -> WebAccess<'_> {
        WebAccess::Server
    }
}

fn search_is_off(e: &AgentError) -> bool {
    let said = e.detail.as_deref().unwrap_or("").to_lowercase();
    e.status == Some(400) && (said.contains("web search") || said.contains("web_search"))
}

fn has_fallback(model: &str) -> bool {
    !model.starts_with("claude-haiku")
}

/// The request body Claude gets; `search`: with the web search tool.
pub fn body(model: &str, req: &Request, search: bool) -> Value {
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
    let mut tools: Vec<Value> = req.tools.iter().map(tool).collect();
    if search {
        // direct: no code execution in between
        tools.push(json!({ "type": SEARCH_TOOL, "name": "web_search", "max_uses": MAX_CALLS,
            "allowed_callers": ["direct"] }));
    }
    if !tools.is_empty() {
        b["tools"] = json!(tools);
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
/// of a round belong in a single user message; a paused reply and what followed it are one reply).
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

impl Block {
    /// The streamed input is in: into the block.
    fn close(&mut self) {
        if !self.json.is_empty() {
            let json = std::mem::take(&mut self.json);
            self.v.insert("input".into(), input(&json));
        }
    }

    /// The web pages a text block cites: (title, url).
    fn cited(&self) -> Vec<(String, String)> {
        let list = self.v.get("citations").and_then(Value::as_array);
        let web = list.into_iter().flatten().filter(|c| c["type"] == "web_search_result_location");
        web.filter_map(|c| Some((c["title"].as_str().unwrap_or("").to_owned(), c["url"].as_str()?.to_owned())))
            .collect()
    }
}

/// What a search came to: how many pages, or why none.
fn found(content: &Value) -> Result<usize, String> {
    if let Some(list) = content.as_array() {
        return Ok(list.iter().filter(|r| r["type"] == "web_search_result").count());
    }
    let code = content["error_code"].as_str().unwrap_or("?");
    Err(match code {
        "too_many_requests" => "搜得太频繁，这次没搜成".into(),
        "max_uses_exceeded" => format!("这一问已经搜了 {MAX_CALLS} 次"),
        "query_too_long" => "搜的词太长".into(),
        "unavailable" => "搜索服务暂时用不了".into(),
        _ => format!("没搜成（{code}）"),
    })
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
                match b.kind() {
                    "text" if !b.str("text").is_empty() => on(Event::Text(b.str("text").into())),
                    // comes whole
                    "web_search_tool_result" => on(Event::Searched {
                        id: b.str("tool_use_id").into(),
                        found: found(&v["content_block"]["content"]),
                    }),
                    _ => {}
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
                    "citations_delta" => match b.v.get_mut("citations") {
                        Some(Value::Array(list)) => list.push(d["citation"].clone()),
                        _ => {
                            b.v.insert("citations".into(), json!([d["citation"]]));
                        }
                    },
                    _ => {}
                }
            }
            "content_block_stop" => {
                let b = index.and_then(|i| self.blocks.get_mut(i)).ok_or_else(|| odd(WHO))?;
                match b.kind() {
                    "server_tool_use" => {
                        b.close();
                        if b.str("name") == "web_search" {
                            let query = b.v["input"]["query"].as_str().unwrap_or("").to_owned();
                            on(Event::Searching { id: b.str("id").into(), query });
                        }
                    }
                    "text" => {
                        let cited = b.cited();
                        if !cited.is_empty() {
                            on(Event::Cited(cited));
                        }
                    }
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
            // ping, and whatever is added later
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
        // that point is void, and so is a search that brought nothing back.
        let from = self.blocks.iter().rposition(|b| b.kind() == "fallback").unwrap_or(0);
        let answered: Vec<String> = self.blocks[..from].iter().map(|b| b.str("tool_use_id").to_owned()).collect();
        let mut raw = Vec::new();
        let mut calls = Vec::new();
        for (i, mut b) in std::mem::take(&mut self.blocks).into_iter().enumerate() {
            match b.kind() {
                "thinking" | "redacted_thinking" | "tool_use" if i < from => continue,
                "server_tool_use" if i < from && !answered.iter().any(|id| id == b.str("id")) => {
                    on(Event::Searched { id: b.str("id").into(), found: Err("没搜完".into()) });
                    continue;
                }
                "server_tool_use" => b.close(),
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
            "pause_turn" => "pause",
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
        let tools = super::super::tools::schemas(false);
        let b = body("claude-sonnet-5-6", &Request { messages: &msgs, tools: &tools }, true);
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
        assert_eq!(b["tools"].as_array().unwrap().len(), tools.len() + 1);
        assert_eq!(
            b["tools"][tools.len()],
            json!({ "type": "web_search_20260318", "name": "web_search", "max_uses": 5, "allowed_callers": ["direct"] })
        );
        let t = &b["tools"][0];
        assert!(t["name"].is_string() && t["input_schema"]["type"] == "object" && t["eager_input_streaming"] == true);
        assert_eq!((&b["fallbacks"], &b["thinking"]["type"]), (&json!("default"), &json!("adaptive")));
        for k in ["temperature", "top_p", "top_k", "tool_choice"] {
            assert!(b.get(k).is_none(), "{k}");
        }
        let b = body("claude-haiku-5-5", &Request { messages: &msgs, tools: &tools }, false);
        assert!(b.get("fallbacks").is_none() && b["tools"].as_array().unwrap().len() == tools.len());
    }

    fn stop(i: usize) -> Value {
        json!({ "type": "content_block_stop", "index": i })
    }

    fn search(i: usize, id: &str) -> [Value; 4] {
        [
            start(i, json!({ "type": "server_tool_use", "id": id, "name": "web_search", "input": {} })),
            delta(i, json!({ "type": "input_json_delta", "partial_json": "{\"query\":\".wdm" })),
            delta(i, json!({ "type": "input_json_delta", "partial_json": " folder\"}" })),
            stop(i),
        ]
    }

    fn hits(id: &str) -> Value {
        json!({ "type": "web_search_tool_result", "tool_use_id": id, "content": [
            { "type": "web_search_result", "url": "https://a.example/", "title": "A", "encrypted_content": "ENC", "page_age": null },
            { "type": "web_search_result", "url": "https://b.example/", "title": "B", "encrypted_content": "ENC2", "page_age": null },
        ] })
    }

    fn blocks_of(e: &[Event]) -> Vec<Value> {
        e.iter().find_map(|x| if let Event::Blocks(b) = x { Some(b.clone()) } else { None }).unwrap()
    }

    #[test]
    fn a_search_and_its_citations_go_back_as_they_came() {
        let cite = |n: &str| {
            json!({ "type": "web_search_result_location", "url": format!("https://{n}.example/"), "title": n,
                "encrypted_index": format!("IDX{n}"), "cited_text": "…" })
        };
        let mut e = search(0, "srvtoolu_1").to_vec();
        e.extend([
            start(1, hits("srvtoolu_1")),
            stop(1),
            start(2, json!({ "type": "text", "text": "", "citations": [] })),
            delta(2, json!({ "type": "citations_delta", "citation": cite("a") })),
            delta(2, json!({ "type": "text_delta", "text": "是浏览器驱动" })),
            delta(2, json!({ "type": "citations_delta", "citation": cite("b") })),
            stop(2),
            start(3, json!({ "type": "text", "text": "" })),
            delta(3, json!({ "type": "text_delta", "text": "。" })),
            stop(3),
        ]);
        e.extend(stopped("end_turn"));
        let (e, r) = run(&e);
        r.unwrap();
        let blocks = vec![
            json!({ "type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": { "query": ".wdm folder" } }),
            hits("srvtoolu_1"),
            json!({ "type": "text", "text": "是浏览器驱动", "citations": [cite("a"), cite("b")] }),
            json!({ "type": "text", "text": "。" }),
        ];
        let page = |n: &str| (n.to_owned(), format!("https://{n}.example/"));
        assert_eq!(
            e,
            [
                Event::Searching { id: "srvtoolu_1".into(), query: ".wdm folder".into() },
                Event::Searched { id: "srvtoolu_1".into(), found: Ok(2) },
                Event::Text("是浏览器驱动".into()),
                Event::Cited(vec![page("a"), page("b")]),
                Event::Text("。".into()),
                Event::Usage { prompt: 0, completion: 30 },
                Event::Blocks(blocks.clone()),
                Event::Done("stop".into()),
            ]
        );
        let msgs = [Msg::new("user", "q"), Msg { role: "assistant".into(), blocks: blocks.clone(), ..Msg::default() }];
        let b = body("claude-sonnet-5-6", &Request { messages: &msgs, tools: &[] }, true);
        assert_eq!(b["messages"][1]["content"], json!(blocks));
    }

    #[test]
    fn searches_that_fail_pause_or_wait() {
        let failed = |code: &str| {
            let content = json!({ "type": "web_search_tool_result_error", "error_code": code });
            let e = [start(0, json!({ "type": "web_search_tool_result", "tool_use_id": "s", "content": content }))];
            let Event::Searched { found, .. } = run(&e).0.remove(0) else { panic!() };
            found.unwrap_err()
        };
        assert!(failed("max_uses_exceeded").contains("5 次"));
        assert!(failed("something_new").contains("something_new"));
        assert_eq!(found(&json!([])), Ok(0));

        // paused with a search not run yet: whole, and no calls of ours
        let mut e = search(0, "s1").to_vec();
        e.extend(stopped("pause_turn"));
        let (e, r) = run(&e);
        r.unwrap();
        assert_eq!(blocks_of(&e)[0]["input"], json!({ "query": ".wdm folder" }));
        assert_eq!(e.last(), Some(&Event::Done("pause".into())));
        assert!(!e.iter().any(|x| matches!(x, Event::ToolCalls(_))));

        // a call of ours beside one: both go back, only ours is run here
        let mut e = search(0, "s1").to_vec();
        e.push(start(1, json!({ "type": "tool_use", "id": "t1", "name": "scan", "input": {} })));
        e.extend(stopped("tool_use"));
        let (e, r) = run(&e);
        r.unwrap();
        assert_eq!(blocks_of(&e).len(), 2);
        assert!(e.iter().any(|x| matches!(x, Event::ToolCalls(c) if c.len() == 1 && c[0].id == "t1")));

        // a fallback: a finished search stays, an unfinished one goes
        let mut e = search(0, "s1").to_vec();
        e.push(start(1, hits("s1")));
        e.extend(search(2, "s2"));
        e.push(start(3, json!({ "type": "fallback", "from": { "model": "a" }, "to": { "model": "b" } })));
        e.extend(search(4, "s3"));
        e.extend(stopped("pause_turn"));
        let (e, r) = run(&e);
        r.unwrap();
        let ids: Vec<Value> = blocks_of(&e).iter().map(|b| b["id"].clone()).collect();
        assert_eq!(ids, [json!("s1"), Value::Null, Value::Null, json!("s3")]);
        assert!(e.iter().any(|x| matches!(x, Event::Searched { id, found: Err(_) } if id == "s2")));
    }

    /// A paused reply, then the rest of it: one assistant message, and what was sent before stays the same.
    #[test]
    fn requests_of_a_turn_only_grow() {
        let assistant = |b: Value| Msg { role: "assistant".into(), blocks: vec![b], ..Msg::default() };
        let call = json!({ "type": "tool_use", "id": "t1", "name": "scan", "input": {} });
        let msgs = [
            Msg::new("system", "规矩"),
            Msg::new("user", "q"),
            assistant(
                json!({ "type": "server_tool_use", "id": "s1", "name": "web_search", "input": { "query": "x" } }),
            ),
            Msg { tool_calls: vec![ToolCall::default()], ..assistant(call) },
            Msg::tool("t1", "{}"),
        ];
        let flat = |n: usize| {
            let b = body("claude-sonnet-5-6", &Request { messages: &msgs[..n], tools: &[] }, true);
            let mut out = vec![b["system"].clone(), b["tools"].clone()];
            for m in b["messages"].as_array().unwrap() {
                out.extend(m["content"].as_array().unwrap().iter().map(|c| json!([m["role"], c])));
            }
            out
        };
        for n in 2..msgs.len() {
            assert!(flat(n + 1).starts_with(&flat(n)), "{n}");
        }
        assert_eq!(flat(5).last().unwrap()[1]["type"], "tool_result");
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

    /// The organisation has web search off (HTTP 400): once more without it, and it stays off.
    #[test]
    fn without_web_search_when_the_organisation_has_it_off() {
        let mut ok = vec![start(0, json!({ "type": "text", "text": "好" }))];
        ok.extend(stopped("end_turn"));
        let refused = |why: &str| {
            json!({ "type": "error", "error": { "type": "invalid_request_error", "message": why } }).to_string()
        };
        let off = refused("Web search is not enabled for this organization.");
        let (base, t) = serve(vec![
            ("400 Bad Request", off.clone()),
            ("200 OK", sse(&ok)),
            ("200 OK", sse(&ok)),
            ("400 Bad Request", off),
            ("400 Bad Request", refused("messages: something else")),
        ]);
        let new = || Claude::at(Key::new("sk-ant-secret").unwrap(), "claude-sonnet-5-6", &base);
        let msgs = [Msg::new("user", "在吗")];
        let no = AtomicBool::new(false);
        let c = new();
        for _ in 0..2 {
            c.stream(&Request { messages: &msgs, tools: &[] }, &no, &mut |_| {}).unwrap();
        }
        // mid-turn the tools can't change any more: the error is the turn's
        let later =
            [Msg::new("user", "q"), Msg { role: "assistant".into(), blocks: vec![json!({})], ..Msg::default() }];
        assert!(new().stream(&Request { messages: &later, tools: &[] }, &no, &mut |_| {}).is_err());
        assert!(new().stream(&Request { messages: &msgs, tools: &[] }, &no, &mut |_| {}).is_err());
        let sent = t.join().unwrap();
        let with: Vec<bool> = sent.iter().map(|r| r.contains("web_search_20260318")).collect();
        assert_eq!(with, [true, false, false, true, true]);
    }

    /// Answers each connection with the next reply; the requests it got (heads in lower case).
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
                let mut body_in = vec![0; len];
                r.read_exact(&mut body_in).unwrap();
                heads.push(head + "\r\n" + &String::from_utf8(body_in).unwrap());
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
        let c = Claude::at(Key::new("sk-ant-secret").unwrap(), "claude-sonnet-5-6", &base);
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
