use serde_json::{Value, json};
use std::collections::HashMap;

use crate::canon::Protocol;
use crate::response::{CanonicalResponse, ToolCall, Usage, usage_from_chat, usage_from_responses};
use crate::sse::SseEvent;

#[derive(Debug, Clone)]
pub enum Delta {
    Text(String),
    Thinking(String),
    ToolStart {
        index: usize,
        id: String,
        name: String,
        thought_signature: Option<String>,
    },
    ToolArgs {
        index: usize,
        args: String,
    },
    Finish(String),
    Usage(Usage),
    Error(String),
    Done,
}

pub fn parse_delta(protocol: Protocol, ev: &SseEvent) -> Vec<Delta> {
    match protocol {
        Protocol::Chat => parse_chat(ev),
        Protocol::Messages => parse_messages(ev),
        Protocol::Responses => parse_responses(ev),
        Protocol::Gemini => crate::gemini::parse_delta(ev),
    }
}

fn parse_chat(ev: &SseEvent) -> Vec<Delta> {
    if ev.data.trim() == "[DONE]" {
        return vec![Delta::Done];
    }
    let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("upstream error");
        out.push(Delta::Error(msg.to_string()));
        return out;
    }
    if let Some(u) = v
        .get("usage")
        .and_then(|u| u.as_object())
        .map(|_| usage_from_chat(&v["usage"]))
    {
        out.push(Delta::Usage(u));
    }
    if let Some(choice) = v.get("choices").and_then(|c| c.get(0)) {
        if let Some(d) = choice.get("delta") {
            if let Some(t) = d.get("content").and_then(Value::as_str)
                && !t.is_empty()
            {
                out.push(Delta::Text(t.to_string()));
            }
            if let Some(t) = d
                .get("reasoning_content")
                .or_else(|| d.get("reasoning"))
                .and_then(Value::as_str)
                && !t.is_empty()
            {
                out.push(Delta::Thinking(t.to_string()));
            }
            if let Some(calls) = d.get("tool_calls").and_then(Value::as_array) {
                for c in calls {
                    let index = c.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let id = c.get("id").and_then(Value::as_str).unwrap_or("");
                    let f = c.get("function").unwrap_or(c);
                    let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                    if !name.is_empty() || !id.is_empty() {
                        out.push(Delta::ToolStart {
                            index,
                            id: id.to_string(),
                            name: name.to_string(),
                            thought_signature: crate::gemini::thought_signature(c),
                        });
                    }
                    if let Some(a) = f.get("arguments").and_then(Value::as_str)
                        && !a.is_empty()
                    {
                        out.push(Delta::ToolArgs {
                            index,
                            args: a.to_string(),
                        });
                    }
                }
            }
        }
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str)
            && !fr.is_empty()
        {
            out.push(Delta::Finish(fr.to_string()));
        }
    }
    out
}

fn parse_messages(ev: &SseEvent) -> Vec<Delta> {
    let name = ev.event.clone().unwrap_or_default();
    let v: Value = serde_json::from_str(&ev.data).unwrap_or(Value::Null);
    let mut out = Vec::new();
    match name.as_str() {
        "message_start" => {
            if let Some(u) = v.get("message").and_then(|m| m.get("usage")) {
                out.push(Delta::Usage(Usage {
                    input: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                    output: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
                    cache_read: u
                        .get("cache_read_input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cache_write: u
                        .get("cache_creation_input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    reasoning: 0,
                }));
            }
        }
        "content_block_start" => {
            let index = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(b) = v.get("content_block") {
                match b.get("type").and_then(Value::as_str).unwrap_or("") {
                    "tool_use" => out.push(Delta::ToolStart {
                        index,
                        thought_signature: None,
                        id: b
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: b
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    }),
                    "text" => {
                        if let Some(t) = b.get("text").and_then(Value::as_str)
                            && !t.is_empty()
                        {
                            out.push(Delta::Text(t.to_string()));
                        }
                    }
                    "thinking" => {
                        if let Some(t) = b.get("thinking").and_then(Value::as_str)
                            && !t.is_empty()
                        {
                            out.push(Delta::Thinking(t.to_string()));
                        }
                    }
                    _ => {}
                }
            }
        }
        "content_block_delta" => {
            let index = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(d) = v.get("delta") {
                match d.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => {
                        if let Some(t) = d.get("text").and_then(Value::as_str) {
                            out.push(Delta::Text(t.to_string()));
                        }
                    }
                    "thinking_delta" => {
                        if let Some(t) = d.get("thinking").and_then(Value::as_str) {
                            out.push(Delta::Thinking(t.to_string()));
                        }
                    }
                    "input_json_delta" => {
                        if let Some(t) = d.get("partial_json").and_then(Value::as_str) {
                            out.push(Delta::ToolArgs {
                                index,
                                args: t.to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(sr) = v
                .get("delta")
                .and_then(|d| d.get("stop_reason"))
                .and_then(Value::as_str)
            {
                out.push(Delta::Finish(sr.to_string()));
            }
            if let Some(u) = v.get("usage") {
                out.push(Delta::Usage(Usage {
                    input: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                    output: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
                    cache_read: 0,
                    cache_write: 0,
                    reasoning: 0,
                }));
            }
        }
        "message_stop" => out.push(Delta::Done),
        "error" => {
            let msg = v
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("upstream error");
            out.push(Delta::Error(msg.to_string()));
        }
        _ => {}
    }
    out
}

fn parse_responses(ev: &SseEvent) -> Vec<Delta> {
    let name = ev
        .event
        .clone()
        .or_else(|| {
            serde_json::from_str::<Value>(&ev.data)
                .ok()
                .and_then(|v| v.get("type").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_default();
    let v: Value = serde_json::from_str(&ev.data).unwrap_or(Value::Null);
    let mut out = Vec::new();
    match name.as_str() {
        "response.output_text.delta" => {
            if let Some(d) = v.get("delta").and_then(Value::as_str) {
                out.push(Delta::Text(d.to_string()));
            }
        }
        "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
            if let Some(d) = v.get("delta").and_then(Value::as_str) {
                out.push(Delta::Thinking(d.to_string()));
            }
        }
        "response.output_item.added" => {
            if let Some(item) = v.get("item")
                && item.get("type").and_then(Value::as_str) == Some("function_call")
            {
                out.push(Delta::ToolStart {
                    thought_signature: crate::gemini::thought_signature(item),
                    index: v.get("output_index").and_then(Value::as_u64).unwrap_or(0) as usize,
                    id: item
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
        "response.function_call_arguments.delta" => {
            if let Some(d) = v.get("delta").and_then(Value::as_str) {
                out.push(Delta::ToolArgs {
                    index: v.get("output_index").and_then(Value::as_u64).unwrap_or(0) as usize,
                    args: d.to_string(),
                });
            }
        }
        "response.completed" => {
            if let Some(resp) = v.get("response") {
                if let Some(u) = resp.get("usage") {
                    out.push(Delta::Usage(usage_from_responses(u)));
                }
                let status = resp
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("completed");
                out.push(Delta::Finish(if status == "incomplete" {
                    "length".into()
                } else {
                    "stop".to_string()
                }));
            }
            out.push(Delta::Done);
        }
        "response.failed" => {
            let msg = v
                .get("response")
                .and_then(|r| r.get("error"))
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("upstream error");
            out.push(Delta::Error(msg.to_string()));
        }
        "error" => {
            let msg = v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("upstream error");
            out.push(Delta::Error(msg.to_string()));
        }
        _ => {}
    }
    out
}

fn canonical_finish(s: &str) -> String {
    match s {
        "end_turn" | "stop_sequence" | "stop" => "stop".into(),
        "max_tokens" | "length" | "incomplete" => "length".into(),
        "tool_use" | "tool_calls" | "function_call" => "tool_calls".into(),
        "refusal" | "content_filter" => "content_filter".into(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Text,
    Thinking,
    Tool(usize),
}

pub struct StreamBridge {
    inbound: Protocol,
    upstream: Protocol,
    id: String,
    model: String,
    created: i64,
    started: bool,
    done: bool,
    next_tool: usize,
    tool_map: HashMap<usize, usize>,
    tool_calls: Vec<ToolCall>,
    text: String,
    thinking: String,
    usage: Usage,
    finish_reason: String,
    next_block: usize,
    open_block: Option<(usize, BlockKind)>,
    gemini_decoder: crate::gemini::GeminiStream,
    error: Option<String>,
}

impl StreamBridge {
    pub fn new(inbound: Protocol, upstream: Protocol, id: &str, model: &str) -> Self {
        Self {
            inbound,
            upstream,
            id: id.to_string(),
            model: model.to_string(),
            created: crate::now_secs(),
            started: false,
            done: false,
            next_tool: 0,
            tool_map: HashMap::new(),
            tool_calls: Vec::new(),
            text: String::new(),
            thinking: String::new(),
            usage: Usage::default(),
            finish_reason: String::new(),
            next_block: 0,
            open_block: None,
            gemini_decoder: crate::gemini::GeminiStream::default(),
            error: None,
        }
    }

    pub fn response(&self) -> CanonicalResponse {
        CanonicalResponse {
            id: self.id.clone(),
            model: self.model.clone(),
            text: self.text.clone(),
            thinking: self.thinking.clone(),
            tool_calls: self.tool_calls.clone(),
            finish_reason: self.effective_finish(),
            usage: self.usage.clone(),
            gemini: None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn native_gemini(&self) -> bool {
        self.inbound == Protocol::Gemini && self.upstream == Protocol::Gemini
    }

    pub fn push(&mut self, ev: &SseEvent) -> Vec<SseEvent> {
        if self.done {
            return Vec::new();
        }
        let native = self.native_gemini();
        let deltas = if self.upstream == Protocol::Gemini {
            if ev.is_done() && !self.gemini_decoder.completed() {
                return self.fail("Gemini event stream ended before a completion result");
            }
            if !native
                && serde_json::from_str::<Value>(&ev.data)
                    .is_ok_and(|value| crate::gemini::has_native_parts(&value))
            {
                return self.fail("native Gemini response parts cannot be converted; use the native Gemini endpoint");
            }
            if !ev.is_done() && serde_json::from_str::<Value>(&ev.data).is_err() {
                return self.fail("invalid JSON in Gemini event stream");
            }
            self.gemini_decoder.push(ev)
        } else {
            parse_delta(self.upstream, ev)
        };
        let mut out = Vec::new();
        for delta in deltas {
            self.apply(delta, &mut out);
            if self.done {
                break;
            }
        }
        if native {
            if ev.is_done() {
                return Vec::new();
            }
            if let Ok(mut value) = serde_json::from_str::<Value>(&ev.data) {
                if value.get("modelVersion").is_some() {
                    value["modelVersion"] = json!(self.model);
                }
                let mut event = ev.clone();
                event.data = value.to_string();
                return vec![event];
            }
        }
        out
    }

    pub fn complete(&mut self, response: &CanonicalResponse) -> Vec<SseEvent> {
        if self.done {
            return Vec::new();
        }
        self.gemini_decoder.mark_completed();
        if self.native_gemini()
            && let Some(value) = &response.gemini
        {
            let out = self.push(&SseEvent::data(value.to_string()));
            self.finish();
            return out;
        }
        let mut out = Vec::new();
        self.apply(Delta::Usage(response.usage.clone()), &mut out);
        self.apply(Delta::Thinking(response.thinking.clone()), &mut out);
        self.apply(Delta::Text(response.text.clone()), &mut out);
        for (index, call) in response.tool_calls.iter().enumerate() {
            self.apply(
                Delta::ToolStart {
                    index,
                    id: call.id.clone(),
                    name: call.name.clone(),
                    thought_signature: call.thought_signature.clone(),
                },
                &mut out,
            );
            self.apply(
                Delta::ToolArgs {
                    index,
                    args: call.arguments.clone(),
                },
                &mut out,
            );
        }
        self.apply(Delta::Finish(response.finish_reason.clone()), &mut out);
        out.extend(self.finish());
        out
    }

    pub fn fail(&mut self, message: &str) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.done {
            self.apply(Delta::Error(message.to_string()), &mut out);
        }
        out
    }

    pub fn finish(&mut self) -> Vec<SseEvent> {
        if !self.done && self.upstream == Protocol::Gemini && !self.gemini_decoder.completed() {
            return self.fail("Gemini event stream ended before a completion result");
        }
        let mut out = Vec::new();
        if !self.done {
            self.done = true;
            if !self.native_gemini() {
                self.ensure_started(&mut out);
                self.close_block(&mut out);
                self.emit_end(&mut out);
            }
        }
        out
    }

    fn effective_finish(&self) -> String {
        if (self.finish_reason.is_empty() || self.finish_reason == "stop")
            && !self.tool_calls.is_empty()
        {
            "tool_calls".into()
        } else if self.finish_reason.is_empty() {
            "stop".into()
        } else {
            self.finish_reason.clone()
        }
    }

    fn ensure_started(&mut self, out: &mut Vec<SseEvent>) {
        if self.started {
            return;
        }
        self.started = true;
        match self.inbound {
            Protocol::Chat => {
                let chunk = json!({
                    "id": self.id,
                    "object": "chat.completion.chunk",
                    "created": self.created,
                    "model": self.model,
                    "choices": [{"index": 0, "delta": {"role": "assistant"}, "finish_reason": null}]
                });
                out.push(SseEvent::data(chunk.to_string()));
            }
            Protocol::Messages => {
                let ev = json!({
                    "type": "message_start",
                    "message": {
                        "id": self.id,
                        "type": "message",
                        "role": "assistant",
                        "model": self.model,
                        "content": [],
                        "stop_reason": null,
                        "stop_sequence": null,
                        "usage": {"input_tokens": self.usage.input, "output_tokens": 0}
                    }
                });
                out.push(SseEvent::named("message_start", ev.to_string()));
            }
            Protocol::Responses => {
                let ev = json!({
                    "type": "response.created",
                    "response": {
                        "id": self.id,
                        "object": "response",
                        "status": "in_progress",
                        "model": self.model,
                        "output": []
                    }
                });
                out.push(SseEvent::named("response.created", ev.to_string()));
            }
            Protocol::Gemini => {}
        }
    }

    fn close_block(&mut self, out: &mut Vec<SseEvent>) {
        if let Some((index, _)) = self.open_block.take()
            && self.inbound == Protocol::Messages
        {
            let ev = json!({"type": "content_block_stop", "index": index});
            out.push(SseEvent::named("content_block_stop", ev.to_string()));
        }
    }

    fn apply(&mut self, d: Delta, out: &mut Vec<SseEvent>) {
        match d {
            Delta::Text(t) => {
                if t.is_empty() {
                    return;
                }
                self.ensure_started(out);
                self.text.push_str(&t);
                match self.inbound {
                    Protocol::Chat => {
                        let chunk = json!({
                            "id": self.id,
                            "object": "chat.completion.chunk",
                            "created": self.created,
                            "model": self.model,
                            "choices": [{"index": 0, "delta": {"content": t}, "finish_reason": null}]
                        });
                        out.push(SseEvent::data(chunk.to_string()));
                    }
                    Protocol::Messages => {
                        if self.open_block.map(|(_, k)| k) != Some(BlockKind::Text) {
                            self.close_block(out);
                            let idx = self.next_block;
                            self.next_block += 1;
                            let ev = json!({
                                "type": "content_block_start",
                                "index": idx,
                                "content_block": {"type": "text", "text": ""}
                            });
                            out.push(SseEvent::named("content_block_start", ev.to_string()));
                            self.open_block = Some((idx, BlockKind::Text));
                        }
                        let idx = self.open_block.map(|(i, _)| i).unwrap_or(0);
                        let ev = json!({
                            "type": "content_block_delta",
                            "index": idx,
                            "delta": {"type": "text_delta", "text": t}
                        });
                        out.push(SseEvent::named("content_block_delta", ev.to_string()));
                    }
                    Protocol::Responses => {
                        let ev = json!({
                            "type": "response.output_text.delta",
                            "item_id": format!("msg_{}", self.id),
                            "output_index": 0,
                            "content_index": 0,
                            "delta": t
                        });
                        out.push(SseEvent::named(
                            "response.output_text.delta",
                            ev.to_string(),
                        ));
                    }
                    Protocol::Gemini => {
                        out.push(SseEvent::data(json!({"candidates":[{"index":0,"content":{"role":"model","parts":[{"text":t}]}}]}).to_string()));
                    }
                }
            }
            Delta::Thinking(t) => {
                if t.is_empty() {
                    return;
                }
                self.ensure_started(out);
                self.thinking.push_str(&t);
                match self.inbound {
                    Protocol::Chat => {
                        let chunk = json!({
                            "id": self.id,
                            "object": "chat.completion.chunk",
                            "created": self.created,
                            "model": self.model,
                            "choices": [{"index": 0, "delta": {"reasoning_content": t}, "finish_reason": null}]
                        });
                        out.push(SseEvent::data(chunk.to_string()));
                    }
                    Protocol::Messages => {
                        if self.open_block.map(|(_, k)| k) != Some(BlockKind::Thinking) {
                            self.close_block(out);
                            let idx = self.next_block;
                            self.next_block += 1;
                            let ev = json!({
                                "type": "content_block_start",
                                "index": idx,
                                "content_block": {"type": "thinking", "thinking": ""}
                            });
                            out.push(SseEvent::named("content_block_start", ev.to_string()));
                            self.open_block = Some((idx, BlockKind::Thinking));
                        }
                        let idx = self.open_block.map(|(i, _)| i).unwrap_or(0);
                        let ev = json!({
                            "type": "content_block_delta",
                            "index": idx,
                            "delta": {"type": "thinking_delta", "thinking": t}
                        });
                        out.push(SseEvent::named("content_block_delta", ev.to_string()));
                    }
                    Protocol::Responses => {
                        let ev = json!({
                            "type": "response.reasoning_summary_text.delta",
                            "item_id": format!("rs_{}", self.id),
                            "output_index": 0,
                            "summary_index": 0,
                            "delta": t
                        });
                        out.push(SseEvent::named(
                            "response.reasoning_summary_text.delta",
                            ev.to_string(),
                        ));
                    }
                    Protocol::Gemini => {
                        out.push(SseEvent::data(json!({"candidates":[{"index":0,"content":{"role":"model","parts":[{"text":t,"thought":true}]}}]}).to_string()));
                    }
                }
            }
            Delta::ToolStart {
                index,
                id,
                name,
                thought_signature,
            } => {
                self.ensure_started(out);
                let ti = match self.tool_map.get(&index) {
                    Some(v) => *v,
                    None => {
                        let v = self.next_tool;
                        self.next_tool += 1;
                        self.tool_map.insert(index, v);
                        self.tool_calls.push(ToolCall {
                            id: id.clone(),
                            name: name.clone(),
                            arguments: String::new(),
                            thought_signature: thought_signature.clone(),
                        });
                        v
                    }
                };
                if !id.is_empty() {
                    self.tool_calls[ti].id = id.clone();
                }
                if !name.is_empty() {
                    self.tool_calls[ti].name = name.clone();
                }
                if thought_signature.is_some() {
                    self.tool_calls[ti].thought_signature = thought_signature;
                }
                match self.inbound {
                    Protocol::Chat => {
                        let mut chunk = json!({
                            "id": self.id,
                            "object": "chat.completion.chunk",
                            "created": self.created,
                            "model": self.model,
                            "choices": [{
                                "index": 0,
                                "delta": {"tool_calls": [{
                                    "index": ti,
                                    "id": self.tool_calls[ti].id,
                                    "type": "function",
                                    "function": {"name": self.tool_calls[ti].name, "arguments": ""}
                                }]},
                                "finish_reason": null
                            }]
                        });
                        crate::gemini::set_thought_signature(
                            &mut chunk["choices"][0]["delta"]["tool_calls"][0],
                            self.tool_calls[ti].thought_signature.as_deref(),
                        );
                        out.push(SseEvent::data(chunk.to_string()));
                    }
                    Protocol::Messages => {
                        self.close_block(out);
                        let idx = self.next_block;
                        self.next_block += 1;
                        let ev = json!({
                            "type": "content_block_start",
                            "index": idx,
                            "content_block": {
                                "type": "tool_use",
                                "id": self.tool_calls[ti].id,
                                "name": self.tool_calls[ti].name,
                                "input": {}
                            }
                        });
                        out.push(SseEvent::named("content_block_start", ev.to_string()));
                        self.open_block = Some((idx, BlockKind::Tool(ti)));
                    }
                    Protocol::Responses => {
                        let mut ev = json!({
                            "type": "response.output_item.added",
                            "output_index": ti + 1,
                            "item": {
                                "type": "function_call",
                                "id": format!("fc_{}_{}", self.id, ti),
                                "call_id": self.tool_calls[ti].id,
                                "name": self.tool_calls[ti].name,
                                "arguments": ""
                            }
                        });
                        crate::gemini::set_thought_signature(
                            &mut ev["item"],
                            self.tool_calls[ti].thought_signature.as_deref(),
                        );
                        out.push(SseEvent::named(
                            "response.output_item.added",
                            ev.to_string(),
                        ));
                    }
                    Protocol::Gemini => {}
                }
            }
            Delta::ToolArgs { index, args } => {
                if args.is_empty() {
                    return;
                }
                let ti = match self.tool_map.get(&index) {
                    Some(v) => *v,
                    None => {
                        let v = self.next_tool;
                        self.next_tool += 1;
                        self.tool_map.insert(index, v);
                        self.tool_calls.push(ToolCall::default());
                        v
                    }
                };
                self.tool_calls[ti].arguments.push_str(&args);
                match self.inbound {
                    Protocol::Chat => {
                        let chunk = json!({
                            "id": self.id,
                            "object": "chat.completion.chunk",
                            "created": self.created,
                            "model": self.model,
                            "choices": [{
                                "index": 0,
                                "delta": {"tool_calls": [{
                                    "index": ti,
                                    "function": {"arguments": args}
                                }]},
                                "finish_reason": null
                            }]
                        });
                        out.push(SseEvent::data(chunk.to_string()));
                    }
                    Protocol::Messages => {
                        if let Some((idx, _)) = self.open_block
                            && self.open_block.map(|(_, k)| k) == Some(BlockKind::Tool(ti))
                        {
                            let ev = json!({
                                "type": "content_block_delta",
                                "index": idx,
                                "delta": {"type": "input_json_delta", "partial_json": args}
                            });
                            out.push(SseEvent::named("content_block_delta", ev.to_string()));
                        }
                    }
                    Protocol::Responses => {
                        let ev = json!({
                            "type": "response.function_call_arguments.delta",
                            "item_id": format!("fc_{}_{}", self.id, ti),
                            "output_index": ti + 1,
                            "delta": args
                        });
                        out.push(SseEvent::named(
                            "response.function_call_arguments.delta",
                            ev.to_string(),
                        ));
                    }
                    Protocol::Gemini => {}
                }
            }
            Delta::Usage(u) => {
                if u.input > 0 {
                    self.usage.input = u.input;
                }
                if u.output > 0 {
                    self.usage.output = u.output;
                }
                self.usage.cache_read = self.usage.cache_read.max(u.cache_read);
                self.usage.cache_write = self.usage.cache_write.max(u.cache_write);
                self.usage.reasoning = self.usage.reasoning.max(u.reasoning);
            }
            Delta::Finish(r) => {
                if !r.is_empty() {
                    self.finish_reason = canonical_finish(&r);
                }
            }
            Delta::Error(msg) => {
                self.error = Some(msg.clone());
                self.ensure_started(out);
                self.close_block(out);
                if self.inbound == Protocol::Messages {
                    let ev =
                        json!({"type": "error", "error": {"type": "api_error", "message": msg}});
                    out.push(SseEvent::named("error", ev.to_string()));
                } else if self.inbound == Protocol::Responses {
                    let ev = json!({
                        "type": "response.failed",
                        "response": {"id": self.id, "status": "failed", "error": {"message": msg}}
                    });
                    out.push(SseEvent::named("response.failed", ev.to_string()));
                } else if self.inbound == Protocol::Gemini {
                    out.push(SseEvent::data(
                        json!({"error":{"code":500,"message":msg,"status":"INTERNAL"}}).to_string(),
                    ));
                } else {
                    out.push(SseEvent::data(
                        json!({"error": {"message": msg, "type": "api_error"}}).to_string(),
                    ));
                }
                self.done = true;
            }
            Delta::Done => {
                if !self.done {
                    self.done = true;
                    self.ensure_started(out);
                    self.close_block(out);
                    self.emit_end(out);
                }
            }
        }
    }

    fn emit_end(&mut self, out: &mut Vec<SseEvent>) {
        let finish = self.effective_finish();
        self.finish_reason = finish.clone();
        match self.inbound {
            Protocol::Chat => {
                let chunk = json!({
                    "id": self.id,
                    "object": "chat.completion.chunk",
                    "created": self.created,
                    "model": self.model,
                    "choices": [{"index": 0, "delta": {}, "finish_reason": finish}]
                });
                out.push(SseEvent::data(chunk.to_string()));
                let usage = json!({
                    "id": self.id,
                    "object": "chat.completion.chunk",
                    "created": self.created,
                    "model": self.model,
                    "choices": [],
                    "usage": {
                        "prompt_tokens": self.usage.input,
                        "completion_tokens": self.usage.output,
                        "total_tokens": self.usage.totals(),
                        "prompt_tokens_details": {"cached_tokens": self.usage.cache_read},
                        "completion_tokens_details": {"reasoning_tokens": self.usage.reasoning}
                    }
                });
                out.push(SseEvent::data(usage.to_string()));
                out.push(SseEvent::data("[DONE]"));
            }
            Protocol::Messages => {
                let stop_reason = match finish.as_str() {
                    "length" => "max_tokens",
                    "tool_calls" => "tool_use",
                    "content_filter" => "refusal",
                    _ => "end_turn",
                };
                let ev = json!({
                    "type": "message_delta",
                    "delta": {"stop_reason": stop_reason, "stop_sequence": null},
                    "usage": {
                        "input_tokens": self.usage.input,
                        "output_tokens": self.usage.output,
                        "cache_read_input_tokens": self.usage.cache_read,
                        "cache_creation_input_tokens": self.usage.cache_write
                    }
                });
                out.push(SseEvent::named("message_delta", ev.to_string()));
                out.push(SseEvent::named(
                    "message_stop",
                    json!({"type": "message_stop"}).to_string(),
                ));
            }
            Protocol::Responses => {
                let resp = self.response().to_responses(&self.model);
                let ev = json!({"type": "response.completed", "response": resp});
                out.push(SseEvent::named("response.completed", ev.to_string()));
            }
            Protocol::Gemini => {
                let parts: Vec<Value> = self
                    .tool_calls
                    .iter()
                    .map(crate::gemini::tool_part)
                    .collect();
                let event = json!({
                    "candidates": [{"index": 0, "content": {"role": "model", "parts": parts}, "finishReason": crate::gemini::native_finish(&finish)}],
                    "usageMetadata": crate::gemini::native_usage(&self.usage),
                    "modelVersion": self.model,
                    "responseId": self.id
                });
                out.push(SseEvent::data(event.to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(data: &str) -> SseEvent {
        SseEvent::data(data)
    }

    #[test]
    fn chat_to_chat_stream() {
        let mut b = StreamBridge::new(Protocol::Chat, Protocol::Chat, "id1", "m");
        let mut out = b.push(&ev(r#"{"choices":[{"delta":{"content":"he"}}]}"#));
        out.extend(b.push(&ev(
            r#"{"choices":[{"delta":{"content":"llo"},"finish_reason":"stop"}]}"#,
        )));
        out.extend(b.push(&ev("[DONE]")));
        let data: Vec<&str> = out.iter().map(|e| e.data.as_str()).collect();
        assert!(data.iter().any(|d| d.contains("\"content\":\"he\"")));
        assert!(data.iter().any(|d| d.contains("\"content\":\"llo\"")));
        assert!(
            data.iter()
                .any(|d| d.contains("\"finish_reason\":\"stop\""))
        );
        assert_eq!(data.last(), Some(&"[DONE]"));
        assert_eq!(b.response().text, "hello");
    }

    #[test]
    fn chat_upstream_to_messages_inbound() {
        let mut b = StreamBridge::new(Protocol::Messages, Protocol::Chat, "id1", "m");
        let mut out = b.push(&ev(r#"{"choices":[{"delta":{"content":"hi"}}]}"#));
        out.extend(b.push(&ev(r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":7,"completion_tokens":2}}"#)));
        out.extend(b.push(&ev("[DONE]")));
        let names: Vec<&str> = out.iter().filter_map(|e| e.event.as_deref()).collect();
        assert_eq!(names[0], "message_start");
        assert!(names.contains(&"content_block_start"));
        assert!(names.contains(&"content_block_delta"));
        assert!(names.contains(&"content_block_stop"));
        assert!(names.contains(&"message_delta"));
        assert_eq!(names.last(), Some(&"message_stop"));
        assert_eq!(b.response().usage.input, 7);
        assert_eq!(b.response().usage.output, 2);
    }

    #[test]
    fn messages_upstream_to_chat_inbound_with_tool() {
        let mut b = StreamBridge::new(Protocol::Chat, Protocol::Messages, "id1", "m");
        let mut out = Vec::new();
        out.extend(b.push(&SseEvent::named(
            "content_block_start",
            r#"{"index":0,"content_block":{"type":"tool_use","id":"t1","name":"get","input":{}}}"#,
        )));
        out.extend(b.push(&SseEvent::named(
            "content_block_delta",
            r#"{"index":0,"delta":{"type":"input_json_delta","partial_json":"{\"q\":1}"}}"#,
        )));
        out.extend(b.push(&SseEvent::named(
            "message_delta",
            r#"{"delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":3}}"#,
        )));
        out.extend(b.push(&SseEvent::named("message_stop", "{}")));
        let all: String = out.iter().map(|e| e.data.clone()).collect();
        assert!(all.contains("\"name\":\"get\""));
        assert!(all.contains("\\\"q\\\":1"));
        assert!(all.contains("\"finish_reason\":\"tool_calls\""));
        assert_eq!(b.response().tool_calls[0].arguments, "{\"q\":1}");
    }

    #[test]
    fn responses_upstream_to_chat_inbound() {
        let mut b = StreamBridge::new(Protocol::Chat, Protocol::Responses, "id1", "m");
        let mut out = b.push(&SseEvent::named(
            "response.output_text.delta",
            r#"{"delta":"yo","output_index":0}"#,
        ));
        out.extend(b.push(&SseEvent::named(
            "response.completed",
            r#"{"response":{"status":"completed","usage":{"input_tokens":4,"output_tokens":1}}}"#,
        )));
        assert!(out.iter().any(|e| e.data.contains("\"content\":\"yo\"")));
        assert!(out.iter().any(|e| e.data == "[DONE]"));
        assert_eq!(b.response().usage.input, 4);
    }

    #[test]
    fn gemini_sse_maps_text_tools_usage_and_finish() {
        let mut bridge =
            StreamBridge::new(Protocol::Chat, Protocol::Gemini, "g1", "gemini-2.5-flash");
        let out = bridge.push(&ev(r#"{"candidates":[{"content":{"parts":[{"text":"hi"},{"functionCall":{"id":"f1","name":"lookup","args":{"q":1}}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":4,"candidatesTokenCount":2}}"#));
        let text = out
            .iter()
            .map(|event| event.data.as_str())
            .collect::<String>();
        assert!(text.contains("hi"));
        assert!(text.contains("lookup"));
        assert!(text.contains("tool_calls"));
        assert_eq!(bridge.response().usage.input, 4);
        assert_eq!(bridge.response().tool_calls[0].arguments, "{\"q\":1}");
    }

    #[test]
    fn gemini_inbound_stream_uses_native_chunks() {
        let mut bridge =
            StreamBridge::new(Protocol::Gemini, Protocol::Chat, "g1", "gemini-2.5-flash");
        let out = bridge.push(&ev(r#"{"choices":[{"delta":{"content":"hello"}}]}"#));
        assert!(
            out.iter()
                .any(|event| event.data.contains("\"text\":\"hello\""))
        );
        let end = bridge.finish();
        assert!(end.iter().any(|event| event.data.contains("finishReason")));
    }

    #[test]
    fn eof_without_done_still_closes() {
        let mut b = StreamBridge::new(Protocol::Chat, Protocol::Chat, "id1", "m");
        b.push(&ev(r#"{"choices":[{"delta":{"content":"x"}}]}"#));
        let out = b.finish();
        assert!(out.iter().any(|e| e.data == "[DONE]"));
        let out2 = b.finish();
        assert!(out2.is_empty());
    }
}
