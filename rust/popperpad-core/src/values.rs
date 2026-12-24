//! Checked quantities and integer-only JSON.

use crate::error::{Error, Result};
use crate::json::{Json, Map};
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive};

pub const MAX_TIME_S: u64 = u64::MAX;

/// An exact non-negative protocol quantity measured in declared atoms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Amount(u128);

impl Amount {
    pub const ZERO: Self = Self(0);

    #[must_use]
    pub const fn new(atoms: u128) -> Self {
        Self(atoms)
    }

    /// Python's `Amount(value)`.
    pub fn from_json(value: &Json) -> Result<Self> {
        value
            .as_int()
            .ok_or_else(|| Error::wrong_type("amount atoms must be an integer"))
            .and_then(Self::from_int)
    }

    pub fn from_int(atoms: &BigInt) -> Result<Self> {
        if atoms.is_negative() {
            return Err(Error::value("amount atoms must be non-negative"));
        }
        atoms.to_u128().map(Self).ok_or_else(too_large)
    }

    #[must_use]
    pub const fn atoms(self) -> u128 {
        self.0
    }

    pub fn plus(self, other: Self) -> Result<Self> {
        self.0.checked_add(other.0).map(Self).ok_or_else(too_large)
    }

    pub fn minus(self, other: Self) -> Result<Self> {
        self.0
            .checked_sub(other.0)
            .map(Self)
            .ok_or_else(|| Error::value("amount subtraction would become negative"))
    }
}

fn too_large() -> Error {
    Error::value("amount atoms must be below 2**128")
}

impl From<Amount> for Json {
    fn from(amount: Amount) -> Self {
        Self::from(amount.0)
    }
}

/// Python's `freeze_json`: a copy with sorted keys, or the first value that has no place in committed JSON.
pub fn freeze_json(value: &Json) -> Result<Json> {
    own(value, &mut vec![Step::Root("$")])
}

enum Step<'a> {
    Root(&'a str),
    Key(&'a str),
    Index(usize),
}

fn own<'a>(value: &'a Json, place: &mut Vec<Step<'a>>) -> Result<Json> {
    Ok(match value {
        Json::Float(number) if !number.is_finite() => {
            return Err(Error::value(format!(
                "non-finite number at {}",
                shown(place)
            )));
        }
        Json::Float(_) => {
            return Err(Error::wrong_type(format!(
                "floating-point value at {}; encode exact integer atoms or a decimal string",
                shown(place)
            )));
        }
        Json::Array(items) => {
            let mut owned = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                place.push(Step::Index(index));
                owned.push(own(item, place)?);
                place.pop();
            }
            Json::Array(owned)
        }
        Json::Object(map) => {
            let mut owned = Map::with_capacity(map.len());
            for (key, child) in map {
                place.push(Step::Key(key));
                owned.insert(key.clone(), own(child, place)?);
                place.pop();
            }
            owned.sort_unstable_keys();
            Json::Object(owned)
        }
        other => other.clone(),
    })
}

fn shown(place: &[Step<'_>]) -> String {
    place
        .iter()
        .map(|step| match step {
            Step::Root(root) => (*root).to_owned(),
            Step::Key(key) => format!(".{key}"),
            Step::Index(index) => format!("[{index}]"),
        })
        .collect()
}
