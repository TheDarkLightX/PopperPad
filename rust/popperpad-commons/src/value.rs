//! Strict values from strangers: whole numbers only, bounded, and in exactly one encoding.

use crate::name::{Key, Ref};
use popperpad_core::json::{dumps, loads_utf8, Layout, Map};
use popperpad_core::{Error, Json, Result};

/// Every number in the commons fits here, so any language that reads JSON reads it exactly.
pub const MAX_INT: u64 = (1 << 53) - 1;

pub fn bad<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::value(why))
}

/// How much of a value from a stranger is read before giving up.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub bytes: usize,
    pub depth: usize,
    pub nodes: usize,
}

/// The one encoding of a value: sorted keys, no spaces, a line feed at the end.
pub fn encode(value: &Json) -> Result<Vec<u8>> {
    check(value, usize::MAX, usize::MAX)?;
    let mut text = dumps(value, Layout::Canonical)?;
    text.push('\n');
    Ok(text.into_bytes())
}

/// Reads bytes only if they are the one encoding of a value within the bounds.
pub fn decode(raw: &[u8], bounds: Bounds) -> Result<Json> {
    if raw.is_empty() || raw.len() > bounds.bytes {
        return bad("wrong size");
    }
    let value = loads_utf8(raw)?;
    check(&value, bounds.depth, bounds.nodes)?;
    let mut text = dumps(&value, Layout::Canonical)?;
    text.push('\n');
    if text.as_bytes() != raw {
        return bad("not written in the one exact form");
    }
    Ok(value)
}

fn check(value: &Json, depth: usize, nodes: usize) -> Result<()> {
    let (mut stack, mut seen) = (vec![(value, 0)], 0_usize);
    while let Some((node, level)) = stack.pop() {
        seen += 1;
        if level > depth || seen > nodes {
            return bad("too large or nested too deeply");
        }
        match node {
            Json::Float(_) => return bad("only whole numbers are allowed"),
            Json::Int(_) => {
                uint(node, MAX_INT)?;
            }
            Json::Array(items) => stack.extend(items.iter().map(|item| (item, level + 1))),
            Json::Object(map) => stack.extend(map.values().map(|item| (item, level + 1))),
            Json::Null | Json::Bool(_) | Json::Str(_) => {}
        }
    }
    Ok(())
}

/// A whole number from 0 to `most`.
pub fn uint(value: &Json, most: u64) -> Result<u64> {
    match value.as_u64() {
        Some(number) if number <= most => Ok(number),
        _ => bad("a number is outside its range"),
    }
}

/// An object with exactly these fields.
pub struct Fields<'a>(&'a Map);

impl<'a> Fields<'a> {
    pub fn of(value: &'a Json, names: &[&str], what: &str) -> Result<Self> {
        match value.as_object() {
            Some(map)
                if map.len() == names.len() && names.iter().all(|name| map.contains_key(*name)) =>
            {
                Ok(Self(map))
            }
            _ => bad(format!("unknown or missing fields in this {what}")),
        }
    }

    #[must_use]
    pub fn at(&self, name: &str) -> &'a Json {
        &self.0[name]
    }

    pub fn uint(&self, name: &str) -> Result<u64> {
        uint(self.at(name), MAX_INT)
    }

    /// A number from `least` to `most`.
    pub fn between(&self, name: &str, least: u64, most: u64) -> Result<u64> {
        match uint(self.at(name), most)? {
            number if number >= least => Ok(number),
            _ => bad(format!("{name} is too small")),
        }
    }

    pub fn text(&self, name: &str, least: usize, most: usize) -> Result<String> {
        text(self.at(name), least, most)
    }

    pub fn key(&self, name: &str) -> Result<Key> {
        key(self.at(name))
    }

    pub fn reference(&self, name: &str) -> Result<Ref> {
        reference(self.at(name))
    }

    pub fn list(&self, name: &str) -> Result<&'a [Json]> {
        list(self.at(name))
    }

    pub fn flag(&self, name: &str) -> Result<bool> {
        self.at(name)
            .as_bool()
            .map_or_else(|| bad(format!("{name} is yes or no")), Ok)
    }
}

pub fn list(value: &Json) -> Result<&[Json]> {
    value.as_array().map_or_else(|| bad("expected a list"), Ok)
}

pub fn key(value: &Json) -> Result<Key> {
    value
        .as_str()
        .map_or_else(|| bad("expected a key"), Key::parse)
}

pub fn reference(value: &Json) -> Result<Ref> {
    value
        .as_str()
        .map_or_else(|| bad("expected a reference"), Ref::parse)
}

/// Text for people: line feeds are the only control characters. Lengths count characters.
pub fn text(value: &Json, least: usize, most: usize) -> Result<String> {
    match value.as_str() {
        Some(text)
            if (least..=most).contains(&text.chars().count())
                && !text.chars().any(|c| c.is_control() && c != '\n') =>
        {
            Ok(text.to_owned())
        }
        _ => bad("a text is missing, too long or has control characters"),
    }
}

/// A row of exactly `N` values.
pub fn row<const N: usize>(value: &Json) -> Result<&[Json; N]> {
    list(value)?
        .try_into()
        .or_else(|_| bad("a row has the wrong length"))
}

/// Strictly rising, so a set has one spelling.
pub fn rising<T: Ord>(items: &[T]) -> Result<()> {
    if items.windows(2).all(|pair| pair[0] < pair[1]) {
        Ok(())
    } else {
        bad("a list is not sorted or repeats something")
    }
}
