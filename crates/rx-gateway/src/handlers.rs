//! HTTP routing: /v1/* inference and /api/* management.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::HeaderValue;
use hyper::{Method, Request, Response, StatusCode};
use serde_json::json;

use rx_core::ledger::LedgerRow;
use rx_proto::{canonical_from_chat, canonical_from_messages, canonical_from_responses, chat};

use crate::auth::{inference_authorized, management_authorized};
use crate::{
    AppState, BoxBody, error_json, full_body, json_response, record, resolve_provider_model,
    sse_forward,
};

pub async fn route(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    let path = req.uri().path().to_string();
    let method = req.method().clone();

    if method == Method::OPTIONS {
        let mut resp = Response::new(full_body(""));
        *resp.status_mut() = StatusCode::NO_CONTENT;
        add_cors(&mut resp);
        return resp;
    }

    if path == "/v1/models" && method == Method::GET {
        return list_models(req, &state);
    }
    if path == "/v1/chat/completions" && method == Method::POST {
        return chat_completions(req, state).await;
    }
    if path == "/v1/messages" && method == Method::POST {
        return messages_completions(req, state).await;
    }
    if path == "/v1/responses" && method == Method::POST {
        return responses_completions(req, state).await;
    }
    if path == "/api/health" && method == Method::GET {
        return json_response(StatusCode::OK, &json!({"ok": true}));
    }
    if path == "/api/status" && method == Method::GET {
        return api_status(req, &state);
    }
    if path == "/api/config" && method == Method::GET {
        return api_config(req, &state);
    }
    if path == "/api/providers" && method == Method::GET {
        return api_providers(req, &state);
    }
    if path == "/api/usage/summary" && method == Method::GET {
        return api_usage_summary(req, &state);
    }

    error_json(StatusCode::NOT_FOUND, "not_found", "unknown route")
}

fn add_cors(resp: &mut Response<BoxBody>) {
    resp.headers_mut()
        .insert("access-control-allow-origin", HeaderValue::from_static("*"));
    resp.headers_mut().insert(
        "access-control-allow-headers",
        HeaderValue::from_static(
            "authorization, content-type, x-api-key, x-all-in-management, anthropic-version",
        ),
    );
    resp.headers_mut().insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
}

fn list_models(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !inference_authorized(req.headers(), req.uri().query(), &cfg.server.auth_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid gateway key",
        );
    }
    let mut data = Vec::new();
    for p in cfg.providers.iter().filter(|p| p.enabled) {
        for m in &p.models {
            data.push(json!({
                "id": format!("{}/{}", p.id, m),
                "object": "model",
                "created": 1704067200i64,
                "owned_by": p.id,
            }));
        }
    }
    if cfg.routing.groups_enabled {
        for g in &cfg.groups {
            data.push(json!({
                "id": format!("group/{}", g.id),
                "object": "model",
                "created": 1704067200i64,
                "owned_by": "group",
            }));
        }
    }
    let mut resp = json_response(StatusCode::OK, &json!({"object": "list", "data": data}));
    add_cors(&mut resp);
    resp
}

async fn read_body(req: Request<Incoming>, max: usize) -> Result<Bytes, Response<BoxBody>> {
    let collected = req.into_body().collect().await;
    let bytes = match collected {
        Ok(c) => c.to_bytes(),
        Err(e) => {
            return Err(error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("body read failed: {e}"),
            ));
        }
    };
    if bytes.len() > max {
        return Err(error_json(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "request body too large",
        ));
    }
    Ok(bytes)
}

/// Common pipeline for the three inbound protocols.
async fn inference(
    req: Request<Incoming>,
    state: Arc<AppState>,
    inbound: Inbound,
) -> Response<BoxBody> {
    let cfg = state.config();
    if !inference_authorized(req.headers(), req.uri().query(), &cfg.server.auth_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid gateway key",
        );
    }
    let body = match read_body(req, cfg.guard.max_body_bytes.max(1024)).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("invalid json body: {e}"),
            );
        }
    };

    let mut canonical = match inbound {
        Inbound::Chat => canonical_from_chat(&value),
        Inbound::Messages => canonical_from_messages(&value),
        Inbound::Responses => canonical_from_responses(&value),
    };

    // privacy masking on outbound text
    if cfg.privacy.enabled {
        if let Some(sys) = canonical.system.take() {
            canonical.system = Some(rx_core::privacy::mask_text(&sys, &cfg.privacy).text);
        }
        for m in &mut canonical.messages {
            m.content = rx_core::privacy::mask_text(&m.content, &cfg.privacy).text;
        }
    }

    let requested_model = canonical.model.clone();
    let (provider_id, model) = match resolve_provider_model(&state, &requested_model) {
        Ok(v) => v,
        Err(msg) => {
            return error_json(StatusCode::BAD_REQUEST, "invalid_request_error", &msg);
        }
    };

    let provider = match cfg
        .providers
        .iter()
        .find(|p| p.id == provider_id && p.enabled)
    {
        Some(p) => p.clone(),
        None => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("provider is disabled or unknown: {provider_id}"),
            );
        }
    };

    let key = match rx_providers::first_enabled_key(&provider) {
        Some(k) => k.to_string(),
        None => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("no available API key for provider: {provider_id}"),
            );
        }
    };

    let protocol = rx_providers::UpstreamProtocol::parse(&provider.protocol);
    let url = rx_providers::upstream_url(&provider, protocol);
    let headers = rx_providers::auth_headers(&provider, protocol, &key);

    canonical.model = model.clone();
    let upstream_body = match protocol {
        rx_providers::UpstreamProtocol::Chat => canonical.to_chat(),
        rx_providers::UpstreamProtocol::Responses => canonical.to_responses(),
        rx_providers::UpstreamProtocol::Anthropic => canonical.to_messages(),
    };

    let started = Instant::now();
    let mut builder = state
        .client
        .post(&url)
        .timeout(std::time::Duration::from_secs(
            cfg.guard.request_timeout_seconds.max(5),
        ))
        .json(&upstream_body);
    for (k, v) in &headers {
        builder = builder.header(k, v);
    }

    let resp = match builder.send().await {
        Ok(r) => r,
        Err(e) => {
            state.requests.fetch_add(1, Ordering::Relaxed);
            record(
                &state,
                &LedgerRow {
                    ts: chrono::Utc::now().timestamp(),
                    prov: provider_id.clone(),
                    model: model.clone(),
                    req: requested_model.clone(),
                    st: 502,
                    failure_kind: "network".into(),
                    ms: started.elapsed().as_millis() as u64,
                    ..Default::default()
                },
            );
            return error_json(
                StatusCode::BAD_GATEWAY,
                "gateway_error",
                &format!("upstream request failed: {e}"),
            );
        }
    };

    let status = resp.status();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let is_sse = content_type.contains("text/event-stream");

    if is_sse {
        state.requests.fetch_add(1, Ordering::Relaxed);
        record(
            &state,
            &LedgerRow {
                ts: chrono::Utc::now().timestamp(),
                prov: provider_id.clone(),
                model: model.clone(),
                req: requested_model.clone(),
                st: status.as_u16(),
                ms: started.elapsed().as_millis() as u64,
                ..Default::default()
            },
        );
        let mut out = Response::new(sse_forward::stream_body(resp));
        *out.status_mut() = status;
        out.headers_mut().insert(
            hyper::header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        out.headers_mut().insert(
            hyper::header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        );
        add_cors(&mut out);
        return out;
    }

    let body = match sse_forward::collect_limited(resp, 32 * 1024 * 1024).await {
        Ok(b) => b,
        Err(e) => {
            return error_json(StatusCode::BAD_GATEWAY, "gateway_error", &e);
        }
    };
    state.requests.fetch_add(1, Ordering::Relaxed);
    record(
        &state,
        &LedgerRow {
            ts: chrono::Utc::now().timestamp(),
            prov: provider_id.clone(),
            model: model.clone(),
            req: requested_model.clone(),
            st: status.as_u16(),
            ms: started.elapsed().as_millis() as u64,
            ..Default::default()
        },
    );
    let mut out = Response::new(full_body(body));
    *out.status_mut() = status;
    out.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    add_cors(&mut out);
    out
}

enum Inbound {
    Chat,
    Messages,
    Responses,
}

async fn chat_completions(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    inference(req, state, Inbound::Chat).await
}

async fn messages_completions(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    inference(req, state, Inbound::Messages).await
}

async fn responses_completions(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    inference(req, state, Inbound::Responses).await
}

fn api_status(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let body = json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "port": cfg.server.port,
        "host": cfg.server.host,
        "requests": state.requests.load(Ordering::Relaxed),
        "tokens": state.tokens.load(Ordering::Relaxed),
        "providers": cfg.providers.len(),
        "uptimeSeconds": chrono::Utc::now().timestamp() - state.started_at,
    });
    let mut resp = json_response(StatusCode::OK, &body);
    add_cors(&mut resp);
    resp
}

fn api_config(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let mut v = serde_json::to_value(&cfg).unwrap_or_else(|_| json!({}));
    if let Some(server) = v.get_mut("server").and_then(|s| s.as_object_mut()) {
        server.remove("authKey");
        server.remove("managementKey");
    }
    let mut resp = json_response(StatusCode::OK, &v);
    add_cors(&mut resp);
    resp
}

fn api_providers(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let list: Vec<serde_json::Value> = cfg
        .providers
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "kind": p.kind,
                "status": p.status,
                "enabled": p.enabled,
                "models": p.models.len(),
                "accounts": p.accounts.len(),
                "keys": p.keys.len(),
            })
        })
        .collect();
    let mut resp = json_response(StatusCode::OK, &json!({"providers": list}));
    add_cors(&mut resp);
    resp
}

fn api_usage_summary(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let rows = rx_core::ledger::read_rows(&state.store.ledger_dir()).unwrap_or_default();
    let s = rx_core::ledger::summarize(&rows);
    let mut resp = json_response(
        StatusCode::OK,
        &serde_json::to_value(s).unwrap_or_else(|_| json!({})),
    );
    add_cors(&mut resp);
    resp
}

// keep the chat module referenced for future response translation
#[allow(dead_code)]
fn _chat_helpers() -> serde_json::Value {
    chat::response("id", "m", "", "stop")
}
