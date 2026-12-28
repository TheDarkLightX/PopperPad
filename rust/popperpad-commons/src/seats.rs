//! Who shares which seat, and how a round's work is dealt.
//!
//! Keys are free, so a rule that counts keys can be gamed. A seat is not free: it is earned with checked work, or
//! shared with the person who invited you, or it is one of the few lobby seats that all newcomers share. Work is dealt
//! one unit per seat per pass. `formal/commons` proves what that guarantees.

use crate::name::Key;
use crate::seed::{lot, Bytes};
use std::collections::{BTreeMap, BTreeSet};

pub const LOBBY: &str = "lobby";
/// Friends of friends sit together up to here. Without an end, one long chain of new keys would be work for everybody.
pub const MOST_STEPS: usize = 8;
/// People with a seat in one round. Their rows in a deal take about 650 bytes each: two thirds of a page.
pub const MOST_SEATED: usize = 1_024;
/// Newcomers in one round. They share the few seats of the lobby, so more of them would only make the page longer.
pub const MOST_NEW: usize = 256;
/// Keys on one seat in one round: a family or a small team. Inviting more keys must not crowd out other seats.
pub const MOST_ON_SEAT: usize = 8;

/// Your own seat if you earned one, else the seat of whoever brought you, else the lobby.
#[must_use]
pub fn seat_of(key: Key, earned: &BTreeSet<Key>, invited_by: &BTreeMap<Key, Key>) -> String {
    let mut key = key;
    for _ in 0..=MOST_STEPS {
        if earned.contains(&key) {
            return key.to_string();
        }
        match invited_by.get(&key) {
            Some(by) => key = *by,
            None => break,
        }
    }
    LOBBY.to_owned()
}

/// People with a seat in the order in which they get into a round. Each seat brings its first key before any seat
/// brings a second one. Between them whoever has waited longest goes first, and a lot decides the rest.
///
/// `last` tells when a player or a seat last got work.
#[must_use]
pub fn queue(
    seats: &BTreeMap<Key, String>,
    seed: &Bytes,
    last: impl Fn(Option<Key>, &str) -> u64,
) -> Vec<Key> {
    let mut tables: BTreeMap<&str, Vec<Key>> = BTreeMap::new();
    for (key, seat) in seats.iter().filter(|(_, seat)| *seat != LOBBY) {
        tables.entry(seat).or_default().push(*key);
    }
    let mut rows = Vec::new();
    for (seat, mut keys) in tables {
        keys.sort_by_cached_key(|key| (last(Some(*key), seat), lot(seed, &key.to_string())));
        let (waited, luck) = (last(None, seat), lot(seed, seat));
        let first = keys.into_iter().take(MOST_ON_SEAT).enumerate();
        rows.extend(first.map(|(i, key)| (i, waited, luck, key)));
    }
    rows.sort_unstable();
    rows.into_iter().map(|(.., key)| key).collect()
}

/// Who takes part when more people want to than a page can hold.
///
/// Whoever is left out would still be left out if others who are left out had not come. So a reader who does not know
/// all of them comes to the same result.
#[must_use]
pub fn let_in(
    seats: &BTreeMap<Key, String>,
    seed: &Bytes,
    last: impl Fn(Option<Key>, &str) -> u64,
) -> BTreeSet<Key> {
    let seated = queue(seats, seed, last).into_iter().take(MOST_SEATED);
    let newcomers = seats.iter().filter(|(_, seat)| *seat == LOBBY);
    let mut lots: Vec<(Bytes, Key)> = newcomers
        .map(|(key, _)| (lot(seed, &key.to_string()), *key))
        .collect();
    lots.sort_unstable();
    let newcomers = lots.into_iter().take(MOST_NEW).map(|(_, key)| key);
    seated.chain(newcomers).collect()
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

/// (key, seat, units) for everybody who wants something. `order` is the round's list of different keys, best claim
/// first. `last` tells when a seat was last served. Together they decide who gets a unit that does not divide evenly,
/// and nothing else.
#[must_use]
pub fn deal(
    asks: &BTreeMap<Key, u64>,
    seats: &BTreeMap<Key, String>,
    pot: u64,
    order: &[Key],
    lobby_seats: u64,
    last: impl Fn(&str) -> u64,
) -> Vec<(Key, String, u64)> {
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
    tables.sort_by_key(|(seat, _)| last(seat));
    let wanted: Vec<u64> = tables
        .iter()
        .map(|(_, keys)| {
            keys.iter()
                .fold(0_u64, |sum, key| sum.saturating_add(asks[key]))
        })
        .collect();
    let mut grants = Vec::new();
    for ((seat, keys), part) in tables.iter().zip(fill(&wanted, pot)) {
        let wanted: Vec<u64> = keys.iter().map(|key| asks[key]).collect();
        let parts = fill(&wanted, part);
        grants.extend(
            keys.iter()
                .zip(parts)
                .map(|(key, units)| (*key, seat.clone(), units)),
        );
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
