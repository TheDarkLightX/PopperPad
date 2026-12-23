//! Named calls with JSON arguments and results.
//!
//! `tools/rust_parity` has the same calls for the Python reference. It writes the vectors that the test of this
//! crate replays, and it can send any other call to the program of this crate.

pub mod arguments;
pub mod calls;
mod damage;

use popperpad_core::json::Map;
use popperpad_core::result::Reject;
use popperpad_core::{object, Error, Json};

/// What a call answers: a value, a rejection or an error, each as the reference would report it.
pub type Answer = Result<Json, Error>;

/// `["name", argument, ...]` to `{"value": ...}` or `{"error": [class, text]}`.
#[must_use]
pub fn answer(call: &Json) -> Json {
    let parts = call.as_array().expect("a call is an array");
    let name = parts[0].as_str().expect("a call starts with its name");
    shown(calls::run(name, &parts[1..]))
}

#[must_use]
pub fn shown(answer: Answer) -> Json {
    match answer {
        Ok(value) => object! {"value" => value},
        Err(error) => object! {"error" => failure(error)},
    }
}

#[must_use]
pub fn failure(error: Error) -> Json {
    vec![error.class.to_owned(), error.message].into()
}

#[must_use]
pub fn rejected(reject: Reject) -> Json {
    object! {"reject" => reject.code, "details" => reject.details}
}

/// Bytes travel as hexadecimal text.
pub fn bytes(value: &Json) -> Vec<u8> {
    hex::decode(text(value)).expect("hexadecimal text")
}

pub fn text(value: &Json) -> &str {
    value.as_str().expect("a text argument")
}

fn map(value: &Json) -> &Map {
    value.as_object().expect("an object argument")
}

fn texts(value: &Json) -> Vec<String> {
    let items = value.as_array().expect("a list of texts");
    items.iter().map(|item| text(item).to_owned()).collect()
}

/// A text and this many spaces after it, for the limits that are too large to write out.
fn padded(value: &Json, spaces: &Json) -> Vec<u8> {
    let spaces = usize::try_from(spaces.as_u64().expect("a number of spaces"));
    let mut data = text(value).as_bytes().to_vec();
    data.resize(data.len() + spaces.expect("a small number"), b' ');
    data
}
