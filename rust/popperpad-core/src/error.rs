//! Errors that carry the name and text of the exception the Python reference raises.

use std::fmt::{Display, Formatter};

pub type Result<T> = std::result::Result<T, Error>;

/// `class` is the Python exception's name. Both parts can end up in a doctor report or on a terminal, so they are
/// part of the behaviour the two implementations share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub class: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(class: &'static str, message: impl Into<String>) -> Self {
        Self {
            class,
            message: message.into(),
        }
    }

    /// A PopperPad object or reference violates a contract.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new("ValidationError", message)
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn wrong_type(message: impl Into<String>) -> Self {
        Self::new("TypeError", message)
    }

    /// Whether Python code that catches `ValueError` would catch this error.
    #[must_use]
    pub fn is_value_error(&self) -> bool {
        matches!(
            self.class,
            "ValueError"
                | "ValidationError"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
                | "UnicodeEncodeError"
        )
    }
}

impl Display for Error {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Fail with a `ValidationError` unless the condition holds.
pub fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::validation(message))
    }
}
