use rx_core::config::{ProviderConfig, ProviderKind};

pub mod builtin;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamProtocol {
    Chat,
    Responses,
    Anthropic,
    Gemini,
}

impl UpstreamProtocol {
    pub fn parse(s: &str) -> Self {
        match s {
            "responses" => UpstreamProtocol::Responses,
            "anthropic" | "messages" => UpstreamProtocol::Anthropic,
            "gemini" | "google" | "googleai" => UpstreamProtocol::Gemini,
            _ => UpstreamProtocol::Chat,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            UpstreamProtocol::Chat => "chat",
            UpstreamProtocol::Responses => "responses",
            UpstreamProtocol::Anthropic => "anthropic",
            UpstreamProtocol::Gemini => "gemini",
        }
    }

    pub fn path(self, base: &str) -> String {
        let base = base.trim_end_matches('/');
        match self {
            UpstreamProtocol::Chat => format!("{base}/chat/completions"),
            UpstreamProtocol::Responses => format!("{base}/responses"),
            UpstreamProtocol::Anthropic => format!("{base}/messages"),
            UpstreamProtocol::Gemini => gemini_root(base),
        }
    }

    pub fn inference_url(self, base: &str, model: &str, stream: bool) -> String {
        if self != UpstreamProtocol::Gemini {
            return self.path(base);
        }
        let root = gemini_root(base);
        let (root, query) = root
            .split_once('?')
            .map_or((root.as_str(), ""), |(path, query)| (path, query));
        let model = model.strip_prefix("models/").unwrap_or(model);
        let model = model
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>();
        let action = if stream {
            "streamGenerateContent"
        } else {
            "generateContent"
        };
        let mut url = format!("{root}/{model}:{action}");
        let mut pairs: Vec<String> = query
            .split('&')
            .filter(|p| !p.is_empty() && !p.starts_with("alt="))
            .map(str::to_string)
            .collect();
        if stream {
            pairs.push("alt=sse".into());
        }
        if !pairs.is_empty() {
            url.push('?');
            url.push_str(&pairs.join("&"));
        }
        url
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
    pub fn inference_url(&self, model: &str, stream: bool) -> String {
        if self.protocol == UpstreamProtocol::Gemini {
            self.protocol.inference_url(&self.url, model, stream)
        } else {
            self.url.clone()
        }
    }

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
    if out.is_empty() && matches!(p.auth_mode.as_str(), "headers" | "none") {
        out.push(("anonymous".into(), String::new()));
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
        "x-goog-api-key" => h.push(("x-goog-api-key".into(), key.to_string())),
        "x-api-key" => h.push(("x-api-key".into(), key.to_string())),
        "bearer" if protocol == UpstreamProtocol::Gemini => {
            h.push(("Authorization".into(), format!("Bearer {key}")));
        }
        "headers" => {}
        "none" => {}
        _ => {
            if protocol == UpstreamProtocol::Gemini {
                h.push(("x-goog-api-key".into(), key.to_string()));
            } else if protocol == UpstreamProtocol::Anthropic {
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

fn gemini_root(base: &str) -> String {
    let (base, query) = base
        .split_once('?')
        .map_or((base, ""), |(path, query)| (path, query));
    let base = base.trim_end_matches('/');
    let versioned = ["/v1", "/v1beta", "/v1alpha"];
    let mut root = if versioned
        .iter()
        .any(|v| base.ends_with(&format!("{v}/models")))
    {
        base.to_string()
    } else if versioned.iter().any(|v| base.ends_with(v)) {
        format!("{base}/models")
    } else {
        format!("{base}/v1beta/models")
    };
    if !query.is_empty() {
        root.push('?');
        root.push_str(query);
    }
    root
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
    fn gemini_url_and_key_header() {
        let mut p = custom();
        p.base_url = "https://generativelanguage.googleapis.com".into();
        p.protocol = "gemini".into();
        p.auth_mode = "auto".into();
        let t = build_target(&p, "key-1", "k1");
        assert_eq!(
            t.inference_url("gemini-2.5-flash", false),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            t.inference_url("gemini-2.5-flash", true),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
        assert!(
            t.headers
                .contains(&("x-goog-api-key".into(), "key-1".into()))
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
    fn inference_urls_do_not_duplicate_non_gemini_paths() {
        for protocol in ["chat", "responses", "anthropic"] {
            let mut p = custom();
            p.protocol = protocol.into();
            let target = build_target(&p, "sk-1", "k1");
            assert_eq!(target.inference_url("m", false), target.url);
            assert_eq!(target.inference_url("m", true), target.url);
        }
    }

    #[test]
    fn gemini_versions_queries_and_model_encoding() {
        let protocol = UpstreamProtocol::Gemini;
        for version in ["v1", "v1beta", "v1alpha"] {
            for suffix in ["", "/", "/models", "/models/"] {
                let base = format!("https://example.test/prefix/{version}{suffix}");
                assert_eq!(
                    protocol.inference_url(&base, "models/gemini-test", false),
                    format!(
                        "https://example.test/prefix/{version}/models/gemini-test:generateContent"
                    )
                );
            }
        }
        assert_eq!(
            protocol.inference_url(
                "https://example.test/v1beta?tenant=abc&alt=json",
                "a/b?x=1#x",
                true
            ),
            "https://example.test/v1beta/models/a%2Fb%3Fx%3D1%23x:streamGenerateContent?tenant=abc&alt=sse"
        );
        assert_eq!(UpstreamProtocol::parse("google"), protocol);
    }

    #[test]
    fn gemini_explicit_bearer_and_custom_key_headers() {
        let mut p = custom();
        let headers = auth_headers(&p, UpstreamProtocol::Gemini, "oauth-token");
        assert_eq!(
            headers,
            vec![("Authorization".into(), "Bearer oauth-token".into())]
        );
        p.auth_mode = "auto".into();
        p.headers.insert("X-Goog-Api-Key".into(), "override".into());
        let headers = auth_headers(&p, UpstreamProtocol::Gemini, "api-key");
        assert_eq!(headers, vec![("X-Goog-Api-Key".into(), "override".into())]);
    }

    #[test]
    fn no_auth_and_header_auth_do_not_require_dummy_keys() {
        let mut p = custom();
        p.keys.clear();
        assert!(credentials(&p).is_empty());
        for mode in ["none", "headers"] {
            p.auth_mode = mode.into();
            assert_eq!(credentials(&p), vec![("anonymous".into(), String::new())]);
        }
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
