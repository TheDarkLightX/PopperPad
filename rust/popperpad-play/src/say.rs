//! Refusals in words a person can use, and what the local web app may ask for.

use popperpad_core::Json;
use std::time::Duration;

/// Why something did not happen, and the one thing to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refuse {
    pub say: String,
    pub act: Option<String>,
    pub code: &'static str,
    pub status: u16,
}

/// Everything the web app can ask of the program behind it.
pub trait Desk: Send + Sync {
    /// `path` begins with `/api/`. The query is already decoded.
    fn get(&self, path: &str, query: &[(String, String)]) -> Result<Json, Refuse>;
    fn post(&self, path: &str, body: &Json) -> Result<Json, Refuse>;
    /// Waits up to `patience` for something newer than `after`. Returns the new number and messages `{"type": ...}`.
    fn changes(&self, after: u64, patience: Duration) -> (u64, Vec<Json>);
    /// The first page came, or the last one has been gone for a while. The helper stops with the page.
    fn watched(&self, open: bool);
}
