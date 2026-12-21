use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rx_core::config::{Config, KeyConfig, ProviderConfig, RouteGroup};
use rx_core::storage::Store;
use rx_gateway::AppState;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

type Body = http_body_util::combinators::BoxBody<Bytes, Infallible>;

#[derive(Clone)]
struct Seen {
    path: String,
    query: String,
    authorization: String,
    api_key: String,
    body: Value,
}

struct Mock {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    task: JoinHandle<()>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn json_reply(code: u16, value: Value) -> Response<Body> {
    let mut response =
        Response::new(Full::new(Bytes::from(serde_json::to_vec(&value).unwrap())).boxed());
    *response.status_mut() = code.try_into().unwrap();
    response
        .headers_mut()
        .insert("content-type", "application/json".parse().unwrap());
    response
}

fn sse_reply(events: Vec<Value>) -> Response<Body> {
    let wire: Vec<u8> = events
        .iter()
        .flat_map(|event| format!("data: {event}\r\n\r\n").into_bytes())
        .collect();
    let frames: Vec<Result<Frame<Bytes>, Infallible>> = wire
        .chunks(3)
        .map(|chunk| Ok(Frame::data(Bytes::copy_from_slice(chunk))))
        .collect();
    let mut response = Response::new(BodyExt::boxed(StreamBody::new(futures_util::stream::iter(
        frames,
    ))));
    response
        .headers_mut()
        .insert("content-type", "text/event-stream".parse().unwrap());
    response
}

async fn mock_reply(
    request: Request<Incoming>,
    seen: Arc<Mutex<Vec<Seen>>>,
) -> Result<Response<Body>, Infallible> {
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or("").to_string();
    let authorization = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let api_key = request
        .headers()
        .get("x-goog-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    seen.lock().unwrap().push(Seen {
        path: path.clone(),
        query,
        authorization,
        api_key: api_key.clone(),
        body: body.clone(),
    });
    if api_key == "limited" {
        return Ok(json_reply(
            429,
            json!({"error":{"code":429,"message":"quota exhausted","status":"RESOURCE_EXHAUSTED","details":[{"retryDelay":"30s"}]}}),
        ));
    }
    if path.ends_with("/chat/completions")
        || path.ends_with("/messages")
        || path.ends_with("/responses")
    {
        let mut canonical = rx_proto::CanonicalResponse {
            id: "c1".into(),
            text: "Hello 世界".into(),
            usage: rx_proto::Usage {
                input: 5,
                output: 3,
                ..Default::default()
            },
            finish_reason: "stop".into(),
            ..Default::default()
        };
        if body["model"] == "tools" {
            canonical.text.clear();
            canonical.tool_calls.push(rx_proto::ToolCall {
                id: "f1".into(),
                name: "lookup".into(),
                arguments: r#"{"q":1}"#.into(),
                ..Default::default()
            });
            canonical.finish_reason = "tool_calls".into();
        }
        let protocol = if path.ends_with("/messages") {
            rx_proto::Protocol::Messages
        } else if path.ends_with("/responses") {
            rx_proto::Protocol::Responses
        } else {
            rx_proto::Protocol::Chat
        };
        return Ok(json_reply(
            200,
            canonical.to_protocol(protocol, body["model"].as_str().unwrap_or("m")),
        ));
    }
    if path.contains("/invalid:") {
        return Ok(json_reply(200, json!({"unexpected":"body"})));
    }
    if path.contains("/error200:") {
        return Ok(json_reply(
            200,
            json!({"error":{"message":"application error"}}),
        ));
    }
    if path.contains("/stream-error:") {
        return Ok(sse_reply(vec![
            json!({"candidates":[{"content":{"parts":[{"text":"partial"}]}}]}),
            json!({"error":{"code":429,"message":"quota during streaming","status":"RESOURCE_EXHAUSTED"}}),
        ]));
    }
    if path.contains("/truncated:") {
        return Ok(sse_reply(vec![
            json!({"candidates":[{"content":{"parts":[{"text":"partial"}]}}]}),
        ]));
    }
    if path.contains("/safety:") {
        return Ok(json_reply(
            200,
            json!({"promptFeedback":{"blockReason":"SAFETY"},"usageMetadata":{"promptTokenCount":5}}),
        ));
    }
    if path.contains(":streamGenerateContent") && !path.contains("/json-only:") {
        let mut events = vec![
            json!({"candidates":[{"index":0,"content":{"role":"model","parts":[{"text":"Hello 世界"}]}}],"modelVersion":"actual-model"}),
        ];
        if path.contains("/tools:") {
            events.push(json!({"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"name":"lookup","args":{"q":1}},"thoughtSignature":"opaque-1"}]}}]}));
            events.push(json!({"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"name":"lookup","args":{"q":2}},"thoughtSignature":"opaque-2"}]}}]}));
        }
        if path.contains("/media:") {
            events.push(json!({"candidates":[{"content":{"role":"model","parts":[{"inlineData":{"mimeType":"image/png","data":"AA=="},"thoughtSignature":"opaque-media"}]},"groundingMetadata":{"query":"keep"}}]}));
        }
        events.push(json!({"candidates":[{"index":0,"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":3,"thoughtsTokenCount":2,"cachedContentTokenCount":1,"totalTokenCount":10},"modelVersion":"actual-model"}));
        return Ok(sse_reply(events));
    }
    let mut parts = vec![json!({"text":"Hello 世界"})];
    if path.contains("/tools:") {
        parts.push(
            json!({"functionCall":{"name":"lookup","args":{"q":1}},"thoughtSignature":"opaque-1"}),
        );
    }
    if path.contains("/media:") {
        parts.push(json!({"inlineData":{"mimeType":"image/png","data":"AA=="},"thoughtSignature":"opaque-media"}));
    }
    Ok(json_reply(
        200,
        json!({
            "responseId":"g1","modelVersion":"actual-model",
            "candidates":[{"index":0,"content":{"role":"model","parts":parts},"finishReason":"STOP","groundingMetadata":{"query":"keep"}}],
            "usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":3,"thoughtsTokenCount":2,"cachedContentTokenCount":1,"totalTokenCount":10}
        }),
    ))
}

async fn start_mock() -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&seen);
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let captured = Arc::clone(&captured);
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(
                        TokioIo::new(stream),
                        service_fn(move |r| mock_reply(r, Arc::clone(&captured))),
                    )
                    .await;
            });
        }
    });
    Mock {
        base: format!("http://{address}/v1beta"),
        seen,
        task,
    }
}

struct Gateway {
    base: String,
    state: Arc<AppState>,
    dir: PathBuf,
    task: JoinHandle<()>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn provider(mock: &Mock, protocol: &str, model: &str) -> ProviderConfig {
    ProviderConfig {
        id: "test".into(),
        enabled: true,
        base_url: mock.base.clone(),
        protocol: protocol.into(),
        auth_mode: "auto".into(),
        models: vec![model.into()],
        keys: vec![KeyConfig {
            id: "k1".into(),
            enabled: true,
            value: "upstream-key".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn config(provider: ProviderConfig) -> Config {
    let mut config = Config::default();
    config.server.auth_key = "gateway-key".into();
    config.providers.push(provider);
    config
}

async fn start_gateway(config: Config) -> Gateway {
    let dir = std::env::temp_dir().join(format!("rx-gemini-gateway-{}", uuid::Uuid::new_v4()));
    let store = Store::new(&dir);
    store.save(&config).unwrap();
    let state = AppState::new(store, config);
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = probe.local_addr().unwrap();
    drop(probe);
    let server_state = Arc::clone(&state);
    let task = tokio::spawn(async move {
        let _ = rx_gateway::serve(server_state, address).await;
    });
    let base = format!("http://{address}");
    let client = reqwest::Client::new();
    for _ in 0..100 {
        if client
            .get(format!("{base}/api/health"))
            .send()
            .await
            .is_ok()
        {
            return Gateway {
                base,
                state,
                dir,
                task,
            };
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("gateway did not start");
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap()
}

async fn rows(gateway: &Gateway, count: usize) -> Vec<rx_core::ledger::LedgerRow> {
    for _ in 0..100 {
        let rows = rx_core::ledger::read_rows(&gateway.state.store.ledger_dir()).unwrap();
        if rows.len() >= count {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("ledger was not written");
}

fn content() -> Value {
    json!({"contents":[{"role":"user","parts":[{"text":"hi"}]}]})
}

#[tokio::test]
async fn gemini_upstream_from_each_inbound_protocol() {
    let mock = start_mock().await;
    let gateway = start_gateway(config(provider(&mock, "gemini", "text"))).await;
    for (endpoint, body, text_pointer) in [
        (
            "/v1/chat/completions",
            json!({"model":"test/text","messages":[{"role":"system","content":"sys"},{"role":"user","content":"hi"}],"max_tokens":64}),
            "/choices/0/message/content",
        ),
        (
            "/v1/messages",
            json!({"model":"test/text","messages":[{"role":"user","content":"hi"}],"max_tokens":64}),
            "/content/0/text",
        ),
        (
            "/v1/responses",
            json!({"model":"test/text","input":"hi","max_output_tokens":64}),
            "/output/0/content/0/text",
        ),
    ] {
        let response = client()
            .post(format!("{}{endpoint}", gateway.base))
            .bearer_auth("gateway-key")
            .json(&body)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        let value: Value = response.json().await.unwrap();
        assert_eq!(value.pointer(text_pointer).unwrap(), "Hello 世界");
    }
    {
        let seen = mock.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for request in seen.iter() {
            assert_eq!(request.path, "/v1beta/models/text:generateContent");
            assert_eq!(request.api_key, "upstream-key");
            assert!(request.authorization.is_empty());
            assert!(request.body.get("model").is_none());
            assert_eq!(request.body["generationConfig"]["maxOutputTokens"], 64);
        }
    }
    let ledger = rows(&gateway, 3).await;
    assert!(
        ledger
            .iter()
            .all(|r| r.input == 5 && r.out == 5 && r.reas == 2 && r.cr == 1)
    );
}

#[tokio::test]
async fn native_inbound_to_other_upstream_protocols() {
    let mock = start_mock().await;
    for protocol in ["chat", "anthropic", "responses"] {
        let gateway = start_gateway(config(provider(&mock, protocol, "text"))).await;
        let mut body = content();
        body["model"] = json!("ignored/body-model");
        body["generationConfig"] = json!({"maxOutputTokens":37,"temperature":0.2});
        let response = client()
            .post(format!(
                "{}/v1beta/models/test%2Ftext:generateContent?key=gateway-key",
                gateway.base
            ))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        let value: Value = response.json().await.unwrap();
        assert_eq!(
            value["candidates"][0]["content"]["parts"][0]["text"],
            "Hello 世界"
        );
        assert_eq!(value["modelVersion"], "test/text");
        assert_eq!(value["usageMetadata"]["totalTokenCount"], 8);
    }
}

#[tokio::test]
async fn native_requests_keep_options_and_apply_privacy_and_aliases() {
    let mock = start_mock().await;
    let mut p = provider(&mock, "gemini", "friendly");
    p.model_aliases.insert("friendly".into(), "text".into());
    let gateway = start_gateway(config(p)).await;
    let body = json!({
        "contents":[{"role":"user","parts":[{"text":"mail me at test@example.com"},{"fileData":{"mimeType":"application/pdf","fileUri":"https://example.test/a.pdf"}}]}],
        "tools":[{"googleSearch":{}}],"generationConfig":{"responseMimeType":"application/json","thinkingConfig":{"thinkingBudget":100}},
        "safetySettings":[{"category":"HARM_CATEGORY_HATE_SPEECH","threshold":"BLOCK_ONLY_HIGH"}]
    });
    let response = client()
        .post(format!(
            "{}/v1beta/models/test/friendly:generateContent",
            gateway.base
        ))
        .header("x-goog-api-key", "gateway-key")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let value: Value = response.json().await.unwrap();
    assert_eq!(value["modelVersion"], "test/friendly");
    assert_eq!(value["candidates"][0]["groundingMetadata"]["query"], "keep");
    let seen = mock.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1beta/models/text:generateContent");
    assert_eq!(
        seen[0].body["contents"][0]["parts"][0]["text"],
        "mail me at [EMAIL]"
    );
    assert_eq!(
        seen[0].body["contents"][0]["parts"][1],
        body["contents"][0]["parts"][1]
    );
    assert_eq!(seen[0].body["tools"], body["tools"]);
    assert_eq!(seen[0].body["generationConfig"], body["generationConfig"]);
    assert_eq!(seen[0].body["safetySettings"], body["safetySettings"]);
}

#[tokio::test]
async fn gemini_sse_to_each_protocol_records_reasoning_and_tools() {
    let mock = start_mock().await;
    let gateway = start_gateway(config(provider(&mock, "gemini", "tools"))).await;
    for (endpoint, body, marker) in [
        (
            "/v1/chat/completions",
            json!({"model":"test/tools","messages":[{"role":"user","content":"hi"}],"stream":true}),
            "[DONE]",
        ),
        (
            "/v1/messages",
            json!({"model":"test/tools","messages":[{"role":"user","content":"hi"}],"max_tokens":64,"stream":true}),
            "message_stop",
        ),
        (
            "/v1/responses",
            json!({"model":"test/tools","input":"hi","stream":true}),
            "response.completed",
        ),
    ] {
        let response = client()
            .post(format!("{}{endpoint}", gateway.base))
            .bearer_auth("gateway-key")
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.headers()["content-type"],
            "text/event-stream; charset=utf-8"
        );
        let text = response.text().await.unwrap();
        assert!(text.contains("Hello 世界"), "{text}");
        assert!(text.contains("lookup"), "{text}");
        assert!(text.contains(marker), "{text}");
        if endpoint != "/v1/messages" {
            assert!(text.contains("opaque-1"));
            assert!(text.contains("opaque-2"));
        } else {
            assert!(text.contains("\"input_tokens\":5"));
        }
    }
    let ledger = rows(&gateway, 3).await;
    assert!(
        ledger
            .iter()
            .all(|r| r.st == 200 && r.out == 5 && r.reas == 2)
    );
    assert_eq!(gateway.state.tokens.load(Ordering::Relaxed), 30);
    assert!(
        mock.seen
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.query == "alt=sse")
    );
}

#[tokio::test]
async fn native_sse_preserves_media_signatures_and_metadata() {
    let mock = start_mock().await;
    let gateway = start_gateway(config(provider(&mock, "gemini", "media"))).await;
    let response = client()
        .post(format!(
            "{}/v1beta/models/test/media:streamGenerateContent?alt=sse&key=gateway-key",
            gateway.base
        ))
        .json(&content())
        .send()
        .await
        .unwrap();
    let wire = response.text().await.unwrap();
    assert_eq!(wire.matches("Hello 世界").count(), 1);
    assert!(wire.contains("opaque-media"));
    assert!(wire.contains("inlineData"));
    assert!(wire.contains("groundingMetadata"));
    assert!(!wire.contains("[DONE]"));
    assert_eq!(wire.matches("finishReason").count(), 1);
    let ledger = rows(&gateway, 1).await;
    assert_eq!(ledger[0].st, 200);
    assert_eq!(ledger[0].out, 5);
}

#[tokio::test]
async fn non_streaming_upstream_can_complete_a_streaming_request() {
    let mock = start_mock().await;
    for (protocol, model) in [("chat", "tools"), ("gemini", "json-only")] {
        let gateway = start_gateway(config(provider(&mock, protocol, model))).await;
        let response = client()
            .post(format!(
                "{}/v1beta/models/test/{model}:streamGenerateContent?alt=sse",
                gateway.base
            ))
            .header("x-goog-api-key", "gateway-key")
            .json(&content())
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        assert!(
            response.headers()["content-type"]
                .to_str()
                .unwrap()
                .contains("text/event-stream")
        );
        let wire = response.text().await.unwrap();
        assert!(wire.contains("finishReason"), "{wire}");
        assert!(wire.contains("usageMetadata"), "{wire}");
        if protocol == "chat" {
            assert!(wire.contains("functionCall"));
        }
    }
}

#[tokio::test]
async fn native_models_auth_errors_and_cors() {
    let mock = start_mock().await;
    let mut cfg = config(provider(&mock, "gemini", "text"));
    cfg.providers[0]
        .model_aliases
        .insert("alias".into(), "text".into());
    cfg.routing.groups_enabled = true;
    cfg.groups.push(RouteGroup {
        id: "g1".into(),
        name: "g1".into(),
        strategy: "order".into(),
        targets: vec!["test/text".into()],
        pick: None,
    });
    let gateway = start_gateway(cfg).await;
    let response = client()
        .get(format!("{}/v1beta/models", gateway.base))
        .header("x-goog-api-key", "wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 401);
    let error: Value = response.json().await.unwrap();
    assert_eq!(error["error"]["status"], "UNAUTHENTICATED");
    for version in ["v1beta", "v1alpha"] {
        let response: Value = client()
            .get(format!(
                "{}/{version}/models?key=gateway%2Dkey",
                gateway.base
            ))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let names: Vec<&str> = response["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"models/test/text"));
        assert!(names.contains(&"models/test/alias"));
        assert!(names.contains(&"models/group/g1"));
        let model: Value = client()
            .get(format!("{}/{version}/models/group%2Fg1", gateway.base))
            .bearer_auth("gateway-key")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(model["name"], "models/group/g1");
    }
    let response = client()
        .request(
            reqwest::Method::OPTIONS,
            format!("{}/v1beta/models/test/text:generateContent", gateway.base),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 204);
    assert!(
        response.headers()["access-control-allow-headers"]
            .to_str()
            .unwrap()
            .contains("x-goog-api-key")
    );
}

#[tokio::test]
async fn invalid_native_bodies_do_not_panic_or_reach_upstream() {
    let mock = start_mock().await;
    let gateway = start_gateway(config(provider(&mock, "gemini", "text"))).await;
    for body in [
        "null",
        "[]",
        "5",
        "true",
        "{}",
        r#"{"contents":[]}"#,
        r#"{"contents":[{"parts":[]}] }"#,
        "{oops",
    ] {
        let response = client()
            .post(format!(
                "{}/v1beta/models/test/text:generateContent",
                gateway.base
            ))
            .bearer_auth("gateway-key")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 400, "{body}");
        let value: Value = response.json().await.unwrap();
        assert_eq!(value["error"]["status"], "INVALID_ARGUMENT");
    }
    assert!(mock.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn native_errors_preserve_google_status_and_details() {
    let mock = start_mock().await;
    let mut p = provider(&mock, "gemini", "text");
    p.keys[0].value = "limited".into();
    let gateway = start_gateway(config(p)).await;
    let response = client()
        .post(format!(
            "{}/v1beta/models/test/text:generateContent",
            gateway.base
        ))
        .header("x-goog-api-key", "gateway-key")
        .json(&content())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 429);
    let value: Value = response.json().await.unwrap();
    assert_eq!(value["error"]["status"], "RESOURCE_EXHAUSTED");
    assert_eq!(value["error"]["message"], "quota exhausted");
    assert_eq!(value["error"]["details"][0]["retryDelay"], "30s");
    assert!(gateway.state.cooling("test/k1"));
}

#[tokio::test]
async fn invalid_upstream_completions_are_failures_not_empty_successes() {
    let mock = start_mock().await;
    for model in ["invalid", "error200"] {
        let gateway = start_gateway(config(provider(&mock, "gemini", model))).await;
        let response = client().post(format!("{}/v1/chat/completions",gateway.base)).bearer_auth("gateway-key").json(&json!({"model":format!("test/{model}"),"messages":[{"role":"user","content":"hi"}]})).send().await.unwrap();
        assert_eq!(response.status().as_u16(), 502);
        assert_eq!(rows(&gateway, 1).await[0].st, 502);
    }
}

#[tokio::test]
async fn stream_errors_and_truncation_are_recorded_as_failures() {
    let mock = start_mock().await;
    for model in ["stream-error", "truncated"] {
        let gateway = start_gateway(config(provider(&mock, "gemini", model))).await;
        let response = client().post(format!("{}/v1/chat/completions",gateway.base)).bearer_auth("gateway-key").json(&json!({"model":format!("test/{model}"),"stream":true,"messages":[{"role":"user","content":"hi"}]})).send().await.unwrap();
        let wire = response.text().await.unwrap();
        assert!(wire.contains("error"), "{wire}");
        assert!(!wire.contains("[DONE]"), "{wire}");
        let ledger = rows(&gateway, 1).await;
        assert_eq!(ledger[0].st, 502);
        assert_eq!(ledger[0].failure_kind, "upstream");
    }
}

#[tokio::test]
async fn native_only_parts_are_never_silently_dropped_in_conversion() {
    let mock = start_mock().await;
    let gateway = start_gateway(config(provider(&mock, "chat", "text"))).await;
    let response = client().post(format!("{}/v1beta/models/test/text:generateContent",gateway.base)).bearer_auth("gateway-key").json(&json!({"contents":[{"role":"user","parts":[{"fileData":{"mimeType":"application/pdf","fileUri":"https://example.test/file.pdf"}}]}]})).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 400);
    assert!(mock.seen.lock().unwrap().is_empty());
    let gateway = start_gateway(config(provider(&mock, "gemini", "media"))).await;
    for stream in [false, true] {
        let response = client().post(format!("{}/v1/chat/completions",gateway.base)).bearer_auth("gateway-key").json(&json!({"model":"test/media","stream":stream,"messages":[{"role":"user","content":"hi"}]})).send().await.unwrap();
        if !stream {
            assert_eq!(response.status().as_u16(), 502);
        }
        assert!(response.text().await.unwrap().contains("native Gemini"));
    }
}
