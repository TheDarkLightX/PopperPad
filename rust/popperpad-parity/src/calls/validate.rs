use crate::damage::problems;
use crate::Answer;
use popperpad_core::refs::{hex_pair, hex_part, parse_optional_ref};
use popperpad_core::validate::validate_object;
use popperpad_core::{object, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("check", [value]) => {
            validate_object(value)?;
            Json::Null
        }
        ("problems", [value, damages]) => problems(value, damages, validate_object),
        ("optional_ref", [value]) => parse_optional_ref(Some(value))?.map(parts).into(),
        _ => panic!("no such call: validate.{call}"),
    })
}

fn parts(reference: &str) -> Json {
    let pair = hex_pair(reference).map(|(folder, name)| vec![folder, name]);
    object! {"ref" => reference, "hex_part" => hex_part(reference), "hex_pair" => pair}
}
