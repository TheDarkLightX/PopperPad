//! What two computers say to each other, over HTTP, and the side that asks.
//!
//! | Question | Answer |
//! |---|---|
//! | `GET /v1/hello` | that a relay answers here |
//! | `POST /v1/heads` | how far the feeds of some ranges go, see [`crate::compare`], and files that are missing |
//! | `GET /v1/feed/<key>?from=<number>` | lines of one feed |
//! | `POST /v1/feeds` | lines of many feeds |
//! | `POST /v1/entries` | takes lines in |
//! | `GET` or `PUT /v1/blob/<name>` | one file |
//! | `POST` or `PUT /v1/blobs` | many small files |
//!
//! What travels is signed or named by its hash, so the connection does not have to be trusted: whoever carries the
//! bytes can hold them back but cannot change them. Everything that arrives is limited in size and in time.

use crate::address::{is_public, Address};
use popperpad_commons::value::{bad, decode, Bounds};
use popperpad_core::{Error, Json, Result};
use rustls::crypto::ring;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::Agent;

/// Bytes of lines or small files in one question or answer: about 2,000 lines, a tenth of a second to check.
pub const MAX_BATCH: usize = 1 << 20;
/// Feeds in one question for lines, and files in one question for small files. One answer rarely holds more.
pub const MAX_FEEDS: usize = 256;
pub const MAX_FILES: usize = 256;
/// A question about feeds: at most 256 ranges of 140 bytes, and 256 keys.
pub const MAX_QUESTION: usize = 64 << 10;
/// Bytes per second. A slower line than an old phone's holds a place that others need.
pub const SLOWEST: usize = 16 << 10;
/// Ours are under 300 bytes. Servers in between add a few hundred.
pub const MAX_HEAD: usize = 8 << 10;
/// Seconds to reach somebody, and to wait for an answer beside the time that its size needs.
const PATIENCE: Duration = Duration::from_secs(15);

// --- bodies ----------------------------------------------------------------------------------------------------------

/// Every line ends with a line feed and has none inside.
pub fn lines(body: &[u8]) -> impl Iterator<Item = &[u8]> {
    body.split_inclusive(|byte| *byte == b'\n')
}

/// A small file with its length before it. A length of zero says that the file is not here.
pub fn add_frame(body: &mut Vec<u8>, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("a file is at most a mebibyte");
    body.extend_from_slice(&size.to_be_bytes());
    body.extend_from_slice(data);
}

/// Bytes that a frame adds to its file.
pub const FRAME: usize = 4;

/// At most [`MAX_FILES`].
pub fn frames(mut body: &[u8]) -> Result<Vec<&[u8]>> {
    let mut found = Vec::new();
    while let Some((size, rest)) = body.split_first_chunk() {
        let size = u32::from_be_bytes(*size) as usize;
        if rest.len() < size || found.len() == MAX_FILES {
            return bad("files that are cut short, or too many");
        }
        let (data, rest) = rest.split_at(size);
        found.push(data);
        body = rest;
    }
    if body.is_empty() {
        Ok(found)
    } else {
        bad("bytes after the last file")
    }
}

/// JSON in the one exact form, as everywhere in the commons.
pub fn read(body: &[u8]) -> Result<Json> {
    decode(
        body,
        Bounds {
            bytes: MAX_BATCH,
            depth: 6,
            // A bound and a fingerprint for each part of each range, and as much again.
            nodes: 64 << 10,
        },
    )
}

// --- asking ----------------------------------------------------------------------------------------------------------

/// Why an exchange stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody answered, or not in time. It may work later.
    Away(String),
    /// The answer breaks the rules, which no honest relay does.
    Lie(String),
    /// This computer failed.
    Here(Error),
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::Here(error)
    }
}

/// An error in reading what somebody sent.
pub fn lie<T>(read: Result<T>) -> Result<T, Trouble> {
    read.map_err(|error| Trouble::Lie(error.message))
}

/// One computer to talk to. A connection is kept from one question to the next.
pub struct Link {
    agent: Agent,
    base: String,
    until: Instant,
}

impl Link {
    /// `chosen`: the owner typed the address or got it in an invitation, so it may lead into a private network. After
    /// `until` nothing more is asked.
    #[must_use]
    pub fn new(address: &Address, chosen: bool, until: Instant) -> Self {
        #[expect(
            deprecated,
            reason = "it cannot keep a secret from the computers of the far future, and everything here is public"
        )]
        let provider = Arc::new(ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(provider);
        let config = Agent::config_builder()
            .tls_config(tls.build())
            // Through a proxy the address that is reached could not be checked.
            .proxy(None)
            // A new place would not have been checked either, and no relay has a reason to send us there.
            .max_redirects(0)
            .http_status_as_error(false)
            .max_response_header_size(MAX_HEAD)
            .max_idle_connections(1)
            .user_agent("popperpad")
            .accept("")
            .timeout_connect(Some(PATIENCE))
            .build();
        Self::with(config, address, chosen, until)
    }

    fn with(config: Config, address: &Address, chosen: bool, until: Instant) -> Self {
        Self {
            agent: Agent::with_parts(config, DefaultConnector::default(), Checked { chosen }),
            base: address.to_string(),
            until,
        }
    }

    pub fn get(&self, path: &str, most: usize) -> Result<(u16, Vec<u8>), Trouble> {
        self.ask("GET", path, &[], most)
    }

    /// Status and body, which may have at most `most` bytes. Asking twice does no harm, whatever the question.
    pub fn ask(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        most: usize,
    ) -> Result<(u16, Vec<u8>), Trouble> {
        let first = self.once(method, path, body, most);
        match first {
            // The other side may have closed the kept connection just now.
            Err(Trouble::Away(_)) if self.left().is_some() => self.once(method, path, body, most),
            answer => answer,
        }
    }

    /// The answer to a question that every relay answers.
    pub fn must(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        most: usize,
    ) -> Result<Vec<u8>, Trouble> {
        match self.ask(method, path, body, most)? {
            (200, body) => Ok(body),
            (429 | 500..=599, _) => Err(Trouble::Away("busy".to_owned())),
            (status, _) => Err(Trouble::Lie(format!("status {status} for {path}"))),
        }
    }

    fn left(&self) -> Option<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    fn once(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        most: usize,
    ) -> Result<(u16, Vec<u8>), Trouble> {
        let Some(left) = self.left() else {
            return Err(Trouble::Away("no time left".to_owned()));
        };
        let size = u64::try_from(body.len() + most).unwrap_or(u64::MAX);
        let patience = PATIENCE + Duration::from_secs(size / SLOWEST as u64);
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        let request = request.body(body).map_err(|error| away(&error))?;
        let request = self
            .agent
            .configure_request(request)
            .timeout_global(Some(patience.min(left)))
            .allow_non_standard_methods(true)
            .build();
        let answer = self.agent.run(request);
        let mut answer = answer.map_err(trouble)?;
        let status = answer.status().as_u16();
        if answer
            .body()
            .content_length()
            .is_some_and(|size| size > most as u64)
        {
            return Err(Trouble::Lie("more than was asked for".to_owned()));
        }
        let body = answer.body_mut().with_config().limit(most as u64);
        Ok((status, body.read_to_vec().map_err(trouble)?))
    }
}

fn away(error: &dyn std::fmt::Display) -> Trouble {
    Trouble::Away(error.to_string())
}

fn trouble(error: ureq::Error) -> Trouble {
    use ureq::Error::{BodyExceedsLimit, LargeResponseHeader, Protocol, TooManyRedirects};
    match error {
        BodyExceedsLimit(_) | LargeResponseHeader(..) | Protocol(_) | TooManyRedirects => {
            Trouble::Lie(error.to_string())
        }
        _ => away(&error),
    }
}

/// Looks a name up once and lets the connection go only to what was checked.
#[derive(Debug)]
struct Checked {
    chosen: bool,
}

impl Resolver for Checked {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut good = self.empty();
        for address in found.iter().filter(|at| self.chosen || is_public(at.ip())) {
            good.push(*address);
        }
        if good.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(good)
    }
}
