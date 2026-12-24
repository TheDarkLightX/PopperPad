//! Python's `repr` for the values that appear inside error texts.

use crate::json::{float_repr, Json};
use std::fmt::Write as _;

#[must_use]
pub fn repr_str(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for character in text.chars() {
        let code = u32::from(character);
        match character {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if character == quote => {
                out.push('\\');
                out.push(quote);
            }
            _ if is_printable(character) => out.push(character),
            _ if code <= 0xff => write!(out, "\\x{code:02x}").expect("writing to a string"),
            _ if code <= 0xffff => write!(out, "\\u{code:04x}").expect("writing to a string"),
            _ => write!(out, "\\U{code:08x}").expect("writing to a string"),
        }
    }
    out.push(quote);
    out
}

/// Python's `str.isprintable` for one character, except that characters which Unicode has not assigned count as
/// printable. Which ones those are depends on the Python version.
fn is_printable(character: char) -> bool {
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
    !character.is_control() && !format_or_space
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
