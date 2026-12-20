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
