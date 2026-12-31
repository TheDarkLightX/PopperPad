//! Where another computer answers, and whether a stranger's hint may lead there.

use popperpad_commons::value::bad;
use popperpad_core::{Error, Result};
use std::fmt::{Display, Formatter};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// Unassigned at IANA, and below the range that systems hand out to outgoing connections.
pub const PORT: u16 = 17_677;
/// The longest name in the domain name system.
const MAX_HOST: usize = 253;
const LOOKS_LIKE: &str =
    "An address looks like http://192.168.1.5:17677 or https://relay.example.org";

/// `http://host:port` with nothing behind it, in exactly one spelling.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address {
    pub secure: bool,
    pub host: Host,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Host {
    Ip(IpAddr),
    Name(String),
}

impl FromStr for Address {
    type Err = Error;

    /// A missing port is ours for http and 443 for https.
    fn from_str(text: &str) -> Result<Self> {
        let (secure, rest) = match (text.strip_prefix("http://"), text.strip_prefix("https://")) {
            (Some(rest), _) => (false, rest),
            (_, Some(rest)) => (true, rest),
            _ => return bad(LOOKS_LIKE),
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => (host, Some(port)),
            _ => (rest, None),
        };
        let port = match port {
            None if secure => 443,
            None => PORT,
            Some(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                match digits.parse() {
                    Ok(port) if port > 0 => port,
                    _ => return bad("a port is a number from 1 to 65535"),
                }
            }
            Some(_) => return bad(LOOKS_LIKE),
        };
        Ok(Self {
            secure,
            host: Host::parse(host)?,
            port,
        })
    }
}

impl Host {
    fn parse(text: &str) -> Result<Self> {
        let inner = text
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'));
        let ip = match inner {
            Some(inner) => inner.parse().ok().map(IpAddr::V6),
            None => text.parse().ok().map(IpAddr::V4),
        };
        match ip {
            Some(ip) if ip.is_unspecified() || ip.is_multicast() => {
                bad("that is not the address of one computer")
            }
            Some(ip) => Ok(Self::Ip(ip)),
            None if is_name(text) => Ok(Self::Name(text.to_owned())),
            None => bad(LOOKS_LIKE),
        }
    }
}

/// Lowercase labels, the last of which begins with a letter: a number in any other spelling is never taken for a name.
fn is_name(text: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let last = text.rsplit('.').next().unwrap_or_default();
    text.len() <= MAX_HOST
        && text.split('.').all(label)
        && last.starts_with(|first: char| first.is_ascii_lowercase())
}

impl Display for Address {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(out, "{scheme}://")?;
        match &self.host {
            Host::Ip(IpAddr::V6(ip)) => write!(out, "[{ip}]")?,
            Host::Ip(ip) => write!(out, "{ip}")?,
            Host::Name(name) => out.write_str(name)?,
        }
        write!(out, ":{}", self.port)
    }
}

/// Reachable on the open internet, and not a wrapped form of an address that might not be.
///
/// The special ranges are those of the IANA registries.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

/// Only the block handed out for general use, without its special parts: 2001::/23 (Teredo among them), examples in
/// 2001:db8::/32 and 3fff::/20, and 6to4 in 2002::/16.
fn public_v6(ip: Ipv6Addr) -> bool {
    match ip.segments() {
        [0x2001, 0..0x200 | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..0x1000, ..] => false,
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

/// Whom to count. One home gets a whole /64 of IPv6 addresses, so those count as one.
#[must_use]
pub fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        ip => ip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_one_spelling() {
        for (typed, exact) in [
            ("http://192.168.1.5", "http://192.168.1.5:17677"),
            ("http://192.168.1.5:80", "http://192.168.1.5:80"),
            (
                "https://relay.example.org/",
                "https://relay.example.org:443",
            ),
            ("http://[2001:db8:0:0::1]:1", "http://[2001:db8::1]:1"),
            ("http://[::1]", "http://[::1]:17677"),
            ("http://localhost:65535", "http://localhost:65535"),
        ] {
            let read: Address = typed.parse().expect(typed);
            assert_eq!(read.to_string(), exact);
            assert_eq!(exact.parse(), Ok(read));
        }
    }

    #[test]
    fn nothing_else_is_an_address() {
        for wrong in [
            "",
            "relay.example.org",
            "ftp://relay.example.org",
            "http://",
            "http://a b",
            "http://user@host",
            "http://host/path",
            "http://host?x",
            "http://host:0",
            "http://host:65536",
            "http://host:+80",
            "http://host:",
            "http://HOST",
            "http://-a.org",
            "http://a..b",
            "http://2130706433",
            "http://0x7f000001",
            "http://127.1",
            "http://0177.0.0.1",
            "http://1.2.3.4.5",
            "http://0.0.0.0",
            "http://255.255.255.256",
            "http://224.0.0.1",
            "http://[::]",
            "http://[fe80::1%eth0]",
            "http://::1",
            "http://host\r\nX: y",
            &format!("http://{}", "a.".repeat(130)),
        ] {
            wrong.parse::<Address>().expect_err(wrong);
        }
    }

    #[test]
    fn only_the_open_internet_is_public() {
        for ip in [
            "1.1.1.1",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700::1",
            "2a00::1",
        ] {
            assert!(is_public(ip.parse().expect(ip)), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "127.9.9.9",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:1.1.1.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001::1",
            "2001:db8::1",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip.parse().expect(ip)), "{ip}");
        }
    }

    #[test]
    fn one_home_counts_once() {
        let of = |ip: &str| network(ip.parse().expect(ip));
        assert_eq!(of("2a00:1:2:3::1"), of("2a00:1:2:3:ffff::9"));
        assert_ne!(of("2a00:1:2:3::1"), of("2a00:1:2:4::1"));
        assert_eq!(of("::ffff:1.2.3.4"), of("1.2.3.4"));
        assert_ne!(of("1.2.3.4"), of("1.2.3.5"));
    }
}
