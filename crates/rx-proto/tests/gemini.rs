use rx_proto::{CanonicalRequest, CanonicalResponse, Part, Protocol, SseEvent, StreamBridge};
use serde_json::{Value, json};

fn event(value: Value) -> SseEvent {
    SseEvent::data(value.to_string())
}

#[test]
fn native_request_preserves_signatures_files_tools_and_options() {
    let value = json!({
        "model": "provider/gemini-test",
        "systemInstruction": {"parts": [{"text": "system"}]},
        "contents": [
            {"role": "user", "parts": [{"text": "look"}, {"fileData": {"mimeType": "application/pdf", "fileUri": "https://example.test/doc.pdf"}}]},
            {"role": "model", "parts": [{"functionCall": {"name": "f", "args": {"a": 1}}, "thoughtSignature": "opaque-signature"}]},
            {"role": "user", "parts": [{"functionResponse": {"name": "f", "response": {"ok": true}}}]}
        ],
        "tools": [{"functionDeclarations": [{"name": "f", "parametersJsonSchema": {"type": "object"}}]}, {"googleSearch": {}}],
        "toolConfig": {"functionCallingConfig": {"mode": "VALIDATED", "allowedFunctionNames": ["f", "g"]}},
        "generationConfig": {"responseMimeType": "application/json", "responseJsonSchema": {"type": "object"}, "topK": 3, "thinkingConfig": {"thinkingBudget": 8192, "includeThoughts": true}},
        "safetySettings": [{"category": "HARM_CATEGORY_HATE_SPEECH", "threshold": "BLOCK_ONLY_HIGH"}],
        "cachedContent": "cachedContents/cache-1"
    });
    let canonical = CanonicalRequest::from_gemini(&value);
    let mut expected = value.clone();
    expected.as_object_mut().unwrap().remove("model");
    assert_eq!(canonical.to_gemini(), expected);
    assert!(canonical.has_gemini_only_parts());
}

#[test]
fn native_metadata_follows_messages_after_context_trimming() {
    let mut request = CanonicalRequest::from_gemini(&json!({"contents": [
        {"role": "user", "parts": [{"text": "old"}]},
        {"role": "model", "parts": [{"text": "thought", "thought": true, "thoughtSignature": "sig-2"}, {"text": "answer"}]},
        {"role": "user", "parts": [{"text": "keep"}]}
    ]}));
    request.messages.remove(0);
    if let Part::Text(text) = &mut request.messages[1].parts[0] {
        *text = "masked".into();
    }
    request.system = Some("new system".into());
    request.max_tokens = Some(50);
    let output = request.to_gemini();
    assert_eq!(
        output["contents"][0]["parts"][0]["thoughtSignature"],
        "sig-2"
    );
    assert_eq!(output["contents"][1]["parts"][0]["text"], "masked");
    assert_eq!(
        output["systemInstruction"]["parts"][0]["text"],
        "new system"
    );
    assert_eq!(output["generationConfig"]["maxOutputTokens"], 50);
    assert!(!output.to_string().contains("old"));
}

#[test]
fn idless_parallel_function_results_match_the_original_calls() {
    let request = CanonicalRequest::from_gemini(&json!({"contents": [
        {"role": "model", "parts": [{"functionCall": {"name": "f", "args": {"i": 1}}}, {"functionCall": {"name": "f", "args": {"i": 2}}}]},
        {"role": "user", "parts": [{"functionResponse": {"name": "f", "response": {"i": 1}}}, {"functionResponse": {"name": "f", "response": {"i": 2}}}]}
    ]}));
    let chat = request.to_chat();
    let calls = chat["messages"][0]["tool_calls"].as_array().unwrap();
    assert_ne!(calls[0]["id"], calls[1]["id"]);
    assert_eq!(chat["messages"][1]["tool_call_id"], calls[0]["id"]);
    assert_eq!(chat["messages"][2]["tool_call_id"], calls[1]["id"]);
    let native = request.to_gemini();
    assert!(
        native["contents"][0]["parts"][0]["functionCall"]
            .get("id")
            .is_none()
    );
}

#[test]
fn chat_function_history_carries_gemini_signature_back_upstream() {
    let value = json!({"candidates":[{"content":{"parts":[{"functionCall":{"name":"f","args":{"a":1}},"thoughtSignature":"opaque"}]},"finishReason":"STOP"}]});
    let response = CanonicalResponse::from_gemini(&value);
    assert_eq!(response.finish_reason, "tool_calls");
    let chat = response.to_chat("google/gemini-test");
    let request = CanonicalRequest::from_chat(
        &json!({"model":"gemini-test","messages":[chat["choices"][0]["message"].clone(), {"role":"tool","tool_call_id":response.tool_calls[0].id,"content":"ok"}]}),
    );
    let output = request.to_gemini();
    assert_eq!(
        output["contents"][0]["parts"][0]["thoughtSignature"],
        "opaque"
    );
    assert_eq!(
        output["contents"][1]["parts"][0]["functionResponse"]["name"],
        "f"
    );
}

#[test]
fn native_function_schema_normalizes_types_without_changing_property_names() {
    let request = CanonicalRequest::from_gemini(
        &json!({"tools":[{"functionDeclarations":[{"name":"f","parameters":{"type":"OBJECT","properties":{"type":{"type":"STRING","enum":["UPPER"]},"x":{"type":"ARRAY","items":{"type":"INTEGER"}}}}}]}]}),
    );
    assert_eq!(
        request.tools[0].parameters["properties"]["type"]["type"],
        "string"
    );
    assert_eq!(
        request.tools[0].parameters["properties"]["type"]["enum"][0],
        "UPPER"
    );
    assert_eq!(
        request.tools[0].parameters["properties"]["x"]["items"]["type"],
        "integer"
    );
    let chat = CanonicalRequest::from_chat(
        &json!({"tools":[{"type":"function","function":{"name":"f","parameters":{"type":"object","additionalProperties":false,"properties":{"type":{"type":"string"}}}}}]}),
    );
    let native = chat.to_gemini();
    assert_eq!(
        native["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"]["properties"]["type"]
            ["type"],
        "string"
    );
}

#[test]
fn native_response_keeps_media_candidates_and_grounding() {
    let value = json!({
        "responseId":"g1","modelVersion":"upstream-model",
        "candidates":[
            {"index":0,"content":{"parts":[{"inlineData":{"mimeType":"image/png","data":"AA=="}},{"text":"one","thoughtSignature":"opaque"}]},"finishReason":"STOP","groundingMetadata":{"webSearchQueries":["hello"]}},
            {"index":1,"content":{"parts":[{"text":"two"}]},"finishReason":"MAX_TOKENS"}
        ],
        "usageMetadata":{"promptTokenCount":8,"candidatesTokenCount":4,"thoughtsTokenCount":2,"totalTokenCount":14}
    });
    let response = CanonicalResponse::from_gemini(&value);
    assert_eq!(response.text, "one");
    assert_eq!(response.usage.output, 6);
    assert_eq!(response.usage.totals(), 14);
    let mut expected = value;
    expected["modelVersion"] = json!("gateway-model");
    assert_eq!(response.to_gemini("gateway-model"), expected);
}

#[test]
fn normalized_output_counts_reasoning_only_once() {
    let response = CanonicalResponse::from_chat(
        &json!({"choices":[{"message":{"content":"x"}}],"usage":{"prompt_tokens":8,"completion_tokens":6,"completion_tokens_details":{"reasoning_tokens":2}}}),
    );
    let native = response.to_gemini("gemini-test");
    assert_eq!(native["usageMetadata"]["candidatesTokenCount"], 4);
    assert_eq!(native["usageMetadata"]["totalTokenCount"], 14);
}

#[test]
fn safety_block_without_candidates_is_a_filtered_completion() {
    let response = CanonicalResponse::from_gemini(
        &json!({"promptFeedback":{"blockReason":"SAFETY"},"usageMetadata":{"promptTokenCount":7}}),
    );
    assert_eq!(response.finish_reason, "content_filter");
    assert_eq!(
        response.to_chat("m")["choices"][0]["finish_reason"],
        "content_filter"
    );
    let mut bridge = StreamBridge::new(Protocol::Chat, Protocol::Gemini, "g1", "m");
    bridge.push(&event(json!({"promptFeedback":{"blockReason":"SAFETY"}})));
    let out = bridge.finish();
    assert!(out.iter().any(|e| e.data.contains("content_filter")));
}

#[test]
fn sequential_tool_chunks_do_not_merge_distinct_calls() {
    let mut bridge = StreamBridge::new(Protocol::Chat, Protocol::Gemini, "g1", "m");
    for i in 0..3 {
        bridge.push(&event(json!({"candidates":[{"content":{"parts":[{"functionCall":{"name":"f","args":{"i":i}},"thoughtSignature":format!("sig-{i}")}]}}]})));
    }
    bridge.push(&event(json!({"candidates":[{"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":4,"candidatesTokenCount":2,"thoughtsTokenCount":3}})));
    bridge.finish();
    let response = bridge.response();
    assert_eq!(response.tool_calls.len(), 3);
    assert_eq!(response.tool_calls[2].arguments, "{\"i\":2}");
    assert_eq!(
        response.tool_calls[1].thought_signature.as_deref(),
        Some("sig-1")
    );
    assert_eq!(response.finish_reason, "tool_calls");
    assert_eq!(response.usage.output, 5);
    assert_eq!(response.usage.totals(), 9);
}

#[test]
fn native_stream_is_forwarded_without_losing_or_repeating_parts() {
    let mut bridge = StreamBridge::new(Protocol::Gemini, Protocol::Gemini, "g1", "public-model");
    let chunk = json!({"modelVersion":"upstream-model","candidates":[{"index":0,"content":{"parts":[{"text":"hello","thoughtSignature":"opaque"},{"inlineData":{"mimeType":"audio/pcm","data":"AA=="}}]},"groundingMetadata":{"query":"x"},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":1,"candidatesTokenCount":1}});
    let out = bridge.push(&event(chunk.clone()));
    assert_eq!(out.len(), 1);
    let mut expected = chunk;
    expected["modelVersion"] = json!("public-model");
    assert_eq!(
        serde_json::from_str::<Value>(&out[0].data).unwrap(),
        expected
    );
    assert!(bridge.finish().is_empty());
    assert!(bridge.finish().is_empty());
}

#[test]
fn only_the_primary_candidate_enters_a_cross_protocol_stream() {
    let mut bridge = StreamBridge::new(Protocol::Messages, Protocol::Gemini, "g1", "m");
    bridge.push(&event(json!({"candidates":[{"index":1,"content":{"parts":[{"text":"ignore"}]}},{"index":0,"content":{"parts":[{"text":"keep"}]}}]})));
    bridge.finish();
    assert_eq!(bridge.response().text, "keep");
}

#[test]
fn upstream_stream_error_never_becomes_a_successful_finish() {
    for inbound in [
        Protocol::Chat,
        Protocol::Messages,
        Protocol::Responses,
        Protocol::Gemini,
    ] {
        let mut bridge = StreamBridge::new(inbound, Protocol::Gemini, "g1", "m");
        let out = bridge.push(&event(
            json!({"error":{"code":429,"message":"quota","status":"RESOURCE_EXHAUSTED"}}),
        ));
        assert!(out.iter().any(|e| e.data.contains("quota")));
        assert_eq!(bridge.error(), Some("quota"));
        assert!(bridge.finish().is_empty());
        assert!(
            bridge
                .push(&event(
                    json!({"candidates":[{"content":{"parts":[{"text":"late"}]}}]})
                ))
                .is_empty()
        );
    }
}

#[test]
fn invalid_gemini_sse_is_an_error_not_an_empty_success() {
    let mut bridge = StreamBridge::new(Protocol::Chat, Protocol::Gemini, "g1", "m");
    let out = bridge.push(&SseEvent::data("{bad json"));
    assert!(out.iter().any(|e| e.data.contains("invalid JSON")));
    assert!(bridge.error().is_some());
    assert!(bridge.finish().is_empty());
}

#[test]
fn json_fallback_can_be_rendered_as_a_native_stream() {
    let response = CanonicalResponse::from_chat(
        &json!({"choices":[{"message":{"content":"fallback"},"finish_reason":"stop"}],"usage":{"prompt_tokens":2,"completion_tokens":1}}),
    );
    let mut bridge = StreamBridge::new(Protocol::Gemini, Protocol::Chat, "g1", "m");
    let out = bridge.complete(&response);
    assert!(out.iter().any(|e| e.data.contains("fallback")));
    assert!(out.iter().any(|e| e.data.contains("usageMetadata")));
    assert!(bridge.finish().is_empty());
}

#[test]
fn snake_case_native_requests_keep_configuration_and_mime_types() {
    let request = CanonicalRequest::from_gemini(&json!({
        "system_instruction":{"parts":[{"text":"sys"}]},
        "contents":[{"role":"user","parts":[{"file_data":{"mime_type":"image/webp","file_uri":"https://example.test/image"}}]}],
        "generation_config":{"max_output_tokens":40,"top_p":0.5,"thinking_config":{"thinkingBudget":10}},
        "tools":[{"function_declarations":[{"name":"f","parameters_json_schema":{"type":"object"}}]}]
    }));
    let value = request.to_gemini();
    assert_eq!(
        value["contents"][0]["parts"][0]["fileData"]["mimeType"],
        "image/webp"
    );
    assert_eq!(value["generationConfig"]["maxOutputTokens"], 40);
    assert!(value.get("generation_config").is_none());
    assert_eq!(request.system.as_deref(), Some("sys"));
}

#[test]
fn native_tool_response_scheduling_and_multimodal_parts_survive_roundtrip() {
    let value = json!({"contents": [
        {"role":"model","parts":[{"functionCall":{"id":"f1","name":"lookup","args":{}}}]},
        {"role":"user","parts":[{"functionResponse":{"id":"f1","name":"lookup","response":{"ok":true},"scheduling":"SILENT","willContinue":true}}]},
        {"role":"user","parts":[{"functionResponse":{"id":"f1","name":"lookup","response":{},"parts":[{"inlineData":{"mimeType":"image/png","data":"AA=="}}]}}]}
    ]});
    let request = CanonicalRequest::from_gemini(&value);
    assert_eq!(request.to_gemini(), value);
    assert!(request.has_gemini_only_parts());
}

#[test]
fn generated_tool_ids_are_unique_across_responses() {
    let value = json!({"candidates":[{"content":{"parts":[{"functionCall":{"name":"lookup","args":{}}}]},"finishReason":"STOP"}]});
    let first = CanonicalResponse::from_gemini(&value);
    let second = CanonicalResponse::from_gemini(&value);
    assert_ne!(first.tool_calls[0].id, second.tool_calls[0].id);
}

#[test]
fn tool_use_prompts_and_thoughts_are_included_in_normalized_usage() {
    let usage = rx_proto::gemini::usage_from_gemini(
        &json!({"promptTokenCount":10,"toolUsePromptTokenCount":4,"candidatesTokenCount":3,"thoughtsTokenCount":2,"cachedContentTokenCount":6}),
    );
    assert_eq!(usage.input, 14);
    assert_eq!(usage.output, 5);
    assert_eq!(usage.totals(), 19);
    assert_eq!(usage.cache_read, 6);
}

#[test]
fn incomplete_or_malformed_native_streams_never_end_as_successes() {
    for text in [
        "null",
        "[]",
        r#"{"other":1}"#,
        r#"{"candidates":[{"content":{"parts":[{"text":"partial"}]}}]}"#,
    ] {
        let mut bridge = StreamBridge::new(Protocol::Chat, Protocol::Gemini, "g1", "m");
        let mut out = bridge.push(&SseEvent::data(text));
        out.extend(bridge.finish());
        assert!(bridge.error().is_some(), "{text}");
        assert!(!out.iter().any(|e| e.data == "[DONE]"));
    }
}

#[test]
fn invalid_completion_shapes_do_not_pass_protocol_validation() {
    for value in [
        json!(null),
        json!([]),
        json!({}),
        json!({"candidates":[null]}),
        json!({"candidates":[{}]}),
        json!({"promptFeedback":{"blockReason":"BLOCK_REASON_UNSPECIFIED"}}),
    ] {
        assert!(
            rx_proto::response::validate_response(Protocol::Gemini, &value).is_err(),
            "{value}"
        );
    }
}
