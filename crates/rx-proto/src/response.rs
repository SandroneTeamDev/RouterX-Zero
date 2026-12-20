use serde_json::{Value, json};

use crate::canon::Protocol;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
}

impl Usage {
    pub fn totals(&self) -> u64 {
        self.input + self.output
    }

    pub fn add(&mut self, other: &Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.reasoning += other.reasoning;
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default)]
pub struct CanonicalResponse {
    pub id: String,
    pub model: String,
    pub text: String,
    pub thinking: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: String,
    pub usage: Usage,
}

impl CanonicalResponse {
    pub fn from_chat(v: &Value) -> Self {
        let mut r = Self {
            id: v
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            model: v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ..Default::default()
        };
        if let Some(choice) = v.get("choices").and_then(|c| c.get(0)) {
            if let Some(msg) = choice.get("message") {
                r.text = content_text(msg.get("content").unwrap_or(&Value::Null));
                if let Some(t) = msg.get("reasoning_content").and_then(Value::as_str) {
                    r.thinking = t.to_string();
                }
                if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                    for c in calls {
                        let f = c.get("function").unwrap_or(c);
                        r.tool_calls.push(ToolCall {
                            id: c
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            name: f
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            arguments: f
                                .get("arguments")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    f.get("arguments").map(Value::to_string).unwrap_or_default()
                                }),
                        });
                    }
                }
            }
            r.finish_reason = choice
                .get("finish_reason")
                .and_then(Value::as_str)
                .unwrap_or("stop")
                .to_string();
        }
        if let Some(u) = v.get("usage") {
            r.usage = usage_from_chat(u);
        }
        r
    }

    pub fn from_messages(v: &Value) -> Self {
        let mut r = Self {
            id: v
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            model: v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ..Default::default()
        };
        if let Some(blocks) = v.get("content").and_then(Value::as_array) {
            for b in blocks {
                match b.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text" => {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            r.text.push_str(t);
                        }
                    }
                    "thinking" => {
                        if let Some(t) = b.get("thinking").and_then(Value::as_str) {
                            r.thinking.push_str(t);
                        }
                    }
                    "tool_use" => r.tool_calls.push(ToolCall {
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
                        arguments: b
                            .get("input")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "{}".into()),
                    }),
                    _ => {}
                }
            }
        }
        r.finish_reason = match v
            .get("stop_reason")
            .and_then(Value::as_str)
            .unwrap_or("end_turn")
        {
            "max_tokens" => "length",
            "tool_use" => "tool_calls",
            "refusal" => "content_filter",
            _ => "stop",
        }
        .to_string();
        if let Some(u) = v.get("usage") {
            r.usage = Usage {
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
            };
        }
        r
    }

    pub fn from_responses(v: &Value) -> Self {
        let mut r = Self {
            id: v
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            model: v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ..Default::default()
        };
        if let Some(items) = v.get("output").and_then(Value::as_array) {
            for it in items {
                match it.get("type").and_then(Value::as_str).unwrap_or("") {
                    "message" => {
                        if let Some(blocks) = it.get("content").and_then(Value::as_array) {
                            for b in blocks {
                                if let Some(t) = b.get("text").and_then(Value::as_str) {
                                    r.text.push_str(t);
                                }
                            }
                        }
                    }
                    "function_call" => r.tool_calls.push(ToolCall {
                        id: it
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: it
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        arguments: it
                            .get("arguments")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| "{}".into()),
                    }),
                    "reasoning" => {
                        if let Some(t) = it
                            .get("summary")
                            .and_then(|s| s.get(0))
                            .and_then(|s| s.get("text"))
                            .and_then(Value::as_str)
                        {
                            r.thinking.push_str(t);
                        }
                    }
                    _ => {}
                }
            }
        }
        r.finish_reason = match v
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("completed")
        {
            "incomplete" => "length",
            _ => "stop",
        }
        .to_string();
        if !r.tool_calls.is_empty() && r.finish_reason == "stop" {
            r.finish_reason = "tool_calls".into();
        }
        if let Some(u) = v.get("usage") {
            r.usage = usage_from_responses(u);
        }
        r
    }

    pub fn from_protocol(p: Protocol, v: &Value) -> Self {
        match p {
            Protocol::Chat => Self::from_chat(v),
            Protocol::Messages => Self::from_messages(v),
            Protocol::Responses => Self::from_responses(v),
        }
    }

    pub fn to_chat(&self, model: &str) -> Value {
        let mut message = json!({"role": "assistant"});
        if self.text.is_empty() && !self.tool_calls.is_empty() {
            message["content"] = Value::Null;
        } else {
            message["content"] = json!(self.text);
        }
        if !self.tool_calls.is_empty() {
            let calls: Vec<Value> = self
                .tool_calls
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "type": "function",
                        "function": {"name": c.name, "arguments": c.arguments}
                    })
                })
                .collect();
            message["tool_calls"] = json!(calls);
        }
        if !self.thinking.is_empty() {
            message["reasoning_content"] = json!(self.thinking);
        }
        json!({
            "id": self.id,
            "object": "chat.completion",
            "created": crate::now_secs(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": message,
                "finish_reason": if self.finish_reason.is_empty() { "stop" } else { &self.finish_reason }
            }],
            "usage": {
                "prompt_tokens": self.usage.input,
                "completion_tokens": self.usage.output,
                "total_tokens": self.usage.totals(),
                "prompt_tokens_details": {"cached_tokens": self.usage.cache_read},
                "completion_tokens_details": {"reasoning_tokens": self.usage.reasoning}
            }
        })
    }

    pub fn to_messages(&self, model: &str) -> Value {
        let mut content: Vec<Value> = Vec::new();
        if !self.thinking.is_empty() {
            content.push(json!({"type": "thinking", "thinking": self.thinking}));
        }
        if !self.text.is_empty() || self.tool_calls.is_empty() {
            content.push(json!({"type": "text", "text": self.text}));
        }
        for c in &self.tool_calls {
            let input: Value = serde_json::from_str(&c.arguments).unwrap_or_else(|_| json!({}));
            content.push(json!({
                "type": "tool_use", "id": c.id, "name": c.name, "input": input
            }));
        }
        let stop_reason = match self.finish_reason.as_str() {
            "length" => "max_tokens",
            "tool_calls" => "tool_use",
            "content_filter" => "refusal",
            _ => "end_turn",
        };
        json!({
            "id": self.id,
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": content,
            "stop_reason": stop_reason,
            "stop_sequence": null,
            "usage": {
                "input_tokens": self.usage.input,
                "output_tokens": self.usage.output,
                "cache_read_input_tokens": self.usage.cache_read,
                "cache_creation_input_tokens": self.usage.cache_write
            }
        })
    }

    pub fn to_responses(&self, model: &str) -> Value {
        let mut output: Vec<Value> = Vec::new();
        if !self.text.is_empty() || self.tool_calls.is_empty() {
            output.push(json!({
                "type": "message",
                "id": format!("msg_{}", self.id),
                "role": "assistant",
                "status": "completed",
                "content": [{"type": "output_text", "text": self.text}]
            }));
        }
        for c in &self.tool_calls {
            output.push(json!({
                "type": "function_call",
                "call_id": c.id,
                "name": c.name,
                "arguments": c.arguments,
                "status": "completed"
            }));
        }
        let status = if self.finish_reason == "length" {
            "incomplete"
        } else {
            "completed"
        };
        json!({
            "id": self.id,
            "object": "response",
            "created_at": crate::now_secs(),
            "status": status,
            "model": model,
            "output": output,
            "usage": {
                "input_tokens": self.usage.input,
                "output_tokens": self.usage.output,
                "total_tokens": self.usage.totals(),
                "input_tokens_details": {"cached_tokens": self.usage.cache_read},
                "output_tokens_details": {"reasoning_tokens": self.usage.reasoning}
            }
        })
    }

    pub fn to_protocol(&self, p: Protocol, model: &str) -> Value {
        match p {
            Protocol::Chat => self.to_chat(model),
            Protocol::Messages => self.to_messages(model),
            Protocol::Responses => self.to_responses(model),
        }
    }
}

fn content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|it| {
                it.as_str()
                    .map(str::to_string)
                    .or_else(|| it.get("text").and_then(Value::as_str).map(str::to_string))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn usage_from_chat(u: &Value) -> Usage {
    Usage {
        input: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
        output: u
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_read: u
            .get("prompt_tokens_details")
            .and_then(|d| d.get("cached_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write: 0,
        reasoning: u
            .get("completion_tokens_details")
            .and_then(|d| d.get("reasoning_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

pub fn usage_from_responses(u: &Value) -> Usage {
    Usage {
        input: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
        output: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read: u
            .get("input_tokens_details")
            .and_then(|d| d.get("cached_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write: 0,
        reasoning: u
            .get("output_tokens_details")
            .and_then(|d| d.get("reasoning_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_response_roundtrip() {
        let v = json!({
            "id": "c1", "model": "m",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi", "reasoning_content": "think"},
                         "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
        });
        let r = CanonicalResponse::from_chat(&v);
        assert_eq!(r.text, "hi");
        assert_eq!(r.thinking, "think");
        assert_eq!(r.usage.input, 5);
        let out = r.to_chat("m");
        assert_eq!(out["choices"][0]["message"]["content"], "hi");
        assert_eq!(out["usage"]["total_tokens"], 7);
        let out = r.to_messages("m");
        assert_eq!(out["stop_reason"], "end_turn");
        assert_eq!(out["content"][0]["type"], "thinking");
        assert_eq!(out["content"][1]["text"], "hi");
        let out = r.to_responses("m");
        assert_eq!(out["output"][0]["content"][0]["text"], "hi");
    }

    #[test]
    fn messages_tool_use() {
        let v = json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude",
            "content": [{"type": "text", "text": "sure"}, {"type": "tool_use", "id": "tu1", "name": "get", "input": {"q": 1}}],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 10, "output_tokens": 4}
        });
        let r = CanonicalResponse::from_messages(&v);
        assert_eq!(r.finish_reason, "tool_calls");
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].arguments, "{\"q\":1}");
        let chat = r.to_chat("m");
        assert_eq!(chat["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            chat["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
            "get"
        );
        let resp = r.to_responses("m");
        assert_eq!(resp["output"][1]["type"], "function_call");
        assert_eq!(resp["output"][1]["call_id"], "tu1");
    }

    #[test]
    fn responses_output_parsing() {
        let v = json!({
            "id": "resp_1", "object": "response", "status": "completed", "model": "r",
            "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "yo"}]}],
            "usage": {"input_tokens": 3, "output_tokens": 1, "total_tokens": 4}
        });
        let r = CanonicalResponse::from_responses(&v);
        assert_eq!(r.text, "yo");
        assert_eq!(r.usage.input, 3);
        assert_eq!(r.to_messages("m")["content"][0]["text"], "yo");
    }

    #[test]
    fn finish_reason_maps() {
        let mut r = CanonicalResponse {
            finish_reason: "length".into(),
            ..Default::default()
        };
        assert_eq!(r.to_messages("m")["stop_reason"], "max_tokens");
        assert_eq!(r.to_responses("m")["status"], "incomplete");
        r.finish_reason = "tool_calls".into();
        assert_eq!(r.to_messages("m")["stop_reason"], "tool_use");
    }
}
