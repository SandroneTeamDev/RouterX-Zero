//! Privacy masking for outbound prompt text.
//!
//! Rust's `regex` crate has no look-around, so boundary checks are done
//! manually (the Java original used negative look-behind/look-ahead).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::config::PrivacyConfig;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MaskStats {
    pub total: usize,
    pub by_kind: std::collections::BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaskResult {
    pub text: String,
    pub count: usize,
}

#[derive(Clone, Copy)]
enum Boundary {
    None,
    NotAlnum,
    NotDigit,
    NotEmailChar,
}

fn pat(re: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    re.get_or_init(|| Regex::new(src).expect("valid privacy regex"))
}

fn re_api_key() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(
        &R,
        r"(sk-[A-Za-z0-9][A-Za-z0-9_-]{19,}|ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{30,}|xox[baprs]-[A-Za-z0-9]{10,}|AIza[0-9A-Za-z\-_]{35}|Bearer\s+[A-Za-z0-9\-_.]{24,})",
    )
}

fn re_email() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(&R, r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,7}")
}

fn re_phone() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(&R, r"(?:\+?\d{1,3}[- ]?)?1[3-9]\d{9}")
}

fn re_id() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(
        &R,
        r"[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]",
    )
}

fn re_bank() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(&R, r"\d{16,19}")
}

fn re_landline() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    pat(&R, r"0\d{2,3}[- ]?\d{7,8}")
}

fn boundary_ok(text: &str, start: usize, end: usize, kind: Boundary) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    match kind {
        Boundary::None => true,
        Boundary::NotAlnum => {
            let b_ok = before.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true);
            let a_ok = after.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true);
            b_ok && a_ok
        }
        Boundary::NotDigit => {
            let b_ok = before.map(|c| !c.is_ascii_digit()).unwrap_or(true);
            let a_ok = after.map(|c| !c.is_ascii_digit()).unwrap_or(true);
            b_ok && a_ok
        }
        Boundary::NotEmailChar => {
            let b_ok = before
                .map(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')))
                .unwrap_or(true);
            let a_ok = after
                .map(|c| !(c.is_ascii_alphanumeric() || c == '-'))
                .unwrap_or(true);
            b_ok && a_ok
        }
    }
}

/// Replace every regex match that passes the boundary check with `placeholder`.
fn replace_masked(text: &str, re: &Regex, placeholder: &str, kind: Boundary) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut count = 0usize;
    for m in re.find_iter(text) {
        if !boundary_ok(text, m.start(), m.end(), kind) {
            continue;
        }
        out.push_str(&text[last..m.start()]);
        out.push_str(placeholder);
        last = m.end();
        count += 1;
    }
    if last == 0 && count == 0 {
        return (text.to_string(), 0);
    }
    out.push_str(&text[last..]);
    (out, count)
}

pub fn mask_text(text: &str, cfg: &PrivacyConfig) -> MaskResult {
    if !cfg.enabled || text.is_empty() {
        return MaskResult {
            text: text.to_string(),
            count: 0,
        };
    }
    let mut out = text.to_string();
    let mut count = 0usize;
    if cfg.mask_api_keys {
        let (s, n) = replace_masked(&out, re_api_key(), "[API_KEY]", Boundary::NotAlnum);
        out = s;
        count += n;
    }
    if cfg.mask_emails {
        let (s, n) = replace_masked(&out, re_email(), "[EMAIL]", Boundary::NotEmailChar);
        out = s;
        count += n;
    }
    if cfg.mask_phones {
        let (s, n) = replace_masked(&out, re_phone(), "[PHONE]", Boundary::NotDigit);
        out = s;
        count += n;
    }
    if cfg.mask_ids {
        let (s, n) = replace_masked(&out, re_id(), "[ID]", Boundary::NotDigit);
        out = s;
        count += n;
    }
    if cfg.mask_bank_cards {
        let (s, n) = replace_masked(&out, re_bank(), "[BANK_CARD]", Boundary::NotDigit);
        out = s;
        count += n;
    }
    if cfg.mask_landlines {
        let (s, n) = replace_masked(&out, re_landline(), "[LANDLINE]", Boundary::NotDigit);
        out = s;
        count += n;
    }
    for p in &cfg.custom_patterns {
        if p.is_empty() {
            continue;
        }
        if let Ok(re) = Regex::new(p) {
            let (s, n) = replace_masked(&out, &re, "[CUSTOM]", Boundary::None);
            out = s;
            count += n;
        }
    }
    MaskResult { text: out, count }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_phone_in_chinese_text() {
        let cfg = PrivacyConfig::default();
        let r = mask_text("我的手机号是13812345678，请联系", &cfg);
        assert_eq!(r.count, 1);
        assert!(r.text.contains("[PHONE]"));
        assert!(!r.text.contains("13812345678"));
    }

    #[test]
    fn masks_email_and_key() {
        let cfg = PrivacyConfig::default();
        let r = mask_text("mail me a@b.com with sk-abcdefghijklmnopqrstuvwx", &cfg);
        assert!(r.text.contains("[EMAIL]"));
        assert!(r.text.contains("[API_KEY]"));
    }

    #[test]
    fn disabled_is_noop() {
        let cfg = PrivacyConfig {
            enabled: false,
            ..Default::default()
        };
        let r = mask_text("a@b.com", &cfg);
        assert_eq!(r.text, "a@b.com");
        assert_eq!(r.count, 0);
    }

    #[test]
    fn does_not_eat_digits_inside_longer_number() {
        let cfg = PrivacyConfig::default();
        let r = mask_text("id 9138123456781234", &cfg);
        assert!(!r.text.contains("13812345678"));
        assert!(r.text.contains("[BANK_CARD]"));
    }
}
