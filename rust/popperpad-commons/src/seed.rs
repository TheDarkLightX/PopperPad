//! Randomness nobody can choose.
//!
//! Before a game opens, each named witness pledges the end of a hash chain. After a round locks, each drops the value
//! before it. The seed mixes the drops that came in time with the lock. One honest witness among them is enough to make
//! it unknown until then. A witness who does not drop in time is struck from later rounds, so `k` dishonest witnesses
//! choose at most `k` times whether their value counts.

use crate::entry::hash;
use crate::name::{Key, Ref};
use popperpad_core::json::Map;
use popperpad_core::{object, Json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const DOMAIN: &str = "popperpad/commons/seed/1";

pub type Bytes = [u8; 32];

#[must_use]
pub fn step(value: &Bytes) -> Bytes {
    Sha256::new()
        .chain_update(b"popperpad/commons/chain/1\n")
        .chain_update(value)
        .finalize()
        .into()
}

/// `steps` steps from a value.
#[must_use]
pub fn walk(value: &Bytes, steps: u64) -> Bytes {
    (0..steps).fold(*value, |value, _| step(&value))
}

/// The value that is pledged at the start, and dropped after round `n` as `drop_of(secret, rounds, n)`.
#[must_use]
pub fn top(secret: &Bytes, rounds: u64) -> Bytes {
    walk(secret, rounds)
}

/// The value for round `n`, counted from 0, is `n + 1` steps before the top.
#[must_use]
pub fn drop_of(secret: &Bytes, rounds: u64, n: u64) -> Bytes {
    walk(secret, rounds - 1 - n)
}

#[must_use]
pub fn mix(game: &Ref, n: u64, lock: &Ref, drops: &BTreeMap<Key, Bytes>) -> Bytes {
    let drops: Map = drops
        .iter()
        .map(|(key, value)| (key.to_string(), Json::from(hex::encode(value))))
        .collect();
    hash(
        DOMAIN,
        &object! {"game" => *game, "round" => n, "lock" => *lock, "drops" => drops},
    )
    .0
}

/// The place of a name in the order that a seed gives.
#[must_use]
pub fn lot(seed: &Bytes, name: &str) -> Bytes {
    Sha256::new()
        .chain_update(seed)
        .chain_update(name)
        .finalize()
        .into()
}

/// Orders names by a hash of the seed and the name. Every reader gets the same order from the same set.
#[must_use]
pub fn shuffled(seed: &Bytes, names: impl IntoIterator<Item = Key>) -> Vec<Key> {
    let mut rows: Vec<(Bytes, Key)> = names
        .into_iter()
        .map(|name| (lot(seed, &name.to_string()), name))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows.into_iter().map(|(_, name)| name).collect()
}

/// `count` different numbers under `below`, or all of them if there are fewer.
#[must_use]
pub fn numbers(seed: &Bytes, below: u64, count: usize) -> Vec<u64> {
    if count as u64 >= below {
        return (0..below).collect();
    }
    let mut out = Vec::with_capacity(count);
    // Each hash gives 128 bits. Dropping the uneven tail keeps any number from being favoured.
    let tail = (u128::MAX % u128::from(below) + 1) % u128::from(below);
    for n in 0_u64.. {
        if out.len() == count {
            break;
        }
        let digest: Bytes = Sha256::new()
            .chain_update(seed)
            .chain_update(n.to_be_bytes())
            .finalize()
            .into();
        let value = u128::from_be_bytes(digest[..16].try_into().expect("16 bytes"));
        let number = u64::try_from(value % u128::from(below)).expect("smaller than a u64");
        if value <= u128::MAX - tail && !out.contains(&number) {
            out.push(number);
        }
    }
    out
}
