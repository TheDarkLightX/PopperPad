//! The text of a file that holds an Ed25519 private key: PKCS #8 in PEM, not encrypted.
//!
//! The reference asks a library, which reads more than it writes: text around the key, other blocks, headers, and any
//! white space. So does this reader.

use ed25519_dalek::SigningKey;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// The DER of such a key up to the 32 bytes that differ.
const BEFORE_SEED: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];
const ED25519: [u8; 5] = [0x06, 0x03, 0x2b, 0x65, 0x70];

const INTEGER: u8 = 0x02;
const OCTETS: u8 = 0x04;
const OBJECT_ID: u8 = 0x06;
const SEQUENCE: u8 = 0x30;
const PUBLIC_KEY: u8 = 0x81;
const ATTRIBUTES: u8 = 0xa0;

/// Why a file gives no key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProblem {
    NotPrivatePem,
    NotEd25519,
}

/// The file for a private key.
#[must_use]
pub fn write_private_key(seed: &[u8; 32]) -> String {
    let digits = base64(&[&BEFORE_SEED[..], seed].concat());
    format!("-----BEGIN PRIVATE KEY-----\n{digits}\n-----END PRIVATE KEY-----\n")
}

/// The usual base64, in which three bytes are four digits. Signs fill up what is missing at the end.
#[must_use]
pub fn base64(data: &[u8]) -> String {
    let digits = data.chunks(3).flat_map(|bytes| {
        let bits = [16, 8, 0].iter().zip(bytes);
        let bits = bits.fold(0, |bits, (shift, byte)| bits | usize::from(*byte) << shift);
        let digits = [18, 12, 6, 0].map(|shift| char::from(ALPHABET[bits >> shift & 0x3f]));
        let filled = std::iter::repeat_n('=', 3 - bytes.len());
        digits.into_iter().take(bytes.len() + 1).chain(filled)
    });
    digits.collect()
}

/// The first private key in a file, of which every block must be sound.
pub fn read_private_key(file: &[u8]) -> Result<[u8; 32], KeyProblem> {
    let blocks = read_blocks(file).ok_or(KeyProblem::NotPrivatePem)?;
    for block in blocks {
        return match block.tag {
            "PRIVATE KEY" | "RSA PRIVATE KEY" | "EC PRIVATE KEY" | "DSA PRIVATE KEY"
                if block.is_encrypted =>
            {
                Err(KeyProblem::NotPrivatePem)
            }
            "PRIVATE KEY" => read_pkcs8(&block.content),
            "ENCRYPTED PRIVATE KEY" => Err(KeyProblem::NotPrivatePem),
            "RSA PRIVATE KEY" | "EC PRIVATE KEY" | "DSA PRIVATE KEY" => {
                Err(match element(&block.content, SEQUENCE) {
                    Some(([_, ..], [])) => KeyProblem::NotEd25519,
                    _ => KeyProblem::NotPrivatePem,
                })
            }
            _ => continue,
        };
    }
    Err(KeyProblem::NotPrivatePem)
}

struct Block<'a> {
    tag: &'a str,
    /// Whether it has the header that only encrypted keys have.
    is_encrypted: bool,
    content: Vec<u8>,
}

/// The PEM blocks of a file, or none if one of them is malformed. What follows the last whole one does not count.
fn read_blocks(mut file: &[u8]) -> Option<Vec<Block<'_>>> {
    let mut blocks = Vec::new();
    while let Some(([tag, body, end_tag], rest)) = next_block(file) {
        let tag = std::str::from_utf8(tag).ok()?;
        if tag.is_empty() || tag.as_bytes() != end_tag {
            return None;
        }
        let body = std::str::from_utf8(body).ok()?;
        let parts = body
            .split_once("\n\n")
            .or_else(|| body.split_once("\r\n\r\n"));
        let (headers, digits) = parts.unwrap_or(("", body));
        let names = headers.lines().map(|line| line.split_once(':'));
        let names: Vec<(&str, &str)> = names.collect::<Option<_>>()?;
        blocks.push(Block {
            tag,
            is_encrypted: names.iter().any(|(name, _)| name.trim() == "Proc-Type"),
            content: read_base64(digits)?,
        });
        file = rest;
    }
    Some(blocks)
}

/// The tag, the body and the end tag of the next block, and what follows it.
fn next_block(file: &[u8]) -> Option<([&[u8]; 3], &[u8])> {
    let (_, rest) = split_at_mark(file, b"-----BEGIN ")?;
    let (tag, rest) = split_at_mark(rest, b"-----")?;
    let is_blank = |byte: &&u8| b" \t\n\r".contains(byte);
    let blank = rest.iter().take_while(is_blank).count();
    let (body, rest) = split_at_mark(&rest[blank..], b"-----END ")?;
    let (end_tag, rest) = split_at_mark(rest, b"-----")?;
    Some(([tag, body, end_tag], rest))
}

/// What comes before the first place that holds the mark, and what comes after it.
fn split_at_mark<'a>(data: &'a [u8], mark: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let mut windows = data.windows(mark.len());
    let at = windows.position(|window| window == mark)?;
    Some((&data[..at], &data[at + mark.len()..]))
}

/// Canonical base64, except that white space does not count.
fn read_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.chars().filter(|digit| !digit.is_whitespace());
    let digits: Vec<char> = digits.collect();
    let padding = digits.iter().rev().take_while(|digit| **digit == '=');
    let padding = padding.count();
    if digits.len() % 4 != 0 || padding > 2 {
        return None;
    }
    let mut data = Vec::with_capacity(digits.len() / 4 * 3);
    for group in digits[..digits.len() - padding].chunks(4) {
        let mut bits = 0;
        for digit in group {
            let value = ALPHABET.iter().position(|one| char::from(*one) == *digit)?;
            bits = bits << 6 | u32::try_from(value).ok()?;
        }
        let missing = 4 - group.len();
        let [_, bytes @ ..] = (bits << (6 * missing)).to_be_bytes();
        let (written, unused) = bytes.split_at(3 - missing);
        if unused.iter().any(|byte| *byte != 0) {
            return None;
        }
        data.extend(written);
    }
    Some(data)
}

struct Pkcs8<'a> {
    version: &'a [u8],
    algorithm: &'a [u8],
    key: &'a [u8],
    after_key: &'a [u8],
}

fn read_pkcs8(der: &[u8]) -> Result<[u8; 32], KeyProblem> {
    let parts = pkcs8_parts(der).ok_or(KeyProblem::NotPrivatePem)?;
    if !parts.algorithm.starts_with(&ED25519) {
        return Err(KeyProblem::NotEd25519);
    }
    ed25519_seed(&parts).ok_or(KeyProblem::NotPrivatePem)
}

fn pkcs8_parts(der: &[u8]) -> Option<Pkcs8<'_>> {
    let (info, []) = element(der, SEQUENCE)? else {
        return None;
    };
    let (version, rest) = element(info, INTEGER)?;
    let (algorithm, rest) = element(rest, SEQUENCE)?;
    let (key, after_key) = element(rest, OCTETS)?;
    element(algorithm, OBJECT_ID)?;
    Some(Pkcs8 {
        version,
        algorithm,
        key,
        after_key,
    })
}

/// Version 1 may state the public key as well, which must be the right one. Attributes are not looked at.
fn ed25519_seed(parts: &Pkcs8<'_>) -> Option<[u8; 32]> {
    let (seed, []) = element(parts.key, OCTETS)? else {
        return None;
    };
    let seed: [u8; 32] = seed.try_into().ok()?;
    let after_attributes = element(parts.after_key, ATTRIBUTES);
    let rest = after_attributes.map_or(parts.after_key, |(_, rest)| rest);
    let is_sound = match (parts.version, rest) {
        ([0 | 1], []) => true,
        ([1], rest) => {
            let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
            let is_right = |stated: &[u8]| stated.strip_prefix(&[0]) == Some(&public[..]);
            matches!(element(rest, PUBLIC_KEY), Some((stated, [])) if is_right(stated))
        }
        _ => false,
    };
    (is_sound && parts.algorithm == ED25519).then_some(seed)
}

/// The content of the DER element at the start of the data, if it has this tag, and what follows it.
fn element(data: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let data = data.strip_prefix(&[tag])?;
    let (length, rest) = match data {
        [length @ 0..=0x7f, rest @ ..] => (usize::from(*length), rest),
        [0x81, length @ 0x80..=0xff, rest @ ..] => (usize::from(*length), rest),
        [0x82, high @ 1..=0xff, low, rest @ ..] => {
            (usize::from(u16::from_be_bytes([*high, *low])), rest)
        }
        _ => return None,
    };
    rest.split_at_checked(length)
}
