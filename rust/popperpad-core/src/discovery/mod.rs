//! Discovery adapters: other tools' search results become triage-only objects, never evidence.

pub mod decimal;
pub mod kurate;
pub mod literature;
pub mod strict_json;
pub mod url;

use crate::error::{Error, Result};
use crate::json::{Json, Map};

pub const DISCOVERY_AUTHORITY: &str = "triage_only";

/// The code and the detail of an adapter's error, whose text is `CODE: detail`.
#[must_use]
pub fn code_and_detail(error: &Error) -> (&str, &str) {
    error
        .message
        .split_once(": ")
        .unwrap_or(("", &error.message))
}

/// Python's lookup of a value in a set of texts: arrays and objects cannot be looked up.
fn is_one_of(value: Option<&Json>, texts: &[&str]) -> Result<bool> {
    match value {
        Some(Json::Str(text)) => Ok(texts.contains(&text.as_str())),
        Some(value) => hashable(value).map(|()| false),
        None => Ok(false),
    }
}

fn hashable(value: &Json) -> Result<()> {
    match value {
        Json::Array(_) | Json::Object(_) => Err(Error::wrong_type(format!(
            "unhashable type: '{}'",
            value.type_name()
        ))),
        _ => Ok(()),
    }
}

fn not_iterable(value: &Json) -> Error {
    Error::wrong_type(format!("'{}' object is not iterable", value.type_name()))
}

fn check(condition: bool, problem: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::value(problem))
    }
}

/// Whether the entry is exactly this text.
fn says(map: &Map, name: &str, text: &str) -> bool {
    map.get(name).and_then(Json::as_str) == Some(text)
}

/// An arXiv identifier without its version: `v[1-9][0-9]*$` removed. As in Python, `$` is also the place before a
/// final newline.
fn without_version(text: &str) -> String {
    let (line, end) = match text.strip_suffix('\n') {
        Some(line) => (line, "\n"),
        None => (text, ""),
    };
    let before = line.trim_end_matches(|character: char| character.is_ascii_digit());
    match before.strip_suffix('v') {
        Some(name) if line[before.len()..].starts_with(|digit| matches!(digit, '1'..='9')) => {
            format!("{name}{end}")
        }
        _ => text.to_owned(),
    }
}
