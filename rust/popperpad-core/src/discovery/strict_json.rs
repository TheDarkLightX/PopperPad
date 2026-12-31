//! Strict JSON shared by the discovery adapters: exact decimals, no duplicate keys, no NaN.

use super::decimal::{Decimal, Number};
use crate::error::{Error, Result};
use crate::json::{
    decode_utf8, dumps, float_repr, loads_with, parse_int, Build, Json, Layout, Map,
};
use indexmap::IndexMap;
use num_bigint::BigInt;

/// A short literal such as `1e99999999` would be written out in full, so refuse exponents no double can hold.
const MAX_EXPONENT: u64 = 400;
/// The class of the errors whose text is meant for the reader.
const REFUSED: &str = "_Refused";

/// A JSON value whose fractional numbers keep every digit.
#[derive(Debug, Clone, PartialEq)]
pub enum Exact {
    Null,
    Bool(bool),
    Int(BigInt),
    Decimal(Decimal),
    Str(String),
    Array(Vec<Exact>),
    Object(ExactMap),
}

pub type ExactMap = IndexMap<String, Exact>;

impl Exact {
    #[must_use]
    pub fn as_object(&self) -> Option<&ExactMap> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    fn to_json(&self) -> Result<Json> {
        Ok(match self {
            Self::Null => Json::Null,
            Self::Bool(value) => Json::Bool(*value),
            Self::Int(value) => Json::Int(value.clone()),
            Self::Decimal(value) => crate::object! {"$decimal" => value.to_fixed()?},
            Self::Str(text) => Json::Str(text.clone()),
            Self::Array(items) => {
                Json::Array(items.iter().map(Self::to_json).collect::<Result<_>>()?)
            }
            Self::Object(map) => Json::Object(
                map.iter()
                    .map(|(key, child)| Ok((key.clone(), child.to_json()?)))
                    .collect::<Result<_>>()?,
            ),
        })
    }
}

/// Canonical bytes of an object with these entries, without a final newline. A decimal is written as
/// `{"$decimal": "1.50"}`.
pub fn canonical_bytes<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a Exact)>,
) -> Result<Vec<u8>> {
    let map: Map = entries
        .into_iter()
        .map(|(key, value)| Ok((key.to_owned(), value.to_json()?)))
        .collect::<Result<_>>()?;
    Ok(dumps(&Json::Object(map), Layout::Canonical)?.into_bytes())
}

/// What a check of one field asks about a value, so that the same checks read exports and stored objects.
pub trait Value: Sized {
    fn is_null(&self) -> bool;
    fn as_bool(&self) -> Option<bool>;
    fn as_int(&self) -> Option<&BigInt>;
    fn as_str(&self) -> Option<&str>;
    fn as_array(&self) -> Option<&[Self]>;
    /// Python's `Decimal(str(value))` for a value that is not a boolean or null.
    fn to_number(&self) -> Option<Number>;
}

impl Value for Exact {
    fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<&BigInt> {
        match self {
            Self::Int(value) => Some(value),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    fn to_number(&self) -> Option<Number> {
        match self {
            Self::Int(value) => Some(Number::Finite(value.into())),
            Self::Decimal(value) => Some(Number::Finite(value.clone())),
            Self::Str(text) => Number::read(text),
            _ => None,
        }
    }
}

impl Value for Json {
    fn is_null(&self) -> bool {
        self.is_null()
    }

    fn as_bool(&self) -> Option<bool> {
        self.as_bool()
    }

    fn as_int(&self) -> Option<&BigInt> {
        self.as_int()
    }

    fn as_str(&self) -> Option<&str> {
        self.as_str()
    }

    fn as_array(&self) -> Option<&[Self]> {
        self.as_array()
    }

    fn to_number(&self) -> Option<Number> {
        match self {
            Self::Int(value) => Some(Number::Finite(value.into())),
            Self::Float(value) => Number::read(&float_repr(*value)),
            Self::Str(text) => Number::read(text),
            _ => None,
        }
    }
}

struct Strict;

impl Build for Strict {
    type Value = Exact;

    fn null(&mut self) -> Exact {
        Exact::Null
    }

    fn boolean(&mut self, value: bool) -> Exact {
        Exact::Bool(value)
    }

    fn integer(&mut self, literal: &str) -> Result<Exact> {
        parse_int(literal).map(Exact::Int)
    }

    fn float(&mut self, literal: &str) -> Result<Exact> {
        let Some(Number::Finite(value)) = Number::read(literal) else {
            return Err(Error::new("InvalidOperation", literal));
        };
        if value.exponent().unsigned_abs() > MAX_EXPONENT + literal.len() as u64 {
            return Err(refused("JSON number exponent is out of range"));
        }
        Ok(Exact::Decimal(value))
    }

    fn constant(&mut self, literal: &str) -> Result<Exact> {
        Err(refused(format!("non-finite JSON number: {literal}")))
    }

    fn string(&mut self, text: String) -> Exact {
        Exact::Str(text)
    }

    fn array(&mut self, items: Vec<Exact>) -> Exact {
        Exact::Array(items)
    }

    fn object(&mut self, pairs: Vec<(String, Exact)>) -> Result<Exact> {
        let mut map = ExactMap::with_capacity(pairs.len());
        for (key, value) in pairs {
            if map.contains_key(&key) {
                return Err(refused(format!("duplicate JSON key: {key}")));
            }
            map.insert(key, value);
        }
        Ok(Exact::Object(map))
    }
}

fn refused(problem: impl Into<String>) -> Error {
    Error::new(REFUSED, problem)
}

/// Parse untrusted bytes. The error is the detail of the adapter's own error for anything outside strict JSON.
pub fn parse_strict_json(raw: &[u8], noun: &str) -> std::result::Result<Exact, String> {
    let text = decode_utf8(raw).map_err(|_| format!("{noun} is not UTF-8"))?;
    loads_with(text, &mut Strict).map_err(|error| match error.class {
        REFUSED => error.message,
        "RecursionError" => format!("{noun} is nested too deeply"),
        _ => format!("{noun} is not strict JSON"),
    })
}
