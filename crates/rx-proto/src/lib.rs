pub mod canon;
pub mod gemini;
pub mod response;
pub mod sse;
pub mod stream;

pub use canon::{CanonicalRequest, Message, Part, Protocol, Tool, ToolChoice};
pub use response::{CanonicalResponse, ToolCall, Usage};
pub use sse::{SseEvent, SseParser};
pub use stream::{Delta, StreamBridge, parse_delta};

use serde_json::Value;

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn unix_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn parse_json(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(body).map_err(|e| format!("invalid json body: {e}"))
}
