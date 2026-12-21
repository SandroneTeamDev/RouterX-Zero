use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_rx")
}

fn tempdir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("rx-cli-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .arg("--data")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "command {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn info_initializes_data_dir() {
    let d = tempdir("info");
    let out = ok(&d, &["info"]);
    assert!(out.contains("data dir"));
    assert!(out.contains("providers: 0"));
    assert!(d.join("config.json").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn gen_key_shape() {
    let d = tempdir("genkey");
    let out = ok(&d, &["gen-key"]);
    assert!(out.trim().starts_with("rx-"));
    assert_eq!(out.trim().len(), 35);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn provider_crud() {
    let d = tempdir("provider");
    let out = ok(
        &d,
        &[
            "provider",
            "add",
            "acme",
            "--name",
            "Acme",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--key",
            "sk-1",
            "--model",
            "gpt-x",
        ],
    );
    assert!(out.contains("provider added"));
    let out = ok(&d, &["provider", "list"]);
    assert!(out.contains("acme"));
    assert!(out.contains("keys=1"));
    let out = ok(&d, &["provider", "show", "acme"]);
    assert!(out.contains("custom-api"));
    assert!(!out.contains("sk-1"));
    ok(&d, &["provider", "disable", "acme"]);
    assert!(ok(&d, &["provider", "list"]).contains("en=false"));
    ok(&d, &["provider", "enable", "acme"]);
    ok(&d, &["provider", "remove", "acme"]);
    assert!(ok(&d, &["provider", "list"]).is_empty());
    let out = run(&d, &["provider", "remove", "acme"]);
    assert!(!out.status.success());
    let out = run(
        &d,
        &[
            "provider",
            "add",
            "x",
            "--base-url",
            "http://a/v1",
            "--protocol",
            "weird",
        ],
    );
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn key_and_model_commands() {
    let d = tempdir("keys");
    ok(
        &d,
        &[
            "provider",
            "add",
            "acme",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--key",
            "sk-1",
        ],
    );
    let out = ok(&d, &["key", "add", "acme", "sk-2", "--label", "backup"]);
    assert!(out.contains("key added"));
    let list = ok(&d, &["key", "list", "acme"]);
    assert_eq!(list.lines().count(), 2);
    assert!(list.contains("backup"));
    ok(&d, &["key", "disable", "acme", "backup"]);
    assert!(ok(&d, &["key", "list", "acme"]).contains("enabled=false"));
    ok(&d, &["key", "remove", "acme", "backup"]);
    assert_eq!(ok(&d, &["key", "list", "acme"]).lines().count(), 1);
    ok(&d, &["model", "add", "acme", "gpt-x", "gpt-y"]);
    let out = ok(&d, &["model", "list", "--provider", "acme"]);
    assert_eq!(out.lines().count(), 2);
    ok(&d, &["model", "remove", "acme", "gpt-y"]);
    assert_eq!(ok(&d, &["model", "list"]).lines().count(), 1);
    let out = run(&d, &["key", "list", "missing"]);
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn account_commands() {
    let d = tempdir("accounts");
    ok(
        &d,
        &[
            "provider",
            "add",
            "pool",
            "--base-url",
            "http://127.0.0.1:9/v1",
        ],
    );
    let out = ok(
        &d,
        &["account", "add", "pool", "--label", "a1", "--access", "tok"],
    );
    assert!(out.contains("account added"));
    assert!(ok(&d, &["account", "list", "pool"]).contains("a1"));
    ok(&d, &["account", "disable", "pool", "a1"]);
    assert!(ok(&d, &["account", "list", "pool"]).contains("enabled=false"));
    ok(&d, &["account", "remove", "pool", "a1"]);
    assert!(ok(&d, &["account", "list", "pool"]).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn group_commands_and_config_set() {
    let d = tempdir("groups");
    ok(
        &d,
        &[
            "provider",
            "add",
            "a",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--model",
            "x",
        ],
    );
    ok(
        &d,
        &[
            "provider",
            "add",
            "b",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--model",
            "y",
        ],
    );
    let out = ok(
        &d,
        &[
            "group",
            "add",
            "g1",
            "--strategy",
            "rotate",
            "--target",
            "a/x",
            "--target",
            "b/y",
        ],
    );
    assert!(out.contains("group added"));
    let out = ok(&d, &["group", "list"]);
    assert!(out.contains("rotate"));
    assert!(out.contains("a/x, b/y"));
    ok(&d, &["group", "pick", "g1", "b/y"]);
    ok(&d, &["config", "set", "routing.groupsEnabled", "true"]);
    let cfg = ok(&d, &["config", "show", "--show-secrets"]);
    assert!(cfg.contains("\"groupsEnabled\": true"));
    let bad = run(&d, &["group", "add", "g2", "--target", "nope"]);
    assert!(!bad.status.success());
    let bad = run(&d, &["config", "set", "nope.field", "1"]);
    assert!(!bad.status.success());
    ok(&d, &["group", "remove", "g1"]);
    assert!(ok(&d, &["group", "list"]).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn privacy_and_usage_commands() {
    let d = tempdir("privacy");
    let out = ok(&d, &["privacy", "test", "mail a@b.com phone 13812345678"]);
    assert!(out.contains("[EMAIL]"));
    assert!(out.contains("[PHONE]"));
    assert!(out.contains("masked: 2"));
    let out = ok(&d, &["usage", "summary"]);
    assert!(out.contains("requests : 0"));
    let out = ok(&d, &["usage", "csv", "--kind", "all"]);
    assert!(out.contains("request_id"));
    let out = ok(&d, &["usage", "csv", "--kind", "summary"]);
    assert!(out.contains("TOTAL"));
    let out = ok(&d, &["usage", "heatmap"]);
    assert!(out.contains("Mon"));
    let bad = run(&d, &["usage", "csv", "--kind", "weird"]);
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn backup_roundtrip() {
    let a = tempdir("backup-a");
    ok(
        &a,
        &[
            "provider",
            "add",
            "acme",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--key",
            "sk-1",
        ],
    );
    let file = a.join("out.rxbk");
    let out = ok(
        &a,
        &[
            "backup",
            "export",
            file.to_str().unwrap(),
            "--password",
            "pw1",
        ],
    );
    assert!(out.contains("backup written"));
    let b = tempdir("backup-b");
    ok(&b, &["info"]);
    ok(
        &b,
        &[
            "backup",
            "import",
            file.to_str().unwrap(),
            "--password",
            "pw1",
        ],
    );
    assert!(ok(&b, &["provider", "list"]).contains("acme"));
    let bad = run(
        &b,
        &[
            "backup",
            "import",
            file.to_str().unwrap(),
            "--password",
            "nope",
        ],
    );
    assert!(!bad.status.success());
    let raw = std::fs::read(&file).unwrap();
    assert_eq!(&raw[..4], b"RXBK");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

#[test]
fn doctor_and_validate() {
    let d = tempdir("doctor");
    ok(
        &d,
        &[
            "provider",
            "add",
            "acme",
            "--base-url",
            "http://127.0.0.1:9/v1",
        ],
    );
    let out = ok(&d, &["doctor"]);
    assert!(out.contains("config ok"));
    assert!(out.contains("warn: provider acme is enabled but has no credentials"));
    assert_eq!(ok(&d, &["config", "validate"]).trim(), "ok");
    let _ = std::fs::remove_dir_all(&d);
}

fn spawn_mock_chat() -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let mut data = Vec::new();
        loop {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if data.windows(4).any(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&data).to_string();
                if let Some(cl) = head
                    .lines()
                    .find(|l| l.to_lowercase().starts_with("content-length:"))
                    .and_then(|l| l.split(':').nth(1))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                {
                    let header_end = data
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|i| i + 4)
                        .unwrap_or(0);
                    if data.len() >= header_end + cl {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let body = r#"{"id":"c1","object":"chat.completion","model":"gpt-test","choices":[{"index":0,"message":{"role":"assistant","content":"mock reply"},"finish_reason":"stop"}],"usage":{"prompt_tokens":4,"completion_tokens":2,"total_tokens":6}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn test_command_hits_upstream() {
    let (base, handle) = spawn_mock_chat();
    let d = tempdir("test");
    ok(
        &d,
        &[
            "provider",
            "add",
            "mock",
            "--base-url",
            &base,
            "--key",
            "sk-x",
            "--model",
            "gpt-test",
        ],
    );
    let out = ok(&d, &["test", "mock/gpt-test"]);
    assert!(out.contains("mock reply"));
    assert!(out.contains("usage: in=4 out=2 total=6"));
    handle.join().unwrap();
    let bad = run(&d, &["test", "missing/x"]);
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

fn spawn_mock_gemini(mode: &str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mode = mode.to_string();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            request.extend_from_slice(&buffer[..n]);
            if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..end]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if request.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let (content_type, body) = match mode.as_str() {
            "stream" => (
                "text/event-stream",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"mock 世界\"}]}}]}\n\ndata: {\"candidates\":[{\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":2,\"thoughtsTokenCount\":1}}\n\n",
            ),
            "error" => (
                "text/event-stream",
                "data: {\"error\":{\"message\":\"stream quota failure\",\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\"}}\n\n",
            ),
            "truncated" => (
                "text/event-stream",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"partial\"}]}}]}\n\n",
            ),
            "invalid" => ("application/json", "{\"bad\":\"shape\"}"),
            _ => (
                "application/json",
                "{\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"mock 世界\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":2,\"thoughtsTokenCount\":1}}",
            ),
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        for chunk in response.as_bytes().chunks(7) {
            stream.write_all(chunk).unwrap();
        }
        stream.flush().unwrap();
        String::from_utf8(request).unwrap()
    });
    (format!("http://{addr}/v1beta"), handle)
}

#[test]
fn gemini_provider_auth_modes_and_aliases_are_accepted() {
    let d = tempdir("gemini-provider");
    for protocol in ["gemini", "google", "googleai"] {
        ok(
            &d,
            &[
                "provider",
                "add",
                protocol,
                "--base-url",
                "https://example.test/v1beta",
                "--protocol",
                protocol,
                "--auth-mode",
                "x-goog-api-key",
                "--key",
                "secret-key",
            ],
        );
        let output = ok(&d, &["provider", "show", protocol]);
        assert!(output.contains("x-goog-api-key"));
        assert!(!output.contains("secret-key"));
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn gemini_test_command_json_stream_fallback_and_model_alias() {
    for mode in ["json", "stream", "fallback"] {
        let (base, handle) = spawn_mock_gemini(mode);
        let d = tempdir("gemini-test");
        ok(
            &d,
            &[
                "provider",
                "add",
                "google",
                "--base-url",
                &base,
                "--protocol",
                "gemini",
                "--key",
                "upstream-key",
                "--model",
                "gemini-test",
            ],
        );
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.join("config.json")).unwrap()).unwrap();
        value["providers"][0]["modelAliases"] = serde_json::json!({"friendly":"gemini-test"});
        std::fs::write(d.join("config.json"), serde_json::to_vec(&value).unwrap()).unwrap();
        let mut args = vec![
            "test",
            "google/friendly",
            "--prompt",
            "hi",
            "--max-tokens",
            "17",
        ];
        if mode != "json" {
            args.push("--stream");
        }
        let output = ok(&d, &args);
        assert!(output.contains("mock 世界"), "{output}");
        assert!(output.contains("usage: in=4 out=3 total=7"), "{output}");
        let request = handle.join().unwrap();
        let action = if mode == "json" {
            "generateContent"
        } else {
            "streamGenerateContent?alt=sse"
        };
        assert!(
            request.starts_with(&format!(
                "POST /v1beta/models/gemini-test:{action} HTTP/1.1"
            )),
            "{request}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-goog-api-key: upstream-key")
        );
        let body: serde_json::Value =
            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 17);
        assert!(body.get("stream").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn gemini_test_command_rejects_stream_errors_and_invalid_completions() {
    for mode in ["error", "truncated", "invalid"] {
        let (base, handle) = spawn_mock_gemini(mode);
        let d = tempdir("gemini-errors");
        ok(
            &d,
            &[
                "provider",
                "add",
                "google",
                "--base-url",
                &base,
                "--protocol",
                "gemini",
                "--key",
                "upstream-key",
            ],
        );
        let output = run(&d, &["test", "google/gemini-test", "--stream"]);
        assert!(!output.status.success(), "{mode}");
        let error = String::from_utf8_lossy(&output.stderr);
        let expected = match mode {
            "error" => "stream quota failure",
            "truncated" => "ended before a completion",
            _ => "invalid completion",
        };
        assert!(error.contains(expected), "{error}");
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }
}
