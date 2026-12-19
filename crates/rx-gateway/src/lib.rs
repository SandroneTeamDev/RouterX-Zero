//! RouterX-Zero HTTP gateway.
//!
//! Serves `/v1/*` inference endpoints plus a small `/api/*` management surface
//! on the same port (3435 by default). Upstream calls are made with reqwest.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderValue;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

use rx_core::config::Config;
use rx_core::ledger::{LedgerRow, append_row};
use rx_core::routing::{ResolvedRoute, resolve_model};
use rx_core::storage::Store;

pub mod auth;
pub mod handlers;
pub mod sse_forward;

pub type BoxBody = http_body_util::combinators::BoxBody<Bytes, std::io::Error>;

pub fn full_body(body: impl Into<Bytes>) -> BoxBody {
    Full::new(body.into())
        .map_err(|never| match never {})
        .boxed()
}

pub struct AppState {
    pub store: Store,
    pub config: std::sync::RwLock<Config>,
    pub client: reqwest::Client,
    pub requests: AtomicU64,
    pub tokens: AtomicU64,
    pub route_cursor: AtomicU64,
    pub account_cursor: AtomicU64,
    pub started_at: i64,
}

impl AppState {
    pub fn new(store: Store, config: Config) -> Arc<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(
                config.guard.connect_timeout_seconds.max(5),
            ))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Arc::new(Self {
            store,
            config: std::sync::RwLock::new(config),
            client,
            requests: AtomicU64::new(0),
            tokens: AtomicU64::new(0),
            route_cursor: AtomicU64::new(0),
            account_cursor: AtomicU64::new(0),
            started_at: chrono::Utc::now().timestamp(),
        })
    }

    pub fn config(&self) -> Config {
        self.config.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn next_route_index(&self) -> u64 {
        self.route_cursor.fetch_add(1, Ordering::Relaxed)
    }

    pub fn next_account_index(&self) -> u64 {
        self.account_cursor.fetch_add(1, Ordering::Relaxed)
    }
}

/// Run the gateway forever on the configured host/port.
pub async fn serve(state: Arc<AppState>, addr: SocketAddr) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    loop {
        let (stream, _peer) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("accept error: {e}");
                continue;
            }
        };
        let io = TokioIo::new(stream);
        let st = state.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req: Request<Incoming>| {
                let st = st.clone();
                async move { Ok::<_, Infallible>(handlers::route(req, st).await) }
            });
            if let Err(e) = hyper::server::conn::http1::Builder::new()
                .serve_connection(io, svc)
                .await
            {
                tracing::debug!("connection ended: {e}");
            }
        });
    }
}

pub fn json_response(status: StatusCode, value: &serde_json::Value) -> Response<BoxBody> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    let mut resp = Response::new(full_body(body));
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    resp.headers_mut().insert(
        hyper::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    resp
}

pub fn text_response(status: StatusCode, text: &str) -> Response<BoxBody> {
    let mut resp = Response::new(full_body(text.to_string()));
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    resp
}

pub fn error_json(status: StatusCode, kind: &str, message: &str) -> Response<BoxBody> {
    json_response(
        status,
        &serde_json::json!({"error": {"message": message, "type": kind}}),
    )
}

/// Record a request in the usage ledger.
pub fn record(state: &AppState, row: &LedgerRow) {
    if let Err(e) = append_row(&state.store.ledger_dir(), row) {
        tracing::warn!("ledger append failed: {e}");
    }
}

/// Resolve a client model name to (provider_id, model) using config.
pub fn resolve_provider_model(state: &AppState, model: &str) -> Result<(String, String), String> {
    let cfg = state.config();
    match resolve_model(model, &cfg.routing) {
        ResolvedRoute::Group(gid) => {
            let group = cfg
                .groups
                .iter()
                .find(|g| g.id == gid)
                .ok_or_else(|| format!("unknown route group: {gid}"))?;
            let idx = state.next_route_index();
            let target = rx_core::routing::pick_group_target(group, idx, &|_| 0.0)
                .ok_or_else(|| format!("route group has no usable target: {gid}"))?;
            let (prov, m) = target
                .split_once('/')
                .ok_or_else(|| format!("bad group target: {target}"))?;
            Ok((prov.to_string(), m.to_string()))
        }
        ResolvedRoute::Model { provider, model } => Ok((provider, model)),
        ResolvedRoute::Bare(m) => {
            if let Some(p) = cfg
                .providers
                .iter()
                .find(|p| p.enabled && p.models.iter().any(|x| x == &m))
            {
                return Ok((p.id.clone(), m));
            }
            Err(format!("no provider serves model: {m}"))
        }
    }
}

pub fn is_loopback(addr: &SocketAddr) -> bool {
    addr.ip().is_loopback()
}

pub fn method_is(req: &Request<Incoming>, m: Method) -> bool {
    req.method() == m
}

#[cfg(test)]
mod tests {
    use super::*;
    use rx_core::config::{Config, ProviderConfig, RouteGroup};

    fn state_with(cfg: Config) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("rx-gw-test-{}", uuid::Uuid::new_v4()));
        let store = Store::new(dir);
        AppState::new(store, cfg)
    }

    fn provider(id: &str, models: &[&str]) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            name: id.into(),
            enabled: true,
            models: models.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn resolve_direct_provider_model() {
        let cfg = Config::default();
        let st = state_with(cfg);
        let (p, m) = resolve_provider_model(&st, "workbuddy/glm-5").unwrap();
        assert_eq!(p, "workbuddy");
        assert_eq!(m, "glm-5");
    }

    #[test]
    fn resolve_group_picks_target() {
        let mut cfg = Config {
            providers: vec![provider("a", &["x"]), provider("b", &["y"])],
            ..Default::default()
        };
        cfg.groups.push(RouteGroup {
            id: "g".into(),
            name: "g".into(),
            strategy: "order".into(),
            targets: vec!["a/x".into(), "b/y".into()],
            pick: None,
        });
        let st = state_with(cfg);
        let (p, m) = resolve_provider_model(&st, "group/g").unwrap();
        assert_eq!((p.as_str(), m.as_str()), ("a", "x"));
    }

    #[test]
    fn resolve_bare_model_searches_providers() {
        let cfg = Config {
            providers: vec![provider("a", &["x"]), provider("b", &["y"])],
            ..Default::default()
        };
        let st = state_with(cfg);
        let (p, m) = resolve_provider_model(&st, "y").unwrap();
        assert_eq!((p.as_str(), m.as_str()), ("b", "y"));
        assert!(resolve_provider_model(&st, "zzz").is_err());
    }
}
