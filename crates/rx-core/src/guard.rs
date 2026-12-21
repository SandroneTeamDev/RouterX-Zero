use rx_proto::CanonicalRequest;

use crate::config::GuardConfig;

pub fn estimate_tokens(text: &str) -> u64 {
    let mut cjk = 0u64;
    let mut other = 0u64;
    for c in text.chars() {
        if c.is_ascii() {
            other += 1;
        } else {
            cjk += 1;
        }
    }
    cjk + other.div_ceil(4)
}

pub fn request_tokens(req: &CanonicalRequest) -> u64 {
    let mut total = req.system.as_deref().map(estimate_tokens).unwrap_or(0);
    for m in &req.messages {
        for p in &m.parts {
            total += match p {
                rx_proto::Part::Text(t) | rx_proto::Part::Thinking(t) => estimate_tokens(t),
                rx_proto::Part::ToolResult { content, .. } => estimate_tokens(content),
                rx_proto::Part::ToolUse { input, .. } => estimate_tokens(&input.to_string()),
                rx_proto::Part::Image(_) | rx_proto::Part::Gemini(_) => 256,
            };
        }
    }
    total
}

pub fn apply(cfg: &GuardConfig, req: &mut CanonicalRequest) -> usize {
    if !cfg.enabled {
        return 0;
    }
    if cfg.max_output_tokens > 0 && req.max_tokens.is_none() {
        req.max_tokens = Some(cfg.max_output_tokens);
    }
    if cfg.max_context_tokens == 0 {
        return 0;
    }
    let budget = cfg
        .max_context_tokens
        .saturating_sub(cfg.reserve_tokens)
        .max(1);
    let mut dropped = 0;
    while req.messages.len() > cfg.keep_recent && request_tokens(req) > budget {
        req.messages.remove(0);
        dropped += 1;
    }
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;
    use rx_proto::Message;

    fn long_request(n: usize, words: usize) -> CanonicalRequest {
        let mut r = CanonicalRequest::new("m");
        for i in 0..n {
            r.messages.push(Message::text(
                "user",
                &format!("{i} {}", "word ".repeat(words)),
            ));
        }
        r
    }

    #[test]
    fn estimate_counts_cjk_heavier() {
        assert!(estimate_tokens("你好世界") >= 4);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert!(!estimate_tokens("hello world").eq(&0));
    }

    #[test]
    fn trims_oldest_but_keeps_recent() {
        let cfg = GuardConfig {
            enabled: true,
            max_context_tokens: 120,
            reserve_tokens: 20,
            keep_recent: 2,
            ..Default::default()
        };
        let mut r = long_request(10, 8);
        let before = r.messages.len();
        let dropped = apply(&cfg, &mut r);
        assert!(dropped > 0);
        assert_eq!(r.messages.len(), before - dropped);
        assert!(r.messages.len() >= 2);
        assert!(request_tokens(&r) <= 100 || r.messages.len() == 2);
    }

    #[test]
    fn disabled_guard_does_nothing() {
        let cfg = GuardConfig::default();
        let mut r = long_request(10, 8);
        assert_eq!(apply(&cfg, &mut r), 0);
        assert_eq!(r.messages.len(), 10);
    }

    #[test]
    fn max_output_tokens_sets_default() {
        let cfg = GuardConfig {
            enabled: true,
            max_output_tokens: 99,
            ..Default::default()
        };
        let mut r = CanonicalRequest::new("m");
        apply(&cfg, &mut r);
        assert_eq!(r.max_tokens, Some(99));
    }
}
