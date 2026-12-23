use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::pyrepr::{frozen_type_name, repr_str};
use crate::refs::is_ref;
use num_bigint::BigInt;

/// Reads the fields of an object without converting or leaving out anything. A missing field is null.
#[derive(Clone, Copy)]
pub(super) struct Fields<'a>(pub(super) &'a Map);

impl<'a> Fields<'a> {
    fn get(self, name: &str) -> &'a Json {
        self.0.get(name).unwrap_or(&Json::Null)
    }

    pub(super) fn object(self, name: &str) -> Result<Fields<'a>> {
        let value = self.get(name);
        value
            .as_object()
            .map(Fields)
            .ok_or_else(|| not_a(name, "an object", value))
    }

    pub(super) fn text(self, name: &str) -> Result<String> {
        let value = self.get(name);
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| not_a(name, "a string", value))
    }

    pub(super) fn integer(self, name: &str) -> Result<BigInt> {
        let value = self.get(name);
        value
            .as_int()
            .cloned()
            .ok_or_else(|| not_a(name, "an integer", value))
    }

    pub(super) fn reference(self, name: &str) -> Result<String> {
        let value = self.get(name);
        let text = value
            .as_str()
            .ok_or_else(|| not_a(name, "a ref string", value))?;
        checked_ref(&repr_str(name), text)
    }

    pub(super) fn optional_reference(self, name: &str) -> Result<Option<String>> {
        match self.get(name) {
            Json::Null => Ok(None),
            Json::Str(text) => checked_ref(&repr_str(name), text).map(Some),
            _ => Err(Error::value(format!(
                "field {} must be null or a ref string",
                repr_str(name)
            ))),
        }
    }

    pub(super) fn references(self, name: &str) -> Result<Vec<String>> {
        self.texts(name, checked_ref)
    }

    pub(super) fn non_empty_texts(self, name: &str) -> Result<Vec<String>> {
        self.texts(name, |place, text| {
            if text.is_empty() {
                return Err(Error::value(format!(
                    "field {place} must be a non-empty string"
                )));
            }
            Ok(text.to_owned())
        })
    }

    fn texts(
        self,
        name: &str,
        check: impl Fn(&str, &str) -> Result<String>,
    ) -> Result<Vec<String>> {
        let value = self.get(name);
        let items = value
            .as_array()
            .ok_or_else(|| not_a(name, "an array", value))?;
        let checked = items.iter().enumerate().map(|(index, item)| {
            let place = format!("{}[{index}]", repr_str(name));
            let text = item.as_str().ok_or_else(|| {
                Error::value(format!(
                    "field {place} must be a string, got {}",
                    frozen_type_name(item)
                ))
            })?;
            check(&place, text)
        });
        checked.collect()
    }
}

fn not_a(name: &str, expected: &str, value: &Json) -> Error {
    Error::value(format!(
        "field {} must be {expected}, got {}",
        repr_str(name),
        frozen_type_name(value)
    ))
}

fn checked_ref(place: &str, text: &str) -> Result<String> {
    if is_ref(text) {
        return Ok(text.to_owned());
    }
    Err(Error::value(format!(
        "field {place} is not a valid sha256 ref: {}",
        repr_str(text)
    )))
}
