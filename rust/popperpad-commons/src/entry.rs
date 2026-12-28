//! One signed line in one person's feed.
//!
//! A key writes a numbered chain of lines. Anyone can read a copy from anyone and check it. Two different lines with
//! the same number prove, to everybody and for good, that the key told two stories.

use crate::name::{Key, Ref};
use crate::value::{bad, decode, encode, Bounds, Fields};
use popperpad_core::codec::domain_frame;
use popperpad_core::verifier::verify_ed25519_signature;
use popperpad_core::{object, Json, Result};

pub const DOMAIN: &str = "popperpad/commons/entry/1";
/// Small enough to pass on for strangers without thinking about it.
pub const MAX_BYTES: usize = 16_384;
const BOUNDS: Bounds = Bounds {
    bytes: MAX_BYTES,
    depth: 16,
    nodes: 2_048,
};
const FIELDS: [&str; 7] = ["at", "body", "feed", "kind", "prev", "seq", "sig"];

/// Readers ignore kinds they do not know, so a feed stays readable when newer programs add some. In use today:
///
/// - people: `profile`, `vouch`, `peer`
/// - hosts: `game`, `deal`, `lock`, `settle`
/// - players: `ask`, `result`, `seal`, `open`, `look`
/// - witnesses: `pledge`, `drop`, `stamp`
/// - swaps: `offer`, `order`, `challenge`, `deliver`, `give`, `circle`, `trust`
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: Ref,
    pub feed: Key,
    pub seq: u64,
    pub prev: Option<Ref>,
    pub at: u64,
    pub kind: String,
    pub body: Json,
    pub raw: Vec<u8>,
}

/// What a line says, before it is signed.
#[derive(Debug, Clone)]
pub struct Draft<'a> {
    pub feed: Key,
    pub seq: u64,
    pub prev: Option<Ref>,
    pub at: u64,
    pub kind: &'a str,
    pub body: Json,
}

/// `sign` holds the private key, so no key ever enters this crate.
pub fn write(draft: Draft<'_>, sign: impl FnOnce(&[u8]) -> [u8; 64]) -> Result<Entry> {
    let Draft {
        feed,
        seq,
        prev,
        at,
        kind,
        body,
    } = draft;
    shape(seq, prev, kind, &body)?;
    let record = encode(&object! {
        "at" => at, "body" => body.clone(), "feed" => feed, "kind" => kind, "prev" => prev, "seq" => seq,
    })?;
    let raw = with_signature(&record, &sign(&message(&record)));
    if raw.len() > MAX_BYTES {
        return bad("this line is too long");
    }
    // What is written has to be readable, whatever the caller put in.
    decode(&raw, BOUNDS)?;
    Ok(Entry {
        id: name(&record),
        feed,
        seq,
        prev,
        at,
        kind: kind.to_owned(),
        body,
        raw,
    })
}

/// Accepts only the exact bytes under a valid signature.
pub fn read(raw: &[u8]) -> Result<Entry> {
    let (entry, record, signature) = parse(raw)?;
    if !verify_ed25519_signature(&entry.feed.0, &signature, &message(&record)) {
        return bad("wrong signature");
    }
    Ok(entry)
}

/// A line from our own disk, whose signature was checked when it came in.
pub fn trusted(raw: &[u8]) -> Result<Entry> {
    parse(raw).map(|(entry, _, _)| entry)
}

fn parse(raw: &[u8]) -> Result<(Entry, Vec<u8>, [u8; 64])> {
    let value = decode(raw, BOUNDS)?;
    let fields = Fields::of(&value, &FIELDS, "line")?;
    let prev = match fields.at("prev") {
        Json::Null => None,
        other => Some(crate::value::reference(other)?),
    };
    let (seq, at) = (fields.uint("seq")?, fields.uint("at")?);
    let kind = fields.at("kind").as_str().unwrap_or_default();
    shape(seq, prev, kind, fields.at("body"))?;
    let digits = fields.at("sig").as_str().unwrap_or_default();
    let mut signature = [0; 64];
    if hex::decode_to_slice(digits, &mut signature).is_err() || hex::encode(signature) != digits {
        return bad("wrong signature encoding");
    }
    // "sig" sorts last, so the signed record is the line without its last field.
    let mut record = raw[..raw.len() - SIGNATURE_BYTES].to_vec();
    record.extend_from_slice(b"}\n");
    let entry = Entry {
        id: name(&record),
        feed: fields.key("feed")?,
        seq,
        prev,
        at,
        kind: kind.to_owned(),
        body: fields.at("body").clone(),
        raw: raw.to_vec(),
    };
    Ok((entry, record, signature))
}

/// `,"sig":"`, 128 digits, `"}` and a line feed.
const SIGNATURE_BYTES: usize = 8 + 128 + 3;

fn with_signature(record: &[u8], signature: &[u8; 64]) -> Vec<u8> {
    let mut raw = record[..record.len() - 2].to_vec();
    raw.extend_from_slice(format!(",\"sig\":\"{}\"}}\n", hex::encode(signature)).as_bytes());
    raw
}

fn message(record: &[u8]) -> Vec<u8> {
    let mut out = b"{\"body\":".to_vec();
    out.extend_from_slice(&record[..record.len() - 1]);
    out.extend_from_slice(format!(",\"domain\":\"{DOMAIN}\"}}\n").as_bytes());
    out
}

fn name(record: &[u8]) -> Ref {
    Ref::of(&domain_frame(DOMAIN, record).expect("a short domain without zeros"))
}

/// The name of a value under a domain of this crate.
pub(crate) fn hash(domain: &str, value: &Json) -> Ref {
    let raw = encode(value).expect("a value this crate built");
    Ref::of(&domain_frame(domain, &raw).expect("a short domain without zeros"))
}

fn shape(seq: u64, prev: Option<Ref>, kind: &str, body: &Json) -> Result<()> {
    if (seq == 0) != prev.is_none() {
        return bad("only the first line has none before it");
    }
    if !(2..=16).contains(&kind.len()) || !kind.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return bad("wrong kind of line");
    }
    if body.as_object().is_none() {
        return bad("a line says something");
    }
    Ok(())
}

/// Whether `entry` is the line right after `previous`. Time never runs backwards in a feed.
#[must_use]
pub fn follows(previous: Option<&Entry>, entry: &Entry) -> bool {
    match previous {
        None => entry.seq == 0,
        Some(last) => {
            entry.feed == last.feed
                && entry.seq == last.seq + 1
                && entry.prev == Some(last.id)
                && entry.at >= last.at
        }
    }
}

/// Both must come from [`read`]. The pair is a proof that anyone can check again.
///
/// Either two lines share a number, or one claims the next number without following the other.
#[must_use]
pub fn told_two_stories(a: &Entry, b: &Entry) -> bool {
    if a.feed != b.feed || a.id == b.id {
        return false;
    }
    let (first, second) = if a.seq <= b.seq { (a, b) } else { (b, a) };
    first.seq == second.seq || (second.seq == first.seq + 1 && second.prev != Some(first.id))
}
