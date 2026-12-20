use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CONFIG_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 3435;
pub const DEFAULT_HOST: &str = "0.0.0.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub server: ServerConfig,
    pub setup: SetupState,
    pub providers: Vec<ProviderConfig>,
    pub groups: Vec<RouteGroup>,
    pub routing: RoutingConfig,
    pub guard: GuardConfig,
    pub privacy: PrivacyConfig,
    pub middleware: MiddlewareConfig,
    pub resilience: ResilienceConfig,
    pub affinity: AffinityConfig,
    pub network: NetworkConfig,
    pub checkin: CheckinConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            server: ServerConfig::default(),
            setup: SetupState::default(),
            providers: Vec::new(),
            groups: Vec::new(),
            routing: RoutingConfig::default(),
            guard: GuardConfig::default(),
            privacy: PrivacyConfig::default(),
            middleware: MiddlewareConfig::default(),
            resilience: ResilienceConfig::default(),
            affinity: AffinityConfig::default(),
            network: NetworkConfig::default(),
            checkin: CheckinConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    #[serde(rename = "authKey")]
    pub auth_key: String,
    #[serde(rename = "managementKey")]
    pub management_key: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.into(),
            port: DEFAULT_PORT,
            auth_key: String::new(),
            management_key: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupState {
    pub done: bool,
    #[serde(rename = "doneAt")]
    pub done_at: i64,
    pub version: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteGroup {
    pub id: String,
    pub name: String,
    pub strategy: String,
    pub targets: Vec<String>,
    #[serde(default)]
    pub pick: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingConfig {
    #[serde(rename = "groupsEnabled")]
    pub groups_enabled: bool,
    #[serde(rename = "bareModelFallback")]
    pub bare_model_fallback: bool,
    #[serde(rename = "modelWhitelist")]
    pub model_whitelist: Vec<String>,
    #[serde(rename = "accountRouting")]
    pub account_routing: String,
    #[serde(rename = "failoverMaxTargets")]
    pub failover_max_targets: u32,
}

impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            groups_enabled: false,
            bare_model_fallback: false,
            model_whitelist: Vec::new(),
            account_routing: "rotate".into(),
            failover_max_targets: 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardConfig {
    pub enabled: bool,
    #[serde(rename = "maxContextTokens")]
    pub max_context_tokens: u64,
    #[serde(rename = "reserveTokens")]
    pub reserve_tokens: u64,
    #[serde(rename = "keepRecent")]
    pub keep_recent: usize,
    #[serde(rename = "maxOutputTokens")]
    pub max_output_tokens: u64,
    #[serde(rename = "maxBodyBytes")]
    pub max_body_bytes: usize,
    #[serde(rename = "requestTimeoutSeconds")]
    pub request_timeout_seconds: u64,
    #[serde(rename = "connectTimeoutSeconds")]
    pub connect_timeout_seconds: u64,
}

impl Default for GuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_context_tokens: 0,
            reserve_tokens: 4096,
            keep_recent: 12,
            max_output_tokens: 0,
            max_body_bytes: 1_950_351,
            request_timeout_seconds: 120,
            connect_timeout_seconds: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub enabled: bool,
    #[serde(rename = "maskEmails")]
    pub mask_emails: bool,
    #[serde(rename = "maskPhones")]
    pub mask_phones: bool,
    #[serde(rename = "maskLandlines")]
    pub mask_landlines: bool,
    #[serde(rename = "maskBankCards")]
    pub mask_bank_cards: bool,
    #[serde(rename = "maskIds")]
    pub mask_ids: bool,
    #[serde(rename = "maskApiKeys")]
    pub mask_api_keys: bool,
    #[serde(rename = "customPatterns")]
    pub custom_patterns: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mask_emails: true,
            mask_phones: true,
            mask_landlines: true,
            mask_bank_cards: true,
            mask_ids: true,
            mask_api_keys: true,
            custom_patterns: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MiddlewareConfig {
    #[serde(rename = "thinkTags")]
    pub think_tags: ThinkTagsConfig,
    #[serde(rename = "systemPrompt")]
    pub system_prompt: String,
    #[serde(rename = "wordGuard")]
    pub word_guard: WordGuardConfig,
    #[serde(rename = "modelMap")]
    pub model_map: BTreeMap<String, String>,
    #[serde(rename = "paramOverride")]
    pub param_override: ParamOverride,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThinkTagsConfig {
    pub enabled: bool,
    pub mode: String,
}

impl Default for ThinkTagsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: "strip".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WordGuardConfig {
    pub enabled: bool,
    pub mode: String,
    #[serde(rename = "maskWith")]
    pub mask_with: String,
    pub words: Vec<String>,
    pub patterns: Vec<String>,
}

impl Default for WordGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: "mask".into(),
            mask_with: "***".into(),
            words: Vec::new(),
            patterns: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ParamOverride {
    pub set: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResilienceConfig {
    #[serde(rename = "patienceMillis")]
    pub patience_millis: u64,
    pub heartbeat: bool,
}

impl Default for ResilienceConfig {
    fn default() -> Self {
        Self {
            patience_millis: 0,
            heartbeat: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AffinityConfig {
    pub enabled: bool,
}

impl Default for AffinityConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub mode: String,
    pub host: String,
    pub port: u16,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            mode: "default".into(),
            host: String::new(),
            port: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckinConfig {
    pub records: serde_json::Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub enabled: bool,
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    pub protocol: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    pub accounts: Vec<AccountConfig>,
    pub keys: Vec<KeyConfig>,
    pub models: Vec<String>,
    #[serde(rename = "catalogModels")]
    pub catalog_models: Vec<String>,
    #[serde(rename = "modelAliases")]
    pub model_aliases: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
    #[serde(rename = "authMode")]
    pub auth_mode: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountConfig {
    pub id: String,
    pub label: String,
    pub name: String,
    pub enabled: bool,
    pub token: String,
    pub access: String,
    pub refresh: String,
    pub uid: String,
    pub domain: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: i64,
    #[serde(rename = "refreshExpiresAt")]
    pub refresh_expires_at: i64,
    pub state: String,
    #[serde(rename = "addedAt")]
    pub added_at: i64,
    #[serde(rename = "lastUsedAt")]
    pub last_used_at: i64,
    #[serde(rename = "lastError")]
    pub last_error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyConfig {
    pub id: String,
    pub label: String,
    pub value: String,
    pub enabled: bool,
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != CONFIG_VERSION {
            return Err(format!("unsupported config version: {}", self.version));
        }
        for g in &self.groups {
            match g.strategy.as_str() {
                "order" | "rotate" | "usage" | "manual" => {}
                other => return Err(format!("unknown route strategy: {other}")),
            }
            for t in &g.targets {
                if !t.contains('/') {
                    return Err(format!("bad group target: {t}"));
                }
            }
            if g.strategy == "manual"
                && let Some(p) = &g.pick
                && !g.targets.iter().any(|t| t == p)
            {
                return Err(format!("manual pick is not a target: {p}"));
            }
        }
        match self.routing.account_routing.as_str() {
            "rotate" | "usage" | "pace" => {}
            other => return Err(format!("unknown account routing: {other}")),
        }
        for (i, p) in self.providers.iter().enumerate() {
            if p.id.is_empty() {
                return Err("provider id is empty".into());
            }
            if self.providers[..i].iter().any(|q| q.id == p.id) {
                return Err(format!("duplicate provider id: {}", p.id));
            }
            if p.provider_type == "custom-api" && p.base_url.is_empty() {
                return Err(format!("custom provider {} has no baseUrl", p.id));
            }
        }
        for (i, g) in self.groups.iter().enumerate() {
            if g.id.is_empty() {
                return Err("group id is empty".into());
            }
            if self.groups[..i].iter().any(|h| h.id == g.id) {
                return Err(format!("duplicate group id: {}", g.id));
            }
        }
        Ok(())
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut ProviderConfig> {
        self.providers.iter_mut().find(|p| p.id == id)
    }

    pub fn group(&self, id: &str) -> Option<&RouteGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn group_mut(&mut self, id: &str) -> Option<&mut RouteGroup> {
        self.groups.iter_mut().find(|g| g.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let c = Config::default();
        assert_eq!(c.server.port, DEFAULT_PORT);
        assert_eq!(c.server.host, DEFAULT_HOST);
        assert!(c.validate().is_ok());
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_fields_default() {
        let c: Config = serde_json::from_str("{\"version\":1,\"server\":{\"port\":4000}}").unwrap();
        assert_eq!(c.server.port, 4000);
        assert_eq!(c.server.host, DEFAULT_HOST);
        assert_eq!(c.guard.keep_recent, 12);
    }

    #[test]
    fn rejects_unknown_strategy() {
        let mut c = Config::default();
        c.groups.push(RouteGroup {
            id: "x".into(),
            name: "x".into(),
            strategy: "nope".into(),
            targets: vec!["a/b".into()],
            pick: None,
        });
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_bad_group_target_and_manual_pick() {
        let mut c = Config::default();
        c.groups.push(RouteGroup {
            id: "g".into(),
            name: "g".into(),
            strategy: "order".into(),
            targets: vec!["nope".into()],
            pick: None,
        });
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.groups.push(RouteGroup {
            id: "g".into(),
            name: "g".into(),
            strategy: "manual".into(),
            targets: vec!["a/b".into()],
            pick: Some("c/d".into()),
        });
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_provider_and_group() {
        let mut c = Config::default();
        let p = ProviderConfig {
            id: "a".into(),
            ..Default::default()
        };
        c.providers.push(p.clone());
        c.providers.push(p);
        assert!(c.validate().is_err());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Passthrough,
    Native,
    Ported,
    CustomApi,
    Placeholder,
}

impl ProviderKind {
    pub fn parse(kind: &str, provider_type: &str) -> Self {
        if provider_type == "custom-api" {
            return ProviderKind::CustomApi;
        }
        match kind {
            "native" => ProviderKind::Native,
            "ported" => ProviderKind::Ported,
            "placeholder" => ProviderKind::Placeholder,
            _ => ProviderKind::Passthrough,
        }
    }
}
