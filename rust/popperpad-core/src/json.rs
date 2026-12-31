//! JSON with the exact reading, writing and error texts of Python's `json` module.
//!
//! Pads are shared between the two implementations, so numbers keep their size, floats print with Python's digits
//! and a repeated key keeps its first place and its last value.

use crate::error::{Error, Result};
use indexmap::IndexMap;
use num_bigint::BigInt;
use num_traits::{ToPrimitive, Zero};
use std::fmt::Write as _;
use std::ops::Range;

/// Containers may be nested this deep. Python's own limit depends on its version and on the caller's stack.
pub const MAX_DEPTH: usize = 1_000;
/// Python refuses to convert longer decimal integers.
pub const MAX_INT_DIGITS: usize = 4_300;

pub type Map = IndexMap<String, Json>;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(BigInt),
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Map),
}

impl Json {
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object().and_then(|map| map.get(key))
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The integer, but not for a boolean (Python's `type(value) is int`).
    #[must_use]
    pub fn as_int(&self) -> Option<&BigInt> {
        match self {
            Self::Int(value) => Some(value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        self.as_int().and_then(ToPrimitive::to_u64)
    }

    #[must_use]
    pub fn as_u128(&self) -> Option<u128> {
        self.as_int().and_then(ToPrimitive::to_u128)
    }

    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Python's `bool(value)`.
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(value) => *value,
            Self::Int(value) => !value.is_zero(),
            Self::Float(value) => *value != 0.0,
            Self::Str(text) => !text.is_empty(),
            Self::Array(items) => !items.is_empty(),
            Self::Object(map) => !map.is_empty(),
        }
    }

    /// Python's `type(value).__name__`.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "NoneType",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Str(_) => "str",
            Self::Array(_) => "list",
            Self::Object(_) => "dict",
        }
    }

    /// Python's `==`, for which `True`, `1` and `1.0` are equal.
    #[must_use]
    pub fn py_eq(&self, other: &Json) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Str(left), Self::Str(right)) => left == right,
            (Self::Array(left), Self::Array(right)) => {
                left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a.py_eq(b))
            }
            (Self::Object(left), Self::Object(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .all(|(key, a)| right.get(key).is_some_and(|b| a.py_eq(b)))
            }
            (Self::Float(left), Self::Float(right)) => left == right,
            (Self::Float(float), number) | (number, Self::Float(float)) => number
                .exact_int()
                .is_some_and(|int| float_equals(*float, &int)),
            _ => match (self.exact_int(), other.exact_int()) {
                (Some(left), Some(right)) => left == right,
                _ => false,
            },
        }
    }

    fn exact_int(&self) -> Option<BigInt> {
        match self {
            Self::Bool(value) => Some(BigInt::from(u8::from(*value))),
            Self::Int(value) => Some(value.clone()),
            _ => None,
        }
    }
}

fn float_equals(float: f64, int: &BigInt) -> bool {
    use num_traits::FromPrimitive;
    float.fract() == 0.0 && BigInt::from_f64(float).as_ref() == Some(int)
}

macro_rules! from_int {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Json {
            fn from(value: $kind) -> Self {
                Self::Int(BigInt::from(value))
            }
        }
    )*};
}
from_int!(i32, i64, u32, u64, u128, usize);

impl From<&str> for Json {
    fn from(text: &str) -> Self {
        Self::Str(text.to_owned())
    }
}

impl From<String> for Json {
    fn from(text: String) -> Self {
        Self::Str(text)
    }
}

impl From<&String> for Json {
    fn from(text: &String) -> Self {
        Self::Str(text.clone())
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<BigInt> for Json {
    fn from(value: BigInt) -> Self {
        Self::Int(value)
    }
}

impl From<Map> for Json {
    fn from(map: Map) -> Self {
        Self::Object(map)
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

impl<T: Into<Json>> From<Vec<T>> for Json {
    fn from(items: Vec<T>) -> Self {
        Self::Array(items.into_iter().map(Into::into).collect())
    }
}

/// `object! { "key" => value, ... }`: a JSON object from anything that converts into [`Json`].
#[macro_export]
macro_rules! object {
    ($($key:expr => $value:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut map = $crate::json::Map::new();
        $(map.insert(String::from($key), $crate::json::Json::from($value));)*
        $crate::json::Json::Object(map)
    }};
}

/// What a parser makes of each piece, so that a stricter reader can refuse or convert pieces as they are read.
pub trait Build {
    type Value;
    fn null(&mut self) -> Self::Value;
    fn boolean(&mut self, value: bool) -> Self::Value;
    fn integer(&mut self, literal: &str) -> Result<Self::Value>;
    fn float(&mut self, literal: &str) -> Result<Self::Value>;
    /// `NaN`, `Infinity` or `-Infinity`.
    fn constant(&mut self, literal: &str) -> Result<Self::Value>;
    fn string(&mut self, text: String) -> Self::Value;
    fn array(&mut self, items: Vec<Self::Value>) -> Self::Value;
    fn object(&mut self, pairs: Vec<(String, Self::Value)>) -> Result<Self::Value>;

    /// The text of a string or a key, before the calls above get it. A `String` cannot hold half of a surrogate
    /// pair, so U+FFFD stands for each escape of one, and `halves` has its place in bytes and its code.
    fn text(&mut self, text: String, _halves: &[(usize, u32)]) -> String {
        text
    }
}

struct Plain;

impl Build for Plain {
    type Value = Json;

    fn null(&mut self) -> Json {
        Json::Null
    }

    fn boolean(&mut self, value: bool) -> Json {
        Json::Bool(value)
    }

    fn integer(&mut self, literal: &str) -> Result<Json> {
        parse_int(literal).map(Json::Int)
    }

    fn float(&mut self, literal: &str) -> Result<Json> {
        Ok(Json::Float(literal.parse().expect("a scanned JSON number")))
    }

    fn constant(&mut self, literal: &str) -> Result<Json> {
        Ok(Json::Float(match literal {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            _ => f64::NEG_INFINITY,
        }))
    }

    fn string(&mut self, text: String) -> Json {
        Json::Str(text)
    }

    fn array(&mut self, items: Vec<Json>) -> Json {
        Json::Array(items)
    }

    fn object(&mut self, pairs: Vec<(String, Json)>) -> Result<Json> {
        Ok(Json::Object(pairs.into_iter().collect()))
    }
}

/// [`Plain`], but the function makes an error of a key that an object has twice.
struct Unique<F>(F);

impl<F: Fn(&str) -> Error> Build for Unique<F> {
    type Value = Json;

    fn null(&mut self) -> Json {
        Plain.null()
    }

    fn boolean(&mut self, value: bool) -> Json {
        Plain.boolean(value)
    }

    fn integer(&mut self, literal: &str) -> Result<Json> {
        Plain.integer(literal)
    }

    fn float(&mut self, literal: &str) -> Result<Json> {
        Plain.float(literal)
    }

    fn constant(&mut self, literal: &str) -> Result<Json> {
        Plain.constant(literal)
    }

    fn string(&mut self, text: String) -> Json {
        Plain.string(text)
    }

    fn array(&mut self, items: Vec<Json>) -> Json {
        Plain.array(items)
    }

    fn object(&mut self, pairs: Vec<(String, Json)>) -> Result<Json> {
        let mut map = Map::with_capacity(pairs.len());
        for (key, value) in pairs {
            if map.contains_key(&key) {
                return Err(self.0(&key));
            }
            map.insert(key, value);
        }
        Ok(Json::Object(map))
    }
}

/// Python's `int(literal)` for an optional sign and decimal digits.
pub fn parse_int(literal: &str) -> Result<BigInt> {
    let digits = literal.trim_start_matches('-').len();
    if digits > MAX_INT_DIGITS {
        return Err(Error::value(format!(
            "Exceeds the limit ({MAX_INT_DIGITS} digits) for integer string conversion: value has {digits} digits; \
             use sys.set_int_max_str_digits() to increase the limit"
        )));
    }
    Ok(literal.parse().expect("a sign and decimal digits"))
}

/// Python's `json.loads(text)`. One difference: an escape for half a surrogate pair is refused here, because such
/// text has no UTF-8 form. Python refuses it when the value is written.
pub fn loads(text: &str) -> Result<Json> {
    loads_with(text, &mut Plain)
}

/// Read bytes the way `json.loads(data.decode("utf-8"))` does.
pub fn loads_utf8(data: &[u8]) -> Result<Json> {
    loads(decode_utf8(data)?)
}

/// Python's `json.loads(data)`: the bytes may be UTF-8, UTF-16 or UTF-32, with a byte order mark or without.
pub fn loads_bytes(data: &[u8]) -> Result<Json> {
    loads_bytes_with(data, &mut Plain)
}

/// The same, but `problem` makes an error of a key that an object has twice.
pub fn loads_unique(data: &[u8], problem: impl Fn(&str) -> Error) -> Result<Json> {
    loads_bytes_with(data, &mut Unique(problem))
}

fn loads_bytes_with(data: &[u8], build: &mut impl Build<Value = Json>) -> Result<Json> {
    match *data {
        [0, 0, 0xfe, 0xff, ..] => loads_wide(data, 4, "utf-32-be", build),
        [0xff, 0xfe, 0, 0, ..] => loads_wide(data, 4, "utf-32-le", build),
        [0xfe, 0xff, ..] => loads_wide(data, 2, "utf-16-be", build),
        [0xff, 0xfe, ..] => loads_wide(data, 2, "utf-16-le", build),
        [0xef, 0xbb, 0xbf, ..] => read(decode_utf8(&data[3..])?, build),
        // JSON text begins with two ASCII characters, so the zeros show how wide a unit is.
        [0, 0, _, _, ..] => loads_wide(data, 0, "utf-32-be", build),
        [_, 0, 0, 0, ..] => loads_wide(data, 0, "utf-32-le", build),
        [0, _, _, _, ..] | [0, _] => loads_wide(data, 0, "utf-16-be", build),
        [_, 0, _, _, ..] | [_, 0] => loads_wide(data, 0, "utf-16-le", build),
        _ => loads_with(decode_utf8(data)?, build),
    }
}

/// `start` is where the text begins.
fn loads_wide(
    data: &[u8],
    start: usize,
    encoding: &str,
    build: &mut impl Build<Value = Json>,
) -> Result<Json> {
    let width = if encoding.starts_with("utf-32") { 4 } else { 2 };
    let units = data[start..].chunks_exact(width);
    let cut_off = data.len() - units.remainder().len();
    let number = |unit: &[u8]| {
        let digits = |number, byte: &u8| number << 8 | u32::from(*byte);
        if encoding.ends_with("be") {
            unit.iter().fold(0, digits)
        } else {
            unit.iter().rev().fold(0, digits)
        }
    };
    let units: Vec<u32> = units.map(number).collect();
    if let Some(at) = units.iter().position(|unit| *unit > 0x0010_ffff) {
        let at = start + at * width;
        let reason = "code point not in range(0x110000)";
        return Err(cannot_decode(encoding, data, at..at + width, reason));
    }
    if cut_off < data.len() {
        let rest = cut_off..data.len();
        return Err(cannot_decode(encoding, data, rest, "truncated data"));
    }
    let text = if width == 4 {
        units.into_iter().map(char::from_u32).collect()
    } else {
        let units: Vec<u16> = units.into_iter().map(|unit| unit as u16).collect();
        String::from_utf16(&units).ok()
    };
    read(&text.ok_or_else(half_a_pair)?, build)
}

/// Python's `data.decode("utf-8")`, with its error text.
pub fn decode_utf8(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data).map_err(|error| {
        let start = error.valid_up_to();
        // A sequence can be cut off by the end of the data.
        let end = error
            .error_len()
            .map_or(data.len(), |length| start + length);
        let reason = match (error.error_len(), data[start]) {
            (None, _) => "unexpected end of data",
            (_, 0xc2..=0xf4) => "invalid continuation byte",
            _ => "invalid start byte",
        };
        cannot_decode("utf-8", data, start..end, reason)
    })
}

fn cannot_decode(encoding: &str, data: &[u8], part: Range<usize>, reason: &str) -> Error {
    let Range { start, end } = part;
    let shown = if end - start == 1 {
        format!("byte 0x{:02x} in position {start}", data[start])
    } else {
        format!("bytes in position {start}-{}", end - 1)
    };
    Error::new(
        "UnicodeDecodeError",
        format!("'{encoding}' codec can't decode {shown}: {reason}"),
    )
}

pub fn loads_with<B: Build>(text: &str, build: &mut B) -> Result<B::Value> {
    if text.starts_with('\u{feff}') {
        return Err(syntax_error(
            text,
            0,
            "Unexpected UTF-8 BOM (decode using utf-8-sig)",
        ));
    }
    read(text, build)
}

fn read<B: Build>(text: &str, build: &mut B) -> Result<B::Value> {
    let mut parser = Parser::new(text, build);
    parser.skip_space();
    let value = parser.value()?;
    parser.skip_space();
    if parser.at != text.len() {
        return Err(parser.error(parser.at, "Extra data"));
    }
    if parser.half_pair {
        return Err(half_a_pair());
    }
    Ok(value)
}

pub(crate) fn half_a_pair() -> Error {
    Error::new(
        "UnicodeEncodeError",
        "JSON text escapes half a surrogate pair: surrogates not allowed",
    )
}

/// Python's `JSONDecoder().raw_decode(text)`: the value at the very start of the text, and the place where it ends.
/// Halves of surrogate pairs are left to [`Build::text`].
pub fn raw_decode_with<B: Build>(text: &str, build: &mut B) -> Result<(B::Value, usize)> {
    let mut parser = Parser::new(text, build);
    let value = parser.value()?;
    Ok((value, parser.at))
}

/// The text of Python's `JSONDecodeError`, whose positions count characters.
fn syntax_error(text: &str, at: usize, problem: &str) -> Error {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    Error::new(
        "JSONDecodeError",
        format!(
            "{problem}: line {} column {} (char {})",
            before.bytes().filter(|byte| *byte == b'\n').count() + 1,
            before[line_start..].chars().count() + 1,
            before.chars().count(),
        ),
    )
}

struct Parser<'a, B: Build> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    depth: usize,
    half_pair: bool,
    build: &'a mut B,
}

impl<'a, B: Build> Parser<'a, B> {
    fn new(text: &'a str, build: &'a mut B) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            at: 0,
            depth: 0,
            half_pair: false,
            build,
        }
    }

    fn error(&self, at: usize, problem: &str) -> Error {
        syntax_error(self.text, at, problem)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, word: &str) -> bool {
        let found = self.bytes[self.at..].starts_with(word.as_bytes());
        if found {
            self.at += word.len();
        }
        found
    }

    fn value(&mut self) -> Result<B::Value> {
        match self.peek() {
            Some(b'"') => {
                let text = self.string()?;
                Ok(self.build.string(text))
            }
            Some(b'{') => self.nested("object", Self::object),
            Some(b'[') => self.nested("array", Self::array),
            _ if self.take("null") => Ok(self.build.null()),
            _ if self.take("true") => Ok(self.build.boolean(true)),
            _ if self.take("false") => Ok(self.build.boolean(false)),
            _ => {
                for literal in ["NaN", "Infinity", "-Infinity"] {
                    if self.take(literal) {
                        return self.build.constant(literal);
                    }
                }
                self.number()
            }
        }
    }

    fn nested(&mut self, kind: &str, read: fn(&mut Self) -> Result<B::Value>) -> Result<B::Value> {
        if self.depth == MAX_DEPTH {
            return Err(Error::new(
                "RecursionError",
                format!("maximum recursion depth exceeded while decoding a JSON {kind} from a unicode string"),
            ));
        }
        self.depth += 1;
        self.at += 1;
        self.skip_space();
        let value = read(self);
        self.depth -= 1;
        value
    }

    fn object(&mut self) -> Result<B::Value> {
        let mut pairs = Vec::new();
        if self.take("}") {
            return self.build.object(pairs);
        }
        loop {
            if self.peek() != Some(b'"') {
                return Err(
                    self.error(self.at, "Expecting property name enclosed in double quotes")
                );
            }
            let key = self.string()?;
            self.skip_space();
            if !self.take(":") {
                return Err(self.error(self.at, "Expecting ':' delimiter"));
            }
            self.skip_space();
            pairs.push((key, self.value()?));
            self.skip_space();
            if self.take("}") {
                return self.build.object(pairs);
            }
            self.comma()?;
        }
    }

    fn array(&mut self) -> Result<B::Value> {
        let mut items = Vec::new();
        if self.take("]") {
            return Ok(self.build.array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_space();
            if self.take("]") {
                return Ok(self.build.array(items));
            }
            self.comma()?;
        }
    }

    fn comma(&mut self) -> Result<()> {
        if !self.take(",") {
            return Err(self.error(self.at, "Expecting ',' delimiter"));
        }
        self.skip_space();
        Ok(())
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<B::Value> {
        let start = self.at;
        self.take("-");
        if !self.take("0") && self.digits() == 0 {
            return Err(self.error(start, "Expecting value"));
        }
        let mut whole = true;
        let before = self.at;
        if self.take(".") {
            if self.digits() > 0 {
                whole = false;
            } else {
                self.at = before;
            }
        }
        let before = self.at;
        if self.take("e") || self.take("E") {
            if !self.take("+") {
                self.take("-");
            }
            if self.digits() > 0 {
                whole = false;
            } else {
                self.at = before;
            }
        }
        let literal = &self.text[start..self.at];
        if whole {
            self.build.integer(literal)
        } else {
            self.build.float(literal)
        }
    }

    fn string(&mut self) -> Result<String> {
        let quote = self.at;
        self.at += 1;
        let mut out = String::new();
        let mut halves = Vec::new();
        loop {
            let start = self.at;
            while matches!(self.peek(), Some(byte) if byte > 0x1f && byte != b'"' && byte != b'\\')
            {
                self.at += 1;
            }
            out.push_str(&self.text[start..self.at]);
            match self.peek() {
                None => return Err(self.error(quote, "Unterminated string starting at")),
                Some(b'"') => {
                    self.at += 1;
                    self.half_pair |= !halves.is_empty();
                    return Ok(self.build.text(out, &halves));
                }
                Some(b'\\') => {
                    let code = self.escape(quote)?;
                    let character = char::from_u32(code);
                    if character.is_none() {
                        halves.push((out.len(), code));
                    }
                    out.push(character.unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                Some(_) => return Err(self.error(self.at, "Invalid control character at")),
            }
        }
    }

    fn escape(&mut self, quote: usize) -> Result<u32> {
        let backslash = self.at;
        self.at += 1;
        let Some(kind) = self.peek() else {
            return Err(self.error(quote, "Unterminated string starting at"));
        };
        self.at += 1;
        Ok(match kind {
            b'"' | b'\\' | b'/' => kind,
            b'b' => 0x8,
            b'f' => 0xc,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => return self.unicode_escape(),
            _ => return Err(self.error(backslash, "Invalid \\escape")),
        }
        .into())
    }

    fn unicode_escape(&mut self) -> Result<u32> {
        let first = self.four_hex_digits()?;
        if (0xd800..0xdc00).contains(&first) && self.bytes[self.at..].starts_with(b"\\u") {
            let resume = self.at;
            self.at += 2;
            let second = self.four_hex_digits()?;
            if (0xdc00..0xe000).contains(&second) {
                return Ok(0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00));
            }
            self.at = resume;
        }
        Ok(first)
    }

    /// Reads the digits after `\u`. The text must go on after them, because a string still has to end.
    fn four_hex_digits(&mut self) -> Result<u32> {
        let digits = self.bytes.get(self.at..self.at + 4);
        match digits {
            Some(digits)
                if digits.iter().all(u8::is_ascii_hexdigit) && self.bytes.len() > self.at + 4 =>
            {
                self.at += 4;
                let text = std::str::from_utf8(digits).expect("ASCII digits");
                Ok(u32::from_str_radix(text, 16).expect("hexadecimal digits"))
            }
            _ => Err(self.error(self.at - 1, "Invalid \\uXXXX escape")),
        }
    }
}

/// How [`dumps`] lays out a value: the calls of `json.dumps` the Python code makes, all with `sort_keys=True`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// `separators=(",", ":"), ensure_ascii=False, allow_nan=False`
    Canonical,
    /// `separators=(",", ":"), ensure_ascii=False`
    Compact,
    /// The defaults: one line of ASCII.
    Line,
    /// `indent=2`
    Pretty,
}

impl Layout {
    const fn is_ascii(self) -> bool {
        matches!(self, Self::Line | Self::Pretty)
    }
}

/// Python's `json.dumps` in one of the layouts the code uses.
pub fn dumps(value: &Json, layout: Layout) -> Result<String> {
    let mut out = String::new();
    write_value(value, layout, 0, &mut out)?;
    Ok(out)
}

fn write_value(value: &Json, layout: Layout, depth: usize, out: &mut String) -> Result<()> {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Json::Int(value) => write!(out, "{value}").expect("writing to a string"),
        Json::Float(value) if value.is_finite() => out.push_str(&float_repr(*value)),
        Json::Float(value) if layout == Layout::Canonical => {
            return Err(Error::value(format!(
                "Out of range float values are not JSON compliant: {}",
                float_repr(*value)
            )));
        }
        Json::Float(value) => out.push_str(match float_repr(*value).as_str() {
            "nan" => "NaN",
            "inf" => "Infinity",
            _ => "-Infinity",
        }),
        Json::Str(text) => write_string(text, layout.is_ascii(), out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                separate(index, layout, depth + 1, out);
                write_value(item, layout, depth + 1, out)?;
            }
            finish(items.len(), layout, depth, out);
            out.push(']');
        }
        Json::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            // UTF-8 bytes sort like code points, which is how Python sorts text.
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            out.push('{');
            for (index, (key, child)) in entries.into_iter().enumerate() {
                separate(index, layout, depth + 1, out);
                write_string(key, layout.is_ascii(), out);
                out.push_str(if layout.is_ascii() { ": " } else { ":" });
                write_value(child, layout, depth + 1, out)?;
            }
            finish(map.len(), layout, depth, out);
            out.push('}');
        }
    }
    Ok(())
}

fn separate(index: usize, layout: Layout, depth: usize, out: &mut String) {
    if index > 0 {
        out.push_str(if layout == Layout::Line { ", " } else { "," });
    }
    if layout == Layout::Pretty {
        new_line(depth, out);
    }
}

fn finish(length: usize, layout: Layout, depth: usize, out: &mut String) {
    if length > 0 && layout == Layout::Pretty {
        new_line(depth, out);
    }
}

fn new_line(depth: usize, out: &mut String) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_string(text: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(character),
            _ if character < ' ' || ascii => {
                for unit in character.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\u{unit:04x}").expect("writing to a string");
                }
            }
            _ => out.push(character),
        }
    }
    out.push('"');
}

/// Python's `repr(value)`: the shortest digits that read back as the same number.
#[must_use]
pub fn float_repr(value: f64) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "nan"
        } else if value > 0.0 {
            "inf"
        } else {
            "-inf"
        }
        .to_owned();
    }
    let mut shortest = format!("{value:e}");
    // Two decimals of that length can be equally close. Python takes the even one, as exact formatting does here.
    let digits = shortest
        .bytes()
        .take_while(|byte| *byte != b'e')
        .filter(u8::is_ascii_digit)
        .count();
    let nearest = format!("{value:.*e}", digits - 1);
    if nearest.parse() == Ok(value) {
        shortest = nearest;
    }
    let (mantissa, exponent) = shortest.split_once('e').expect("exponent notation");
    let exponent: i32 = exponent.parse().expect("a decimal exponent");
    if !(-4..16).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let (sign, digits) = match mantissa.strip_prefix('-') {
        Some(digits) => ("-", digits.replace('.', "")),
        None => ("", mantissa.replace('.', "")),
    };
    let Ok(whole) = usize::try_from(exponent + 1) else {
        return format!(
            "{sign}0.{}{digits}",
            "0".repeat(exponent.unsigned_abs() as usize - 1)
        );
    };
    if whole == 0 {
        format!("{sign}0.{digits}")
    } else if digits.len() <= whole {
        format!("{sign}{digits}{}.0", "0".repeat(whole - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..whole], &digits[whole..])
    }
}
