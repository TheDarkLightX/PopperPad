//! What checked work earns. Every rule here is an exact function of public facts.
//!
//! Neither rank, standing, speed within a round, nor the number of keys appears in any signature below. The proofs in
//! `formal/commons` are about these rules.

use crate::name::Key;
use crate::value::{bad, MAX_INT};
use popperpad_core::Result;
use std::collections::BTreeMap;

/// Equal pay for equal good: the only rule that neither splitting into many keys nor pooling into one can change.
#[must_use]
pub fn per_unit(checked: &BTreeMap<Key, u64>, rate: u64) -> Vec<(Key, u64)> {
    checked
        .iter()
        .map(|(key, units)| (*key, units * rate))
        .filter(|(_, amount)| *amount > 0)
        .collect()
}

/// Split evenly between seats, then between the keys on one seat. A remainder goes in the given order.
#[must_use]
pub fn share(amount: u64, claims: &[(Key, String)]) -> BTreeMap<Key, u64> {
    let mut seats: Vec<(&str, Vec<Key>)> = Vec::new();
    for (key, seat) in claims {
        match seats.iter_mut().find(|(name, _)| name == seat) {
            Some((_, keys)) => keys.push(*key),
            None => seats.push((seat, vec![*key])),
        }
    }
    let mut out = BTreeMap::new();
    for ((_, keys), part) in seats.iter().zip(even(amount, seats.len())) {
        for (key, piece) in keys.iter().zip(even(part, keys.len())) {
            if piece > 0 {
                *out.entry(*key).or_insert(0) += piece;
            }
        }
    }
    out
}

fn even(amount: u64, parts: usize) -> Vec<u64> {
    let parts = parts as u64;
    (0..parts)
        .map(|i| amount / parts + u64::from(i < amount % parts))
        .collect()
}

/// The price list of one relay, fixed when it opens. Going from `start` to `target` is worth the whole pot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prices {
    pub start: u64,
    pub target: u64,
    pub pot: u64,
}

impl Prices {
    pub fn new(start: u64, target: u64, pot: u64) -> Result<Self> {
        if start >= target || target.max(pot) > MAX_INT {
            return bad("a record run needs a target above its start");
        }
        Ok(Self { start, target, pot })
    }

    /// Exact at both ends and never falling.
    #[must_use]
    pub fn at(&self, height: u64) -> u64 {
        let height = height.clamp(self.start, self.target) - self.start;
        let part = u128::from(self.pot) * u128::from(height) / u128::from(self.target - self.start);
        u64::try_from(part).expect("at most the pot")
    }
}

/// The best answer of a round is paid for how far it moves the public record. Returns the pay and the new record.
///
/// `scores` holds every answer that was opened and checked, in the shuffled order of the round. Over a whole game the
/// pay adds up to the price of the distance covered, so slicing an answer into steps adds nothing and a published lead
/// is worth nothing the second time. The runner-up is not paid: any share for second place could be taken by the
/// winner under a second key. Equal bests share by seat.
#[must_use]
pub fn relay(
    prices: &Prices,
    record: u64,
    scores: &[(Key, String, u64)],
) -> (BTreeMap<Key, u64>, u64) {
    let best = scores
        .iter()
        .map(|(_, _, score)| (*score).min(prices.target))
        .max()
        .unwrap_or(record);
    if best <= record {
        return (BTreeMap::new(), record);
    }
    let winners: Vec<_> = scores
        .iter()
        .filter(|(_, _, score)| (*score).min(prices.target) == best)
        .map(|(key, seat, _)| (*key, seat.clone()))
        .collect();
    (share(prices.at(best) - prices.at(record), &winners), best)
}
