use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Chat,
    Messages,
    Responses,
    Gemini,
}

impl Protocol {
    pub fn parse(s: &str) -> Protocol {
        match s {
            "messages" | "anthropic" => Protocol::Messages,
            "responses" => Protocol::Responses,
            "gemini" | "google" | "googleai" => Protocol::Gemini,
            _ => Protocol::Chat,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Chat => "chat",
            Protocol::Messages => "messages",
            Protocol::Responses => "responses",
            Protocol::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Image(String),
    ToolUse {
        id: String,
        name: String,
        input: Value,
        thought_signature: Option<String>,
    },
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
    },
    Thinking(String),
    Gemini(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: String,
    pub parts: Vec<Part>,
    pub gemini: Option<Value>,
}

impl Message {
    pub fn text(role: &str, text: &str) -> Self {
        Self {
            role: role.to_string(),
            parts: vec![Part::Text(text.to_string())],
            gemini: None,
        }
    }

    pub fn text_content(&self) -> String {
        let mut out = String::new();
        for p in &self.parts {
            if let Part::Text(t) = p {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(t);
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Named(String),
}

#[derive(Debug, Clone)]
pub struct CanonicalRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    pub tool_choice: Option<ToolChoice>,
    pub max_tokens: Option<u64>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub stop: Vec<String>,
    pub stream: bool,
    pub reasoning: Option<String>,
    pub gemini: Option<Value>,
}

impl CanonicalRequest {
    pub fn new(model: &str) -> Self {
        Self {
            model: model.to_string(),
            system: None,
            messages: Vec::new(),
            tools: Vec::new(),
            tool_choice: None,
            max_tokens: None,
            temperature: None,
            top_p: None,
            stop: Vec::new(),
            stream: false,
            reasoning: None,
            gemini: None,
        }
    }

    pub fn from_chat(v: &Value) -> Self {
        let mut req = Self::new(v.get("model").and_then(Value::as_str).unwrap_or(""));
        req.stream = v.get("stream").and_then(Value::as_bool).unwrap_or(false);
        req.max_tokens = v
            .get("max_tokens")
            .or_else(|| v.get("max_completion_tokens"))
            .and_then(Value::as_u64);
        req.temperature = v.get("temperature").and_then(Value::as_f64);
        req.top_p = v.get("top_p").and_then(Value::as_f64);
        req.reasoning = v
            .get("reasoning_effort")
            .and_then(Value::as_str)
            .map(str::to_string);
        req.stop = match v.get("stop") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        };
        if let Some(arr) = v.get("tools").and_then(Value::as_array) {
            for t in arr {
                let f = t.get("function").unwrap_or(t);
                let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                req.tools.push(Tool {
                    name: name.to_string(),
                    description: f
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    parameters: f
                        .get("parameters")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                });
            }
        }
        req.tool_choice = match v.get("tool_choice") {
            Some(Value::String(s)) => match s.as_str() {
                "none" => Some(ToolChoice::None),
                "required" | "any" => Some(ToolChoice::Required),
                _ => Some(ToolChoice::Auto),
            },
            Some(Value::Object(o)) => o
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .map(|n| ToolChoice::Named(n.to_string())),
            _ => None,
        };
        if let Some(arr) = v.get("messages").and_then(Value::as_array) {
            for m in arr {
                let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
                if role == "system" || role == "developer" {
                    let text = content_text(m.get("content").unwrap_or(&Value::Null));
                    push_system(&mut req.system, &text);
                    continue;
                }
                if role == "tool" {
                    let id = m
                        .get("tool_call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let content = content_text(m.get("content").unwrap_or(&Value::Null));
                    req.messages.push(Message {
                        gemini: None,
                        role: "user".into(),
                        parts: vec![Part::ToolResult {
                            id,
                            content,
                            is_error: false,
                        }],
                    });
                    continue;
                }
                let mut parts = Vec::new();
                if let Some(rc) = m.get("reasoning_content").and_then(Value::as_str)
                    && !rc.is_empty()
                {
                    parts.push(Part::Thinking(rc.to_string()));
                }
                match m.get("content") {
                    Some(Value::String(s)) => {
                        if !s.is_empty() {
                            parts.push(Part::Text(s.clone()));
                        }
                    }
                    Some(Value::Array(items)) => {
                        for item in items {
                            let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
                            if ty == "text" || ty == "input_text" {
                                if let Some(t) = item.get("text").and_then(Value::as_str) {
                                    parts.push(Part::Text(t.to_string()));
                                }
                            } else if ty == "image_url" {
                                let url = item
                                    .get("image_url")
                                    .and_then(|u| {
                                        u.as_str().or_else(|| u.get("url").and_then(Value::as_str))
                                    })
                                    .unwrap_or("");
                                if !url.is_empty() {
                                    parts.push(Part::Image(url.to_string()));
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(calls) = m.get("tool_calls").and_then(Value::as_array) {
                    for c in calls {
                        let id = c
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let f = c.get("function").unwrap_or(c);
                        let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                        let args = f.get("arguments").cloned().unwrap_or(Value::Null);
                        let input = match args {
                            Value::String(s) => {
                                serde_json::from_str(&s).unwrap_or(Value::String(s))
                            }
                            other => other,
                        };
                        parts.push(Part::ToolUse {
                            id,
                            name: name.to_string(),
                            input,
                            thought_signature: crate::gemini::thought_signature(c),
                        });
                    }
                }
                if parts.is_empty() {
                    continue;
                }
                req.messages.push(Message {
                    gemini: None,
                    role: if role == "assistant" {
                        "assistant".into()
                    } else {
                        "user".into()
                    },
                    parts,
                });
            }
        }
        req
    }

    pub fn from_messages(v: &Value) -> Self {
        let mut req = Self::new(v.get("model").and_then(Value::as_str).unwrap_or(""));
        req.stream = v.get("stream").and_then(Value::as_bool).unwrap_or(false);
        req.max_tokens = v.get("max_tokens").and_then(Value::as_u64);
        req.temperature = v.get("temperature").and_then(Value::as_f64);
        req.top_p = v.get("top_p").and_then(Value::as_f64);
        if let Some(s) = v.get("system") {
            let t = content_text(s);
            if !t.is_empty() {
                req.system = Some(t);
            }
        }
        if let Some(a) = v.get("stop_sequences").and_then(Value::as_array) {
            req.stop = a
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
        }
        if let Some(arr) = v.get("tools").and_then(Value::as_array) {
            for t in arr {
                let name = t.get("name").and_then(Value::as_str).unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                req.tools.push(Tool {
                    name: name.to_string(),
                    description: t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    parameters: t
                        .get("input_schema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                });
            }
        }
        req.tool_choice = match v.get("tool_choice") {
            Some(Value::Object(o)) => match o.get("type").and_then(Value::as_str) {
                Some("any") => Some(ToolChoice::Required),
                Some("none") => Some(ToolChoice::None),
                Some("tool") => o
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|n| ToolChoice::Named(n.to_string())),
                _ => Some(ToolChoice::Auto),
            },
            Some(Value::String(s)) => match s.as_str() {
                "none" => Some(ToolChoice::None),
                "any" => Some(ToolChoice::Required),
                _ => Some(ToolChoice::Auto),
            },
            _ => None,
        };
        if let Some(arr) = v.get("messages").and_then(Value::as_array) {
            for m in arr {
                let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
                let mut parts = Vec::new();
                match m.get("content") {
                    Some(Value::String(s)) => {
                        if !s.is_empty() {
                            parts.push(Part::Text(s.clone()));
                        }
                    }
                    Some(Value::Array(blocks)) => {
                        for b in blocks {
                            let ty = b.get("type").and_then(Value::as_str).unwrap_or("");
                            match ty {
                                "text" => {
                                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                                        parts.push(Part::Text(t.to_string()));
                                    }
                                }
                                "thinking" => {
                                    if let Some(t) = b.get("thinking").and_then(Value::as_str) {
                                        parts.push(Part::Thinking(t.to_string()));
                                    }
                                }
                                "image" => {
                                    if let Some(url) = image_source_url(b)
                                        && !url.is_empty()
                                    {
                                        parts.push(Part::Image(url));
                                    }
                                }
                                "tool_use" => {
                                    parts.push(Part::ToolUse {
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
                                        input: b.get("input").cloned().unwrap_or(json!({})),
                                        thought_signature: None,
                                    });
                                }
                                "tool_result" => {
                                    parts.push(Part::ToolResult {
                                        id: b
                                            .get("tool_use_id")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string(),
                                        content: content_text(
                                            b.get("content").unwrap_or(&Value::Null),
                                        ),
                                        is_error: b
                                            .get("is_error")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(false),
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
                if parts.is_empty() {
                    continue;
                }
                req.messages.push(Message {
                    gemini: None,
                    role: if role == "assistant" {
                        "assistant".into()
                    } else {
                        "user".into()
                    },
                    parts,
                });
            }
        }
        req
    }

    pub fn from_responses(v: &Value) -> Self {
        let mut req = Self::new(v.get("model").and_then(Value::as_str).unwrap_or(""));
        req.stream = v.get("stream").and_then(Value::as_bool).unwrap_or(false);
        req.max_tokens = v.get("max_output_tokens").and_then(Value::as_u64);
        req.temperature = v.get("temperature").and_then(Value::as_f64);
        req.top_p = v.get("top_p").and_then(Value::as_f64);
        if let Some(s) = v.get("instructions").and_then(Value::as_str)
            && !s.is_empty()
        {
            req.system = Some(s.to_string());
        }
        if let Some(eff) = v
            .get("reasoning")
            .and_then(|r| r.get("effort"))
            .and_then(Value::as_str)
        {
            req.reasoning = Some(eff.to_string());
        }
        if let Some(arr) = v.get("tools").and_then(Value::as_array) {
            for t in arr {
                let name = t
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        t.get("function")
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                let f = t.get("function").unwrap_or(t);
                req.tools.push(Tool {
                    name: name.to_string(),
                    description: f
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    parameters: f
                        .get("parameters")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                });
            }
        }
        req.tool_choice = match v.get("tool_choice") {
            Some(Value::String(s)) => match s.as_str() {
                "none" => Some(ToolChoice::None),
                "required" => Some(ToolChoice::Required),
                _ => Some(ToolChoice::Auto),
            },
            Some(Value::Object(o)) => o
                .get("name")
                .and_then(Value::as_str)
                .map(|n| ToolChoice::Named(n.to_string())),
            _ => None,
        };
        match v.get("input") {
            Some(Value::String(s)) => {
                if !s.is_empty() {
                    req.messages.push(Message::text("user", s));
                }
            }
            Some(Value::Array(items)) => {
                for item in items {
                    let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
                    if ty == "function_call" {
                        let args = item.get("arguments").cloned().unwrap_or(Value::Null);
                        let input = match args {
                            Value::String(s) => {
                                serde_json::from_str(&s).unwrap_or(Value::String(s))
                            }
                            other => other,
                        };
                        req.messages.push(Message {
                            gemini: None,
                            role: "assistant".into(),
                            parts: vec![Part::ToolUse {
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
                                input,
                                thought_signature: crate::gemini::thought_signature(item),
                            }],
                        });
                        continue;
                    }
                    if ty == "function_call_output" {
                        req.messages.push(Message {
                            gemini: None,
                            role: "user".into(),
                            parts: vec![Part::ToolResult {
                                id: item
                                    .get("call_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                content: output_text(item.get("output").unwrap_or(&Value::Null)),
                                is_error: false,
                            }],
                        });
                        continue;
                    }
                    let role = item.get("role").and_then(Value::as_str).unwrap_or("user");
                    let mut parts = Vec::new();
                    match item.get("content") {
                        Some(Value::String(s)) => {
                            if !s.is_empty() {
                                parts.push(Part::Text(s.clone()));
                            }
                        }
                        Some(Value::Array(blocks)) => {
                            for b in blocks {
                                let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                                if bt == "input_text" || bt == "output_text" || bt == "text" {
                                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                                        parts.push(Part::Text(t.to_string()));
                                    }
                                } else if bt == "input_image" || bt == "image_url" {
                                    let url = b
                                        .get("image_url")
                                        .and_then(|u| {
                                            u.as_str()
                                                .or_else(|| u.get("url").and_then(Value::as_str))
                                        })
                                        .unwrap_or("");
                                    if !url.is_empty() {
                                        parts.push(Part::Image(url.to_string()));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if parts.is_empty() {
                        continue;
                    }
                    if role == "system" || role == "developer" {
                        let t = parts
                            .iter()
                            .filter_map(|p| match p {
                                Part::Text(s) => Some(s.clone()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        push_system(&mut req.system, &t);
                        continue;
                    }
                    req.messages.push(Message {
                        gemini: None,
                        role: if role == "assistant" {
                            "assistant".into()
                        } else {
                            "user".into()
                        },
                        parts,
                    });
                }
            }
            _ => {}
        }
        req
    }

    pub fn to_chat(&self) -> Value {
        let mut msgs: Vec<Value> = Vec::new();
        if let Some(sys) = &self.system
            && !sys.is_empty()
        {
            msgs.push(json!({"role": "system", "content": sys}));
        }
        for m in &self.messages {
            let mut texts: Vec<String> = Vec::new();
            let mut images: Vec<Value> = Vec::new();
            let mut tool_calls: Vec<Value> = Vec::new();
            for p in &m.parts {
                match p {
                    Part::Text(t) => texts.push(t.clone()),
                    Part::Image(u) => {
                        images.push(json!({"type": "image_url", "image_url": {"url": u}}))
                    }
                    Part::ToolUse {
                        id,
                        name,
                        input,
                        thought_signature,
                    } => {
                        let mut call = json!({
                            "id": id,
                            "type": "function",
                            "function": {"name": name, "arguments": input_string(input)}
                        });
                        crate::gemini::set_thought_signature(
                            &mut call,
                            thought_signature.as_deref(),
                        );
                        tool_calls.push(call);
                    }
                    Part::ToolResult { id, content, .. } => msgs.push(json!({
                        "role": "tool",
                        "tool_call_id": id,
                        "content": content
                    })),
                    Part::Thinking(_) | Part::Gemini(_) => {}
                }
            }
            if m.role == "assistant" {
                if texts.is_empty() && images.is_empty() && tool_calls.is_empty() {
                    continue;
                }
                let content = if images.is_empty() {
                    if texts.is_empty() {
                        Value::Null
                    } else {
                        json!(texts.join("\n"))
                    }
                } else {
                    content_array(&texts, &images)
                };
                let mut msg = json!({"role": "assistant", "content": content});
                if !tool_calls.is_empty() {
                    msg["tool_calls"] = Value::Array(tool_calls);
                }
                msgs.push(msg);
            } else {
                if texts.is_empty() && images.is_empty() {
                    continue;
                }
                msgs.push(json!({"role": "user", "content": content_array(&texts, &images)}));
            }
        }
        let mut body = json!({"model": self.model, "messages": msgs, "stream": self.stream});
        if self.stream {
            body["stream_options"] = json!({"include_usage": true});
        }
        if let Some(v) = self.max_tokens {
            body["max_tokens"] = json!(v);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        if !self.stop.is_empty() {
            body["stop"] = json!(self.stop);
        }
        if let Some(r) = &self.reasoning {
            body["reasoning_effort"] = json!(r);
        }
        if !self.tools.is_empty() {
            let tools: Vec<Value> = self
                .tools
                .iter()
                .map(|t| {
                    json!({"type": "function", "function": {
                        "name": t.name, "description": t.description, "parameters": t.parameters
                    }})
                })
                .collect();
            body["tools"] = json!(tools);
        }
        if let Some(tc) = &self.tool_choice {
            body["tool_choice"] = match tc {
                ToolChoice::Auto => json!("auto"),
                ToolChoice::None => json!("none"),
                ToolChoice::Required => json!("required"),
                ToolChoice::Named(n) => json!({"type": "function", "function": {"name": n}}),
            };
        }
        body
    }

    pub fn to_messages(&self) -> Value {
        let mut out: Vec<Value> = Vec::new();
        for m in &self.messages {
            let mut blocks: Vec<Value> = Vec::new();
            for p in &m.parts {
                match p {
                    Part::Text(t) => blocks.push(json!({"type": "text", "text": t})),
                    Part::Image(u) => blocks.push(image_block(u)),
                    Part::ToolUse {
                        id, name, input, ..
                    } => blocks.push(json!({
                        "type": "tool_use", "id": id, "name": name, "input": input
                    })),
                    Part::ToolResult {
                        id,
                        content,
                        is_error,
                    } => {
                        let mut b = json!({
                            "type": "tool_result",
                            "tool_use_id": id,
                            "content": content
                        });
                        if *is_error {
                            b["is_error"] = json!(true);
                        }
                        blocks.push(b);
                    }
                    Part::Thinking(_) | Part::Gemini(_) => {}
                }
            }
            if blocks.is_empty() {
                continue;
            }
            let role = if m.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            if let Some(last) = out.last_mut()
                && last["role"] == role
                && let Some(arr) = last.get_mut("content").and_then(Value::as_array_mut)
            {
                arr.extend(blocks);
                continue;
            }
            out.push(json!({"role": role, "content": blocks}));
        }
        let mut body = json!({
            "model": self.model,
            "messages": out,
            "max_tokens": self.max_tokens.unwrap_or(4096),
            "stream": self.stream
        });
        if let Some(sys) = &self.system
            && !sys.is_empty()
        {
            body["system"] = json!(sys);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        if !self.stop.is_empty() {
            body["stop_sequences"] = json!(self.stop);
        }
        if !self.tools.is_empty() {
            let tools: Vec<Value> = self
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters
                    })
                })
                .collect();
            body["tools"] = json!(tools);
        }
        if let Some(tc) = &self.tool_choice {
            body["tool_choice"] = match tc {
                ToolChoice::Auto => json!({"type": "auto"}),
                ToolChoice::None => json!({"type": "none"}),
                ToolChoice::Required => json!({"type": "any"}),
                ToolChoice::Named(n) => json!({"type": "tool", "name": n}),
            };
        }
        body
    }

    pub fn to_responses(&self) -> Value {
        let mut input: Vec<Value> = Vec::new();
        for m in &self.messages {
            let mut content: Vec<Value> = Vec::new();
            let flush = |content: &mut Vec<Value>, input: &mut Vec<Value>| {
                if content.is_empty() {
                    return;
                }
                let kind = if m.role == "assistant" {
                    "output_text"
                } else {
                    "input_text"
                };
                let mut block = Vec::new();
                for c in content.drain(..) {
                    if c["type"] == "text" {
                        block.push(json!({"type": kind, "text": c["text"]}));
                    } else {
                        block.push(c);
                    }
                }
                input.push(json!({"role": m.role, "content": block}));
            };
            for p in &m.parts {
                match p {
                    Part::Text(t) => content.push(json!({"type": "text", "text": t})),
                    Part::Image(u) => content.push(json!({"type": "input_image", "image_url": u})),
                    Part::ToolUse {
                        id,
                        name,
                        input: inp,
                        thought_signature,
                    } => {
                        flush(&mut content, &mut input);
                        let mut call = json!({
                            "type": "function_call",
                            "call_id": id,
                            "name": name,
                            "arguments": input_string(inp)
                        });
                        crate::gemini::set_thought_signature(
                            &mut call,
                            thought_signature.as_deref(),
                        );
                        input.push(call);
                    }
                    Part::ToolResult { id, content: c, .. } => {
                        flush(&mut content, &mut input);
                        input.push(json!({
                            "type": "function_call_output",
                            "call_id": id,
                            "output": c
                        }));
                    }
                    Part::Thinking(_) | Part::Gemini(_) => {}
                }
            }
            flush(&mut content, &mut input);
        }
        let mut body = json!({"model": self.model, "input": input, "stream": self.stream});
        if let Some(sys) = &self.system
            && !sys.is_empty()
        {
            body["instructions"] = json!(sys);
        }
        if let Some(v) = self.max_tokens {
            body["max_output_tokens"] = json!(v);
        }
        if let Some(v) = self.temperature {
            body["temperature"] = json!(v);
        }
        if let Some(v) = self.top_p {
            body["top_p"] = json!(v);
        }
        if !self.tools.is_empty() {
            let tools: Vec<Value> = self
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    })
                })
                .collect();
            body["tools"] = json!(tools);
        }
        if let Some(tc) = &self.tool_choice {
            body["tool_choice"] = match tc {
                ToolChoice::Auto => json!("auto"),
                ToolChoice::None => json!("none"),
                ToolChoice::Required => json!("required"),
                ToolChoice::Named(n) => json!({"type": "function", "name": n}),
            };
        }
        body
    }

    pub fn to_protocol(&self, p: Protocol) -> Value {
        match p {
            Protocol::Chat => self.to_chat(),
            Protocol::Messages => self.to_messages(),
            Protocol::Responses => self.to_responses(),
            Protocol::Gemini => self.to_gemini(),
        }
    }

    pub fn all_text(&self) -> String {
        let mut s = String::new();
        if let Some(sys) = &self.system {
            s.push_str(sys);
            s.push('\n');
        }
        for m in &self.messages {
            for p in &m.parts {
                match p {
                    Part::Text(t) | Part::Thinking(t) => {
                        s.push_str(t);
                        s.push('\n');
                    }
                    Part::ToolResult { content, .. } => {
                        s.push_str(content);
                        s.push('\n');
                    }
                    Part::ToolUse { input, .. } => {
                        s.push_str(&input.to_string());
                        s.push('\n');
                    }
                    Part::Image(_) | Part::Gemini(_) => {}
                }
            }
        }
        s
    }
}

fn push_system(slot: &mut Option<String>, text: &str) {
    if text.is_empty() {
        return;
    }
    match slot {
        Some(s) => {
            s.push('\n');
            s.push_str(text);
        }
        None => *slot = Some(text.to_string()),
    }
}

fn content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let mut out: Vec<String> = Vec::new();
            for it in items {
                if let Some(s) = it.as_str() {
                    out.push(s.to_string());
                } else if let Some(t) = it.get("text").and_then(Value::as_str) {
                    out.push(t.to_string());
                } else if let Some(c) = it.get("content") {
                    let t = content_text(c);
                    if !t.is_empty() {
                        out.push(t);
                    }
                }
            }
            out.join("\n")
        }
        _ => String::new(),
    }
}

fn output_text(v: &Value) -> String {
    content_text(v)
}

fn image_source_url(block: &Value) -> Option<String> {
    let source = block.get("source")?;
    match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            let media = source
                .get("media_type")
                .and_then(Value::as_str)
                .unwrap_or("image/png");
            let data = source.get("data").and_then(Value::as_str).unwrap_or("");
            if data.is_empty() {
                None
            } else {
                Some(format!("data:{media};base64,{data}"))
            }
        }
        Some("url") => source
            .get("url")
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

fn image_block(url: &str) -> Value {
    if let Some(rest) = url.strip_prefix("data:")
        && let Some((mime, data)) = rest.split_once(";base64,")
    {
        return json!({"type": "image", "source": {
            "type": "base64", "media_type": mime, "data": data
        }});
    }
    json!({"type": "image", "source": {"type": "url", "url": url}})
}

fn content_array(texts: &[String], images: &[Value]) -> Value {
    if images.is_empty() && texts.len() == 1 {
        return json!(texts[0]);
    }
    if texts.is_empty() && images.is_empty() {
        return json!("");
    }
    let mut parts: Vec<Value> = Vec::new();
    for t in texts {
        parts.push(json!({"type": "text", "text": t}));
    }
    for i in images {
        parts.push(i.clone());
    }
    Value::Array(parts)
}

fn input_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_tools_and_tool_results() {
        let v = json!({
            "model": "m",
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "call_1", "type": "function", "function": {"name": "get", "arguments": "{\"q\":1}"}}
                ]},
                {"role": "tool", "tool_call_id": "call_1", "content": "42"}
            ],
            "tools": [{"type": "function", "function": {"name": "get", "description": "d", "parameters": {"type": "object"}}}],
            "tool_choice": "auto"
        });
        let c = CanonicalRequest::from_chat(&v);
        assert_eq!(c.system.as_deref(), Some("sys"));
        assert_eq!(c.messages.len(), 3);
        assert!(matches!(&c.messages[1].parts[0], Part::ToolUse { name, .. } if name == "get"));
        assert!(
            matches!(&c.messages[2].parts[0], Part::ToolResult { id, content, .. } if id == "call_1" && content == "42")
        );
        assert_eq!(c.tools.len(), 1);
        let back = c.to_chat();
        assert_eq!(back["messages"][0]["role"], "system");
        assert_eq!(
            back["messages"][2]["tool_calls"][0]["function"]["name"],
            "get"
        );
        assert_eq!(back["messages"][3]["role"], "tool");
        assert_eq!(back["tools"][0]["function"]["name"], "get");
        assert_eq!(back["tool_choice"], "auto");
    }

    #[test]
    fn messages_blocks_roundtrip() {
        let v = json!({
            "model": "claude",
            "max_tokens": 128,
            "system": [{"type": "text", "text": "sys"}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "yo"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "f", "input": {"a": 1}}]},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}
            ],
            "tools": [{"name": "f", "description": "d", "input_schema": {"type": "object"}}],
            "tool_choice": {"type": "auto"}
        });
        let c = CanonicalRequest::from_messages(&v);
        assert_eq!(c.max_tokens, Some(128));
        assert_eq!(c.system.as_deref(), Some("sys"));
        assert_eq!(c.messages.len(), 3);
        assert_eq!(c.tools[0].name, "f");
        let m = c.to_messages();
        assert_eq!(m["system"], "sys");
        assert_eq!(m["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(m["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(m["tools"][0]["input_schema"]["type"], "object");
        assert_eq!(m["tool_choice"]["type"], "auto");
    }

    #[test]
    fn responses_items_roundtrip() {
        let v = json!({
            "model": "r",
            "instructions": "inst",
            "input": [
                {"role": "user", "content": [{"type": "input_text", "text": "x"}]},
                {"type": "function_call", "call_id": "c1", "name": "f", "arguments": "{\"k\":2}"},
                {"type": "function_call_output", "call_id": "c1", "output": "res"}
            ],
            "tools": [{"type": "function", "name": "f", "description": "d", "parameters": {"type": "object"}}]
        });
        let c = CanonicalRequest::from_responses(&v);
        assert_eq!(c.system.as_deref(), Some("inst"));
        assert_eq!(c.messages.len(), 3);
        assert!(matches!(&c.messages[1].parts[0], Part::ToolUse { name, .. } if name == "f"));
        let r = c.to_responses();
        assert_eq!(r["instructions"], "inst");
        assert_eq!(r["input"][1]["type"], "function_call");
        assert_eq!(r["input"][2]["type"], "function_call_output");
        assert_eq!(r["tools"][0]["name"], "f");
    }

    #[test]
    fn image_data_url_roundtrip() {
        let v = json!({"model": "m", "messages": [{"role": "user", "content": [
            {"type": "text", "text": "see"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA=="}}
        ]}]});
        let c = CanonicalRequest::from_chat(&v);
        assert!(
            matches!(&c.messages[0].parts[1], Part::Image(u) if u.starts_with("data:image/png"))
        );
        let m = c.to_messages();
        assert_eq!(
            m["messages"][0]["content"][1]["source"]["media_type"],
            "image/png"
        );
        assert_eq!(m["messages"][0]["content"][1]["source"]["data"], "AA==");
        let c2 = CanonicalRequest::from_messages(&m);
        assert!(
            matches!(&c2.messages[0].parts[1], Part::Image(u) if u == "data:image/png;base64,AA==")
        );
    }

    #[test]
    fn consecutive_same_role_messages_merge_for_anthropic() {
        let c = CanonicalRequest {
            model: "m".into(),
            system: None,
            messages: vec![Message::text("user", "a"), Message::text("user", "b")],
            tools: vec![],
            tool_choice: None,
            max_tokens: None,
            temperature: None,
            top_p: None,
            stop: vec![],
            stream: false,
            reasoning: None,
            gemini: None,
        };
        let m = c.to_messages();
        assert_eq!(m["messages"].as_array().unwrap().len(), 1);
        assert_eq!(m["messages"][0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(m["max_tokens"], 4096);
    }

    #[test]
    fn gemini_contents_tools_and_generation_config_roundtrip() {
        let value = json!({
            "model": "gemini-2.5-flash",
            "systemInstruction": {"parts": [{"text": "be concise"}]},
            "contents": [
                {"role": "user", "parts": [{"text": "hello"}, {"inlineData": {"mimeType": "image/png", "data": "AA=="}}]},
                {"role": "model", "parts": [{"functionCall": {"id": "call-1", "name": "lookup", "args": {"q": "x"}}}]},
                {"role": "user", "parts": [{"functionResponse": {"id": "call-1", "name": "lookup", "response": {"ok": true}}}]}
            ],
            "tools": [{"functionDeclarations": [{"name": "lookup", "description": "find", "parameters": {"type": "OBJECT", "properties": {"q": {"type": "STRING"}}}}]}],
            "toolConfig": {"functionCallingConfig": {"mode": "ANY", "allowedFunctionNames": ["lookup"]}},
            "generationConfig": {"maxOutputTokens": 128, "temperature": 0.2, "topP": 0.8, "stopSequences": ["END"]}
        });
        let canonical = CanonicalRequest::from_gemini(&value);
        assert_eq!(canonical.system.as_deref(), Some("be concise"));
        assert_eq!(canonical.messages.len(), 3);
        assert_eq!(canonical.max_tokens, Some(128));
        assert_eq!(canonical.tools[0].name, "lookup");
        assert_eq!(
            canonical.tool_choice,
            Some(ToolChoice::Named("lookup".into()))
        );
        let output = canonical.to_gemini();
        assert_eq!(
            output["contents"][0]["parts"][1]["inlineData"]["data"],
            "AA=="
        );
        assert_eq!(
            output["contents"][1]["parts"][0]["functionCall"]["args"]["q"],
            "x"
        );
        assert_eq!(
            output["contents"][2]["parts"][0]["functionResponse"]["name"],
            "lookup"
        );
        assert_eq!(output["generationConfig"]["maxOutputTokens"], 128);
        assert_eq!(
            output["toolConfig"]["functionCallingConfig"]["allowedFunctionNames"][0],
            "lookup"
        );
    }

    #[test]
    fn chat_stream_adds_usage_option() {
        let mut c = CanonicalRequest::new("m");
        c.stream = true;
        c.stop = vec!["x".into()];
        let v = c.to_chat();
        assert_eq!(v["stream_options"]["include_usage"], true);
        assert_eq!(v["stop"][0], "x");
    }
}
