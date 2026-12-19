//! `rx` — RouterX-Zero headless command line.

use std::net::SocketAddr;
use std::sync::Arc;

use clap::{Parser, Subcommand};

use rx_core::storage::{Store, default_data_dir};
use rx_gateway::AppState;

#[derive(Parser)]
#[command(name = "rx", version, about = "RouterX-Zero: a local AI gateway")]
struct Cli {
    /// Data directory (overrides RX_DATA_DIR / platform default).
    #[arg(long, global = true)]
    data: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the gateway in the foreground.
    Serve {
        /// Override listen address, e.g. 127.0.0.1:3435
        #[arg(long)]
        addr: Option<String>,
    },
    /// Print where the data lives and the current summary.
    Info,
    /// Generate a fresh random gateway key.
    GenKey,
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let dir = cli
        .data
        .map(std::path::PathBuf::from)
        .unwrap_or_else(default_data_dir);

    match cli.cmd {
        Cmd::Info => {
            let store = Store::new(&dir);
            let cfg = store.load_or_init().expect("load config");
            println!("data dir : {}", dir.display());
            println!("listen   : {}:{}", cfg.server.host, cfg.server.port);
            println!("providers: {}", cfg.providers.len());
            println!("groups   : {}", cfg.groups.len());
            println!(
                "auth key : {}...",
                &cfg.server.auth_key.chars().take(8).collect::<String>()
            );
        }
        Cmd::GenKey => {
            println!("{}", rx_core::storage::new_secret("rx-"));
        }
        Cmd::Serve { addr } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(async move {
                let store = Store::new(&dir);
                let cfg = store.load_or_init().expect("load config");
                let listen =
                    addr.unwrap_or_else(|| format!("{}:{}", cfg.server.host, cfg.server.port));
                let addr: SocketAddr = listen.parse().expect("invalid listen address");
                let state = AppState::new(store, cfg);
                tracing::info!("RouterX-Zero gateway listening on http://{addr}");
                if let Err(e) = rx_gateway::serve(Arc::clone(&state), addr).await {
                    eprintln!("gateway error: {e}");
                    std::process::exit(1);
                }
            });
        }
    }
}
