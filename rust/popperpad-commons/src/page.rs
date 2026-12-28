//! Longer public records. A line names the hash of a page, and the page travels beside it.

use crate::name::Ref;
use crate::value::{bad, decode, encode, Bounds};
use popperpad_core::{Json, Result};

/// One mebibyte holds a round with several thousand players.
pub const MAX_PAGE: usize = 1 << 20;
const BOUNDS: Bounds = Bounds {
    bytes: MAX_PAGE,
    depth: 12,
    nodes: MAX_PAGE,
};

pub fn write(value: &Json) -> Result<(Ref, Vec<u8>)> {
    let raw = encode(value)?;
    if raw.len() > MAX_PAGE {
        return bad("this page is too large");
    }
    Ok((Ref::of(&raw), raw))
}

/// Exact bytes only, so that one page has one name.
pub fn read(raw: &[u8], name: &Ref) -> Result<Json> {
    if Ref::of(raw) != *name {
        return bad("these bytes are not that page");
    }
    decode(raw, BOUNDS)
}
