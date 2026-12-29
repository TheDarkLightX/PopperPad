//! A second signature over everything a feed has said so far, one that a quantum computer cannot forge.
//!
//! Every line is signed with Ed25519, which is small and fast, and which a large quantum computer would break. The
//! second key of a name uses SLH-DSA (FIPS 205), which rests on SHA-256 alone. Its signatures are long, so there is
//! none in every line. But each line names the one before it, and so a single signature over the name of one line
//! holds for that line and for all before it.
//!
//! It travels in a line of its own kind, `bind`. The line itself is not covered by what it carries, only the ones before
//! it are. Stores and relays treat it like any other, except that they refuse one whose signature does not hold: nobody
//! honest writes that, and whoever could forge the first signature would otherwise use such lines to hide the real ones.

use crate::entry::Entry;
use crate::name::{Key, Ref};
use crate::value::{bad, encode, Fields};
use fips205::slh_dsa_sha2_128s::{PublicKey, SIG_LEN};
use fips205::traits::{SerDes, Verifier};
use popperpad_core::key_file::base64;
use popperpad_core::{object, Json, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

pub const KIND: &str = "bind";
pub const DOMAIN: &str = "popperpad/commons/bind/1";
/// Bytes of one signature of SLH-DSA-SHA2-128s.
pub const SIGNATURE: usize = SIG_LEN;

/// What the second key signs: whose line, which number, and the name of the line with that number.
#[must_use]
pub fn message(feed: Key, seq: u64, line: Ref) -> Vec<u8> {
    let body = object! {"feed" => feed, "line" => line, "seq" => seq};
    encode(&object! {"body" => body, "domain" => DOMAIN}).expect("two names and a number")
}

/// The body of the line that comes right after the given one. `sign` holds the second private key of this feed, so no
/// private key ever enters this crate.
#[must_use]
pub fn body(feed: Key, seq: u64, line: Ref, sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE]) -> Json {
    object! {"sig" => base64(&sign(&message(feed, seq, line)))}
}

/// The number of the last line that this one covers. An error means that it covers nothing.
///
/// The line must come from [`crate::entry::read`], or from a store that did so. This takes about a millisecond, and
/// the answer for a line never changes, so it is worth remembering under the name of the line.
pub fn read(line: &Entry) -> Result<u64> {
    if line.kind != KIND {
        return bad("not a line with a second signature");
    }
    let fields = Fields::of(&line.body, &["sig"], KIND)?;
    let text = fields.at("sig").as_str().unwrap_or_default();
    let (Some(signature), Some(prev)) = (signature(text), line.prev) else {
        return bad("wrong encoding of the second signature, or nothing before it");
    };
    let covered = line.seq - 1;
    let good = PublicKey::try_from_bytes(line.keys.bind)
        .is_ok_and(|key| key.verify(&message(line.feed, covered, prev), &signature, &[]));
    if good {
        Ok(covered)
    } else {
        bad("wrong second signature")
    }
}

/// Whether a store may take this line: every line but one with a second signature that covers nothing.
#[must_use]
pub fn holds(line: &Entry) -> bool {
    line.kind != KIND || read(line).is_ok()
}

/// Digits of a signature in base64, with the signs that fill up the end.
const DIGITS: usize = SIGNATURE.div_ceil(3) * 4;

/// Only the usual spelling is accepted, so that nobody can write the same signature in two ways.
fn signature(text: &str) -> Option<[u8; SIGNATURE]> {
    if text.len() != DIGITS {
        return None;
    }
    let mut out = Vec::with_capacity(SIGNATURE + 3);
    for four in text.as_bytes().chunks(4) {
        let bits = four
            .iter()
            .try_fold(0, |bits, digit| Some(bits << 6 | u32::from(value(*digit)?)))?;
        out.extend_from_slice(&bits.to_be_bytes()[1..]);
    }
    out.truncate(SIGNATURE);
    let out: [u8; SIGNATURE] = out.try_into().ok()?;
    (base64(&out) == text).then_some(out)
}

fn value(digit: u8) -> Option<u8> {
    Some(match digit {
        b'A'..=b'Z' => digit - b'A',
        b'a'..=b'z' => digit - b'a' + 26,
        b'0'..=b'9' => digit - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        // It stands for no bits. Anywhere but at the end, it does not come back when the bytes are written again.
        b'=' => 0,
        _ => return None,
    })
}

/// The lines of one feed that its second key stands behind.
///
/// A reader who no longer trusts Ed25519 listens to these alone. Whoever broke that key can write lines after the last
/// second signature or beside it, but none of them is ever in here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cover(BTreeSet<(u64, Ref)>);

impl Cover {
    /// From all known lines of one feed in any order, the contradicting ones included.
    ///
    /// `good` says whether [`read`] accepts a line. It is asked about the last lines first and only as often as needed,
    /// which is once for a feed in order.
    pub fn of<'a>(
        lines: impl IntoIterator<Item = &'a Entry>,
        mut good: impl FnMut(&Entry) -> bool,
    ) -> Self {
        let lines: BTreeMap<Ref, &Entry> = lines.into_iter().map(|line| (line.id, line)).collect();
        let mut binds: Vec<&Entry> = lines
            .values()
            .copied()
            .filter(|line| line.kind == KIND)
            .collect();
        binds.sort_by_key(|line| (Reverse(line.seq), line.id));
        let mut cover = Self::default();
        for bind in binds {
            let Some(before) = before(bind) else { continue };
            if !cover.0.contains(&before) && good(bind) {
                cover.add(before, &lines);
            }
        }
        cover
    }

    /// One line and all before it, as far as they are known.
    fn add(&mut self, last: (u64, Ref), lines: &BTreeMap<Ref, &Entry>) {
        let mut next = Some(last);
        while let Some((seq, id)) = next.filter(|line| self.0.insert(*line)) {
            next = lines
                .get(&id)
                .filter(|line| line.seq == seq)
                .and_then(|line| before(line));
        }
    }

    #[must_use]
    pub fn has(&self, line: &Entry) -> bool {
        self.0.contains(&(line.seq, line.id))
    }

    /// The highest number that is covered.
    #[must_use]
    pub fn last(&self) -> Option<u64> {
        self.0.last().map(|(seq, _)| *seq)
    }

    /// The first number with two different lines that are both covered. No broken key explains that: whoever holds the
    /// second one told two stories.
    #[must_use]
    pub fn split(&self) -> Option<u64> {
        let mut numbers = self.0.iter().map(|(seq, _)| *seq);
        let mut last = numbers.next()?;
        numbers.find(|seq| std::mem::replace(&mut last, *seq) == *seq)
    }

    /// Whether these two lines of the feed contradict each other and are both covered.
    #[must_use]
    pub fn proves(&self, a: &Entry, b: &Entry) -> bool {
        crate::entry::told_two_stories(a, b) && self.has(a) && self.has(b)
    }
}

/// Number and name of the line that this one follows.
fn before(line: &Entry) -> Option<(u64, Ref)> {
    Some((line.seq.checked_sub(1)?, line.prev?))
}
