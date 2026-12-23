//! Content-addressed references and the small closed vocabularies.

use crate::error::{Error, Result};
use crate::json::Json;
use crate::pyrepr::repr;

/// `sha256:` and 64 lowercase hexadecimal digits.
#[must_use]
pub fn is_ref(text: &str) -> bool {
    hex_part(text).is_some()
}

/// The digits of a reference.
#[must_use]
pub fn hex_part(text: &str) -> Option<&str> {
    text.strip_prefix("sha256:").filter(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The digits of a reference as the folder and the name of its file.
#[must_use]
pub fn hex_pair(text: &str) -> Option<(&str, &str)> {
    hex_part(text).map(|digits| digits.split_at(2))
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

/// Python's `Ref.parse(value)`: nothing for a missing or empty value.
pub fn parse_optional_ref(value: Option<&Json>) -> Result<Option<&str>> {
    value
        .filter(|value| !value.is_null() && value.as_str() != Some(""))
        .map(parse_ref)
        .transpose()
}

pub fn require_ref<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a str> {
    value
        .and_then(as_ref)
        .ok_or_else(|| Error::validation(message))
}

pub fn require_str<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a str> {
    value
        .and_then(Json::as_str)
        .ok_or_else(|| Error::validation(message))
}

pub fn require_list<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a [Json]> {
    value
        .and_then(Json::as_array)
        .ok_or_else(|| Error::validation(message))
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
