use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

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
use rx_core::routing::{ResolvedRoute, order_targets, resolve_model};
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
    pub config: RwLock<Config>,
    pub client: reqwest::Client,
    pub requests: AtomicU64,
    pub tokens: AtomicU64,
    pub route_cursor: AtomicU64,
    pub account_cursor: AtomicU64,
    pub started_at: i64,
    cooldowns: Mutex<HashMap<String, i64>>,
    config_stamp: Mutex<Option<std::time::SystemTime>>,
}

impl AppState {
    pub fn new(store: Store, config: Config) -> Arc<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(
                config.guard.connect_timeout_seconds.max(1),
            ))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let stamp = std::fs::metadata(store.config_path())
            .and_then(|m| m.modified())
            .ok();
        Arc::new(Self {
            store,
            config: RwLock::new(config),
            client,
            requests: AtomicU64::new(0),
            tokens: AtomicU64::new(0),
            route_cursor: AtomicU64::new(0),
            account_cursor: AtomicU64::new(0),
            started_at: chrono::Utc::now().timestamp(),
            cooldowns: Mutex::new(HashMap::new()),
            config_stamp: Mutex::new(stamp),
        })
    }

    fn reload_if_changed(&self) {
        let Ok(stamp) = std::fs::metadata(self.store.config_path()).and_then(|m| m.modified())
        else {
            return;
        };
        let changed = match self.config_stamp.lock() {
            Ok(mut guard) => match *guard {
                Some(prev) if prev == stamp => false,
                _ => {
                    *guard = Some(stamp);
                    true
                }
            },
            Err(_) => false,
        };
        if !changed {
            return;
        }
        let Ok(text) = std::fs::read_to_string(self.store.config_path()) else {
            return;
        };
        let Ok(cfg) = serde_json::from_str::<Config>(&text) else {
            return;
        };
        if cfg.validate().is_ok() {
            self.replace_config(cfg);
        }
    }

    pub fn config(&self) -> Config {
        self.reload_if_changed();
        self.config.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn replace_config(&self, cfg: Config) {
        if let Ok(mut w) = self.config.write() {
            *w = cfg;
        }
    }

    pub fn next_route_index(&self) -> u64 {
        self.route_cursor.fetch_add(1, Ordering::Relaxed)
    }

    pub fn next_account_index(&self) -> u64 {
        self.account_cursor.fetch_add(1, Ordering::Relaxed)
    }

    fn now_millis(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    pub fn cooling(&self, key: &str) -> bool {
        match self.cooldowns.lock() {
            Ok(m) => m
                .get(key)
                .map(|until| *until > self.now_millis())
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    pub fn set_cooldown(&self, key: &str, millis: i64) {
        if let Ok(mut m) = self.cooldowns.lock() {
            let now = self.now_millis();
            let until = now + millis.max(0);
            let entry = m.entry(key.to_string()).or_insert(0);
            if until > *entry {
                *entry = until;
            }
        }
    }

    pub fn clear_cooldown(&self, key: &str) {
        if let Ok(mut m) = self.cooldowns.lock() {
            m.remove(key);
        }
    }
}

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

pub fn record(state: &AppState, row: &LedgerRow) {
    if let Err(e) = append_row(&state.store.ledger_dir(), row) {
        tracing::warn!("ledger append failed: {e}");
    }
}

pub fn resolve_provider_model(state: &AppState, model: &str) -> Result<(String, String), String> {
    let cfg = state.config();
    match resolve_model(model, &cfg.routing) {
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
            let targets = order_targets(group, idx, &|_| 0.0);
            let target = targets
                .first()
                .ok_or_else(|| format!("route group has no usable target: {gid}"))?;
            let (prov, m) = target
                .split_once('/')
                .ok_or_else(|| format!("bad group target: {target}"))?;
            Ok((prov.to_string(), m.to_string()))
        }
        ResolvedRoute::Model { provider, model } => Ok((provider, model)),
        ResolvedRoute::Bare(m) => {
            if !cfg.routing.bare_model_fallback {
                return Err(format!("model must be provider/model or group/id: {m}"));
            }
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
        let st = state_with(Config::default());
        let (p, m) = resolve_provider_model(&st, "workbuddy/glm-5").unwrap();
        assert_eq!((p.as_str(), m.as_str()), ("workbuddy", "glm-5"));
    }

    #[test]
    fn groups_disabled_by_default() {
        let mut cfg = Config {
            providers: vec![provider("a", &["x"])],
            ..Default::default()
        };
        cfg.groups.push(RouteGroup {
            id: "g".into(),
            name: "g".into(),
            strategy: "order".into(),
            targets: vec!["a/x".into()],
            pick: None,
        });
        let st = state_with(cfg);
        assert!(resolve_provider_model(&st, "group/g").is_err());
    }

    #[test]
    fn resolve_group_picks_target() {
        let mut cfg = Config {
            providers: vec![provider("a", &["x"]), provider("b", &["y"])],
            ..Default::default()
        };
        cfg.routing.groups_enabled = true;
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
    fn bare_model_needs_fallback_flag() {
        let cfg = Config {
            providers: vec![provider("a", &["x"]), provider("b", &["y"])],
            ..Default::default()
        };
        let st = state_with(cfg);
        assert!(resolve_provider_model(&st, "y").is_err());
        let mut cfg = Config {
            providers: vec![provider("a", &["x"]), provider("b", &["y"])],
            ..Default::default()
        };
        cfg.routing.bare_model_fallback = true;
        let st = state_with(cfg);
        let (p, m) = resolve_provider_model(&st, "y").unwrap();
        assert_eq!((p.as_str(), m.as_str()), ("b", "y"));
    }

    #[test]
    fn cooldown_expires() {
        let st = state_with(Config::default());
        st.set_cooldown("k", 50);
        assert!(st.cooling("k"));
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(!st.cooling("k"));
        st.clear_cooldown("k");
        assert!(!st.cooling("k"));
    }
}
