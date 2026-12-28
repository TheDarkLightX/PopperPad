//! What goes into a program and comes out of it.

use crate::heap::MAX_LISTS;
use num_traits::ToPrimitive;
use popperpad_core::{Error, Json, Result};

/// A whole number or a list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    Int(i64),
    List(Vec<Value>),
}

impl Value {
    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(number) => Some(*number),
            Self::List(_) => None,
        }
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Self::Int(_) => None,
            Self::List(items) => Some(items),
        }
    }

    fn read(json: &Json, depth: usize) -> Result<Self> {
        match json {
            Json::Int(number) => match number.to_i64() {
                Some(number) => Ok(Self::Int(number)),
                None => Err(Error::value("a number does not fit into 64 bits")),
            },
            Json::Array(_) if depth == MAX_LISTS => {
                Err(Error::value("too many lists inside each other"))
            }
            Json::Array(items) => {
                let items = items.iter().map(|item| Self::read(item, depth + 1));
                items.collect::<Result<_>>().map(Self::List)
            }
            _ => Err(Error::value(
                "a program only takes whole numbers and lists of them",
            )),
        }
    }
}

impl TryFrom<&Json> for Value {
    type Error = Error;

    fn try_from(json: &Json) -> Result<Self> {
        Self::read(json, 0)
    }
}

impl From<&Value> for Json {
    /// Numbers below 0 or above 2^53 - 1 are written as they are. The strict encoding of the commons refuses them, so
    /// a program whose result is published should not return any.
    fn from(value: &Value) -> Self {
        match value {
            Value::Int(number) => (*number).into(),
            Value::List(items) => Self::Array(items.iter().map(Self::from).collect()),
        }
    }
}

impl From<i64> for Value {
    fn from(number: i64) -> Self {
        Self::Int(number)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(items: Vec<T>) -> Self {
        Self::List(items.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<Value> + Clone> From<&[T]> for Value {
    fn from(items: &[T]) -> Self {
        Self::List(items.iter().cloned().map(Into::into).collect())
    }
}
