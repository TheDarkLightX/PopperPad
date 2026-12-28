//! Python's `urllib.parse`, as far as the adapters need it.

use crate::error::{Error, Result};
use crate::pyrepr::repr_str;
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
