//! The fairness rules, compared with the slow and obvious way to compute them on every small case.

use popperpad_commons::pay::{per_unit, relay, share, Prices};
use popperpad_commons::seats::{
    self, let_in, level, queue, seat_of, LOBBY, MOST_NEW, MOST_ON_SEAT, MOST_SEATED, MOST_STEPS,
};
use popperpad_commons::seed::{drop_of, numbers, shuffled, step, top, walk};
use popperpad_commons::value::MAX_INT;
use popperpad_commons::Key;
use std::collections::{BTreeMap, BTreeSet};

fn key(n: u8) -> Key {
    Key([n; 32])
}

/// Units by key when nobody has waited longer than anybody else.
fn deal(
    asks: &BTreeMap<Key, u64>,
    places: &BTreeMap<Key, String>,
    pot: u64,
    order: &[Key],
    lobby: u64,
) -> BTreeMap<Key, u64> {
    let rows = seats::deal(asks, places, pot, order, lobby, |_| 0);
    rows.into_iter()
        .map(|(who, _, units)| (who, units))
        .collect()
}

/// Every list of `len` numbers from `least` to `most`.
fn lists(len: usize, least: u64, most: u64) -> Vec<Vec<u64>> {
    (0..len).fold(vec![Vec::new()], |lists, _| {
        lists
            .iter()
            .flat_map(|list| (least..=most).map(move |n| [&list[..], &[n]].concat()))
            .collect()
    })
}

/// The rule as a person would explain it: one each, round the table, until it runs out.
fn one_at_a_time(asks: &[u64], mut pot: u64) -> Vec<u64> {
    let mut out = vec![0; asks.len()];
    while pot > 0 && out != asks {
        for (got, ask) in out.iter_mut().zip(asks) {
            if pot > 0 && *got < *ask {
                *got += 1;
                pot -= 1;
            }
        }
    }
    out
}

/// A seat of its own for every key, in the order of the keys.
fn deal_alone(asks: &[u64], pot: u64) -> Vec<u64> {
    let keys: Vec<Key> = (0..asks.len() as u8).map(key).collect();
    let wanted = keys.iter().copied().zip(asks.iter().copied()).collect();
    let seats = keys.iter().map(|who| (*who, who.to_string())).collect();
    let got = deal(&wanted, &seats, pot, &keys, 1);
    keys.iter()
        .map(|who| got.get(who).copied().unwrap_or(0))
        .collect()
}

#[test]
fn dealing_is_one_each_round_the_table() {
    for people in 1..5 {
        for asks in lists(people, 0, 4) {
            for pot in 0..14 {
                assert_eq!(
                    deal_alone(&asks, pot),
                    one_at_a_time(&asks, pot),
                    "{asks:?} {pot}"
                );
            }
        }
    }
}

/// Seats take turns, and at each seat the keys take turns with what the seat got.
#[test]
fn crowded_seats_take_turns_twice() {
    for places in lists(4, 0, 2) {
        for asks in lists(4, 0, 2) {
            for pot in 0..9 {
                let keys: Vec<Key> = (0..4).map(key).collect();
                let wanted: BTreeMap<_, _> =
                    keys.iter().copied().zip(asks.iter().copied()).collect();
                let seats = keys
                    .iter()
                    .zip(&places)
                    .map(|(who, place)| (*who, format!("s{place}")))
                    .collect();
                let got = deal(&wanted, &seats, pot, &keys, 1);
                let mut tables: Vec<(u64, Vec<usize>)> = Vec::new();
                for i in (0..4).filter(|i| asks[*i] > 0) {
                    match tables.iter_mut().find(|(place, _)| *place == places[i]) {
                        Some((_, at)) => at.push(i),
                        None => tables.push((places[i], vec![i])),
                    }
                }
                let sums: Vec<u64> = tables
                    .iter()
                    .map(|(_, at)| at.iter().map(|i| asks[*i]).sum())
                    .collect();
                for ((_, at), part) in tables.iter().zip(one_at_a_time(&sums, pot)) {
                    let own: Vec<u64> = at.iter().map(|i| asks[*i]).collect();
                    let want = one_at_a_time(&own, part);
                    assert_eq!(at.iter().map(|i| got[&keys[*i]]).collect::<Vec<_>>(), want);
                }
            }
        }
    }
}

#[test]
fn a_giant_cannot_push_a_small_player_below_an_equal_share() {
    for giant in [0, 1, 10, 1 << 20, u64::MAX] {
        let got = deal_alone(&[3, 3, 3, 3, 3, 3, 3, 3, 3, giant], 40);
        assert!(got[..9].iter().all(|units| *units == 3));
        assert_eq!(got[9], giant.min(13));
    }
}

#[test]
fn keys_on_one_seat_get_what_one_key_would() {
    let (a, b, c) = (key(200), key(201), key(202));
    let others = [(a, 5), (b, 2), (c, 9)];
    let own = |who: Key| (who, who.to_string());
    for pot in 0..30 {
        let asks: BTreeMap<_, _> = others.into_iter().chain([(key(0), 12)]).collect();
        let seats = asks.keys().map(|who| own(*who)).collect();
        let alone = deal(&asks, &seats, pot, &[a, key(0), b, c], 1);
        for count in 2..13_u8 {
            let many: Vec<Key> = (0..count).map(key).collect();
            let piece = |i: &Key| {
                12 / u64::from(count) + u64::from(u64::from(i.0[0]) < 12 % u64::from(count))
            };
            let asks = others
                .into_iter()
                .chain(many.iter().map(|who| (*who, piece(who))))
                .collect();
            let seats = [a, b, c]
                .map(own)
                .into_iter()
                .chain(many.iter().map(|who| (*who, "x".to_owned())))
                .collect();
            let order = [&[a][..], &many, &[b, c]].concat();
            let got = deal(&asks, &seats, pot, &order, 1);
            assert_eq!(many.iter().map(|who| got[who]).sum::<u64>(), alone[&key(0)]);
            assert!([a, b, c].iter().all(|who| got[who] == alone[who]));
        }
    }
}

#[test]
fn a_crowd_of_new_keys_only_crowds_the_lobby() {
    let crowd: Vec<Key> = (0..400_u16)
        .map(|n| {
            let mut raw = [0; 32];
            raw[..2].copy_from_slice(&n.to_be_bytes());
            Key(raw)
        })
        .collect();
    let earned = key(255);
    let asks = crowd
        .iter()
        .map(|who| (*who, 50))
        .chain([(earned, 6)])
        .collect();
    let seats = crowd
        .iter()
        .map(|who| (*who, LOBBY.to_owned()))
        .chain([(earned, earned.to_string())])
        .collect();
    let order = [&crowd[..], &[earned]].concat();
    let got = deal(&asks, &seats, 18, &order, 2);
    assert_eq!(got[&earned], 6);
    assert_eq!(crowd.iter().map(|who| got[who]).sum::<u64>(), 12);
}

#[test]
fn an_invited_key_sits_with_whoever_brought_it() {
    let [a, b, c, loop1, loop2, z, nobody, new] = [1, 2, 3, 4, 5, 6, 7, 8].map(key);
    let invited = BTreeMap::from([(b, a), (c, b), (loop1, loop2), (loop2, loop1), (z, nobody)]);
    let one = BTreeSet::from([a]);
    for who in [a, b, c] {
        assert_eq!(seat_of(who, &one, &invited), a.to_string());
    }
    for who in [loop1, loop2, z, nobody, new] {
        assert_eq!(seat_of(who, &one, &invited), LOBBY);
    }
    assert_eq!(seat_of(b, &BTreeSet::from([a, b]), &invited), b.to_string());
    assert_eq!(seat_of(c, &BTreeSet::from([a, b]), &invited), b.to_string());
}

#[test]
fn level_is_the_highest_that_fits() {
    for people in 1..5 {
        for asks in lists(people, 1, 5) {
            for pot in 0..22 {
                let cost = |level: u64| asks.iter().map(|ask| (*ask).min(level)).sum::<u64>();
                let want = (0..=*asks.iter().max().unwrap())
                    .filter(|n| cost(*n) <= pot)
                    .max()
                    .unwrap();
                assert_eq!(level(&asks, pot), want);
            }
        }
    }
    assert_eq!(level(&[], 5), 0);
    assert_eq!(level(&[u64::MAX; 3], u64::MAX), u64::MAX / 3);
}

#[test]
fn pay_per_unit_ignores_how_work_is_split_over_keys() {
    for rate in 0..4 {
        for total in 0..9 {
            for cut in 0..=total {
                let paid = per_unit(
                    &BTreeMap::from([(key(0), cut), (key(1), total - cut)]),
                    rate,
                );
                assert!(paid.iter().all(|(_, amount)| *amount > 0));
                assert_eq!(
                    paid.iter().map(|(_, amount)| amount).sum::<u64>(),
                    rate * total
                );
            }
        }
    }
}

#[test]
fn a_relay_pays_for_distance_whoever_covers_it() {
    let prices = Prices::new(3, 11, 1_000).unwrap();
    for steps in 1..5 {
        for run in lists(steps, 2, 13) {
            let (mut record, mut total) = (3, 0);
            for (i, score) in run.iter().enumerate() {
                let (paid, best) =
                    relay(&prices, record, &[(key(i as u8), format!("s{i}"), *score)]);
                total += paid.values().sum::<u64>();
                assert!(best >= record);
                record = best;
            }
            assert_eq!(record, (*run.iter().max().unwrap()).clamp(3, 11));
            assert_eq!(total, prices.at(record));
        }
    }
}

/// The reason second place is not paid.
#[test]
fn extra_keys_at_any_height_never_help_the_winner() {
    let prices = Prices::new(0, 6, 720).unwrap();
    let (rival, me) = (key(99), |i: u8| (key(i), key(i).to_string()));
    let mine = |scores: &[u64], theirs: u64| {
        let mut rows: Vec<_> = scores
            .iter()
            .enumerate()
            .map(|(i, score)| (me(i as u8).0, me(i as u8).1, *score))
            .collect();
        rows.push((rival, rival.to_string(), theirs));
        let (paid, _) = relay(&prices, 0, &rows);
        paid.iter()
            .filter(|(who, _)| **who != rival)
            .map(|(_, amount)| amount)
            .sum::<u64>()
    };
    for pair in lists(2, 0, 6).iter().filter(|pair| pair[0] != pair[1]) {
        for extra in lists(2, 0, pair[0]) {
            assert!(mine(&[pair[0], extra[0], extra[1]], pair[1]) <= mine(&[pair[0]], pair[1]));
        }
    }
}

/// The variant that also pays the runner-up looks kinder, and a second key takes it.
#[test]
fn paying_the_runner_up_would_reward_a_second_key() {
    let prices = Prices::new(0, 6, 720).unwrap();
    let kinder = |rows: &[(u8, u64)]| {
        let mut sorted = rows.to_vec();
        sorted.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
        let pot = prices.at(sorted[0].1);
        let second = if sorted.len() > 1 { pot / 4 } else { 0 };
        BTreeMap::from([
            (sorted[0].0, pot - second),
            (sorted.get(1).map_or(255, |row| row.0), second),
        ])
    };
    let (rival, honest) = (9, kinder(&[(0, 6), (9, 3)]));
    let split = kinder(&[(0, 6), (1, 5), (rival, 3)]);
    assert!(split[&0] + split[&1] > honest[&0]);
}

#[test]
fn waiting_with_a_better_answer_never_pays_more() {
    let prices = Prices::new(0, 9, 900).unwrap();
    let pay = |record, score| {
        relay(&prices, record, &[(key(0), "a".to_owned(), score)])
            .0
            .values()
            .sum::<u64>()
    };
    for mine in 0..10 {
        for others in 0..10 {
            assert!(pay(others, mine) <= pay(0, mine));
        }
    }
}

#[test]
fn equal_answers_share_by_seat_and_nothing_is_lost() {
    let (a, b, b2) = (key(1), key(2), key(3));
    let claims = [
        (a, "a".to_owned()),
        (b, "b".to_owned()),
        (b2, "b".to_owned()),
    ];
    assert_eq!(
        share(10, &claims),
        BTreeMap::from([(a, 5), (b, 3), (b2, 2)])
    );
    for amount in 0..12 {
        for people in 1..6_u8 {
            let claims: Vec<_> = (0..people)
                .map(|i| (key(i), format!("s{}", i % 3)))
                .collect();
            let got = share(amount, &claims);
            assert_eq!(got.values().sum::<u64>(), amount);
            // No seat gets two more than another, whatever the number of its keys.
            let seat = |n: u8| {
                (0..people)
                    .filter(|i| i % 3 == n)
                    .filter_map(|i| got.get(&key(i)))
                    .sum::<u64>()
            };
            let sums: Vec<u64> = (0..people.min(3)).map(seat).collect();
            assert!(sums.iter().max().unwrap() - sums.iter().min().unwrap() <= 1);
        }
    }
    assert!(share(5, &[]).is_empty());
}

#[test]
fn prices_hold_at_the_largest_numbers() {
    let prices = Prices::new(0, MAX_INT, MAX_INT).unwrap();
    assert_eq!(
        (prices.at(0), prices.at(MAX_INT - 1), prices.at(u64::MAX)),
        (0, MAX_INT - 1, MAX_INT)
    );
    let steep = Prices::new(MAX_INT - 1, MAX_INT, MAX_INT).unwrap();
    assert_eq!(
        (steep.at(0), steep.at(MAX_INT - 1), steep.at(MAX_INT)),
        (0, 0, MAX_INT)
    );
    for (start, target, pot) in [
        (0, 0, 1),
        (2, 1, 1),
        (0, MAX_INT + 1, 1),
        (0, 1, MAX_INT + 1),
    ] {
        assert!(Prices::new(start, target, pot).is_err());
    }
    let free = Prices::new(0, 5, 0).unwrap();
    assert_eq!(
        relay(&free, 0, &[(key(0), "a".to_owned(), 3)]),
        (BTreeMap::new(), 3)
    );
}

// --- draws ---------------------------------------------------------------------------------------------------------

#[test]
fn draws_are_distinct_in_range_and_repeatable() {
    let one = numbers(&[1; 32], 1_000, 30);
    assert_eq!(one, numbers(&[1; 32], 1_000, 30));
    assert!(one.iter().all(|n| *n < 1_000) && one.iter().collect::<BTreeSet<_>>().len() == 30);
    assert_ne!(one, numbers(&[2; 32], 1_000, 30));
    assert_eq!(numbers(&[1; 32], 5, 9), [0, 1, 2, 3, 4]);
    assert_eq!(numbers(&[1; 32], 0, 9), Vec::<u64>::new());
    assert!(numbers(&[1; 32], u64::MAX, 3).len() == 3 && numbers(&[1; 32], 9, 0).is_empty());
    let all: BTreeSet<u64> = numbers(&[1; 32], 20, 19).into_iter().collect();
    assert_eq!(all.len(), 19);
}

#[test]
fn a_chain_opens_one_step_at_a_time() {
    let (secret, rounds) = ([7; 32], 4);
    let mut last = top(&secret, rounds);
    for n in 0..rounds {
        let value = drop_of(&secret, rounds, n);
        assert_eq!(step(&value), last);
        assert_eq!(walk(&value, n + 1), top(&secret, rounds));
        last = value;
    }
    assert_eq!(last, secret);
}

#[test]
fn an_order_depends_on_the_names_and_not_on_how_they_came() {
    let names: Vec<Key> = (0..20).map(key).collect();
    let mut twice: Vec<Key> = names.iter().rev().chain(&names).copied().collect();
    twice.rotate_left(7);
    let order = shuffled(&[1; 32], names.iter().copied());
    assert_eq!(order, shuffled(&[1; 32], twice));
    assert_ne!(order, shuffled(&[2; 32], names.iter().copied()));
    assert_eq!(
        order.iter().copied().collect::<BTreeSet<_>>(),
        names.into_iter().collect()
    );
}

// --- who gets into a round -----------------------------------------------------------------------------------------

fn many(count: u16) -> Vec<Key> {
    let one = |n: u16| {
        let mut raw = [0; 32];
        raw[..2].copy_from_slice(&n.to_be_bytes());
        Key(raw)
    };
    (0..count).map(one).collect()
}

/// Whoever waited longest is served first, so with a fixed set of seats nobody is left out for more rounds in a row
/// than the others need to be served once.
#[test]
fn nobody_waits_longer_than_the_others_take_once() {
    for people in 1..9_u8 {
        for budget in 1..5_u64 {
            let keys: Vec<Key> = (0..people).map(key).collect();
            let places: BTreeMap<Key, String> =
                keys.iter().map(|who| (*who, who.to_string())).collect();
            let mut served: BTreeMap<String, u64> = BTreeMap::new();
            let mut left_out: BTreeMap<Key, u64> = BTreeMap::new();
            for n in 0..40_u64 {
                // Some come only now and then. Whoever is here every time has nothing to fear from them.
                let here = keys
                    .iter()
                    .filter(|who| who.0[0] % 3 == 0 || (n + u64::from(who.0[0])) % 3 != 0);
                let asks = here.map(|who| (*who, 3)).collect::<BTreeMap<_, _>>();
                let last = |seat: &str| served.get(seat).copied().unwrap_or(n);
                let mut order = shuffled(&[n as u8; 32], asks.keys().copied());
                order.sort_by_key(|who| last(&who.to_string()));
                let rows = seats::deal(&asks, &places, budget, &order, 1, last);
                for (who, seat, units) in rows {
                    let waited = left_out.entry(who).or_insert(0);
                    served.entry(seat.clone()).or_insert(n);
                    if units > 0 {
                        served.insert(seat, n + 1);
                        *waited = 0;
                    } else {
                        *waited += 1;
                    }
                    assert!(
                        *waited <= (u64::from(people) - 1) / budget,
                        "{people} {budget} {n}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_seat_brings_only_so_many_keys_and_never_crowds_out_another() {
    let crowd = many(20_000);
    let (rich, small, new) = (Key([200; 32]), Key([201; 32]), Key([202; 32]));
    let mut places: BTreeMap<Key, String> =
        crowd.iter().map(|who| (*who, rich.to_string())).collect();
    places.insert(rich, rich.to_string());
    places.insert(small, small.to_string());
    places.insert(new, LOBBY.to_owned());
    // Even somebody who was served a moment ago gets in before the second key of another seat.
    let last =
        |who: Option<Key>, seat: &str| u64::from(who == Some(small) || seat == small.to_string());
    let line = queue(&places, &[1; 32], last);
    assert_eq!(line.len(), MOST_ON_SEAT + 1);
    assert!(line[..2].contains(&small));
    let inside = let_in(&places, &[1; 32], last);
    assert!(inside.contains(&small) && inside.contains(&new) && inside.len() == MOST_ON_SEAT + 2);
}

/// A reader may not know everybody who was left out. That must not change who is in.
#[test]
fn who_gets_in_does_not_depend_on_who_does_not() {
    let people = many(6_000);
    let places: BTreeMap<Key, String> = people
        .iter()
        .enumerate()
        .map(|(i, who)| match i % 3 {
            0 => (*who, LOBBY.to_owned()),
            1 => (*who, who.to_string()),
            _ => (*who, people[i / 40 * 3 + 1].to_string()),
        })
        .collect();
    let last = |who: Option<Key>, _: &str| who.map_or(0, |who| u64::from(who.0[1] % 5));
    let inside = let_in(&places, &[3; 32], last);
    assert_eq!(inside.len(), MOST_SEATED + MOST_NEW);
    for step in [2, 3, 7, 100] {
        let known = places
            .iter()
            .enumerate()
            .filter(|(i, (who, _))| i % step == 0 || inside.contains(who));
        let known = known.map(|(_, (who, seat))| (*who, seat.clone())).collect();
        assert_eq!(let_in(&known, &[3; 32], last), inside);
    }
    assert_ne!(let_in(&places, &[4; 32], last), inside);
}

#[test]
fn friends_of_friends_sit_together_up_to_a_point() {
    let chain = many(20);
    let invited = chain.windows(2).map(|pair| (pair[1], pair[0])).collect();
    let earned = BTreeSet::from([chain[0]]);
    let seats: Vec<bool> = chain
        .iter()
        .map(|who| seat_of(*who, &earned, &invited) != LOBBY)
        .collect();
    let far: Vec<bool> = (0..20).map(|steps| steps <= MOST_STEPS).collect();
    assert_eq!(seats, far);
}
