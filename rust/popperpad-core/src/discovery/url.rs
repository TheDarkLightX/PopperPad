//! Python's `urllib.parse`, as far as the adapters need it.

use crate::error::{Error, Result};
use crate::pyrepr::repr_str;
use std::fmt::{Display, Formatter};
use std::net::{Ipv4Addr, Ipv6Addr};

/// Python's `urlsplit(url)`.
pub struct SplitUrl {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
    pub query: String,
    pub fragment: String,
}

impl SplitUrl {
    pub fn new(url: &str) -> Result<Self> {
        let url: String = url
            .trim_start_matches(|character| character <= ' ')
            .chars()
            .filter(|character| !matches!(character, '\t' | '\r' | '\n'))
            .collect();
        let (scheme, rest) = split_scheme(&url);
        let (netloc, rest) = match rest.strip_prefix("//") {
            Some(rest) => rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len())),
            None => ("", rest),
        };
        check_brackets(netloc)?;
        let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        check_normalized(netloc)?;
        Ok(Self {
            scheme,
            netloc: netloc.to_owned(),
            path: path.to_owned(),
            query: query.to_owned(),
            fragment: fragment.to_owned(),
        })
    }
}

impl SplitUrl {
    /// What stands before `@`, and the host with its port.
    fn netloc_parts(&self) -> (Option<&str>, &str) {
        match self.netloc.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, &self.netloc),
        }
    }

    fn host_and_port(&self) -> (&str, &str) {
        let (_, host) = self.netloc_parts();
        match host.split_once('[') {
            Some((_, bracketed)) => {
                let (host, rest) = bracketed.split_once(']').unwrap_or((bracketed, ""));
                (host, rest.split_once(':').map_or("", |(_, port)| port))
            }
            None => host.split_once(':').unwrap_or((host, "")),
        }
    }

    #[must_use]
    pub fn username(&self) -> Option<&str> {
        let (user, _) = self.netloc_parts();
        user.map(|user| user.split_once(':').map_or(user, |(name, _)| name))
    }

    /// In small letters, apart from the zone of an address.
    #[must_use]
    pub fn hostname(&self) -> Option<String> {
        let (host, _) = self.host_and_port();
        let (name, zone) = host.split_at(host.find('%').unwrap_or(host.len()));
        (!host.is_empty()).then(|| name.to_lowercase() + zone)
    }

    pub fn port(&self) -> Result<Option<u16>> {
        let (_, port) = self.host_and_port();
        if port.is_empty() {
            return Ok(None);
        }
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::value(format!(
                "Port could not be cast to integer value as {}",
                repr_str(port)
            )));
        }
        let number = port
            .parse()
            .map_err(|_| Error::value("Port out of range 0-65535"));
        number.map(Some)
    }
}

fn split_scheme(url: &str) -> (String, &str) {
    let is_scheme = |text: &str| {
        text.starts_with(|first: char| first.is_ascii_alphabetic())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
    };
    match url.split_once(':') {
        Some((scheme, rest)) if is_scheme(scheme) => (scheme.to_ascii_lowercase(), rest),
        _ => (String::new(), url),
    }
}

fn check_brackets(netloc: &str) -> Result<()> {
    let invalid = || Error::value("Invalid IPv6 URL");
    match (netloc.contains('['), netloc.contains(']')) {
        (false, false) => return Ok(()),
        (true, true) => {}
        _ => return Err(invalid()),
    }
    let host_and_port = netloc
        .rsplit_once('@')
        .map_or(netloc, |(_, after_user)| after_user);
    let Some((before, bracketed)) = host_and_port.split_once('[') else {
        let (host, _) = host_and_port.split_once(':').unwrap_or((host_and_port, ""));
        return check_bracketed_host(host);
    };
    let (host, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
    if !before.is_empty() || !(port.is_empty() || port.starts_with(':')) {
        return Err(invalid());
    }
    check_bracketed_host(host)
}

fn check_bracketed_host(host: &str) -> Result<()> {
    if let Some(future) = host.strip_prefix('v') {
        let is_valid = future.split_once('.').is_some_and(|(version, address)| {
            !version.is_empty()
                && version.bytes().all(|byte| byte.is_ascii_hexdigit())
                && !address.is_empty()
        });
        return if is_valid {
            Ok(())
        } else {
            Err(Error::value("IPvFuture address is invalid"))
        };
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return Err(Error::value("An IPv4 address cannot be in brackets"));
    }
    let (address, zone) = host.split_once('%').unwrap_or((host, "1"));
    if zone.is_empty() || zone.contains('%') || address.parse::<Ipv6Addr>().is_err() {
        return Err(Error::value(format!(
            "{} does not appear to be an IPv4 or IPv6 address",
            repr_str(host)
        )));
    }
    Ok(())
}

/// Refuse a host with a character that Unicode normalization (NFKC) would turn into a delimiter of URLs.
fn check_normalized(netloc: &str) -> Result<()> {
    const BECOME_DELIMITERS: [char; 19] = [
        '\u{2047}', '\u{2048}', '\u{2049}', '\u{2100}', '\u{2101}', '\u{2105}', '\u{2106}',
        '\u{2a74}', '\u{fe13}', '\u{fe16}', '\u{fe55}', '\u{fe56}', '\u{fe5f}', '\u{fe6b}',
        '\u{ff03}', '\u{ff0f}', '\u{ff1a}', '\u{ff1f}', '\u{ff20}',
    ];
    if netloc.contains(BECOME_DELIMITERS) {
        return Err(Error::value(format!(
            "netloc '{netloc}' contains invalid characters under NFKC normalization"
        )));
    }
    Ok(())
}

/// Python's `urlunsplit`, for `http`, `https` and `ftp`.
impl Display for SplitUrl {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        let has_host = !self.netloc.is_empty();
        if !self.scheme.is_empty() {
            write!(out, "{}:", self.scheme)?;
        }
        if has_host || (!self.scheme.is_empty() && !self.path.starts_with("//")) {
            let is_apart = self.path.is_empty() || self.path.starts_with('/');
            write!(out, "//{}{}", self.netloc, if is_apart { "" } else { "/" })?;
        }
        out.write_str(&self.path)?;
        if !self.query.is_empty() {
            write!(out, "?{}", self.query)?;
        }
        if !self.fragment.is_empty() {
            write!(out, "#{}", self.fragment)?;
        }
        Ok(())
    }
}

/// Python's `urljoin(base, url)`, for a base with one of the schemes `http`, `https` and `ftp`.
pub fn urljoin(base: &str, url: &str) -> Result<String> {
    if url.is_empty() {
        return Ok(base.to_owned());
    }
    let (base, mut parts) = (SplitUrl::new(base)?, SplitUrl::new(url)?);
    if !parts.scheme.is_empty() && parts.scheme != base.scheme {
        return Ok(url.to_owned());
    }
    parts.scheme = base.scheme;
    // Parameters may follow the last part of a path. They are no part of it.
    let (path, parameters) = split_parameters(&parts.path);
    let (from, base_parameters) = split_parameters(&base.path);
    parts.path = if !parts.netloc.is_empty() {
        with_parameters(path, parameters)
    } else {
        parts.netloc = base.netloc;
        if !(path.is_empty() && parameters.is_empty()) {
            with_parameters(&joined_path(from, path), parameters)
        } else {
            if parts.query.is_empty() {
                parts.query = base.query;
            }
            with_parameters(from, base_parameters)
        }
    };
    Ok(parts.to_string())
}

fn with_parameters(path: &str, parameters: &str) -> String {
    let mark = if parameters.is_empty() { "" } else { ";" };
    format!("{path}{mark}{parameters}")
}

fn split_parameters(path: &str) -> (&str, &str) {
    let last = path.rfind('/').unwrap_or(0);
    let found = path[last..].find(';').map(|at| last + at);
    found.map_or((path, ""), |at| (&path[..at], &path[at + 1..]))
}

fn joined_path(base: &str, path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    if path.starts_with('/') {
        segments.extend(path.split('/'));
    } else {
        // What stands after the last slash of the base is no folder.
        segments.extend(
            base.rsplit_once('/')
                .map_or("", |(folder, _)| folder)
                .split('/'),
        );
        let first = segments.first().copied();
        segments.extend(path.split('/'));
        let last = segments.last().copied();
        let inner = segments.len().saturating_sub(1);
        let inner = segments[1.min(inner)..inner].iter().copied();
        let inner = inner.filter(|segment| !segment.is_empty());
        segments = first.into_iter().chain(inner).chain(last).collect();
    }
    let mut resolved = Vec::new();
    for segment in &segments {
        match *segment {
            ".." => _ = resolved.pop(),
            "." => {}
            segment => resolved.push(segment),
        }
    }
    if matches!(segments.last(), Some(&("." | ".."))) {
        resolved.push("");
    }
    let path = resolved.join("/");
    if path.is_empty() {
        "/".to_owned()
    } else {
        path
    }
}

/// The bytes of a text in which `%` and two digits stand for one.
#[must_use]
pub fn unquoted_bytes(text: &str) -> Vec<u8> {
    let digit = |byte: Option<&u8>| byte.and_then(|byte| char::from(*byte).to_digit(16));
    let (text, mut bytes, mut at) = (text.as_bytes(), Vec::new(), 0);
    while let Some(byte) = text.get(at) {
        let digits = (digit(text.get(at + 1)), digit(text.get(at + 2)));
        if let (b'%', (Some(high), Some(low))) = (byte, digits) {
            bytes.extend(u8::try_from(high << 4 | low));
            at += 3;
        } else {
            bytes.push(*byte);
            at += 1;
        }
    }
    bytes
}

/// Python's `unquote(text)`.
#[must_use]
pub fn unquote(text: &str) -> String {
    String::from_utf8_lossy(&unquoted_bytes(text)).into_owned()
}

/// Python's `quote(text, safe="")`.
pub fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"_.-~".contains(&byte) {
            quoted.push(char::from(byte));
        } else {
            quoted.push_str(&format!("%{byte:02X}"));
        }
    }
    quoted
}

/// Python's `urlencode(parameters)`.
pub fn urlencode(parameters: &[(&str, &str)]) -> String {
    let encoded: Vec<String> = parameters
        .iter()
        .map(|(name, value)| format!("{name}={}", quote(value).replace("%20", "+")))
        .collect();
    encoded.join("&")
}
