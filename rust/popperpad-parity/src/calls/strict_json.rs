use crate::{bytes, text, Answer};
use popperpad_core::discovery::strict_json::{canonical_bytes, parse_strict_json};
use popperpad_core::Error;

pub fn run(call: &str, arguments: &[popperpad_core::Json]) -> Answer {
    let raw = match call {
        "read" => text(&arguments[0]).as_bytes().to_vec(),
        "read_bytes" => bytes(&arguments[0]),
        _ => panic!("no such call: strict_json.{call}"),
    };
    let value = parse_strict_json(&raw, text(&arguments[1])).map_err(Error::value)?;
    let canonical = canonical_bytes([("value", &value)])?;
    Ok(String::from_utf8(canonical).expect("JSON is UTF-8").into())
}
