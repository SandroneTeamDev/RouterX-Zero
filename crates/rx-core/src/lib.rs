pub mod config;
pub mod guard;
pub mod ledger;
pub mod middleware;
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
