//! Ed25519 public keys that nobody holds.

use crate::error::{Error, Result};

/// The y coordinates, little-endian, of the eight points of small order: 1, -1, 0, y8 and -y8, and the only two that
/// have a second spelling below 2**255, which are 0 as p and 1 as p + 1.
const SMALL_ORDER_Y: [&str; 7] = [
    "0100000000000000000000000000000000000000000000000000000000000000",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
];

/// Whether anyone can sign under the key, because one fixed signature fits any message or many of them.
#[must_use]
pub fn has_no_holder(public_key: &[u8; 32]) -> bool {
    let mut y = *public_key;
    y[31] &= 0x7f;
    SMALL_ORDER_Y.contains(&hex::encode(y).as_str())
}

pub(crate) fn require_holder(public_key: &[u8; 32]) -> Result<()> {
    if has_no_holder(public_key) {
        return Err(Error::value("anyone can sign under this public key"));
    }
    Ok(())
}
