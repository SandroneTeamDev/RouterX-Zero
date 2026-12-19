//! Route groups and account routing policies.

use crate::config::{RouteGroup, RoutingConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedRoute {
    Group(String),
    Model { provider: String, model: String },
    Bare(String),
}

/// Resolve a client model id against routing config.
pub fn resolve_model(model: &str, routing: &RoutingConfig) -> ResolvedRoute {
    if let Some(rest) = model.strip_prefix("group/") {
        return ResolvedRoute::Group(rest.to_string());
    }
    if let Some((provider, m)) = model.split_once('/') {
        if !provider.is_empty() && !m.is_empty() {
            return ResolvedRoute::Model {
                provider: provider.to_string(),
                model: m.to_string(),
            };
        }
    }
    if routing.bare_model_fallback {
        ResolvedRoute::Bare(model.to_string())
    } else {
        ResolvedRoute::Bare(model.to_string())
    }
}

/// True when a model id is allowed by the optional whitelist (empty = allow all).
pub fn is_model_allowed(model: &str, routing: &RoutingConfig) -> bool {
    routing.model_whitelist.is_empty() || routing.model_whitelist.iter().any(|m| m == model)
}

/// Pick a target for a group strategy. `index` is a monotonically increasing
/// counter used by rotate; `loads` returns a comparable load for usage.
pub fn pick_group_target<'a>(
    group: &'a RouteGroup,
    index: u64,
    load: &dyn Fn(&str) -> f64,
) -> Option<&'a str> {
    if group.targets.is_empty() {
        return None;
    }
    match group.strategy.as_str() {
        "manual" => group
            .pick
            .as_deref()
            .filter(|p| group.targets.iter().any(|t| t == p)),
        "rotate" => {
            let i = (index % group.targets.len() as u64) as usize;
            Some(group.targets[i].as_str())
        }
        "usage" => group
            .targets
            .iter()
            .min_by(|a, b| {
                load(a)
                    .partial_cmp(&load(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|s| s.as_str()),
        _ => Some(group.targets[0].as_str()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRoutingMode {
    Rotate,
    Usage,
    Pace,
}

pub fn parse_account_mode(s: &str) -> AccountRoutingMode {
    match s {
        "usage" => AccountRoutingMode::Usage,
        "pace" => AccountRoutingMode::Pace,
        _ => AccountRoutingMode::Rotate,
    }
}

/// Choose an account index given a cursor and per-account load.
pub fn pick_account(mode: AccountRoutingMode, cursor: u64, loads: &[f64]) -> Option<usize> {
    if loads.is_empty() {
        return None;
    }
    match mode {
        AccountRoutingMode::Rotate => Some((cursor % loads.len() as u64) as usize),
        AccountRoutingMode::Usage | AccountRoutingMode::Pace => loads
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(strategy: &str) -> RouteGroup {
        RouteGroup {
            id: "g".into(),
            name: "g".into(),
            strategy: strategy.into(),
            targets: vec!["a/x".into(), "b/y".into(), "c/z".into()],
            pick: None,
        }
    }

    #[test]
    fn resolves_prefixes() {
        let r = RoutingConfig::default();
        assert_eq!(
            resolve_model("group/smart", &r),
            ResolvedRoute::Group("smart".into())
        );
        assert_eq!(
            resolve_model("workbuddy/glm", &r),
            ResolvedRoute::Model {
                provider: "workbuddy".into(),
                model: "glm".into()
            }
        );
        assert_eq!(resolve_model("glm", &r), ResolvedRoute::Bare("glm".into()));
    }

    #[test]
    fn order_picks_first_rotate_cycles() {
        let g = group("order");
        assert_eq!(pick_group_target(&g, 0, &|_| 0.0), Some("a/x"));
        let g = group("rotate");
        assert_eq!(pick_group_target(&g, 0, &|_| 0.0), Some("a/x"));
        assert_eq!(pick_group_target(&g, 1, &|_| 0.0), Some("b/y"));
        assert_eq!(pick_group_target(&g, 4, &|_| 0.0), Some("b/y"));
    }

    #[test]
    fn usage_picks_least_loaded() {
        let g = group("usage");
        let f = |s: &str| match s {
            "a/x" => 0.9,
            "b/y" => 0.1,
            _ => 0.5,
        };
        assert_eq!(pick_group_target(&g, 0, &f), Some("b/y"));
    }

    #[test]
    fn manual_honors_pick() {
        let mut g = group("manual");
        assert_eq!(pick_group_target(&g, 0, &|_| 0.0), None);
        g.pick = Some("c/z".into());
        assert_eq!(pick_group_target(&g, 0, &|_| 0.0), Some("c/z"));
    }

    #[test]
    fn account_pick() {
        assert_eq!(
            pick_account(AccountRoutingMode::Rotate, 2, &[1.0, 2.0, 3.0]),
            Some(2)
        );
        assert_eq!(
            pick_account(AccountRoutingMode::Usage, 0, &[0.5, 0.2, 0.9]),
            Some(1)
        );
        assert_eq!(pick_account(AccountRoutingMode::Rotate, 0, &[]), None);
    }
}
