//! Python's `repr` for the values that appear inside error texts.

use crate::json::{float_repr, Json};
use std::fmt::Write as _;

#[must_use]
pub fn repr_str(text: &str) -> String {
    repr_points(text.chars().map(u32::from))
}

/// `repr` of the text with these code points, which may be halves of surrogate pairs.
#[must_use]
pub fn repr_points(points: impl Iterator<Item = u32> + Clone) -> String {
    let has = |mark: char| points.clone().any(|code| code == u32::from(mark));
    let quote = if has('\'') && !has('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for code in points {
        match char::from_u32(code) {
            Some('\\') => out.push_str("\\\\"),
            Some('\n') => out.push_str("\\n"),
            Some('\r') => out.push_str("\\r"),
            Some('\t') => out.push_str("\\t"),
            Some(character) if character == quote => {
                out.push('\\');
                out.push(quote);
            }
            Some(character) if is_printable(character) => out.push(character),
            _ if code <= 0xff => write!(out, "\\x{code:02x}").expect("writing to a string"),
            _ if code <= 0xffff => write!(out, "\\u{code:04x}").expect("writing to a string"),
            _ => write!(out, "\\U{code:08x}").expect("writing to a string"),
        }
    }
    out.push(quote);
    out
}

/// Python's `str.isprintable` for one character, except that characters which Unicode has not assigned count as
/// printable. Which ones those are depends on the Python version. The ones that never will be assigned are not printable.
#[must_use]
pub fn is_printable(character: char) -> bool {
    let code = u32::from(character);
    let format_or_space = matches!(
        code,
        0xa0 | 0xad
            | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x890..=0x891
            | 0x8e2
            | 0x1680
            | 0x180e
            | 0x2000..=0x200f
            | 0x2028..=0x202f
            | 0x205f..=0x2064
            | 0x2066..=0x206f
            | 0x3000
            | 0xe000..=0xf8ff
            | 0xfdd0..=0xfdef
            | 0xfeff
            | 0xfff9..=0xfffb
            | 0x1_10bd
            | 0x1_10cd
            | 0x1_3430..=0x1_343f
            | 0x1_bca0..=0x1_bca3
            | 0x1_d173..=0x1_d17a
            | 0xe_0001
            | 0xe_0020..=0xe_007f
            | 0xf_0000..=0x10_ffff
    );
    let never_assigned = code & 0xfffe == 0xfffe;
    !character.is_control() && !format_or_space && !never_assigned
}

/// Python's `str(value)`.
#[must_use]
pub fn to_str(value: &Json) -> String {
    match value {
        Json::Str(text) => text.clone(),
        other => repr(other),
    }
}

#[must_use]
pub fn repr(value: &Json) -> String {
    match value {
        Json::Null => "None".to_owned(),
        Json::Bool(true) => "True".to_owned(),
        Json::Bool(false) => "False".to_owned(),
        Json::Int(value) => value.to_string(),
        Json::Float(value) => float_repr(*value),
        Json::Str(text) => repr_str(text),
        Json::Array(items) => {
            let items: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", items.join(", "))
        }
        Json::Object(map) => {
            let entries: Vec<String> = map
                .iter()
                .map(|(key, child)| format!("{}: {}", repr_str(key), repr(child)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// Python's `type(value).__name__` for the value that `freeze_json` makes.
#[must_use]
pub fn frozen_type_name(value: &Json) -> &'static str {
    match value {
        Json::Array(_) => "tuple",
        Json::Object(_) => "FrozenDict",
        other => other.type_name(),
    }
}

/// Python's `repr` for the value that `freeze_json` makes, whose keys are sorted.
#[must_use]
pub fn repr_frozen(value: &Json) -> String {
    match value {
        Json::Array(items) => repr_tuple(items.iter().map(repr_frozen)),
        Json::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_unstable_by_key(|(key, _)| *key);
            let entries = entries
                .into_iter()
                .map(|(key, child)| format!("({}, {})", repr_str(key), repr_frozen(child)));
            format!("FrozenDict(_items={})", repr_tuple(entries))
        }
        other => repr(other),
    }
}

fn repr_tuple(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    match &items[..] {
        [only] => format!("({only},)"),
        items => format!("({})", items.join(", ")),
    }
}
