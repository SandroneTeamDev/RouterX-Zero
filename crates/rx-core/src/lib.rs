//! RouterX-Zero shared core: config, storage, routing, ledger, privacy.

pub mod config;
pub mod ledger;
pub mod privacy;
pub mod routing;
pub mod storage;

pub use config::*;
pub use ledger::*;
pub use privacy::*;
pub use routing::*;
pub use storage::*;

pub const APP_NAME: &str = "RouterX-Zero";

pub fn greeting() -> &'static str {
    APP_NAME
}
