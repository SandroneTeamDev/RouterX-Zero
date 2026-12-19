//! Gateway auth: inference key and management key.

use hyper::HeaderMap;

/// Extract a bearer token from headers or a `?key=` query string.
pub fn extract_key_parts(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    if let Some(a) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(rest) = a
            .strip_prefix("Bearer ")
            .or_else(|| a.strip_prefix("bearer "))
        {
            let t = rest.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(k) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        if !k.trim().is_empty() {
            return Some(k.trim().to_string());
        }
    }
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("key=") {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

pub fn extract_key(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    extract_key_parts(headers, query)
}

pub fn inference_authorized(headers: &HeaderMap, query: Option<&str>, auth_key: &str) -> bool {
    if auth_key.is_empty() {
        return true;
    }
    extract_key_parts(headers, query)
        .map(|k| k == auth_key)
        .unwrap_or(false)
}

pub fn management_authorized(
    headers: &HeaderMap,
    query: Option<&str>,
    management_key: &str,
) -> bool {
    if management_key.is_empty() {
        return true;
    }
    let h = headers
        .get("x-all-in-management")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());
    if let Some(k) = h {
        if k == management_key {
            return true;
        }
    }
    extract_key_parts(headers, query)
        .map(|k| k == management_key)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::HeaderValue;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                hyper::header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    #[test]
    fn bearer_and_x_api_key() {
        let h = headers(&[("authorization", "Bearer abc")]);
        assert_eq!(extract_key(&h, None).as_deref(), Some("abc"));
        let h = headers(&[("x-api-key", "xyz")]);
        assert_eq!(extract_key(&h, None).as_deref(), Some("xyz"));
    }

    #[test]
    fn query_key_and_auth_check() {
        let h = HeaderMap::new();
        assert_eq!(extract_key(&h, Some("key=q1&x=2")).as_deref(), Some("q1"));
        assert!(inference_authorized(&h, Some("key=q1"), "q1"));
        assert!(!inference_authorized(&h, Some("key=q1"), "other"));
        assert!(inference_authorized(&h, None, ""));
    }

    #[test]
    fn management_header() {
        let h = headers(&[("x-all-in-management", "m")]);
        assert!(management_authorized(&h, None, "m"));
        assert!(!management_authorized(&h, None, "n"));
    }
}
