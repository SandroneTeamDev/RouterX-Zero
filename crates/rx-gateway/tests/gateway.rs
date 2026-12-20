use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use rx_core::config::{Config, KeyConfig, ProviderConfig, RouteGroup};
use rx_core::storage::Store;
use rx_gateway::AppState;

async fn mock_upstream(req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = req.uri().path().to_string();
    let auth = req
        .headers()
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = req.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if auth == "Bearer bad" {
        return Ok(json_resp(401, &json!({"error": {"message": "bad key"}})));
    }
    let stream = v.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let model = v
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("m")
        .to_string();
    if path.ends_with("/chat/completions") {
        if stream {
            let sse = format!(
                "data: {{\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"{model}\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"Hello\"}}}}]}}\n\ndata: {{\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"{model}\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\" world\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: {{\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"{model}\",\"choices\":[],\"usage\":{{\"prompt_tokens\":5,\"completion_tokens\":2,\"total_tokens\":7}}}}\n\ndata: [DONE]\n\n"
            );
            return Ok(sse_resp(sse));
        }
        return Ok(json_resp(
            200,
            &json!({
                "id": "c1",
                "object": "chat.completion",
                "model": model,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": "Hello from mock"}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
            }),
        ));
    }
    if path.ends_with("/messages") {
        return Ok(json_resp(
            200,
            &json!({
                "id": "m1",
                "type": "message",
                "role": "assistant",
                "model": model,
                "content": [{"type": "text", "text": "Hi there"}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 3, "output_tokens": 2}
            }),
        ));
    }
    Ok(json_resp(404, &json!({"error": {"message": "not found"}})))
}

fn json_resp(code: u16, v: &Value) -> Response<Full<Bytes>> {
    let body = serde_json::to_vec(v).unwrap();
    let mut r = Response::new(Full::new(Bytes::from(body)));
    *r.status_mut() = hyper::StatusCode::from_u16(code).unwrap();
    r.headers_mut()
        .insert("content-type", "application/json".parse().unwrap());
    r
}

fn sse_resp(text: String) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(Bytes::from(text)));
    *r.status_mut() = hyper::StatusCode::OK;
    r.headers_mut()
        .insert("content-type", "text/event-stream".parse().unwrap());
    r
}

async fn start_mock() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let io = TokioIo::new(stream);
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service_fn(mock_upstream))
                    .await;
            });
        }
    });
    format!("http://{addr}/v1")
}

fn provider(id: &str, base: &str, protocol: &str, key: &str) -> ProviderConfig {
    ProviderConfig {
        id: id.into(),
        name: id.into(),
        provider_type: "custom-api".into(),
        kind: "custom".into(),
        status: "custom".into(),
        enabled: true,
        base_url: base.into(),
        protocol: protocol.into(),
        auth_mode: "bearer".into(),
        keys: vec![KeyConfig {
            id: "k1".into(),
            label: "main".into(),
            value: key.into(),
            enabled: true,
        }],
        models: vec!["gpt-test".into()],
        ..Default::default()
    }
}

struct Harness {
    base: String,
    state: Arc<AppState>,
    dir: std::path::PathBuf,
    key: String,
    mgmt: String,
}

async fn start_gateway(cfg: Config) -> Harness {
    let dir = std::env::temp_dir().join(format!("rx-gw-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::new(&dir);
    store.save(&cfg).unwrap();
    let key = cfg.server.auth_key.clone();
    let mgmt = cfg.server.management_key.clone();
    let state = AppState::new(Store::new(&dir), cfg);
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let _ = rx_gateway::serve(st, addr).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    Harness {
        base: format!("http://{addr}"),
        state,
        dir,
        key,
        mgmt,
    }
}

fn base_config() -> Config {
    let mut cfg = Config::default();
    cfg.server.auth_key = "rx-test-key".into();
    cfg.server.management_key = "rxm-test-key".into();
    cfg
}

#[tokio::test]
async fn chat_roundtrip_and_ledger() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("mock", &upstream, "chat", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let resp: Value = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "mock/gpt-test", "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resp["choices"][0]["message"]["content"], "Hello from mock");
    assert_eq!(resp["usage"]["total_tokens"], 7);
    let rows = rx_core::ledger::read_rows(&h.state.store.ledger_dir()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].input, 5);
    assert_eq!(rows[0].st, 200);
    assert_eq!(rows[0].req, "mock/gpt-test");
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn chat_stream_translates_and_records_usage() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("mock", &upstream, "chat", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let text = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "mock/gpt-test", "stream": true, "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(text.contains("Hello"));
    assert!(text.contains(" world"));
    assert!(text.contains("[DONE]"));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let rows = rx_core::ledger::read_rows(&h.state.store.ledger_dir()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].input, 5);
    assert_eq!(rows[0].out, 2);
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn messages_and_responses_inbound_translate() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("mock", &upstream, "chat", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let msg: Value = client
        .post(format!("{}/v1/messages", h.base))
        .header("x-api-key", &h.key)
        .json(&json!({"model": "mock/gpt-test", "max_tokens": 32, "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(msg["type"], "message");
    assert_eq!(msg["content"][0]["text"], "Hello from mock");
    let resp: Value = client
        .post(format!("{}/v1/responses", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "mock/gpt-test", "input": "hi"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resp["object"], "response");
    assert_eq!(resp["output"][0]["content"][0]["text"], "Hello from mock");
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn anthropic_upstream_from_chat_inbound() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("anth", &upstream, "anthropic", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let resp: Value = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "anth/gpt-test", "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resp["choices"][0]["message"]["content"], "Hi there");
    assert_eq!(resp["usage"]["prompt_tokens"], 3);
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn auth_and_error_paths() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("mock", &upstream, "chat", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let r = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth("wrong")
        .json(&json!({"model": "mock/gpt-test", "messages": []}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);
    let r = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "nope/none", "messages": []}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 400);
    let r = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .header("content-type", "application/json")
        .body("{oops")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 400);
    let models: Value = client
        .get(format!("{}/v1/models", h.base))
        .bearer_auth(&h.key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(models["data"][0]["id"], "mock/gpt-test");
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn group_failover_skips_bad_key() {
    let upstream = start_mock().await;
    let mut cfg = base_config();
    cfg.providers
        .push(provider("bad", &upstream, "chat", "bad"));
    cfg.providers
        .push(provider("good", &upstream, "chat", "sk-ok"));
    cfg.routing.groups_enabled = true;
    cfg.groups.push(RouteGroup {
        id: "g1".into(),
        name: "g1".into(),
        strategy: "order".into(),
        targets: vec!["bad/gpt-test".into(), "good/gpt-test".into()],
        pick: None,
    });
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let resp: Value = client
        .post(format!("{}/v1/chat/completions", h.base))
        .bearer_auth(&h.key)
        .json(&json!({"model": "group/g1", "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resp["choices"][0]["message"]["content"], "Hello from mock");
    assert!(h.state.cooling("bad/k1"));
    let _ = std::fs::remove_dir_all(&h.dir);
}

#[tokio::test]
async fn management_api_requires_key() {
    let mut cfg = base_config();
    cfg.providers
        .push(provider("mock", "http://127.0.0.1:1/v1", "chat", "sk-ok"));
    let h = start_gateway(cfg).await;
    let client = reqwest::Client::new();
    let r = client
        .get(format!("{}/api/status", h.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);
    let v: Value = client
        .get(format!("{}/api/status", h.base))
        .bearer_auth(&h.mgmt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["ok"], true);
    let v: Value = client
        .get(format!("{}/api/config", h.base))
        .bearer_auth(&h.mgmt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["server"].get("authKey").is_none());
    let _ = std::fs::remove_dir_all(&h.dir);
}
