//! Checked quantities and integer-only JSON.

use crate::error::{Error, Result};
use crate::json::{Json, Map};
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive};

pub const MAX_TIME_S: u64 = u64::MAX;
/// How deep the objects and arrays of a committed value may nest.
pub const MAX_NESTING: usize = 128;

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
    freeze_json_at(value, "$")
}

/// The same for a part of something larger. `path` says where, for the errors.
pub fn freeze_json_at(value: &Json, path: &str) -> Result<Json> {
    own(value, &mut vec![Step::Root(path)])
}

/// An object that [`freeze_json`] accepted, so it has canonical bytes. Two of them are equal when Python finds them
/// equal, which includes `True == 1`.
#[derive(Debug, Clone)]
pub struct FrozenDict(Json);

impl FrozenDict {
    /// `freeze_json(map)`
    pub fn new(map: &Map) -> Result<Self> {
        own_map(map, &mut vec![Step::Root("$")]).map(|owned| Self(Json::Object(owned)))
    }

    #[must_use]
    pub fn as_json(&self) -> &Json {
        &self.0
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.0.get(key)
    }
}

impl PartialEq for FrozenDict {
    fn eq(&self, other: &Self) -> bool {
        self.0.py_eq(&other.0)
    }
}

impl From<&FrozenDict> for Json {
    fn from(value: &FrozenDict) -> Self {
        value.0.clone()
    }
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
            check_level(place)?;
            let mut owned = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                place.push(Step::Index(index));
                owned.push(own(item, place)?);
                place.pop();
            }
            Json::Array(owned)
        }
        Json::Object(map) => Json::Object(own_map(map, place)?),
        other => other.clone(),
    })
}

/// Fail if the container at `place` is one too many.
fn check_level(place: &[Step]) -> Result<()> {
    if place.len() > MAX_NESTING {
        return Err(Error::nested_too_deeply());
    }
    Ok(())
}

fn own_map<'a>(map: &'a Map, place: &mut Vec<Step<'a>>) -> Result<Map> {
    check_level(place)?;
    let mut owned = Map::with_capacity(map.len());
    for (key, child) in map {
        place.push(Step::Key(key));
        owned.insert(key.clone(), own(child, place)?);
        place.pop();
    }
    owned.sort_unstable_keys();
    Ok(owned)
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
