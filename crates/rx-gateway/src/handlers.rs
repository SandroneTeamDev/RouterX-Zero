use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::HeaderValue;
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Value, json};

use rx_core::ledger::LedgerRow;
use rx_core::routing::{
    ResolvedRoute, is_model_allowed, order_targets, resolve_model, split_target,
};
use rx_proto::canon::Protocol;

fn to_proto_protocol(p: rx_providers::UpstreamProtocol) -> Protocol {
    match p {
        rx_providers::UpstreamProtocol::Chat => Protocol::Chat,
        rx_providers::UpstreamProtocol::Responses => Protocol::Responses,
        rx_providers::UpstreamProtocol::Anthropic => Protocol::Messages,
    }
}
use rx_proto::response::CanonicalResponse;
use rx_proto::stream::StreamBridge;
use rx_proto::{CanonicalRequest, SseEvent, SseParser};

use crate::auth::{inference_authorized, management_authorized};
use crate::{AppState, BoxBody, error_json, full_body, json_response, record};

pub async fn route(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    let mut resp = dispatch(req, state).await;
    add_cors(&mut resp);
    resp
}

async fn dispatch(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    let path = req.uri().path().to_string();
    let method = req.method().clone();

    if method == Method::OPTIONS {
        let mut resp = Response::new(full_body(""));
        *resp.status_mut() = StatusCode::NO_CONTENT;
        return resp;
    }

    if method == Method::GET {
        if path == "/v1/models" {
            return list_models(req, &state);
        }
        if let Some(rest) = path.strip_prefix("/v1/models/") {
            return model_info(rest, req, &state);
        }
        if path == "/api/health" {
            return json_response(StatusCode::OK, &json!({"ok": true}));
        }
        if path == "/api/status" {
            return api_status(req, &state);
        }
        if path == "/api/config" {
            return api_config_get(req, &state);
        }
        if path == "/api/providers" {
            return api_providers(req, &state);
        }
        if path == "/api/usage/summary" {
            return api_usage_summary(req, &state);
        }
        if path == "/api/usage/csv" {
            return api_usage_csv(req, &state);
        }
        if let Some(rest) = path.strip_prefix("/v1/videos/") {
            return media_get(rest, req, state).await;
        }
    }

    if method == Method::POST {
        match path.as_str() {
            "/v1/chat/completions" => return inference(req, state, Protocol::Chat).await,
            "/v1/messages" => return inference(req, state, Protocol::Messages).await,
            "/v1/responses" | "/responses" => {
                return inference(req, state, Protocol::Responses).await;
            }
            "/v1/images/generations" => return media_json(req, state, "/images/generations").await,
            "/v1/images/edits" => return media_raw(req, state, "/images/edits").await,
            "/v1/videos" => return media_json(req, state, "/videos").await,
            "/api/config" => return api_config_put(req, state).await,
            _ => {}
        }
    }

    error_json(StatusCode::NOT_FOUND, "not_found", "unknown route")
}

fn add_cors(resp: &mut Response<BoxBody>) {
    resp.headers_mut()
        .insert("access-control-allow-origin", HeaderValue::from_static("*"));
    resp.headers_mut().insert(
        "access-control-allow-headers",
        HeaderValue::from_static(
            "authorization, content-type, x-api-key, x-allin-management, anthropic-version",
        ),
    );
    resp.headers_mut().insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, PUT, OPTIONS"),
    );
}

fn model_entry(p: &rx_core::config::ProviderConfig, m: &str) -> Value {
    json!({
        "id": format!("{}/{}", p.id, m),
        "object": "model",
        "created": 1704067200i64,
        "owned_by": p.id,
    })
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
            data.push(model_entry(p, m));
        }
        for m in &p.catalog_models {
            if !p.models.contains(m) {
                data.push(model_entry(p, m));
            }
        }
        for alias in p.model_aliases.keys() {
            data.push(json!({
                "id": format!("{}/{}", p.id, alias),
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
    json_response(StatusCode::OK, &json!({"object": "list", "data": data}))
}

fn model_info(id: &str, req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !inference_authorized(req.headers(), req.uri().query(), &cfg.server.auth_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid gateway key",
        );
    }
    let decoded = percent_decode(id);
    if let Some(gid) = decoded.strip_prefix("group/")
        && cfg.routing.groups_enabled
        && cfg.groups.iter().any(|g| g.id == gid)
    {
        return json_response(
            StatusCode::OK,
            &json!({
                "id": format!("group/{gid}"),
                "object": "model",
                "created": 1704067200i64,
                "owned_by": "group",
            }),
        );
    }
    let (want_provider, needle) = match decoded.split_once('/') {
        Some((p, m)) => (Some(p), m),
        None => (None, decoded.as_str()),
    };
    for p in cfg.providers.iter().filter(|p| p.enabled) {
        if let Some(want) = want_provider
            && p.id != want
        {
            continue;
        }
        if p.models.iter().any(|m| m == needle)
            || p.catalog_models.iter().any(|m| m == needle)
            || p.model_aliases.contains_key(needle)
        {
            return json_response(StatusCode::OK, &model_entry(p, needle));
        }
    }
    error_json(
        StatusCode::NOT_FOUND,
        "not_found",
        &format!("unknown model: {decoded}"),
    )
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn read_body(req: Request<Incoming>, max: usize) -> Result<Bytes, Response<BoxBody>> {
    let want = req
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok());
    if let Some(n) = want
        && n > max
    {
        return Err(error_json(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "request body too large",
        ));
    }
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

fn candidates(
    state: &AppState,
    cfg: &rx_core::config::Config,
    requested: &str,
) -> Result<Vec<(String, String)>, String> {
    match resolve_model(requested, &cfg.routing) {
        ResolvedRoute::Group(gid) => {
            if !cfg.routing.groups_enabled {
                return Err("route groups are disabled".into());
            }
            let group = cfg
                .groups
                .iter()
                .find(|g| g.id == gid)
                .ok_or_else(|| format!("unknown route group: {gid}"))?;
            let idx = state.next_route_index();
            let mut out = Vec::new();
            for t in order_targets(group, idx, &|_| 0.0) {
                if let Some((p, m)) = split_target(t) {
                    out.push((p.to_string(), m.to_string()));
                }
            }
            if out.is_empty() {
                return Err(format!("route group has no usable target: {gid}"));
            }
            Ok(out)
        }
        ResolvedRoute::Model { provider, model } => Ok(vec![(provider, model)]),
        ResolvedRoute::Bare(m) => {
            if !cfg.routing.bare_model_fallback {
                return Err(format!("model must be provider/model or group/id: {m}"));
            }
            let out: Vec<(String, String)> = cfg
                .providers
                .iter()
                .filter(|p| p.enabled)
                .filter(|p| p.models.iter().any(|x| x == &m))
                .map(|p| (p.id.clone(), m.clone()))
                .collect();
            if out.is_empty() {
                return Err(format!("no provider serves model: {m}"));
            }
            Ok(out)
        }
    }
}

fn retryable(status: u16) -> bool {
    matches!(
        status,
        401 | 403 | 408 | 409 | 429 | 500 | 502 | 503 | 504 | 529
    )
}

fn failure_kind(status: u16) -> &'static str {
    match status {
        401 | 403 => "auth",
        404 => "not_found",
        408 | 504 => "timeout",
        413 => "request",
        429 => "rate_limit",
        400 | 422 => "request",
        500..=599 => "overload",
        _ => "http",
    }
}

fn request_id() -> String {
    format!("rx_{}", uuid::Uuid::new_v4().simple())
}

fn mask_canonical(cfg: &rx_core::config::Config, canonical: &mut CanonicalRequest) {
    if !cfg.privacy.enabled {
        return;
    }
    if let Some(sys) = canonical.system.take() {
        canonical.system = Some(rx_core::privacy::mask_text(&sys, &cfg.privacy).text);
    }
    for m in &mut canonical.messages {
        for p in &mut m.parts {
            match p {
                rx_proto::Part::Text(t) | rx_proto::Part::Thinking(t) => {
                    *t = rx_core::privacy::mask_text(t, &cfg.privacy).text;
                }
                rx_proto::Part::ToolResult { content, .. } => {
                    *content = rx_core::privacy::mask_text(content, &cfg.privacy).text;
                }
                _ => {}
            }
        }
    }
}

async fn inference(
    req: Request<Incoming>,
    state: Arc<AppState>,
    inbound: Protocol,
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
    let value: Value = match serde_json::from_slice(&body) {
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
        Protocol::Chat => CanonicalRequest::from_chat(&value),
        Protocol::Messages => CanonicalRequest::from_messages(&value),
        Protocol::Responses => CanonicalRequest::from_responses(&value),
    };
    if canonical.model.is_empty() {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "model is required",
        );
    }
    rx_core::middleware::apply(&cfg.middleware, &mut canonical);
    mask_canonical(&cfg, &mut canonical);

    let requested_model = canonical.model.clone();
    if !is_model_allowed(&requested_model, &cfg.routing) {
        return error_json(
            StatusCode::FORBIDDEN,
            "invalid_request_error",
            &format!("model is not in the allow list: {requested_model}"),
        );
    }
    let _ = rx_core::guard::apply(&cfg.guard, &mut canonical);

    let cands = match candidates(&state, &cfg, &requested_model) {
        Ok(c) => c,
        Err(msg) => {
            return error_json(StatusCode::BAD_REQUEST, "invalid_request_error", &msg);
        }
    };

    let req_id = request_id();
    let started = Instant::now();
    let max_attempts = cfg.routing.failover_max_targets.max(1);
    let mut tries: u32 = 0;
    let mut last_status = 502u16;
    let mut last_message = String::from("no upstream attempt succeeded");
    let mut last_kind = "unknown".to_string();
    let mut last_provider = String::new();
    let mut last_model = String::new();
    let mut saw_credential = false;

    'outer: for (pid, model) in &cands {
        let Some(provider) = cfg.provider(pid).filter(|p| p.enabled) else {
            last_status = 400;
            last_message = format!("provider is disabled or unknown: {pid}");
            last_kind = "request".into();
            continue;
        };
        let creds = rx_providers::credentials(provider);
        if creds.is_empty() {
            last_status = 400;
            last_message = format!("no available API key for provider: {pid}");
            last_kind = "request".into();
            continue;
        }
        saw_credential = true;
        let start = (state.next_account_index() % creds.len() as u64) as usize;
        let mut ordered = creds;
        ordered.rotate_left(start);
        let resolved_model = provider
            .model_aliases
            .get(model)
            .cloned()
            .unwrap_or_else(|| model.clone());
        for (cid, secret) in ordered {
            if tries >= max_attempts {
                break 'outer;
            }
            let ck = format!("{pid}/{cid}");
            if state.cooling(&ck) {
                continue;
            }
            tries += 1;
            last_provider = pid.clone();
            last_model = model.clone();
            let target = rx_providers::build_target(provider, &secret, &cid);
            canonical.model = resolved_model.clone();
            let mut upstream_body = canonical.to_protocol(to_proto_protocol(target.protocol));
            rx_core::middleware::apply_param_override(
                &cfg.middleware.param_override.set,
                &mut upstream_body,
            );
            let mut builder = state
                .client
                .post(&target.url)
                .timeout(std::time::Duration::from_secs(
                    cfg.guard.request_timeout_seconds.max(1),
                ))
                .json(&upstream_body);
            for (k, v) in &target.headers {
                builder = builder.header(k, v);
            }
            match builder.send().await {
                Err(e) => {
                    let kind = if e.is_timeout() { "timeout" } else { "network" };
                    state.set_cooldown(&ck, 5_000);
                    last_status = if e.is_timeout() { 504 } else { 502 };
                    last_kind = kind.into();
                    last_message = format!("upstream request failed: {e}");
                    continue;
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if resp.status().is_success() {
                        state.clear_cooldown(&ck);
                        return finish_success(
                            &state,
                            resp,
                            inbound,
                            to_proto_protocol(target.protocol),
                            &requested_model,
                            pid,
                            &resolved_model,
                            &req_id,
                            started,
                            tries,
                        )
                        .await;
                    }
                    let text = match crate::sse_forward::collect_limited(resp, 256 * 1024).await {
                        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                        Err(_) => String::new(),
                    };
                    if status == 401 || status == 403 {
                        state.set_cooldown(&ck, 60_000);
                    } else if status == 429 {
                        state.set_cooldown(&ck, 30_000);
                    }
                    last_status = status;
                    last_kind = failure_kind(status).into();
                    last_message = if text.is_empty() {
                        format!("upstream returned HTTP {status}")
                    } else {
                        text
                    };
                    if !retryable(status) {
                        break 'outer;
                    }
                }
            }
        }
    }

    if tries == 0 && saw_credential {
        last_status = 429;
        last_kind = "rate_limit".into();
        last_message = "all credentials are cooling down".into();
    }
    let row = LedgerRow {
        ts: chrono::Utc::now().timestamp(),
        req_id: req_id.clone(),
        prov: if last_provider.is_empty() {
            cands.first().map(|c| c.0.clone()).unwrap_or_default()
        } else {
            last_provider
        },
        model: if last_model.is_empty() {
            cands.first().map(|c| c.1.clone()).unwrap_or_default()
        } else {
            last_model
        },
        req: requested_model.clone(),
        ms: started.elapsed().as_millis() as u64,
        st: last_status,
        attempt: tries,
        tries,
        failure_kind: last_kind.clone(),
        ..Default::default()
    };
    record(&state, &row);
    state.requests.fetch_add(1, Ordering::Relaxed);
    let code = StatusCode::from_u16(last_status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut out = error_json(code, &last_kind, &last_message);
    out.headers_mut()
        .insert("x-request-id", HeaderValue::from_str(&req_id).unwrap());
    out
}

#[allow(clippy::too_many_arguments)]
async fn finish_success(
    state: &Arc<AppState>,
    resp: reqwest::Response,
    inbound: Protocol,
    upstream: Protocol,
    requested_model: &str,
    provider_id: &str,
    upstream_model: &str,
    req_id: &str,
    started: Instant,
    tries: u32,
) -> Response<BoxBody> {
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let is_sse = content_type.contains("text/event-stream");

    if is_sse {
        return stream_success(
            Arc::clone(state),
            resp,
            inbound,
            upstream,
            requested_model.to_string(),
            provider_id.to_string(),
            upstream_model.to_string(),
            req_id.to_string(),
            started,
            tries,
        )
        .await;
    }

    let body = match crate::sse_forward::collect_limited(resp, 64 * 1024 * 1024).await {
        Ok(b) => b,
        Err(e) => {
            return error_json(StatusCode::BAD_GATEWAY, "gateway_error", &e);
        }
    };
    let parsed: Option<Value> = serde_json::from_slice(&body).ok();
    let Some(v) = parsed else {
        let mut out = Response::new(full_body(body));
        *out.status_mut() = StatusCode::OK;
        out.headers_mut().insert(
            hyper::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        return out;
    };
    let canon = CanonicalResponse::from_protocol(upstream, &v);
    let out_value = canon.to_protocol(inbound, requested_model);
    let row = LedgerRow {
        ts: chrono::Utc::now().timestamp(),
        req_id: req_id.to_string(),
        prov: provider_id.to_string(),
        model: upstream_model.to_string(),
        req: requested_model.to_string(),
        input: canon.usage.input,
        out: canon.usage.output,
        reas: canon.usage.reasoning,
        cr: canon.usage.cache_read,
        cw: canon.usage.cache_write,
        ms: started.elapsed().as_millis() as u64,
        st: 200,
        attempt: tries,
        tries,
        usage_source: if canon.usage.input > 0 || canon.usage.output > 0 {
            "known".into()
        } else {
            String::new()
        },
        ..Default::default()
    };
    record(state, &row);
    state.requests.fetch_add(1, Ordering::Relaxed);
    state
        .tokens
        .fetch_add(canon.usage.totals(), Ordering::Relaxed);
    let mut out = json_response(StatusCode::OK, &out_value);
    out.headers_mut()
        .insert("x-request-id", HeaderValue::from_str(req_id).unwrap());
    out
}

#[allow(clippy::too_many_arguments)]
async fn stream_success(
    state: Arc<AppState>,
    resp: reqwest::Response,
    inbound: Protocol,
    upstream: Protocol,
    requested_model: String,
    provider_id: String,
    upstream_model: String,
    req_id: String,
    started: Instant,
    tries: u32,
) -> Response<BoxBody> {
    use futures_util::StreamExt;
    use hyper::body::Frame;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(32);
    let mut bridge = StreamBridge::new(inbound, upstream, &req_id, &requested_model);
    let row_req_id = req_id.clone();
    tokio::spawn(async move {
        let mut parser = SseParser::new();
        let mut pending: Vec<u8> = Vec::new();
        let mut stream = resp.bytes_stream();
        let mut first_ms: Option<u64> = None;
        let mut failure = String::new();
        while let Some(chunk) = stream.next().await {
            let bytes = match chunk {
                Ok(b) => b,
                Err(e) => {
                    failure = e.to_string();
                    break;
                }
            };
            pending.extend_from_slice(&bytes);
            let valid = match std::str::from_utf8(&pending) {
                Ok(_) => pending.len(),
                Err(e) => e.valid_up_to(),
            };
            if valid == 0 {
                continue;
            }
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            pending.drain(..valid);
            for ev in parser.push(&text) {
                emit(&mut bridge, &ev, &tx, &mut first_ms, started).await;
            }
        }
        if let Some(ev) = parser.finish() {
            emit(&mut bridge, &ev, &tx, &mut first_ms, started).await;
        }
        for out in bridge.finish() {
            let _ = tx.send(Ok(Frame::data(Bytes::from(out.to_wire())))).await;
        }
        let snap = bridge.response();
        let row = LedgerRow {
            ts: chrono::Utc::now().timestamp(),
            req_id: row_req_id,
            prov: provider_id,
            model: upstream_model,
            req: requested_model,
            input: snap.usage.input,
            out: snap.usage.output,
            reas: snap.usage.reasoning,
            cr: snap.usage.cache_read,
            cw: snap.usage.cache_write,
            ms: started.elapsed().as_millis() as u64,
            ttft_ms: first_ms.unwrap_or(0),
            st: if failure.is_empty() { 200 } else { 502 },
            attempt: tries,
            tries,
            usage_source: if snap.usage.input > 0 || snap.usage.output > 0 {
                "known".into()
            } else {
                String::new()
            },
            failure_kind: if failure.is_empty() {
                String::new()
            } else {
                "network".into()
            },
            ..Default::default()
        };
        record(&state, &row);
        state.requests.fetch_add(1, Ordering::Relaxed);
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let body = BodyExt::boxed(http_body_util::StreamBody::new(stream));
    let mut out = Response::new(body);
    *out.status_mut() = StatusCode::OK;
    out.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    out.headers_mut().insert(
        hyper::header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    out.headers_mut()
        .insert("x-request-id", HeaderValue::from_str(&req_id).unwrap());
    out
}

async fn emit(
    bridge: &mut StreamBridge,
    ev: &SseEvent,
    tx: &tokio::sync::mpsc::Sender<Result<hyper::body::Frame<Bytes>, std::io::Error>>,
    first_ms: &mut Option<u64>,
    started: Instant,
) {
    for out in bridge.push(ev) {
        if first_ms.is_none() {
            *first_ms = Some(started.elapsed().as_millis() as u64);
        }
        let _ = tx
            .send(Ok(hyper::body::Frame::data(Bytes::from(out.to_wire()))))
            .await;
    }
}

async fn media_json(
    req: Request<Incoming>,
    state: Arc<AppState>,
    suffix: &str,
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
    let value: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("invalid json body: {e}"),
            );
        }
    };
    let model = value.get("model").and_then(Value::as_str).unwrap_or("");
    let (pid, upstream_model) = match crate::resolve_provider_model(&state, model) {
        Ok(v) => v,
        Err(msg) => return error_json(StatusCode::BAD_REQUEST, "invalid_request_error", &msg),
    };
    let Some(provider) = cfg.provider(&pid).cloned() else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            &format!("provider is disabled or unknown: {pid}"),
        );
    };
    let creds = rx_providers::credentials(&provider);
    let Some((cid, secret)) = creds.first().cloned() else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            &format!("no available API key for provider: {pid}"),
        );
    };
    let url = rx_providers::media_url(&provider, suffix);
    let mut body_out = value;
    body_out["model"] = json!(upstream_model);
    let protocol = rx_providers::protocol_of(&provider);
    let headers = rx_providers::auth_headers(&provider, protocol, &secret);
    let mut builder = state
        .client
        .post(&url)
        .timeout(std::time::Duration::from_secs(
            cfg.guard.request_timeout_seconds.max(1),
        ))
        .json(&body_out);
    for (k, v) in &headers {
        builder = builder.header(k, v);
    }
    let _ = cid;
    respond_passthrough(builder.send().await).await
}

async fn media_raw(
    req: Request<Incoming>,
    state: Arc<AppState>,
    suffix: &str,
) -> Response<BoxBody> {
    let cfg = state.config();
    if !inference_authorized(req.headers(), req.uri().query(), &cfg.server.auth_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid gateway key",
        );
    }
    let content_type = req
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();
    let body = match read_body(req, cfg.guard.max_body_bytes.max(1024) * 16).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let model = extract_model_hint(&body, &content_type);
    let (pid, _upstream_model) = match crate::resolve_provider_model(&state, &model) {
        Ok(v) => v,
        Err(msg) => return error_json(StatusCode::BAD_REQUEST, "invalid_request_error", &msg),
    };
    let Some(provider) = cfg.provider(&pid).cloned() else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            &format!("provider is disabled or unknown: {pid}"),
        );
    };
    let creds = rx_providers::credentials(&provider);
    let Some((_, secret)) = creds.first().cloned() else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            &format!("no available API key for provider: {pid}"),
        );
    };
    let url = rx_providers::media_url(&provider, suffix);
    let protocol = rx_providers::protocol_of(&provider);
    let headers = rx_providers::auth_headers(&provider, protocol, &secret);
    let mut builder = state
        .client
        .post(&url)
        .header(hyper::header::CONTENT_TYPE, content_type)
        .timeout(std::time::Duration::from_secs(
            cfg.guard.request_timeout_seconds.max(1),
        ))
        .body(body.to_vec());
    for (k, v) in &headers {
        builder = builder.header(k, v);
    }
    respond_passthrough(builder.send().await).await
}

fn extract_model_hint(body: &[u8], content_type: &str) -> String {
    if content_type.contains("json") {
        if let Ok(v) = serde_json::from_slice::<Value>(body) {
            return v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
        return String::new();
    }
    let text = String::from_utf8_lossy(body);
    if let Some(idx) = text.find("name=\"model\"") {
        let rest = &text[idx..];
        if let Some(pos) = rest.find("\r\n\r\n")
            && let Some(end) = rest[pos + 4..].find("\r\n")
        {
            return rest[pos + 4..pos + 4 + end].to_string();
        }
    }
    String::new()
}

async fn media_get(rest: &str, req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    let cfg = state.config();
    if !inference_authorized(req.headers(), req.uri().query(), &cfg.server.auth_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid gateway key",
        );
    }
    let mut parts = rest.splitn(2, '/');
    let id = parts.next().unwrap_or("");
    let tail = parts.next().unwrap_or("");
    let Some(provider) = cfg
        .providers
        .iter()
        .find(|p| p.enabled && !p.base_url.is_empty())
        .cloned()
    else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "no provider configured",
        );
    };
    let creds = rx_providers::credentials(&provider);
    let Some((_, secret)) = creds.first().cloned() else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "no available API key",
        );
    };
    let suffix = if tail.is_empty() {
        format!("/videos/{id}")
    } else {
        format!("/videos/{id}/{tail}")
    };
    let url = rx_providers::media_url(&provider, &suffix);
    let protocol = rx_providers::protocol_of(&provider);
    let headers = rx_providers::auth_headers(&provider, protocol, &secret);
    let mut builder = state
        .client
        .get(&url)
        .timeout(std::time::Duration::from_secs(
            cfg.guard.request_timeout_seconds.max(1),
        ));
    for (k, v) in &headers {
        builder = builder.header(k, v);
    }
    respond_passthrough(builder.send().await).await
}

async fn respond_passthrough(
    result: Result<reqwest::Response, reqwest::Error>,
) -> Response<BoxBody> {
    match result {
        Err(e) => error_json(
            StatusCode::BAD_GATEWAY,
            "gateway_error",
            &format!("upstream request failed: {e}"),
        ),
        Ok(resp) => {
            let status =
                StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let ct = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json; charset=utf-8")
                .to_string();
            match crate::sse_forward::collect_limited(resp, 64 * 1024 * 1024).await {
                Ok(b) => {
                    let mut out = Response::new(full_body(b));
                    *out.status_mut() = status;
                    if let Ok(v) = HeaderValue::from_str(&ct) {
                        out.headers_mut().insert(hyper::header::CONTENT_TYPE, v);
                    }
                    out
                }
                Err(e) => error_json(StatusCode::BAD_GATEWAY, "gateway_error", &e),
            }
        }
    }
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
    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "port": cfg.server.port,
            "host": cfg.server.host,
            "requests": state.requests.load(Ordering::Relaxed),
            "tokens": state.tokens.load(Ordering::Relaxed),
            "providers": cfg.providers.len(),
            "uptimeSeconds": chrono::Utc::now().timestamp() - state.started_at,
        }),
    )
}

fn api_config_get(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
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
    json_response(StatusCode::OK, &v)
}

async fn api_config_put(req: Request<Incoming>, state: Arc<AppState>) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let body = match read_body(req, 16 * 1024 * 1024).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let mut incoming: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("invalid json body: {e}"),
            );
        }
    };
    if let Some(server) = incoming.get_mut("server").and_then(|s| s.as_object_mut()) {
        server
            .entry("authKey")
            .or_insert_with(|| json!(cfg.server.auth_key));
        server
            .entry("managementKey")
            .or_insert_with(|| json!(cfg.server.management_key));
    }
    let next: rx_core::config::Config = match serde_json::from_value(incoming) {
        Ok(c) => c,
        Err(e) => {
            return error_json(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("invalid config: {e}"),
            );
        }
    };
    if let Err(e) = next.validate() {
        return error_json(StatusCode::BAD_REQUEST, "invalid_config", &e);
    }
    if let Err(e) = state.store.save(&next) {
        return error_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_error",
            &e.to_string(),
        );
    }
    state.replace_config(next);
    json_response(StatusCode::OK, &json!({"ok": true}))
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
    let list: Vec<Value> = cfg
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
    json_response(StatusCode::OK, &json!({"providers": list}))
}

fn usage_window(req: &Request<Incoming>) -> (i64, i64) {
    let now = chrono::Utc::now().timestamp();
    let mut from = 0i64;
    let mut to = now;
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("from=")
                && let Ok(n) = v.parse::<i64>()
            {
                from = n;
            }
            if let Some(v) = pair.strip_prefix("to=")
                && let Ok(n) = v.parse::<i64>()
            {
                to = n;
            }
        }
    }
    (from, to)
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
    let (from, to) = usage_window(&req);
    let rows = if from > 0 || to < chrono::Utc::now().timestamp() {
        rx_core::ledger::filter_range(&rows, from, to)
    } else {
        rows
    };
    let s = rx_core::ledger::summarize(&rows);
    json_response(
        StatusCode::OK,
        &json!({
            "summary": s,
            "byProvider": rx_core::ledger::by_provider(&rows),
            "byModel": rx_core::ledger::by_model(&rows),
            "byDay": rx_core::ledger::by_day(&rows),
        }),
    )
}

fn api_usage_csv(req: Request<Incoming>, state: &AppState) -> Response<BoxBody> {
    let cfg = state.config();
    if !management_authorized(req.headers(), req.uri().query(), &cfg.server.management_key) {
        return error_json(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid management key",
        );
    }
    let mut kind = rx_core::ledger::CsvKind::All;
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("kind=")
                && let Some(k) = rx_core::ledger::CsvKind::parse(v)
            {
                kind = k;
            }
        }
    }
    let rows = rx_core::ledger::read_rows(&state.store.ledger_dir()).unwrap_or_default();
    let csv = rx_core::ledger::csv_export(&rows, kind);
    let mut out = Response::new(full_body(csv));
    *out.status_mut() = StatusCode::OK;
    out.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    out
}
