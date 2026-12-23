//! The outcome of a pure transition.

use crate::json::{Json, Map};
use crate::pyrepr::repr;
use std::fmt::{Display, Formatter};

/// A semantic rejection: no authoritative state or effect is committed.
#[derive(Debug, Clone, PartialEq)]
pub struct Reject {
    pub code: String,
    pub details: Map,
}

impl Reject {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            details: Map::new(),
        }
    }

    /// Adds one detail. Details stay sorted by name, as they are in the reference.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<Json>) -> Self {
        self.details.insert(name.to_owned(), value.into());
        self.details.sort_unstable_keys();
        self
    }
}

impl Display for Reject {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        let details = Json::Object(self.details.clone());
        write!(formatter, "{}: {}", self.code, repr(&details))
    }
}

/// A transition that is not rejected. `failure` is set when the protocol commits the state of a failure.
#[derive(Debug, Clone, PartialEq)]
pub struct Committed<State, Effect, Receipt> {
    pub next_state: State,
    pub effects: Vec<Effect>,
    pub receipt: Receipt,
    pub failure: Option<Reject>,
}

pub type Decision<State, Effect, Receipt> =
    std::result::Result<Committed<State, Effect, Receipt>, Reject>;
