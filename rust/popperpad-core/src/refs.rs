//! Content-addressed references and the small closed vocabularies.

use crate::error::{Error, Result};
use crate::json::Json;
use crate::pyrepr::repr;

/// `sha256:` and 64 lowercase hexadecimal digits.
#[must_use]
pub fn is_ref(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The text of a JSON value that is a valid reference.
#[must_use]
pub fn as_ref(value: &Json) -> Option<&str> {
    value.as_str().filter(|text| is_ref(text))
}

/// Python's `Ref(value)`.
pub fn parse_ref(value: &Json) -> Result<&str> {
    as_ref(value).ok_or_else(|| {
        Error::validation(format!(
            "invalid ref (expected sha256:<64hex>): {}",
            repr(value)
        ))
    })
}

macro_rules! closed_text {
    ($(#[$note:meta])* $name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        $(#[$note])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($variant),*
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),*
                }
            }

            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl From<$name> for $crate::json::Json {
            fn from(value: $name) -> Self {
                Self::from(value.as_str())
            }
        }
    };
}
#[allow(unused_imports)] // the ported modules use it
pub(crate) use closed_text;

closed_text!(RunMode { Prove = "prove", Refute = "refute" });
closed_text!(CheckStatus {
    Pass = "PASS",
    Fail = "FAIL",
    Skip = "SKIP",
    Timeout = "TIMEOUT",
    Error = "ERROR",
});
closed_text!(Verdict { Pass = "PASS", Fail = "FAIL", Inconclusive = "INCONCLUSIVE" });
closed_text!(ClaimState {
    Unknown = "unknown",
    Supported = "supported",
    Falsified = "falsified",
    Disputed = "disputed",
});

impl CheckStatus {
    #[must_use]
    pub const fn is_inconclusive(self) -> bool {
        matches!(self, Self::Skip | Self::Timeout | Self::Error)
    }
}
