//! What a request must look like before anybody acts on it, and what every answer tells the browser.

use super::door::{locked, Door};
use crate::say::Refuse;
use hyper::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE, HOST, ORIGIN};
use hyper::http::request::Parts;
use popperpad_commons::value::{bad, MAX_INT};
use popperpad_core::json::{decode_utf8, loads_with, Build, Map};
use popperpad_core::{Error, Json, Result};

/// A signed line may be 16 levels deep, and a page wraps one in a few more.
const MAX_DEPTH: usize = 32;
/// The longest path names a record by 71 letters, each of which may be written as an escape of three.
const MAX_PATH: usize = 300;
/// A search text of a few hundred letters from any alphabet, written as escapes.
const MAX_QUERY: usize = 4096;
const KEY: HeaderName = HeaderName::from_static("x-popperpad");
const FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Text of strangers ends up on this page. If a piece of it ever became markup, these rules are what keeps it from
/// running, loading or sending anything.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'";
const ALWAYS: [(&str, &str); 6] = [
    ("content-security-policy", POLICY),
    ("cache-control", "no-store"),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
    ("referrer-policy", "no-referrer"),
    ("x-content-type-options", "nosniff"),
];

pub fn dress(headers: &mut HeaderMap) {
    for (name, value) in ALWAYS {
        headers.insert(name, HeaderValue::from_static(value));
    }
}

/// A website can point its own name at 127.0.0.1 and then read answers as its own. The browser still sends that
/// name, so anything but this exact address is refused.
pub fn right_address(parts: &Parts, door: &Door) -> Result<(), Refuse> {
    let port = door.port();
    let ours = |host: &[u8]| {
        host == format!("127.0.0.1:{port}").as_bytes()
            || host == format!("localhost:{port}").as_bytes()
    };
    match only(&parts.headers, &HOST) {
        Some(host) if ours(host) && parts.uri.authority().is_none() => Ok(()),
        _ => Err(refuse(
            421,
            "address",
            format!("This page is only at {}", door.url()),
        )),
    }
}

/// Other websites and other programs' pages have another origin. `writes` must say theirs, as browsers always do.
pub fn right_sender(parts: &Parts, writes: bool) -> Result<(), Refuse> {
    let headers = &parts.headers;
    let host = only(headers, &HOST).unwrap_or_default();
    let from_here = match only(headers, &ORIGIN) {
        Some(origin) => origin.strip_prefix(b"http://") == Some(host),
        None => !writes && !headers.contains_key(ORIGIN),
    };
    if from_here && !from_elsewhere(headers) {
        Ok(())
    } else {
        Err(refuse(
            403,
            "sender",
            "This came from another page, so nothing was done.",
        ))
    }
}

/// What the browser itself says about where a request began. Browsers from before 2023 may not say it.
pub fn from_elsewhere(headers: &HeaderMap) -> bool {
    let sites = headers.get_all(FETCH_SITE);
    !sites.iter().all(|site| site == "same-origin")
}

pub fn right_key(parts: &Parts, door: &Door) -> Result<(), Refuse> {
    match only(&parts.headers, &KEY) {
        Some(key) if door.is_key(key) => Ok(()),
        _ => Err(locked("This page is locked.")),
    }
}

/// A form on a website can send some types without asking. This is not one of them.
pub fn right_kind(parts: &Parts) -> Result<(), Refuse> {
    let kind = only(&parts.headers, &CONTENT_TYPE).unwrap_or_default();
    let kind = kind.split(|byte| *byte == b';').next().unwrap_or_default();
    if kind.trim_ascii().eq_ignore_ascii_case(b"application/json") {
        Ok(())
    } else {
        Err(refuse(415, "kind", "PopperPad reads only JSON."))
    }
}

/// The value of a header that was sent exactly once.
fn only<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a [u8]> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => Some(value.as_bytes()),
        _ => None,
    }
}

/// The path the desk sees: plain names between single slashes. Escapes are read once, and none of them can add a slash
/// or a step upwards.
pub fn path(raw: &str) -> Result<String, Refuse> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-._~:".contains(c);
    let good = |name: &str| !matches!(name, "" | "." | "..") && name.chars().all(plain);
    let names = raw.strip_prefix('/').unwrap_or_default().split('/');
    let mut path = String::new();
    if raw.len() <= MAX_PATH {
        for name in names {
            match unescape(name, false) {
                Some(name) if good(&name) => path.extend(["/", &name]),
                _ => return Err(nothing_here()),
            }
        }
        return Ok(path);
    }
    Err(nothing_here())
}

pub fn nothing_here() -> Refuse {
    refuse(404, "unknown", "There is nothing at this address.")
}

pub fn query(raw: Option<&str>) -> Result<Vec<(String, String)>, Refuse> {
    let wrong = || refuse(400, "query", "PopperPad cannot read this question.");
    let raw = raw.unwrap_or_default();
    if raw.len() > MAX_QUERY {
        return Err(wrong());
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for pair in raw.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = unescape(name, true).ok_or_else(wrong)?;
        let value = unescape(value, true).ok_or_else(wrong)?;
        // Two readers could each pick another one of two values.
        if pairs.iter().any(|(seen, _)| *seen == name) {
            return Err(wrong());
        }
        pairs.push((name, value));
    }
    Ok(pairs)
}

/// Text without its percent escapes. In a query, a plus sign is a space.
fn unescape(raw: &str, query: bool) -> Option<String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while let [first, after @ ..] = rest {
        rest = after;
        out.push(match first {
            b'%' => {
                let (digits, after) = after.split_at_checked(2)?;
                rest = after;
                hex::decode(digits).ok()?[0]
            }
            b'+' if query => b' ',
            byte => *byte,
        });
    }
    String::from_utf8(out).ok()
}

/// The value in a body: an object in JSON without fractions, repeated names or numbers that other languages round.
pub fn value(raw: &[u8]) -> Result<Json, Refuse> {
    let read = || {
        let text = decode_utf8(raw)?;
        if depth(text) > MAX_DEPTH {
            return bad("nested too deeply");
        }
        let value = loads_with(text, &mut Strict)?;
        match value {
            Json::Object(_) => Ok(value),
            _ => bad("expected an object"),
        }
    };
    read().map_err(|error: Error| {
        refuse(
            400,
            "body",
            format!("PopperPad cannot read what the page sent: {error}."),
        )
    })
}

/// The deepest nesting that a reader of this text can meet.
fn depth(text: &str) -> usize {
    let (mut now, mut most, mut quoted, mut escaped) = (0_usize, 0, false, false);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => {
                now += 1;
                most = most.max(now);
            }
            b']' | b'}' if !quoted => now = now.saturating_sub(1),
            _ => {}
        }
    }
    most
}

struct Strict;

impl Build for Strict {
    type Value = Json;

    fn null(&mut self) -> Json {
        Json::Null
    }

    fn boolean(&mut self, value: bool) -> Json {
        Json::Bool(value)
    }

    fn integer(&mut self, literal: &str) -> Result<Json> {
        match literal.parse::<i64>() {
            Ok(number) if number.unsigned_abs() <= MAX_INT => Ok(number.into()),
            _ => bad("a number is too large"),
        }
    }

    fn float(&mut self, _literal: &str) -> Result<Json> {
        bad("only whole numbers are allowed")
    }

    fn constant(&mut self, _literal: &str) -> Result<Json> {
        bad("only whole numbers are allowed")
    }

    fn string(&mut self, text: String) -> Json {
        Json::Str(text)
    }

    fn array(&mut self, items: Vec<Json>) -> Json {
        Json::Array(items)
    }

    fn object(&mut self, pairs: Vec<(String, Json)>) -> Result<Json> {
        let named = pairs.len();
        let map: Map = pairs.into_iter().collect();
        if map.len() == named {
            Ok(Json::Object(map))
        } else {
            bad("a name is used twice in one object")
        }
    }
}

pub fn refuse(status: u16, code: &'static str, say: impl Into<String>) -> Refuse {
    Refuse {
        say: say.into(),
        act: None,
        code,
        status,
    }
}
