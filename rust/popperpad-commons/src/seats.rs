//! Who shares which seat, and how a round's work is dealt.
//!
//! Keys are free, so a rule that counts keys can be gamed. A seat is not free: it is earned with checked work, or
//! shared with the person who invited you, or it is one of the few lobby seats that all newcomers share. Work is dealt
//! one unit per seat per pass. `formal/commons` proves what that guarantees.

use crate::name::Key;
use std::collections::{BTreeMap, BTreeSet};

pub const LOBBY: &str = "lobby";

/// Your own seat if you earned one, else the seat of whoever brought you, else the lobby.
#[must_use]
pub fn seat_of(key: Key, earned: &BTreeSet<Key>, invited_by: &BTreeMap<Key, Key>) -> String {
    let (mut key, mut seen) = (key, BTreeSet::new());
    while !earned.contains(&key) {
        seen.insert(key);
        match invited_by.get(&key) {
            Some(by) if !seen.contains(by) => key = *by,
            _ => return LOBBY.to_owned(),
        }
    }
    key.to_string()
}

/// The highest number of full passes that fits the pot.
#[must_use]
pub fn level(asks: &[u64], pot: u64) -> u64 {
    let mut sorted = asks.to_vec();
    sorted.sort_unstable();
    let (mut left, mut last) = (pot, 0);
    for (i, ask) in sorted.iter().enumerate() {
        let still = (sorted.len() - i) as u64;
        match (ask - last).checked_mul(still) {
            Some(cost) if cost <= left => left -= cost,
            _ => return last + left / still,
        }
        last = *ask;
    }
    last
}

/// Units per key. `order` is the round's shuffled list of different keys. It decides who gets a unit that does not
/// divide evenly, and nothing else.
#[must_use]
pub fn deal(
    asks: &BTreeMap<Key, u64>,
    seats: &BTreeMap<Key, String>,
    pot: u64,
    order: &[Key],
    lobby_seats: u64,
) -> BTreeMap<Key, u64> {
    let mut tables: Vec<(String, Vec<Key>)> = Vec::new();
    let mut place: BTreeMap<String, usize> = BTreeMap::new();
    let mut newcomers = 0;
    for key in order
        .iter()
        .filter(|key| asks.get(key).is_some_and(|wanted| *wanted > 0))
    {
        let mut seat = seats[key].clone();
        if seat == LOBBY {
            // Newcomers fill the lobby seats in turn.
            seat = format!("{LOBBY}:{}", newcomers % lobby_seats.max(1));
            newcomers += 1;
        }
        let at = *place.entry(seat.clone()).or_insert_with(|| {
            tables.push((seat, Vec::new()));
            tables.len() - 1
        });
        tables[at].1.push(*key);
    }
    let wanted: Vec<u64> = tables
        .iter()
        .map(|(_, keys)| {
            keys.iter()
                .fold(0_u64, |sum, key| sum.saturating_add(asks[key]))
        })
        .collect();
    let mut grants = BTreeMap::new();
    for ((_, keys), part) in tables.iter().zip(fill(&wanted, pot)) {
        let wanted: Vec<u64> = keys.iter().map(|key| asks[key]).collect();
        grants.extend(keys.iter().copied().zip(fill(&wanted, part)));
    }
    grants
}

fn fill(asks: &[u64], pot: u64) -> Vec<u64> {
    let base = level(asks, pot);
    let mut out: Vec<u64> = asks.iter().map(|ask| (*ask).min(base)).collect();
    let mut left = pot - out.iter().sum::<u64>();
    for (got, ask) in out.iter_mut().zip(asks) {
        if left > 0 && *got < *ask {
            *got += 1;
            left -= 1;
        }
    }
    out
}
