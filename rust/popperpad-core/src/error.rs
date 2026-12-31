//! Errors that carry the name and text of the exception the Python reference raises.

use std::fmt::{Display, Formatter};

pub type Result<T, E = Error> = std::result::Result<T, E>;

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

    /// A value exceeds [`crate::values::MAX_NESTING`].
    pub fn nested_too_deeply() -> Self {
        Self::new("NestedTooDeeply", "object is nested too deeply")
    }

    /// Whether Python code that catches `ValueError` would catch this error.
    #[must_use]
    pub fn is_value_error(&self) -> bool {
        matches!(
            self.class,
            "ValueError"
                | "ValidationError"
                | "NestedTooDeeply"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
                | "UnicodeEncodeError"
                | "KurateAdapterError"
                | "LiteratureAdapterError"
        )
    }

    /// Whether Python code that catches `OSError` would catch this error.
    #[must_use]
    pub fn is_os_error(&self) -> bool {
        matches!(
            self.class,
            "OSError"
                | "FileNotFoundError"
                | "PermissionError"
                | "FileExistsError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "BrokenPipeError"
                | "ConnectionRefusedError"
                | "ConnectionResetError"
                | "ConnectionAbortedError"
                | "InterruptedError"
                | "TimeoutError"
                | "BlockingIOError"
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
