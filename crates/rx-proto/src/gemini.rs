use std::collections::VecDeque;

use serde_json::{Value, json};

use crate::canon::{CanonicalRequest, Message, Part, Tool, ToolChoice};
use crate::response::{CanonicalResponse, ToolCall, Usage};
use crate::sse::SseEvent;
use crate::stream::Delta;

fn field<'a>(v: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
    v.get(camel).or_else(|| v.get(snake))
}

fn normalize(v: &mut Value, fields: &[(&str, &str)]) {
    if let Some(obj) = v.as_object_mut() {
        for (camel, snake) in fields {
            if let Some(value) = obj.remove(*snake) {
                obj.entry(*camel).or_insert(value);
            }
        }
    }
}

pub fn thought_signature(v: &Value) -> Option<String> {
    v.pointer("/extra_content/google/thought_signature")
        .or_else(|| v.pointer("/extra_content/google/thoughtSignature"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn set_thought_signature(v: &mut Value, signature: Option<&str>) {
    if let Some(signature) = signature.filter(|s| !s.is_empty()) {
        v["extra_content"] = json!({"google": {"thought_signature": signature}});
    }
}

impl CanonicalRequest {
    pub fn from_gemini(v: &Value) -> Self {
        let mut req = Self::new(v.get("model").and_then(Value::as_str).unwrap_or(""));
        req.gemini = Some(v.clone());
        if let Some(system) = field(v, "systemInstruction", "system_instruction") {
            let text = parts_text(system.get("parts").unwrap_or(&Value::Null));
            if !text.is_empty() {
                req.system = Some(text);
            }
        }
        if let Some(config) = field(v, "generationConfig", "generation_config") {
            req.max_tokens =
                field(config, "maxOutputTokens", "max_output_tokens").and_then(Value::as_u64);
            req.temperature = config.get("temperature").and_then(Value::as_f64);
            req.top_p = field(config, "topP", "top_p").and_then(Value::as_f64);
            if let Some(stop) =
                field(config, "stopSequences", "stop_sequences").and_then(Value::as_array)
            {
                req.stop = stop
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
            }
            req.reasoning = field(config, "thinkingConfig", "thinking_config")
                .and_then(|c| field(c, "thinkingLevel", "thinking_level"))
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase);
        }
        req.stream = v.get("stream").and_then(Value::as_bool).unwrap_or(false);
        let mut pending: VecDeque<(String, String)> = VecDeque::new();
        if let Some(contents) = v.get("contents").and_then(Value::as_array) {
            for (mi, content) in contents.iter().enumerate() {
                let role = if content.get("role").and_then(Value::as_str) == Some("model") {
                    "assistant"
                } else {
                    "user"
                };
                let mut parts = Vec::new();
                if let Some(items) = content.get("parts").and_then(Value::as_array) {
                    for (pi, item) in items.iter().enumerate() {
                        let part = if let Some(text) = item.get("text").and_then(Value::as_str) {
                            if item
                                .get("thought")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                Part::Thinking(text.to_string())
                            } else {
                                Part::Text(text.to_string())
                            }
                        } else if let Some(call) = field(item, "functionCall", "function_call") {
                            let name = call
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let id = call
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| format!("call_gemini_{mi}_{pi}"));
                            pending.push_back((id.clone(), name.clone()));
                            Part::ToolUse {
                                id,
                                name,
                                input: call.get("args").cloned().unwrap_or_else(|| json!({})),
                                thought_signature: field(
                                    item,
                                    "thoughtSignature",
                                    "thought_signature",
                                )
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            }
                        } else if let Some(result) =
                            field(item, "functionResponse", "function_response")
                        {
                            let name = result.get("name").and_then(Value::as_str).unwrap_or("");
                            let supplied = result
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty());
                            let index = pending
                                .iter()
                                .position(|(id, n)| supplied.map_or(n == name, |s| id == s));
                            let id = index
                                .and_then(|i| pending.remove(i))
                                .map(|(id, _)| id)
                                .unwrap_or_else(|| supplied.unwrap_or(name).to_string());
                            let response =
                                result.get("response").cloned().unwrap_or_else(|| json!({}));
                            if result
                                .get("parts")
                                .and_then(Value::as_array)
                                .is_some_and(|parts| !parts.is_empty())
                            {
                                Part::Gemini(item.clone())
                            } else {
                                Part::ToolResult {
                                    id,
                                    content: response.to_string(),
                                    is_error: response.get("error").is_some(),
                                }
                            }
                        } else if let Some(data) = field(item, "inlineData", "inline_data") {
                            let mime = field(data, "mimeType", "mime_type")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let data = data.get("data").and_then(Value::as_str).unwrap_or("");
                            if mime.starts_with("image/") && !data.is_empty() {
                                Part::Image(format!("data:{mime};base64,{data}"))
                            } else {
                                Part::Gemini(item.clone())
                            }
                        } else if let Some(file) = field(item, "fileData", "file_data") {
                            let mime = field(file, "mimeType", "mime_type")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let uri = field(file, "fileUri", "file_uri")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            if mime.starts_with("image/") && !uri.is_empty() {
                                Part::Image(uri.to_string())
                            } else {
                                Part::Gemini(item.clone())
                            }
                        } else {
                            Part::Gemini(item.clone())
                        };
                        parts.push(part);
                    }
                }
                if !parts.is_empty() {
                    req.messages.push(Message {
                        role: role.into(),
                        parts,
                        gemini: Some(content.clone()),
                    });
                }
            }
        }
        if let Some(tools) = v.get("tools").and_then(Value::as_array) {
            for tool in tools {
                if let Some(declarations) =
                    field(tool, "functionDeclarations", "function_declarations")
                        .and_then(Value::as_array)
                {
                    for declaration in declarations {
                        let name = declaration
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !name.is_empty() {
                            let parameters = field(
                                declaration,
                                "parametersJsonSchema",
                                "parameters_json_schema",
                            )
                            .cloned()
                            .or_else(|| declaration.get("parameters").map(json_schema))
                            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                            req.tools.push(Tool {
                                name: name.to_string(),
                                description: declaration
                                    .get("description")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                parameters,
                            });
                        }
                    }
                }
            }
        }
        if let Some(config) = field(v, "toolConfig", "tool_config")
            && let Some(functions) =
                field(config, "functionCallingConfig", "function_calling_config")
        {
            let names = field(functions, "allowedFunctionNames", "allowed_function_names")
                .and_then(Value::as_array);
            req.tool_choice = Some(
                match functions
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("AUTO")
                {
                    "NONE" => ToolChoice::None,
                    "ANY" if names.is_some_and(|n| n.len() == 1) => {
                        ToolChoice::Named(names.unwrap()[0].as_str().unwrap_or("").to_string())
                    }
                    "ANY" => ToolChoice::Required,
                    _ => ToolChoice::Auto,
                },
            );
        }
        req
    }

    pub fn to_gemini(&self) -> Value {
        let mut out = self
            .gemini
            .clone()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        normalize(
            &mut out,
            &[
                ("systemInstruction", "system_instruction"),
                ("generationConfig", "generation_config"),
                ("toolConfig", "tool_config"),
                ("safetySettings", "safety_settings"),
                ("cachedContent", "cached_content"),
            ],
        );
        out.as_object_mut().unwrap().remove("model");
        out.as_object_mut().unwrap().remove("stream");
        let tool_names: std::collections::HashMap<&str, &str> = self
            .messages
            .iter()
            .flat_map(|m| &m.parts)
            .filter_map(|p| match p {
                Part::ToolUse { id, name, .. } => Some((id.as_str(), name.as_str())),
                _ => None,
            })
            .collect();
        let mut contents: Vec<Value> = Vec::new();
        for message in &self.messages {
            let mut content = message
                .gemini
                .clone()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            let original_parts = content
                .get("parts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut parts = Vec::new();
            for (i, part) in message.parts.iter().enumerate() {
                let mut native = original_parts
                    .get(i)
                    .cloned()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({}));
                normalize(
                    &mut native,
                    &[
                        ("thoughtSignature", "thought_signature"),
                        ("functionCall", "function_call"),
                        ("functionResponse", "function_response"),
                        ("inlineData", "inline_data"),
                        ("fileData", "file_data"),
                    ],
                );
                match part {
                    Part::Text(text) => {
                        native["text"] = json!(text);
                    }
                    Part::Thinking(text) => {
                        native["text"] = json!(text);
                        native["thought"] = json!(true);
                    }
                    Part::Image(uri) => {
                        if let Some(rest) = uri.strip_prefix("data:")
                            && let Some((mime, data)) = rest.split_once(";base64,")
                        {
                            native["inlineData"] = json!({"mimeType": mime, "data": data});
                        } else {
                            let mime = native
                                .get("fileData")
                                .and_then(|f| field(f, "mimeType", "mime_type"))
                                .and_then(Value::as_str)
                                .unwrap_or_else(|| image_mime(uri))
                                .to_string();
                            native["fileData"] = json!({"mimeType": mime, "fileUri": uri});
                        }
                    }
                    Part::ToolUse {
                        id,
                        name,
                        input,
                        thought_signature,
                    } => {
                        let had_id = native.pointer("/functionCall/id").is_some();
                        if !native.get("functionCall").is_some_and(Value::is_object) {
                            native["functionCall"] = json!({});
                        }
                        native["functionCall"]["name"] = json!(name);
                        native["functionCall"]["args"] = input.clone();
                        if !id.is_empty() && (message.gemini.is_none() || had_id) {
                            native["functionCall"]["id"] = json!(id);
                        }
                        if let Some(signature) = thought_signature {
                            native["thoughtSignature"] = json!(signature);
                        }
                    }
                    Part::ToolResult {
                        id,
                        content,
                        is_error,
                    } => {
                        let had_id = native.pointer("/functionResponse/id").is_some();
                        let name = native
                            .pointer("/functionResponse/name")
                            .and_then(Value::as_str)
                            .unwrap_or_else(|| tool_names.get(id.as_str()).copied().unwrap_or(id))
                            .to_string();
                        let result = serde_json::from_str::<Value>(content)
                            .unwrap_or_else(|_| json!(content));
                        let response = if result.is_object() {
                            result
                        } else if *is_error {
                            json!({"error": result})
                        } else {
                            json!({"result": result})
                        };
                        if !native.get("functionResponse").is_some_and(Value::is_object) {
                            native["functionResponse"] = json!({});
                        }
                        native["functionResponse"]["name"] = json!(name);
                        native["functionResponse"]["response"] = response;
                        if !id.is_empty() && (message.gemini.is_none() || had_id) {
                            native["functionResponse"]["id"] = json!(id);
                        }
                    }
                    Part::Gemini(value) => native = value.clone(),
                }
                parts.push(native);
            }
            if !parts.is_empty() {
                content["role"] = json!(if message.role == "assistant" {
                    "model"
                } else {
                    "user"
                });
                content["parts"] = json!(parts);
                if self.gemini.is_none()
                    && let Some(last) = contents.last_mut()
                    && last["role"] == content["role"]
                    && let Some(parts) = last.get_mut("parts").and_then(Value::as_array_mut)
                {
                    parts.extend(content["parts"].as_array().unwrap().iter().cloned());
                } else {
                    contents.push(content);
                }
            }
        }
        out["contents"] = json!(contents);
        match &self.system {
            Some(system) if !system.is_empty() => {
                let original = out
                    .get("systemInstruction")
                    .and_then(|s| s.get("parts"))
                    .map(parts_text)
                    .unwrap_or_default();
                if original != *system {
                    out["systemInstruction"] = json!({"parts": [{"text": system}]});
                }
            }
            _ => {
                out.as_object_mut().unwrap().remove("systemInstruction");
            }
        }
        let mut config = out
            .get("generationConfig")
            .cloned()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        normalize(
            &mut config,
            &[
                ("maxOutputTokens", "max_output_tokens"),
                ("topP", "top_p"),
                ("stopSequences", "stop_sequences"),
                ("thinkingConfig", "thinking_config"),
            ],
        );
        if let Some(n) = self.max_tokens {
            config["maxOutputTokens"] = json!(n);
        }
        if let Some(t) = self.temperature {
            config["temperature"] = json!(t);
        }
        if let Some(p) = self.top_p {
            config["topP"] = json!(p);
        }
        if !self.stop.is_empty() {
            config["stopSequences"] = json!(self.stop);
        }
        if self.gemini.is_none()
            && let Some(effort) = &self.reasoning
        {
            if self
                .model
                .trim_start_matches("models/")
                .starts_with("gemini-3")
            {
                config["thinkingConfig"] =
                    json!({"thinkingLevel": effort.to_ascii_uppercase(), "includeThoughts": true});
            } else {
                let budget = match effort.as_str() {
                    "none" => 0,
                    "minimal" => 128,
                    "low" => 1024,
                    "medium" => 8192,
                    "high" | "xhigh" => 24576,
                    _ => -1,
                };
                config["thinkingConfig"] =
                    json!({"thinkingBudget": budget, "includeThoughts": true});
            }
        }
        if config.as_object().is_some_and(|m| !m.is_empty()) {
            out["generationConfig"] = config;
        }
        if self.gemini.is_none() && !self.tools.is_empty() {
            let declarations: Vec<Value> = self.tools.iter().map(|t| json!({"name": t.name, "description": t.description, "parametersJsonSchema": t.parameters})).collect();
            out["tools"] = json!([{"functionDeclarations": declarations}]);
        }
        if self.gemini.is_none()
            && let Some(choice) = &self.tool_choice
        {
            let config = match choice {
                ToolChoice::Auto => json!({"mode": "AUTO"}),
                ToolChoice::None => json!({"mode": "NONE"}),
                ToolChoice::Required => json!({"mode": "ANY"}),
                ToolChoice::Named(name) => json!({"mode": "ANY", "allowedFunctionNames": [name]}),
            };
            out["toolConfig"] = json!({"functionCallingConfig": config});
        }
        out
    }

    pub fn has_gemini_only_parts(&self) -> bool {
        self.messages
            .iter()
            .flat_map(|m| &m.parts)
            .any(|p| matches!(p, Part::Gemini(_)))
    }
}

impl CanonicalResponse {
    pub fn from_gemini(v: &Value) -> Self {
        let mut r = Self {
            id: field(v, "responseId", "response_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            model: field(v, "modelVersion", "model_version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            gemini: Some(v.clone()),
            ..Default::default()
        };
        if let Some(candidate) = first_candidate(v) {
            r.finish_reason = finish_reason(
                field(candidate, "finishReason", "finish_reason")
                    .and_then(Value::as_str)
                    .unwrap_or("STOP"),
            );
            if let Some(parts) = candidate
                .pointer("/content/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if part
                            .get("thought")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            r.thinking.push_str(text);
                        } else {
                            r.text.push_str(text);
                        }
                    }
                    if let Some(call) = field(part, "functionCall", "function_call") {
                        r.tool_calls.push(ToolCall {
                            id: call
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    format!("call_{}", uuid::Uuid::new_v4().simple())
                                }),
                            name: call
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            arguments: call
                                .get("args")
                                .cloned()
                                .unwrap_or_else(|| json!({}))
                                .to_string(),
                            thought_signature: field(part, "thoughtSignature", "thought_signature")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                        });
                    }
                }
            }
        }
        if field(v, "promptFeedback", "prompt_feedback")
            .and_then(|p| field(p, "blockReason", "block_reason"))
            .and_then(Value::as_str)
            .is_some_and(|s| s != "BLOCK_REASON_UNSPECIFIED" && !s.is_empty())
        {
            r.finish_reason = "content_filter".into();
        }
        if r.finish_reason.is_empty() {
            r.finish_reason = "stop".into();
        }
        if r.finish_reason == "stop" && !r.tool_calls.is_empty() {
            r.finish_reason = "tool_calls".into();
        }
        if let Some(usage) = field(v, "usageMetadata", "usage_metadata") {
            r.usage = usage_from_gemini(usage);
        }
        r
    }

    pub fn to_gemini(&self, model: &str) -> Value {
        if let Some(mut native) = self.gemini.clone() {
            if native.is_object() {
                native["modelVersion"] = json!(model);
            }
            return native;
        }
        let mut parts = Vec::new();
        if !self.thinking.is_empty() {
            parts.push(json!({"text": self.thinking, "thought": true}));
        }
        if !self.text.is_empty() || self.tool_calls.is_empty() {
            parts.push(json!({"text": self.text}));
        }
        for call in &self.tool_calls {
            parts.push(tool_part(call));
        }
        json!({
            "candidates": [{"index": 0, "content": {"role": "model", "parts": parts}, "finishReason": native_finish(&self.finish_reason)}],
            "usageMetadata": native_usage(&self.usage),
            "modelVersion": model,
            "responseId": self.id
        })
    }
}

pub fn tool_part(call: &ToolCall) -> Value {
    let args = serde_json::from_str::<Value>(&call.arguments).unwrap_or_else(|_| json!({}));
    let mut part = json!({"functionCall": {"name": call.name, "args": args}});
    if !call.id.is_empty() {
        part["functionCall"]["id"] = json!(call.id);
    }
    if let Some(signature) = &call.thought_signature {
        part["thoughtSignature"] = json!(signature);
    }
    part
}

pub fn native_usage(usage: &Usage) -> Value {
    json!({
        "promptTokenCount": usage.input,
        "candidatesTokenCount": usage.output.saturating_sub(usage.reasoning),
        "thoughtsTokenCount": usage.reasoning,
        "cachedContentTokenCount": usage.cache_read,
        "totalTokenCount": usage.totals()
    })
}

pub fn native_finish(reason: &str) -> &'static str {
    match reason {
        "length" => "MAX_TOKENS",
        "content_filter" => "SAFETY",
        _ => "STOP",
    }
}

pub fn usage_from_gemini(v: &Value) -> Usage {
    let reasoning = field(v, "thoughtsTokenCount", "thoughts_token_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Usage {
        input: field(v, "promptTokenCount", "prompt_token_count")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .saturating_add(
                field(v, "toolUsePromptTokenCount", "tool_use_prompt_token_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            ),
        output: field(v, "candidatesTokenCount", "candidates_token_count")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .saturating_add(reasoning),
        cache_read: field(v, "cachedContentTokenCount", "cached_content_token_count")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write: 0,
        reasoning,
    }
}

#[derive(Default)]
pub struct GeminiStream {
    next_tool: usize,
    completed: bool,
}

impl GeminiStream {
    pub fn completed(&self) -> bool {
        self.completed
    }

    pub fn mark_completed(&mut self) {
        self.completed = true;
    }

    pub fn push(&mut self, ev: &SseEvent) -> Vec<Delta> {
        if ev.data.trim() == "[DONE]" {
            return vec![Delta::Done];
        }
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
            return Vec::new();
        };
        if let Some(error) = v.get("error") {
            return vec![Delta::Error(
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("upstream error")
                    .to_string(),
            )];
        }
        if !v.is_object()
            || !(v.get("candidates").is_some_and(Value::is_array)
                || field(&v, "usageMetadata", "usage_metadata").is_some_and(Value::is_object)
                || field(&v, "promptFeedback", "prompt_feedback").is_some_and(Value::is_object)
                || field(&v, "modelVersion", "model_version").is_some_and(Value::is_string))
        {
            return vec![Delta::Error("invalid Gemini event stream response".into())];
        }
        let mut out = Vec::new();
        if let Some(usage) = field(&v, "usageMetadata", "usage_metadata") {
            out.push(Delta::Usage(usage_from_gemini(usage)));
        }
        if let Some(candidate) = first_candidate(&v) {
            if let Some(parts) = candidate
                .pointer("/content/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(text) = part
                        .get("text")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        if part
                            .get("thought")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            out.push(Delta::Thinking(text.to_string()));
                        } else {
                            out.push(Delta::Text(text.to_string()));
                        }
                    }
                    if let Some(call) = field(part, "functionCall", "function_call") {
                        let index = self.next_tool;
                        self.next_tool += 1;
                        let id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("call_{}", uuid::Uuid::new_v4().simple()));
                        out.push(Delta::ToolStart {
                            index,
                            id,
                            name: call
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            thought_signature: field(part, "thoughtSignature", "thought_signature")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                        });
                        out.push(Delta::ToolArgs {
                            index,
                            args: call
                                .get("args")
                                .cloned()
                                .unwrap_or_else(|| json!({}))
                                .to_string(),
                        });
                    }
                }
            }
            if let Some(reason) = field(candidate, "finishReason", "finish_reason")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "FINISH_REASON_UNSPECIFIED")
            {
                self.completed = true;
                out.push(Delta::Finish(finish_reason(reason)));
            }
        }
        if field(&v, "promptFeedback", "prompt_feedback")
            .and_then(|p| field(p, "blockReason", "block_reason"))
            .and_then(Value::as_str)
            .is_some_and(|s| s != "BLOCK_REASON_UNSPECIFIED" && !s.is_empty())
        {
            self.completed = true;
            out.push(Delta::Finish("content_filter".into()));
        }
        out
    }
}

pub fn parse_delta(ev: &SseEvent) -> Vec<Delta> {
    GeminiStream::default().push(ev)
}

pub fn has_native_parts(v: &Value) -> bool {
    first_candidate(v)
        .and_then(|c| c.pointer("/content/parts"))
        .and_then(Value::as_array)
        .is_some_and(|parts| {
            parts.iter().any(|part| {
                part.get("text").is_none() && field(part, "functionCall", "function_call").is_none()
            })
        })
}

fn first_candidate(v: &Value) -> Option<&Value> {
    v.get("candidates")
        .and_then(Value::as_array)?
        .iter()
        .find(|c| c.get("index").and_then(Value::as_u64).unwrap_or(0) == 0)
}

fn finish_reason(reason: &str) -> String {
    match reason {
        "MAX_TOKENS" => "length",
        "SAFETY"
        | "RECITATION"
        | "BLOCKLIST"
        | "PROHIBITED_CONTENT"
        | "SPII"
        | "IMAGE_SAFETY"
        | "IMAGE_PROHIBITED_CONTENT"
        | "IMAGE_RECITATION" => "content_filter",
        _ => "stop",
    }
    .into()
}

fn parts_text(parts: &Value) -> String {
    parts
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn image_mime(uri: &str) -> &'static str {
    let path = uri
        .split(['?', '#'])
        .next()
        .unwrap_or(uri)
        .to_ascii_lowercase();
    if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".webp") {
        "image/webp"
    } else if path.ends_with(".gif") {
        "image/gif"
    } else {
        "image/jpeg"
    }
}

fn json_schema(value: &Value) -> Value {
    let Some(map) = value.as_object() else {
        return value.clone();
    };
    let mut out = serde_json::Map::new();
    for (key, value) in map {
        let v = match key.as_str() {
            "type" => value
                .as_str()
                .map(|s| json!(s.to_ascii_lowercase()))
                .unwrap_or_else(|| value.clone()),
            "properties" | "$defs" | "definitions" => value
                .as_object()
                .map(|m| {
                    Value::Object(m.iter().map(|(k, v)| (k.clone(), json_schema(v))).collect())
                })
                .unwrap_or_else(|| value.clone()),
            "items" | "additionalProperties" | "not" => json_schema(value),
            "anyOf" | "allOf" | "oneOf" | "prefixItems" => value
                .as_array()
                .map(|a| Value::Array(a.iter().map(json_schema).collect()))
                .unwrap_or_else(|| value.clone()),
            _ => value.clone(),
        };
        out.insert(key.clone(), v);
    }
    Value::Object(out)
}
