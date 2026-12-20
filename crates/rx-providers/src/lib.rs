use rx_core::config::{ProviderConfig, ProviderKind};

pub mod builtin;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamProtocol {
    Chat,
    Responses,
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

    pub fn as_str(self) -> &'static str {
        match self {
            UpstreamProtocol::Chat => "chat",
            UpstreamProtocol::Responses => "responses",
            UpstreamProtocol::Anthropic => "anthropic",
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

    pub fn media_path(self, base: &str, suffix: &str) -> String {
        format!("{}{}", base.trim_end_matches('/'), suffix)
    }
}

#[derive(Debug, Clone)]
pub struct UpstreamTarget {
    pub provider_id: String,
    pub url: String,
    pub protocol: UpstreamProtocol,
    pub headers: Vec<(String, String)>,
    pub credential_id: String,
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

pub fn first_enabled_key(p: &ProviderConfig) -> Option<&str> {
    if let Some(k) = p.keys.iter().find(|k| k.enabled && !k.value.is_empty()) {
        return Some(k.value.as_str());
    }
    p.accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| {
            if !a.access.is_empty() {
                a.access.as_str()
            } else {
                a.token.as_str()
            }
        })
        .find(|s| !s.is_empty())
}

pub fn credentials(p: &ProviderConfig) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for k in &p.keys {
        if k.enabled && !k.value.is_empty() {
            out.push((k.id.clone(), k.value.clone()));
        }
    }
    for a in &p.accounts {
        if !a.enabled {
            continue;
        }
        let secret = if !a.access.is_empty() {
            a.access.clone()
        } else {
            a.token.clone()
        };
        if !secret.is_empty() {
            out.push((a.id.clone(), secret));
        }
    }
    out
}

pub fn auth_headers(
    p: &ProviderConfig,
    protocol: UpstreamProtocol,
    key: &str,
) -> Vec<(String, String)> {
    let mut h: Vec<(String, String)> = Vec::new();
    match p.auth_mode.as_str() {
        "x-api-key" => h.push(("x-api-key".into(), key.to_string())),
        "headers" => {}
        "none" => {}
        _ => {
            if protocol == UpstreamProtocol::Anthropic {
                h.push(("x-api-key".into(), key.to_string()));
            } else {
                h.push(("Authorization".into(), format!("Bearer {key}")));
            }
        }
    }
    if protocol == UpstreamProtocol::Anthropic {
        h.push(("anthropic-version".into(), "2023-06-01".into()));
    }
    for (k, v) in &p.headers {
        h.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
        h.push((k.clone(), v.clone()));
    }
    h
}

pub fn upstream_url(p: &ProviderConfig, protocol: UpstreamProtocol) -> String {
    protocol.path(&p.base_url)
}

pub fn media_url(p: &ProviderConfig, suffix: &str) -> String {
    format!("{}{}", p.base_url.trim_end_matches('/'), suffix)
}

pub fn kind_of(p: &ProviderConfig) -> ProviderKind {
    ProviderKind::parse(&p.kind, &p.provider_type)
}

pub fn protocol_of(p: &ProviderConfig) -> UpstreamProtocol {
    UpstreamProtocol::parse(&p.protocol)
}

pub fn build_target(p: &ProviderConfig, key: &str, credential_id: &str) -> UpstreamTarget {
    let protocol = protocol_of(p);
    UpstreamTarget {
        provider_id: p.id.clone(),
        url: upstream_url(p, protocol),
        protocol,
        headers: auth_headers(p, protocol, key),
        credential_id: credential_id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use rx_core::config::{KeyConfig, ProviderConfig};

    use super::*;

    fn custom() -> ProviderConfig {
        ProviderConfig {
            id: "acme".into(),
            name: "Acme".into(),
            provider_type: "custom-api".into(),
            base_url: "https://api.acme.test/v1/".into(),
            protocol: "chat".into(),
            auth_mode: "bearer".into(),
            keys: vec![KeyConfig {
                id: "k1".into(),
                label: "main".into(),
                value: "sk-1".into(),
                enabled: true,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn url_and_headers_for_chat() {
        let p = custom();
        let t = build_target(&p, "sk-1", "k1");
        assert_eq!(t.url, "https://api.acme.test/v1/chat/completions");
        assert!(
            t.headers
                .contains(&("Authorization".into(), "Bearer sk-1".into()))
        );
    }

    #[test]
    fn anthropic_gets_version_header_and_x_api_key() {
        let mut p = custom();
        p.protocol = "anthropic".into();
        let t = build_target(&p, "sk-2", "k1");
        assert_eq!(t.url, "https://api.acme.test/v1/messages");
        assert!(t.headers.contains(&("x-api-key".into(), "sk-2".into())));
        assert!(
            t.headers
                .iter()
                .any(|(k, v)| k == "anthropic-version" && v == "2023-06-01")
        );
        assert!(!t.headers.iter().any(|(k, _)| k == "Authorization"));
    }

    #[test]
    fn custom_headers_override_defaults() {
        let mut p = custom();
        p.headers.insert("Authorization".into(), "Token xyz".into());
        let h = auth_headers(&p, UpstreamProtocol::Chat, "sk-1");
        let auths: Vec<&str> = h
            .iter()
            .filter(|(k, _)| k == "Authorization")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(auths, vec!["Token xyz"]);
    }

    #[test]
    fn auth_modes() {
        let mut p = custom();
        p.auth_mode = "none".into();
        assert!(auth_headers(&p, UpstreamProtocol::Chat, "sk-1").is_empty());
        p.auth_mode = "x-api-key".into();
        assert!(
            auth_headers(&p, UpstreamProtocol::Chat, "sk-1")
                .iter()
                .any(|(k, v)| k == "x-api-key" && v == "sk-1")
        );
    }

    #[test]
    fn credentials_prefer_keys_then_accounts() {
        let p = custom();
        assert_eq!(credentials(&p).len(), 1);
        assert_eq!(first_enabled_key(&p), Some("sk-1"));
    }

    #[test]
    fn media_url_joins_suffix() {
        let p = custom();
        assert_eq!(
            media_url(&p, "/images/generations"),
            "https://api.acme.test/v1/images/generations"
        );
    }
}
