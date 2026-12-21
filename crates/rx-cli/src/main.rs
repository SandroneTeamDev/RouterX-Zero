use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::Value;

use rx_core::config::{Config, ProviderConfig, RouteGroup};
use rx_core::storage::{Store, default_data_dir, new_secret};

#[derive(Parser)]
#[command(name = "rx", version, about = "RouterX-Zero: a local AI gateway")]
struct Cli {
    #[arg(long, global = true)]
    data: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Serve {
        #[arg(long)]
        addr: Option<String>,
    },
    Info,
    GenKey,
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    Provider {
        #[command(subcommand)]
        cmd: ProviderCmd,
    },
    Key {
        #[command(subcommand)]
        cmd: KeyCmd,
    },
    Account {
        #[command(subcommand)]
        cmd: AccountCmd,
    },
    Model {
        #[command(subcommand)]
        cmd: ModelCmd,
    },
    Group {
        #[command(subcommand)]
        cmd: GroupCmd,
    },
    Test {
        model: String,
        #[arg(long, default_value = "1+1=?")]
        prompt: String,
        #[arg(long)]
        stream: bool,
        #[arg(long, default_value_t = 64)]
        max_tokens: u64,
    },
    Usage {
        #[command(subcommand)]
        cmd: UsageCmd,
    },
    Privacy {
        #[command(subcommand)]
        cmd: PrivacyCmd,
    },
    Backup {
        #[command(subcommand)]
        cmd: BackupCmd,
    },
    Doctor,
}

#[derive(Subcommand)]
enum ConfigCmd {
    Path,
    Show {
        #[arg(long)]
        show_secrets: bool,
    },
    Validate,
    Set {
        key: String,
        value: String,
    },
}

#[derive(Subcommand)]
enum ProviderCmd {
    Builtins,
    AddBuiltin {
        id: String,
    },
    List,
    Show {
        id: String,
    },
    Add {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        base_url: String,
        #[arg(long, default_value = "chat")]
        protocol: String,
        #[arg(long, default_value = "auto")]
        auth_mode: String,
        #[arg(long = "header")]
        headers: Vec<String>,
        #[arg(long = "key")]
        keys: Vec<String>,
        #[arg(long = "model")]
        models: Vec<String>,
    },
    Remove {
        id: String,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
}

#[derive(Subcommand)]
enum KeyCmd {
    List {
        provider: String,
    },
    Add {
        provider: String,
        value: String,
        #[arg(long, default_value = "")]
        label: String,
    },
    Remove {
        provider: String,
        id: String,
    },
    Enable {
        provider: String,
        id: String,
    },
    Disable {
        provider: String,
        id: String,
    },
}

#[derive(Subcommand)]
enum AccountCmd {
    List {
        provider: String,
    },
    Add {
        provider: String,
        #[arg(long)]
        label: String,
        #[arg(long)]
        access: String,
        #[arg(long, default_value = "")]
        refresh: String,
    },
    Remove {
        provider: String,
        id: String,
    },
    Enable {
        provider: String,
        id: String,
    },
    Disable {
        provider: String,
        id: String,
    },
}

#[derive(Subcommand)]
enum ModelCmd {
    List {
        #[arg(long)]
        provider: Option<String>,
    },
    Add {
        provider: String,
        models: Vec<String>,
    },
    Remove {
        provider: String,
        models: Vec<String>,
    },
}

#[derive(Subcommand)]
enum GroupCmd {
    List,
    Add {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "order")]
        strategy: String,
        #[arg(long = "target", required = true)]
        targets: Vec<String>,
        #[arg(long)]
        pick: Option<String>,
    },
    Remove {
        id: String,
    },
    Pick {
        id: String,
        target: String,
    },
}

#[derive(Subcommand)]
enum UsageCmd {
    Summary {
        #[arg(long)]
        days: Option<i64>,
    },
    Rows {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Heatmap,
    Csv {
        #[arg(long, default_value = "all")]
        kind: String,
        #[arg(long)]
        out: Option<String>,
    },
}

#[derive(Subcommand)]
enum PrivacyCmd {
    Test { text: String },
}

#[derive(Subcommand)]
enum BackupCmd {
    Export {
        file: String,
        #[arg(long)]
        password: String,
    },
    Import {
        file: String,
        #[arg(long)]
        password: String,
        #[arg(long)]
        overwrite: bool,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();
    let cli = Cli::parse();
    let dir = cli.data.map(PathBuf::from).unwrap_or_else(default_data_dir);
    match run(cli.cmd, &dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(f)
}

fn store(dir: &PathBuf) -> Store {
    Store::new(dir)
}

fn load(store: &Store) -> Result<Config, String> {
    store.load_or_init().map_err(|e| e.to_string())
}

fn save(store: &Store, cfg: &Config) -> Result<(), String> {
    cfg.validate()?;
    store.save(cfg).map_err(|e| e.to_string())
}

fn run(cmd: Cmd, dir: &PathBuf) -> Result<(), String> {
    let st = store(dir);
    match cmd {
        Cmd::Serve { addr } => {
            let cfg = load(&st)?;
            let listen = addr.unwrap_or_else(|| {
                let host = if cfg.server.host.is_empty() {
                    "0.0.0.0".to_string()
                } else {
                    cfg.server.host.clone()
                };
                format!("{host}:{}", cfg.server.port)
            });
            let addr: std::net::SocketAddr = listen
                .parse()
                .map_err(|_| format!("invalid listen address: {listen}"))?;
            block_on(async move {
                let state = rx_gateway::AppState::new(st, cfg);
                eprintln!("RouterX-Zero listening on http://{addr}");
                rx_gateway::serve(state, addr)
                    .await
                    .map_err(|e| format!("gateway error: {e}"))
            })
        }
        Cmd::Info => {
            let cfg = load(&st)?;
            let keys: usize = cfg.providers.iter().map(|p| p.keys.len()).sum();
            let accounts: usize = cfg.providers.iter().map(|p| p.accounts.len()).sum();
            println!("data dir : {}", dir.display());
            println!("listen   : {}:{}", cfg.server.host, cfg.server.port);
            println!("providers: {}", cfg.providers.len());
            println!("keys     : {keys}");
            println!("accounts : {accounts}");
            println!("groups   : {}", cfg.groups.len());
            let shown = &cfg.server.auth_key.chars().take(10).collect::<String>();
            println!("auth key : {shown}...");
            Ok(())
        }
        Cmd::GenKey => {
            println!("{}", new_secret("rx-"));
            Ok(())
        }
        Cmd::Config { cmd } => config_cmd(cmd, &st),
        Cmd::Provider { cmd } => provider_cmd(cmd, &st),
        Cmd::Key { cmd } => key_cmd(cmd, &st),
        Cmd::Account { cmd } => account_cmd(cmd, &st),
        Cmd::Model { cmd } => model_cmd(cmd, &st),
        Cmd::Group { cmd } => group_cmd(cmd, &st),
        Cmd::Test {
            model,
            prompt,
            stream,
            max_tokens,
        } => block_on(test_cmd(&st, &model, &prompt, stream, max_tokens)),
        Cmd::Usage { cmd } => usage_cmd(cmd, &st),
        Cmd::Privacy { cmd } => privacy_cmd(cmd, &st),
        Cmd::Backup { cmd } => backup_cmd(cmd, &st),
        Cmd::Doctor => doctor(&st),
    }
}

fn config_cmd(cmd: ConfigCmd, st: &Store) -> Result<(), String> {
    match cmd {
        ConfigCmd::Path => {
            println!("{}", st.config_path().display());
            Ok(())
        }
        ConfigCmd::Show { show_secrets } => {
            let cfg = load(st)?;
            let mut v = serde_json::to_value(&cfg).map_err(|e| e.to_string())?;
            if !show_secrets {
                redact(&mut v);
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        ConfigCmd::Validate => {
            let cfg = load(st)?;
            cfg.validate()?;
            println!("ok");
            Ok(())
        }
        ConfigCmd::Set { key, value } => {
            let cfg = load(st)?;
            let mut v = serde_json::to_value(&cfg).map_err(|e| e.to_string())?;
            let parsed: Value = serde_json::from_str(&value).unwrap_or(Value::String(value));
            set_pointer(&mut v, &key, parsed)?;
            let next: Config = serde_json::from_value(v).map_err(|e| e.to_string())?;
            save(st, &next)?;
            println!("{key} updated");
            Ok(())
        }
    }
}

fn redact(v: &mut Value) {
    if let Some(server) = v.get_mut("server").and_then(|s| s.as_object_mut()) {
        for k in ["authKey", "managementKey"] {
            if let Some(s) = server.get(k).and_then(Value::as_str) {
                let head: String = s.chars().take(6).collect();
                server.insert(k.to_string(), Value::String(format!("{head}...")));
            }
        }
    }
    if let Some(ps) = v.get_mut("providers").and_then(Value::as_array_mut) {
        for p in ps {
            redact_provider(p);
        }
    }
}

fn redact_provider(p: &mut Value) {
    if let Some(ks) = p.get_mut("keys").and_then(Value::as_array_mut) {
        for k in ks {
            if let Some(obj) = k.as_object_mut() {
                obj.insert("value".into(), Value::String("***".into()));
            }
        }
    }
    if let Some(acs) = p.get_mut("accounts").and_then(Value::as_array_mut) {
        for a in acs {
            if let Some(obj) = a.as_object_mut() {
                for f in ["token", "access", "refresh"] {
                    if obj.contains_key(f) {
                        obj.insert(f.into(), Value::String("***".into()));
                    }
                }
            }
        }
    }
}

fn set_pointer(v: &mut Value, key: &str, value: Value) -> Result<(), String> {
    let parts: Vec<&str> = key.split('.').collect();
    let mut cur = v;
    for (i, part) in parts.iter().enumerate() {
        if i + 1 == parts.len() {
            let obj = cur
                .as_object_mut()
                .ok_or_else(|| format!("not an object at {key}"))?;
            obj.insert((*part).to_string(), value);
            return Ok(());
        }
        cur = cur
            .get_mut(*part)
            .ok_or_else(|| format!("unknown config key: {key}"))?;
    }
    Err("empty key".into())
}

fn provider_cmd(cmd: ProviderCmd, st: &Store) -> Result<(), String> {
    let mut cfg = load(st)?;
    match cmd {
        ProviderCmd::Builtins => {
            for b in rx_providers::builtin::BUILTINS {
                println!("{:<14} {:<28} {:<12} {}", b.id, b.name, b.kind, b.base_url);
            }
            Ok(())
        }
        ProviderCmd::AddBuiltin { id } => {
            let b = rx_providers::builtin::find(&id)
                .ok_or_else(|| format!("unknown builtin provider: {id}"))?;
            if cfg.provider(&id).is_some() {
                return Err(format!("provider already exists: {id}"));
            }
            cfg.providers.push(rx_providers::builtin::default_config(b));
            save(st, &cfg)?;
            println!("builtin provider added: {id}");
            Ok(())
        }
        ProviderCmd::List => {
            for p in &cfg.providers {
                println!(
                    "{:<14} {:<24} {:<10} {:<10} en={:<5} keys={} accounts={} models={} {}",
                    p.id,
                    p.name,
                    if p.provider_type.is_empty() {
                        p.kind.as_str()
                    } else {
                        p.provider_type.as_str()
                    },
                    if p.protocol.is_empty() {
                        "chat"
                    } else {
                        p.protocol.as_str()
                    },
                    p.enabled,
                    p.keys.len(),
                    p.accounts.len(),
                    p.models.len(),
                    p.base_url
                );
            }
            Ok(())
        }
        ProviderCmd::Show { id } => {
            let p = cfg
                .provider(&id)
                .ok_or_else(|| format!("unknown provider: {id}"))?;
            let mut v = serde_json::to_value(p).map_err(|e| e.to_string())?;
            redact_provider(&mut v);
            println!(
                "{}",
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        ProviderCmd::Add {
            id,
            name,
            base_url,
            protocol,
            auth_mode,
            headers,
            keys,
            models,
        } => {
            if cfg.provider(&id).is_some() {
                return Err(format!("provider already exists: {id}"));
            }
            if ![
                "chat",
                "responses",
                "anthropic",
                "messages",
                "gemini",
                "google",
                "googleai",
            ]
            .contains(&protocol.as_str())
            {
                return Err(format!("unknown protocol: {protocol}"));
            }
            if ![
                "auto",
                "bearer",
                "x-api-key",
                "x-goog-api-key",
                "headers",
                "none",
            ]
            .contains(&auth_mode.as_str())
            {
                return Err(format!("unknown auth mode: {auth_mode}"));
            }
            let mut hdr = std::collections::BTreeMap::new();
            for h in headers {
                let (k, v) = h
                    .split_once(':')
                    .ok_or_else(|| format!("header must be key:value: {h}"))?;
                hdr.insert(k.trim().to_string(), v.trim().to_string());
            }
            let mut p = ProviderConfig {
                id: id.clone(),
                name: name.unwrap_or_else(|| id.clone()),
                provider_type: "custom-api".into(),
                kind: "custom".into(),
                status: "custom".into(),
                enabled: true,
                base_url,
                protocol,
                auth_mode,
                headers: hdr,
                models,
                ..Default::default()
            };
            for k in keys {
                p.keys.push(rx_core::config::KeyConfig {
                    id: format!("k_{}", uuid::Uuid::new_v4().simple()),
                    label: String::new(),
                    value: k,
                    enabled: true,
                });
            }
            cfg.providers.push(p);
            save(st, &cfg)?;
            println!("provider added: {id}");
            Ok(())
        }
        ProviderCmd::Remove { id } => {
            let before = cfg.providers.len();
            cfg.providers.retain(|p| p.id != id);
            if cfg.providers.len() == before {
                return Err(format!("unknown provider: {id}"));
            }
            save(st, &cfg)?;
            println!("provider removed: {id}");
            Ok(())
        }
        ProviderCmd::Enable { id } => set_provider_enabled(&mut cfg, &id, true, st),
        ProviderCmd::Disable { id } => set_provider_enabled(&mut cfg, &id, false, st),
    }
}

fn set_provider_enabled(cfg: &mut Config, id: &str, on: bool, st: &Store) -> Result<(), String> {
    let p = cfg
        .provider_mut(id)
        .ok_or_else(|| format!("unknown provider: {id}"))?;
    p.enabled = on;
    save(st, cfg)?;
    println!("{id} enabled={on}");
    Ok(())
}

fn key_cmd(cmd: KeyCmd, st: &Store) -> Result<(), String> {
    let mut cfg = load(st)?;
    match cmd {
        KeyCmd::List { provider } => {
            let p = cfg
                .provider(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            for k in &p.keys {
                let hidden: String = k.value.chars().take(8).collect();
                println!("{}  {}  enabled={}  {}…", k.id, k.label, k.enabled, hidden);
            }
            Ok(())
        }
        KeyCmd::Add {
            provider,
            value,
            label,
        } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            let id = format!("k_{}", uuid::Uuid::new_v4().simple());
            p.keys.push(rx_core::config::KeyConfig {
                id: id.clone(),
                label,
                value,
                enabled: true,
            });
            save(st, &cfg)?;
            println!("key added: {id}");
            Ok(())
        }
        KeyCmd::Remove { provider, id } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            let before = p.keys.len();
            p.keys.retain(|k| k.id != id && k.label != id);
            if p.keys.len() == before {
                return Err(format!("unknown key: {id}"));
            }
            save(st, &cfg)?;
            println!("key removed: {id}");
            Ok(())
        }
        KeyCmd::Enable { provider, id } => set_key_enabled(&mut cfg, &provider, &id, true, st),
        KeyCmd::Disable { provider, id } => set_key_enabled(&mut cfg, &provider, &id, false, st),
    }
}

fn set_key_enabled(
    cfg: &mut Config,
    provider: &str,
    id: &str,
    on: bool,
    st: &Store,
) -> Result<(), String> {
    let p = cfg
        .provider_mut(provider)
        .ok_or_else(|| format!("unknown provider: {provider}"))?;
    let k = p
        .keys
        .iter_mut()
        .find(|k| k.id == id || k.label == id)
        .ok_or_else(|| format!("unknown key: {id}"))?;
    k.enabled = on;
    save(st, cfg)?;
    println!("{id} enabled={on}");
    Ok(())
}

fn account_cmd(cmd: AccountCmd, st: &Store) -> Result<(), String> {
    let mut cfg = load(st)?;
    match cmd {
        AccountCmd::List { provider } => {
            let p = cfg
                .provider(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            for a in &p.accounts {
                println!(
                    "{}  {}  enabled={}  state={}",
                    a.id, a.label, a.enabled, a.state
                );
            }
            Ok(())
        }
        AccountCmd::Add {
            provider,
            label,
            access,
            refresh,
        } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            let id = format!("a_{}", uuid::Uuid::new_v4().simple());
            p.accounts.push(rx_core::config::AccountConfig {
                id: id.clone(),
                label,
                name: String::new(),
                enabled: true,
                token: String::new(),
                access,
                refresh,
                uid: String::new(),
                domain: String::new(),
                expires_at: 0,
                refresh_expires_at: 0,
                state: String::new(),
                added_at: chrono::Utc::now().timestamp(),
                last_used_at: 0,
                last_error: String::new(),
            });
            save(st, &cfg)?;
            println!("account added: {id}");
            Ok(())
        }
        AccountCmd::Remove { provider, id } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            let before = p.accounts.len();
            p.accounts.retain(|a| a.id != id && a.label != id);
            if p.accounts.len() == before {
                return Err(format!("unknown account: {id}"));
            }
            save(st, &cfg)?;
            println!("account removed: {id}");
            Ok(())
        }
        AccountCmd::Enable { provider, id } => {
            set_account_enabled(&mut cfg, &provider, &id, true, st)
        }
        AccountCmd::Disable { provider, id } => {
            set_account_enabled(&mut cfg, &provider, &id, false, st)
        }
    }
}

fn set_account_enabled(
    cfg: &mut Config,
    provider: &str,
    id: &str,
    on: bool,
    st: &Store,
) -> Result<(), String> {
    let p = cfg
        .provider_mut(provider)
        .ok_or_else(|| format!("unknown provider: {provider}"))?;
    let a = p
        .accounts
        .iter_mut()
        .find(|a| a.id == id || a.label == id)
        .ok_or_else(|| format!("unknown account: {id}"))?;
    a.enabled = on;
    save(st, cfg)?;
    println!("{id} enabled={on}");
    Ok(())
}

fn model_cmd(cmd: ModelCmd, st: &Store) -> Result<(), String> {
    let mut cfg = load(st)?;
    match cmd {
        ModelCmd::List { provider } => {
            for p in &cfg.providers {
                if let Some(want) = &provider
                    && &p.id != want
                {
                    continue;
                }
                for m in &p.models {
                    println!("{}/{}", p.id, m);
                }
            }
            Ok(())
        }
        ModelCmd::Add { provider, models } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            for m in models {
                if !p.models.contains(&m) {
                    p.models.push(m);
                }
            }
            save(st, &cfg)?;
            Ok(())
        }
        ModelCmd::Remove { provider, models } => {
            let p = cfg
                .provider_mut(&provider)
                .ok_or_else(|| format!("unknown provider: {provider}"))?;
            p.models.retain(|m| !models.contains(m));
            save(st, &cfg)?;
            Ok(())
        }
    }
}

fn group_cmd(cmd: GroupCmd, st: &Store) -> Result<(), String> {
    let mut cfg = load(st)?;
    match cmd {
        GroupCmd::List => {
            for g in &cfg.groups {
                println!(
                    "{:<12} {:<20} {:<8} {}",
                    g.id,
                    g.name,
                    g.strategy,
                    g.targets.join(", ")
                );
            }
            Ok(())
        }
        GroupCmd::Add {
            id,
            name,
            strategy,
            targets,
            pick,
        } => {
            if cfg.group(&id).is_some() {
                return Err(format!("group already exists: {id}"));
            }
            let g = RouteGroup {
                id: id.clone(),
                name: name.unwrap_or_else(|| id.clone()),
                strategy,
                targets,
                pick,
            };
            let mut next = cfg.clone();
            next.groups.push(g);
            save(st, &next)?;
            println!("group added: {id}");
            Ok(())
        }
        GroupCmd::Remove { id } => {
            let before = cfg.groups.len();
            cfg.groups.retain(|g| g.id != id);
            if cfg.groups.len() == before {
                return Err(format!("unknown group: {id}"));
            }
            save(st, &cfg)?;
            println!("group removed: {id}");
            Ok(())
        }
        GroupCmd::Pick { id, target } => {
            let g = cfg
                .group_mut(&id)
                .ok_or_else(|| format!("unknown group: {id}"))?;
            if !g.targets.contains(&target) {
                return Err(format!("{target} is not a target of group {id}"));
            }
            g.pick = Some(target);
            save(st, &cfg)?;
            Ok(())
        }
    }
}

fn usage_cmd(cmd: UsageCmd, st: &Store) -> Result<(), String> {
    let rows = rx_core::ledger::read_rows(&st.ledger_dir()).map_err(|e| e.to_string())?;
    match cmd {
        UsageCmd::Summary { days } => {
            let rows = match days {
                Some(d) => {
                    let cutoff = chrono::Utc::now().timestamp() - d.max(0) * 86400;
                    rx_core::ledger::filter_range(&rows, cutoff, i64::MAX)
                }
                None => rows,
            };
            let s = rx_core::ledger::summarize(&rows);
            println!("requests : {}", s.requests);
            println!("failures : {}", s.failures);
            println!("input    : {}", s.input);
            println!("output   : {}", s.output);
            println!("reasoning: {}", s.reasoning);
            println!("cacheRead: {}", s.cache_read);
            println!("avgMs    : {}", s.avg_ms);
            println!("avgTtftMs: {}", s.avg_ttft_ms);
            Ok(())
        }
        UsageCmd::Rows { limit } => {
            let start = rows.len().saturating_sub(limit);
            for r in &rows[start..] {
                let time = chrono::DateTime::from_timestamp(r.ts, 0)
                    .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
                    .unwrap_or_default();
                println!(
                    "{time}  {}  {}/{}  in={} out={} ms={} st={}{}",
                    r.req_id,
                    r.prov,
                    r.model,
                    r.input,
                    r.out,
                    r.ms,
                    r.st,
                    if r.failure_kind.is_empty() {
                        String::new()
                    } else {
                        format!(" {}", r.failure_kind)
                    }
                );
            }
            Ok(())
        }
        UsageCmd::Heatmap => {
            let grid = rx_core::ledger::heatmap(&rows);
            let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            for (i, row) in grid.iter().enumerate() {
                let cells: Vec<String> = row.iter().map(|n| format!("{n:>3}")).collect();
                println!("{} {}", names[i], cells.join(" "));
            }
            Ok(())
        }
        UsageCmd::Csv { kind, out } => {
            let k = rx_core::ledger::CsvKind::parse(&kind)
                .ok_or_else(|| format!("unknown csv kind: {kind}"))?;
            let csv = rx_core::ledger::csv_export(&rows, k);
            match out {
                Some(path) => {
                    std::fs::write(&path, csv).map_err(|e| e.to_string())?;
                    println!("wrote {path}");
                }
                None => print!("{csv}"),
            }
            Ok(())
        }
    }
}

fn privacy_cmd(cmd: PrivacyCmd, st: &Store) -> Result<(), String> {
    match cmd {
        PrivacyCmd::Test { text } => {
            let cfg = load(st)?;
            let r = rx_core::privacy::mask_text(&text, &cfg.privacy);
            println!("{}", r.text);
            println!("masked: {}", r.count);
            Ok(())
        }
    }
}

fn backup_cmd(cmd: BackupCmd, st: &Store) -> Result<(), String> {
    match cmd {
        BackupCmd::Export { file, password } => {
            let cfg = load(st)?;
            let mut v = serde_json::to_value(&cfg).map_err(|e| e.to_string())?;
            if let Some(server) = v.get_mut("server").and_then(|s| s.as_object_mut()) {
                server.insert("authKey".into(), Value::String(String::new()));
                server.insert("managementKey".into(), Value::String(String::new()));
            }
            let payload = serde_json::json!({
                "version": 1,
                "exportedAt": chrono::Utc::now().timestamp(),
                "config": v
            });
            let blob = rx_secure::encrypt_json(&payload, &password).map_err(|e| e.to_string())?;
            std::fs::write(&file, &blob).map_err(|e| e.to_string())?;
            println!("backup written: {file} ({} bytes)", blob.len());
            Ok(())
        }
        BackupCmd::Import {
            file,
            password,
            overwrite,
        } => {
            let blob = std::fs::read(&file).map_err(|e| e.to_string())?;
            let payload: Value =
                rx_secure::decrypt_json(&blob, &password).map_err(|e| e.to_string())?;
            let cfg_value = payload
                .get("config")
                .cloned()
                .ok_or("backup has no config")?;
            let imported: Config = serde_json::from_value(cfg_value).map_err(|e| e.to_string())?;
            imported.validate()?;
            let current = load(st)?;
            let next = if overwrite {
                let mut c = imported;
                c.server.auth_key = current.server.auth_key.clone();
                c.server.management_key = current.server.management_key.clone();
                c
            } else {
                let mut c = current;
                for p in imported.providers {
                    if c.provider(&p.id).is_none() {
                        c.providers.push(p);
                    }
                }
                for g in imported.groups {
                    if c.group(&g.id).is_none() {
                        c.groups.push(g);
                    }
                }
                c
            };
            save(st, &next)?;
            println!(
                "backup imported: {}",
                if overwrite { "overwrite" } else { "merge" }
            );
            Ok(())
        }
    }
}

fn doctor(st: &Store) -> Result<(), String> {
    let cfg = load(st)?;
    cfg.validate()?;
    println!(
        "config ok: {} providers, {} groups",
        cfg.providers.len(),
        cfg.groups.len()
    );
    for p in &cfg.providers {
        let creds = rx_providers::credentials(p);
        if p.enabled && creds.is_empty() {
            println!("warn: provider {} is enabled but has no credentials", p.id);
        }
    }
    let _ = cfg;
    println!("data dir: {}", st.dir().display());
    Ok(())
}

fn to_proto(p: rx_providers::UpstreamProtocol) -> rx_proto::Protocol {
    match p {
        rx_providers::UpstreamProtocol::Chat => rx_proto::Protocol::Chat,
        rx_providers::UpstreamProtocol::Responses => rx_proto::Protocol::Responses,
        rx_providers::UpstreamProtocol::Anthropic => rx_proto::Protocol::Messages,
        rx_providers::UpstreamProtocol::Gemini => rx_proto::Protocol::Gemini,
    }
}

async fn test_cmd(
    st: &Store,
    model: &str,
    prompt: &str,
    stream: bool,
    max_tokens: u64,
) -> Result<(), String> {
    let cfg = load(st)?;
    let state = rx_gateway::AppState::new(Store::new(st.dir().to_path_buf()), cfg.clone());
    let (pid, model) = rx_gateway::resolve_provider_model(&state, model)?;
    let provider = cfg
        .provider(&pid)
        .filter(|p| p.enabled)
        .ok_or_else(|| format!("provider is disabled or unknown: {pid}"))?
        .clone();
    let creds = rx_providers::credentials(&provider);
    let (cid, secret) = creds
        .first()
        .cloned()
        .ok_or_else(|| format!("no available credentials for provider: {pid}"))?;
    let model = provider.model_aliases.get(&model).cloned().unwrap_or(model);
    let target = rx_providers::build_target(&provider, &secret, &cid);
    let mut canon = rx_proto::CanonicalRequest::new(&model);
    canon.messages.push(rx_proto::Message::text("user", prompt));
    canon.max_tokens = Some(max_tokens);
    canon.stream = stream;
    let body = canon.to_protocol(to_proto(target.protocol));
    let url = target.inference_url(&model, stream);
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(
            cfg.guard.connect_timeout_seconds.max(1),
        ))
        .build()
        .map_err(|e| e.to_string())?;
    let mut builder = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(
            cfg.guard.request_timeout_seconds.max(1),
        ))
        .json(&body);
    for (k, v) in &target.headers {
        builder = builder.header(k, v);
    }
    let resp = builder.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.map_err(|e| e.to_string())?;
        return Err(format!("upstream HTTP {}: {}", status.as_u16(), text));
    }
    let is_sse = resp
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("text/event-stream"));
    let result = if stream && is_sse {
        use futures_util::StreamExt;
        let mut parser = rx_proto::SseParser::new();
        let mut bridge = rx_proto::StreamBridge::new(
            rx_proto::Protocol::Chat,
            to_proto(target.protocol),
            "rx_test",
            &model,
        );
        let mut bytes = resp.bytes_stream();
        let mut pending: Vec<u8> = Vec::new();
        while let Some(chunk) = bytes.next().await {
            let b = chunk.map_err(|e| e.to_string())?;
            pending.extend_from_slice(&b);
            let valid = match std::str::from_utf8(&pending) {
                Ok(_) => pending.len(),
                Err(e) if e.error_len().is_none() => e.valid_up_to(),
                Err(_) => return Err("upstream event stream contains invalid UTF-8".into()),
            };
            if valid == 0 {
                continue;
            }
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            pending.drain(..valid);
            for event in parser.push(&text) {
                for out in bridge.push(&event) {
                    print_stream_event(&out);
                }
                if let Some(error) = bridge.error() {
                    return Err(error.to_string());
                }
            }
        }
        if !pending.is_empty() {
            return Err("upstream event stream ended with incomplete UTF-8".into());
        }
        if let Some(event) = parser.finish() {
            for out in bridge.push(&event) {
                print_stream_event(&out);
            }
        }
        if let Some(error) = bridge.error() {
            return Err(error.to_string());
        }
        for out in bridge.finish() {
            print_stream_event(&out);
        }
        if let Some(error) = bridge.error() {
            return Err(error.to_string());
        }
        println!();
        bridge.response()
    } else {
        if is_sse {
            return Err("upstream returned an unexpected event stream".into());
        }
        let value: Value = resp.json().await.map_err(|e| e.to_string())?;
        rx_proto::response::validate_response(to_proto(target.protocol), &value)?;
        if target.protocol == rx_providers::UpstreamProtocol::Gemini
            && rx_proto::gemini::has_native_parts(&value)
        {
            return Err("native Gemini response parts cannot be displayed by rx test; use the native Gemini endpoint".into());
        }
        let response =
            rx_proto::CanonicalResponse::from_protocol(to_proto(target.protocol), &value);
        println!("{}", response.text);
        response
    };
    println!(
        "usage: in={} out={} total={}",
        result.usage.input,
        result.usage.output,
        result.usage.totals()
    );
    Ok(())
}

fn print_stream_event(ev: &rx_proto::SseEvent) {
    if let Ok(v) = serde_json::from_str::<Value>(&ev.data)
        && let Some(choices) = v.get("choices").and_then(Value::as_array)
    {
        for c in choices {
            if let Some(d) = c.get("delta")
                && let Some(t) = d.get("content").and_then(Value::as_str)
            {
                print!("{t}");
                use std::io::Write;
                let _ = std::io::stdout().flush();
            }
        }
    }
}
