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
        self.input.saturating_add(self.output)
    }

    pub fn add(&mut self, other: &Usage) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    pub thought_signature: Option<String>,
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
    pub gemini: Option<Value>,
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
                            thought_signature: crate::gemini::thought_signature(c),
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
                        thought_signature: crate::gemini::thought_signature(it),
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
            Protocol::Gemini => Self::from_gemini(v),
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
                    let mut call = json!({
                        "id": c.id,
                        "type": "function",
                        "function": {"name": c.name, "arguments": c.arguments}
                    });
                    crate::gemini::set_thought_signature(&mut call, c.thought_signature.as_deref());
                    call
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
        if !self.thinking.is_empty() {
            output.push(json!({"type": "reasoning", "id": format!("rs_{}", self.id), "summary": [{"type": "summary_text", "text": self.thinking}]}));
        }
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
            let mut call = json!({
                "type": "function_call",
                "call_id": c.id,
                "name": c.name,
                "arguments": c.arguments,
                "status": "completed"
            });
            crate::gemini::set_thought_signature(&mut call, c.thought_signature.as_deref());
            output.push(call);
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
            Protocol::Gemini => self.to_gemini(model),
        }
    }
}

pub fn validate_response(protocol: Protocol, value: &Value) -> Result<(), String> {
    if let Some(error) = value.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("upstream returned an error")
            .to_string());
    }
    let valid = match protocol {
        Protocol::Chat => value
            .get("choices")
            .and_then(Value::as_array)
            .is_some_and(|a| {
                a.first()
                    .is_some_and(|choice| choice.get("message").is_some_and(Value::is_object))
            }),
        Protocol::Messages => value.get("content").and_then(Value::as_array).is_some(),
        Protocol::Responses => {
            value.get("output").and_then(Value::as_array).is_some()
                && value.get("status").and_then(Value::as_str) != Some("failed")
        }
        Protocol::Gemini => {
            value
                .get("candidates")
                .and_then(Value::as_array)
                .is_some_and(|a| {
                    !a.is_empty()
                        && a.iter().all(|candidate| {
                            candidate
                                .get("content")
                                .and_then(|c| c.get("parts"))
                                .is_some_and(Value::is_array)
                                || candidate
                                    .get("finishReason")
                                    .or_else(|| candidate.get("finish_reason"))
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| {
                                        !s.is_empty() && s != "FINISH_REASON_UNSPECIFIED"
                                    })
                        })
                })
                || value
                    .get("promptFeedback")
                    .or_else(|| value.get("prompt_feedback"))
                    .and_then(|p| p.get("blockReason").or_else(|| p.get("block_reason")))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty() && s != "BLOCK_REASON_UNSPECIFIED")
        }
    };
    if valid {
        Ok(())
    } else {
        Err("upstream returned an invalid completion response".into())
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
        assert_eq!(out["output"][0]["summary"][0]["text"], "think");
        assert_eq!(out["output"][1]["content"][0]["text"], "hi");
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
    fn gemini_response_and_usage_roundtrip() {
        let value = json!({
            "responseId": "g1",
            "modelVersion": "gemini-2.5-flash",
            "candidates": [{"content": {"role": "model", "parts": [
                {"text": "thinking", "thought": true},
                {"text": "answer"},
                {"functionCall": {"id": "f1", "name": "lookup", "args": {"q": 1}}}
            ]}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 8, "candidatesTokenCount": 4, "thoughtsTokenCount": 2, "cachedContentTokenCount": 3, "totalTokenCount": 14}
        });
        let response = CanonicalResponse::from_gemini(&value);
        assert_eq!(response.text, "answer");
        assert_eq!(response.thinking, "thinking");
        assert_eq!(response.tool_calls[0].name, "lookup");
        assert_eq!(response.usage.input, 8);
        assert_eq!(response.usage.cache_read, 3);
        let output = response.to_gemini("gemini-2.5-flash");
        assert_eq!(
            output["candidates"][0]["content"]["parts"][2]["functionCall"]["args"]["q"],
            1
        );
        assert_eq!(output["usageMetadata"]["totalTokenCount"], 14);
        assert_eq!(response.usage.output, 6);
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
