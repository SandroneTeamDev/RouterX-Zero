//! RouterX-Zero provider adapters.
//!
//! Each provider resolves to an upstream endpoint plus auth headers. The
//! gateway converts the canonical request to the provider's wire protocol.

use rx_core::config::{ProviderConfig, ProviderKind};

pub mod builtin;

/// Protocol of the upstream endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamProtocol {
    /// OpenAI Chat Completions (`/chat/completions`)
    Chat,
    /// OpenAI Responses (`/responses`)
    Responses,
    /// Anthropic Messages (`/messages`)
    Anthropic,
}

impl UpstreamProtocol {
    pub fn parse(s: &str) -> Self {
        match s {
            "responses" => UpstreamProtocol::Responses,
            "anthropic" | "messages" => UpstreamProtocol::Anthropic,
            _ => UpstreamProtocol::Chat,
        }
    }

    pub fn path(self, base: &str) -> String {
        let base = base.trim_end_matches('/');
        match self {
            UpstreamProtocol::Chat => format!("{base}/chat/completions"),
            UpstreamProtocol::Responses => format!("{base}/responses"),
            UpstreamProtocol::Anthropic => format!("{base}/messages"),
        }
    }
}

/// A resolved upstream target for one request.
#[derive(Debug, Clone)]
pub struct UpstreamTarget {
    pub provider_id: String,
    pub url: String,
    pub protocol: UpstreamProtocol,
    pub headers: Vec<(String, String)>,
}

impl UpstreamTarget {
    pub fn apply_headers(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let mut r = req;
        for (k, v) in &self.headers {
            r = r.header(k, v);
        }
        r
    }
}

/// Pick the first enabled key for a provider.
pub fn first_enabled_key(p: &ProviderConfig) -> Option<&str> {
    p.keys
        .iter()
        .find(|k| k.enabled && !k.value.is_empty())
        .map(|k| k.value.as_str())
}

/// Resolve auth headers for a provider and API key.
pub fn auth_headers(
    p: &ProviderConfig,
    protocol: UpstreamProtocol,
    key: &str,
) -> Vec<(String, String)> {
    let mut h = Vec::new();
    match p.auth_mode.as_str() {
        "x-api-key" => h.push(("x-api-key".into(), key.to_string())),
        "headers" => {}
        "none" => {}
        _ => {
            if protocol == UpstreamProtocol::Anthropic {
                h.push(("x-api-key".into(), key.to_string()));
                h.push(("anthropic-version".into(), "2023-06-01".into()));
            } else {
                h.push(("Authorization".into(), format!("Bearer {key}")));
            }
        }
    }
    for (k, v) in &p.headers {
        h.push((k.clone(), v.clone()));
    }
    h
}

/// Build the URL for a provider's upstream call.
pub fn upstream_url(p: &ProviderConfig, protocol: UpstreamProtocol) -> String {
    protocol.path(&p.base_url)
}

pub fn kind_of(p: &ProviderConfig) -> ProviderKind {
    ProviderKind::parse(&p.kind, &p.provider_type)
}
