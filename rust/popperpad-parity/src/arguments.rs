//! Reading the JSON arguments of a call.

use crate::text;
use popperpad_core::json::Map;
use popperpad_core::BigInt;
use popperpad_core::Json;

pub fn list(value: &Json) -> &[Json] {
    value.as_array().expect("a list argument")
}

pub fn map(value: &Json) -> &Map {
    value.as_object().expect("an object argument")
}

pub fn flag(value: &Json) -> bool {
    value.as_bool().expect("a boolean argument")
}

pub fn optional_text(value: &Json) -> Option<&str> {
    (!value.is_null()).then(|| text(value))
}

pub fn texts<Texts: FromIterator<String>>(value: &Json) -> Texts {
    list(value).iter().map(|one| text(one).to_owned()).collect()
}

/// A position or a size. A number that is none stands for the largest one, which is out of every bound as well.
pub fn position(value: &Json) -> usize {
    let number = value.as_u64().and_then(|number| number.try_into().ok());
    number.unwrap_or(usize::MAX)
}

pub fn integer(value: &Json) -> BigInt {
    value.as_int().expect("an integer argument").clone()
}

pub fn numbers(values: &[BigInt]) -> Json {
    values.to_vec().into()
}
