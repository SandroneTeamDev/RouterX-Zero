use std::collections::BTreeMap;

use regex::Regex;
use rx_proto::{CanonicalRequest, Part};
use serde_json::Value;

use crate::config::MiddlewareConfig;

pub fn apply(cfg: &MiddlewareConfig, req: &mut CanonicalRequest) {
    if let Some(mapped) = cfg.model_map.get(&req.model) {
        req.model = mapped.clone();
    }
    if !cfg.system_prompt.is_empty() {
        match &mut req.system {
            Some(s) => {
                s.push('\n');
                s.push_str(&cfg.system_prompt);
            }
            None => req.system = Some(cfg.system_prompt.clone()),
        }
    }
    if cfg.think_tags.enabled && cfg.think_tags.mode == "strip" {
        for m in &mut req.messages {
            for p in &mut m.parts {
                if let Part::Text(t) = p {
                    *t = strip_think(t);
                }
            }
        }
    }
    if cfg.word_guard.enabled {
        let wg = &cfg.word_guard;
        let mask = if wg.mask_with.is_empty() {
            "***"
        } else {
            wg.mask_with.as_str()
        };
        let patterns: Vec<Regex> = wg
            .patterns
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();
        let remove = wg.mode == "remove";
        for m in &mut req.messages {
            for p in &mut m.parts {
                if let Part::Text(t) = p {
                    for w in &wg.words {
                        if !w.is_empty() {
                            *t = if remove {
                                t.replace(w, "")
                            } else {
                                t.replace(w, mask)
                            };
                        }
                    }
                    for re in &patterns {
                        *t = if remove {
                            re.replace_all(t, "").into_owned()
                        } else {
                            re.replace_all(t, mask).into_owned()
                        };
                    }
                }
            }
        }
    }
}

pub fn strip_think(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 7..];
        match after.find("</think>") {
            Some(end) => rest = &after[end + 8..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.trim_start_matches('\n').to_string()
}

pub fn apply_param_override(set: &BTreeMap<String, Value>, body: &mut Value) {
    if let Some(obj) = body.as_object_mut() {
        for (k, v) in set {
            obj.insert(k.clone(), v.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rx_proto::Message;

    fn request() -> CanonicalRequest {
        let mut r = CanonicalRequest::new("a/m");
        r.system = Some("sys".into());
        r.messages
            .push(Message::text("user", "hello <think>secret</think>world"));
        r
    }

    #[test]
    fn model_map_and_system_prompt() {
        let mut cfg = MiddlewareConfig::default();
        cfg.model_map.insert("a/m".into(), "b/n".into());
        cfg.system_prompt = "be brief".into();
        let mut r = request();
        apply(&cfg, &mut r);
        assert_eq!(r.model, "b/n");
        assert_eq!(r.system.as_deref(), Some("sys\nbe brief"));
    }

    #[test]
    fn think_tags_are_stripped() {
        let cfg = MiddlewareConfig::default();
        let mut r = request();
        apply(&cfg, &mut r);
        let text = match &r.messages[0].parts[0] {
            Part::Text(t) => t.clone(),
            _ => String::new(),
        };
        assert_eq!(text, "hello world");
    }

    #[test]
    fn unclosed_think_is_dropped() {
        assert_eq!(strip_think("a<think>rest"), "a");
        assert_eq!(strip_think("abc"), "abc");
    }

    #[test]
    fn word_guard_masks_words_and_patterns() {
        let mut cfg = MiddlewareConfig::default();
        cfg.word_guard.words = vec!["secret".into()];
        cfg.word_guard.patterns = vec![r"\d{3,}".into()];
        cfg.word_guard.mask_with = "[x]".into();
        let mut r = CanonicalRequest::new("m");
        r.messages.push(Message::text("user", "my secret is 12345"));
        apply(&cfg, &mut r);
        let text = match &r.messages[0].parts[0] {
            Part::Text(t) => t.clone(),
            _ => String::new(),
        };
        assert_eq!(text, "my [x] is [x]");
    }

    #[test]
    fn param_override_sets_top_level_keys() {
        let mut set = BTreeMap::new();
        set.insert("temperature".to_string(), serde_json::json!(0.2));
        let mut body = serde_json::json!({"model": "m", "temperature": 1.0});
        apply_param_override(&set, &mut body);
        assert_eq!(body["temperature"], 0.2);
    }
}
