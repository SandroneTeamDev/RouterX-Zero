//! RouterX-Zero protocol types and bridges.
//!
//! Three wire protocols are supported:
//!   - OpenAI Chat Completions (`/v1/chat/completions`)
//!   - Anthropic Messages (`/v1/messages`)
//!   - OpenAI Responses (`/v1/responses`)
//!
//! Each has its own request/response types; a canonical representation is
//! used in the middle so any inbound protocol can be sent to any upstream.

pub mod sse;

pub use sse::{SseEvent, SseParser};

use serde_json::{Value, json};

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn unix_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Extract plain text from a chat-style `content` value (string or array of parts).
pub fn content_to_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.clone()),
                Value::Object(o) => o
                    .get("text")
                    .and_then(|t| t.as_str())
                    .map(|s| s.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Parse a JSON body, returning a descriptive error string on failure.
pub fn parse_json(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(body).map_err(|e| format!("invalid json body: {e}"))
}

/// Chat Completions request helpers.
pub mod chat {
    use super::*;

    pub fn model(req: &Value) -> &str {
        req.get("model").and_then(|v| v.as_str()).unwrap_or("")
    }

    pub fn is_stream(req: &Value) -> bool {
        req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn messages(req: &Value) -> Vec<Value> {
        req.get("messages")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    }

    pub fn max_tokens(req: &Value) -> Option<u64> {
        req.get("max_tokens").and_then(|v| v.as_u64())
    }

    pub fn text_of_message(msg: &Value) -> String {
        content_to_text(msg.get("content").unwrap_or(&Value::Null))
    }

    /// Build a minimal non-streaming response object.
    pub fn response(id: &str, model: &str, content: &str, finish_reason: &str) -> Value {
        json!({
            "id": id,
            "object": "chat.completion",
            "created": now_secs(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": content},
                "finish_reason": finish_reason
            }],
            "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}
        })
    }

    /// Build a chat completion chunk for streaming.
    pub fn chunk(id: &str, model: &str, delta: &str, finish_reason: Option<&str>) -> Value {
        json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": now_secs(),
            "model": model,
            "choices": [{
                "index": 0,
                "delta": {"content": delta},
                "finish_reason": finish_reason
            }]
        })
    }
}

/// Anthropic Messages request helpers.
pub mod messages {
    use super::*;

    pub fn model(req: &Value) -> &str {
        req.get("model").and_then(|v| v.as_str()).unwrap_or("")
    }

    pub fn is_stream(req: &Value) -> bool {
        req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn max_tokens(req: &Value) -> Option<u64> {
        req.get("max_tokens").and_then(|v| v.as_u64())
    }

    /// Convert an Anthropic `messages` array into OpenAI chat messages.
    pub fn to_chat_messages(req: &Value) -> Vec<Value> {
        let mut out = Vec::new();
        if let Some(sys) = req.get("system") {
            let text = content_to_text(sys);
            if !text.is_empty() {
                out.push(json!({"role": "system", "content": text}));
            }
        }
        if let Some(arr) = req.get("messages").and_then(|v| v.as_array()) {
            for m in arr {
                let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                let text = content_to_text(m.get("content").unwrap_or(&Value::Null));
                out.push(json!({"role": role, "content": text}));
            }
        }
        out
    }

    /// Build a non-streaming Messages response.
    pub fn response(id: &str, model: &str, content: &str, stop_reason: &str) -> Value {
        json!({
            "id": id,
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": [{"type": "text", "text": content}],
            "stop_reason": stop_reason,
            "stop_sequence": null,
            "usage": {"input_tokens": 0, "output_tokens": 0}
        })
    }
}

/// OpenAI Responses request helpers.
pub mod responses {
    use super::*;

    pub fn model(req: &Value) -> &str {
        req.get("model").and_then(|v| v.as_str()).unwrap_or("")
    }

    pub fn is_stream(req: &Value) -> bool {
        req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn input_text(req: &Value) -> String {
        match req.get("input") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                        t.to_string()
                    } else if let Some(c) = item.get("content") {
                        content_to_text(c)
                    } else {
                        String::new()
                    }
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        }
    }

    /// Build a non-streaming Responses payload.
    pub fn response(id: &str, model: &str, content: &str) -> Value {
        json!({
            "id": id,
            "object": "response",
            "created_at": now_secs(),
            "status": "completed",
            "model": model,
            "output": [{
                "type": "message",
                "role": "assistant",
                "content": [{"type": "output_text", "text": content}]
            }],
            "usage": {"input_tokens": 0, "output_tokens": 0, "total_tokens": 0}
        })
    }
}

/// Canonical request used between inbound protocols and upstream adapters.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CanonicalRequest {
    pub model: String,
    pub messages: Vec<CanonicalMessage>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CanonicalMessage {
    pub role: String,
    pub content: String,
}

impl CanonicalRequest {
    /// Convert to an OpenAI Chat Completions request body.
    pub fn to_chat(&self) -> Value {
        let mut msgs: Vec<Value> = Vec::new();
        if let Some(sys) = &self.system {
            if !sys.is_empty() {
                msgs.push(json!({"role": "system", "content": sys}));
            }
        }
        for m in &self.messages {
            msgs.push(json!({"role": m.role, "content": m.content}));
        }
        let mut body = json!({"model": self.model, "messages": msgs, "stream": self.stream});
        if let Some(v) = self.max_tokens {
            body["max_tokens"] = json!(v);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        body
    }

    /// Convert to an Anthropic Messages request body.
    pub fn to_messages(&self) -> Value {
        let msgs: Vec<Value> = self
            .messages
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| json!({"role": m.role, "content": m.content}))
            .collect();
        let mut body = json!({
            "model": self.model,
            "messages": msgs,
            "max_tokens": self.max_tokens.unwrap_or(4096),
            "stream": self.stream
        });
        if let Some(sys) = &self.system {
            body["system"] = json!(sys);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        body
    }

    /// Convert to an OpenAI Responses request body.
    pub fn to_responses(&self) -> Value {
        let input: Vec<Value> = self
            .messages
            .iter()
            .map(|m| json!({"role": m.role, "content": m.content}))
            .collect();
        let mut body = json!({"model": self.model, "input": input, "stream": self.stream});
        if let Some(v) = self.max_tokens {
            body["max_output_tokens"] = json!(v);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        body
    }
}

/// Build a canonical request from a Chat Completions body.
pub fn canonical_from_chat(req: &Value) -> CanonicalRequest {
    let mut system: Option<String> = None;
    let mut msgs = Vec::new();
    for m in chat::messages(req) {
        let role = m
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("user")
            .to_string();
        let text = chat::text_of_message(&m);
        if role == "system" {
            match &mut system {
                Some(s) => {
                    s.push('\n');
                    s.push_str(&text);
                }
                None => system = Some(text),
            }
        } else {
            msgs.push(CanonicalMessage {
                role,
                content: text,
            });
        }
    }
    CanonicalRequest {
        model: chat::model(req).to_string(),
        messages: msgs,
        stream: chat::is_stream(req),
        max_tokens: chat::max_tokens(req),
        temperature: req.get("temperature").and_then(|v| v.as_f64()),
        top_p: req.get("top_p").and_then(|v| v.as_f64()),
        system,
    }
}

/// Build a canonical request from a Messages body.
pub fn canonical_from_messages(req: &Value) -> CanonicalRequest {
    let mut system = req
        .get("system")
        .map(content_to_text)
        .filter(|s| !s.is_empty());
    let mut msgs = Vec::new();
    if let Some(arr) = req.get("messages").and_then(|v| v.as_array()) {
        for m in arr {
            let role = m
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("user")
                .to_string();
            let text = content_to_text(m.get("content").unwrap_or(&Value::Null));
            if role == "system" {
                match &mut system {
                    Some(s) => {
                        s.push('\n');
                        s.push_str(&text);
                    }
                    None => system = Some(text),
                }
            } else {
                msgs.push(CanonicalMessage {
                    role,
                    content: text,
                });
            }
        }
    }
    CanonicalRequest {
        model: messages::model(req).to_string(),
        messages: msgs,
        stream: messages::is_stream(req),
        max_tokens: messages::max_tokens(req),
        temperature: req.get("temperature").and_then(|v| v.as_f64()),
        top_p: req.get("top_p").and_then(|v| v.as_f64()),
        system,
    }
}

/// Build a canonical request from a Responses body.
pub fn canonical_from_responses(req: &Value) -> CanonicalRequest {
    let mut system: Option<String> = None;
    let mut msgs = Vec::new();
    if let Some(instructions) = req.get("instructions").and_then(|v| v.as_str()) {
        if !instructions.is_empty() {
            system = Some(instructions.to_string());
        }
    }
    match req.get("input") {
        Some(Value::String(s)) => msgs.push(CanonicalMessage {
            role: "user".into(),
            content: s.clone(),
        }),
        Some(Value::Array(items)) => {
            for item in items {
                let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                let text = if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                    t.to_string()
                } else {
                    content_to_text(item.get("content").unwrap_or(&Value::Null))
                };
                if role == "system" || role == "developer" {
                    match &mut system {
                        Some(s) => {
                            s.push('\n');
                            s.push_str(&text);
                        }
                        None => system = Some(text),
                    }
                } else {
                    msgs.push(CanonicalMessage {
                        role: role.to_string(),
                        content: text,
                    });
                }
            }
        }
        _ => {}
    }
    CanonicalRequest {
        model: responses::model(req).to_string(),
        messages: msgs,
        stream: responses::is_stream(req),
        max_tokens: req.get("max_output_tokens").and_then(|v| v.as_u64()),
        temperature: req.get("temperature").and_then(|v| v.as_f64()),
        top_p: req.get("top_p").and_then(|v| v.as_f64()),
        system,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chat_roundtrip() {
        let req = json!({"model": "m", "messages": [
            {"role": "system", "content": "be nice"},
            {"role": "user", "content": "hi"}
        ], "stream": false});
        let c = canonical_from_chat(&req);
        assert_eq!(c.model, "m");
        assert_eq!(c.system.as_deref(), Some("be nice"));
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.messages[0].content, "hi");
        let back = c.to_chat();
        assert_eq!(back["messages"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn messages_to_canonical_and_back() {
        let req = json!({"model": "claude", "max_tokens": 128, "system": "sys",
            "messages": [{"role": "user", "content": [{"type": "text", "text": "yo"}]}]});
        let c = canonical_from_messages(&req);
        assert_eq!(c.max_tokens, Some(128));
        assert_eq!(c.system.as_deref(), Some("sys"));
        assert_eq!(c.messages[0].content, "yo");
        let m = c.to_messages();
        assert_eq!(m["max_tokens"], 128);
        assert_eq!(m["system"], "sys");
        assert_eq!(m["messages"][0]["content"], "yo");
    }

    #[test]
    fn responses_input_forms() {
        let req = json!({"model": "r", "input": "hello"});
        let c = canonical_from_responses(&req);
        assert_eq!(c.messages[0].content, "hello");

        let req2 = json!({"model": "r", "instructions": "inst",
            "input": [{"role": "user", "content": [{"type": "input_text", "text": "x"}]}]});
        let c2 = canonical_from_responses(&req2);
        assert_eq!(c2.system.as_deref(), Some("inst"));
        assert_eq!(c2.messages[0].content, "x");
    }

    #[test]
    fn response_builders_shape() {
        let r = chat::response("id", "m", "ok", "stop");
        assert_eq!(r["object"], "chat.completion");
        assert_eq!(r["choices"][0]["message"]["content"], "ok");
        let r = messages::response("id", "m", "ok", "end_turn");
        assert_eq!(r["type"], "message");
        assert_eq!(r["content"][0]["text"], "ok");
        let r = responses::response("id", "m", "ok");
        assert_eq!(r["object"], "response");
        assert_eq!(r["output"][0]["content"][0]["text"], "ok");
    }

    #[test]
    fn content_to_text_handles_parts() {
        let v = json!([{"type": "text", "text": "a"}, {"type": "image_url", "image_url": {}}, "b"]);
        assert_eq!(content_to_text(&v), "a\nb");
    }
}
