//! Named calls with JSON arguments and results.
//!
//! `tools/rust_parity` has the same calls for the Python reference. It writes the vectors that the test of this
//! crate replays, and it can send any other call to the program of this crate.

pub mod calls;

use popperpad_core::result::Reject;
use popperpad_core::{object, Error, Json};

/// What a call answers: a value, a rejection or an error, each as the reference would report it.
pub type Answer = Result<Json, Error>;

/// `["name", argument, ...]` to `{"value": ...}` or `{"error": [class, text]}`.
#[must_use]
pub fn answer(call: &Json) -> Json {
    let parts = call.as_array().expect("a call is an array");
    let name = parts[0].as_str().expect("a call starts with its name");
    match calls::run(name, &parts[1..]) {
        Ok(value) => object! {"value" => value},
        Err(error) => object! {"error" => vec![error.class.to_owned(), error.message]},
    }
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
