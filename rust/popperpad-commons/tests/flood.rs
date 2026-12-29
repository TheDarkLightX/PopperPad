//! New keys cost nothing. A flood of them must not stop a game, and must not take anything from people with a seat.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::facts::Upto;
use popperpad_commons::moves::MOST_TRIES;
use popperpad_commons::pages::{Basis, Bond, Deal, First, Lock, Paid, Scored, Settle};
use popperpad_commons::rounds::window;
use popperpad_commons::seats::{MOST_NEW, MOST_ON_SEAT, MOST_SEATED};
use popperpad_commons::terms::{Terms, MAX_BUDGET, MAX_WITNESSES};
use popperpad_commons::value::MAX_INT;
use popperpad_commons::{object, page, Entry, Json, Key, Ref};

const EVERYBODY: usize = MOST_SEATED + MOST_NEW;

fn key(n: usize) -> Key {
    let mut raw = [7; 32];
    raw[..8].copy_from_slice(&n.to_be_bytes());
    Key(raw)
}

fn line(n: usize) -> Ref {
    Ref(key(n).0)
}

fn upto() -> Upto {
    let row = |n| (key(n), (MAX_INT, line(n)));
    (0..MAX_WITNESSES).map(row).collect()
}

/// Everybody with a seat came as a guest of somebody else, whose own seat rests on three settlements elsewhere.
fn basis() -> Basis {
    let guest = |n: usize| {
        let bond = Bond {
            by: key(1_000_000 + n),
            guests: line(n),
            theirs: line(n + 1),
        };
        (key(n), bond)
    };
    let proof = |n: usize| {
        (
            key(1_000_000 + n),
            (0..8).map(|i| line(8 * n + i)).collect(),
        )
    };
    Basis {
        upto: upto(),
        invites: (0..MOST_SEATED).map(guest).collect(),
        // At most so many settlements are shown for one person, and for all together.
        elsewhere: (0..128).map(proof).collect(),
    }
}

fn largest_deal() -> First {
    // Every shard is a range of its own, with the longest numbers there are.
    let shard = |n: u64| MAX_INT - 2 * (MAX_BUDGET - n);
    let each = MAX_BUDGET as usize / EVERYBODY + 1;
    let mut shards = (0..MAX_BUDGET).map(shard);
    let own = |n| (key(n), shards.by_ref().take(each).collect::<Vec<_>>());
    let dealt = (0..EVERYBODY).map(own);
    First::Deal(Deal {
        game: line(0),
        round: 9_999,
        dealt: dealt.filter(|(_, own)| !own.is_empty()).collect(),
        asks: (0..EVERYBODY).map(|n| (key(n), 1 << 20, line(n))).collect(),
        seats: (0..EVERYBODY)
            .map(|n| (key(n), key(n).to_string()))
            .collect(),
        basis: basis(),
    })
}

fn largest_lock() -> First {
    First::Lock(Lock {
        game: line(0),
        round: 9_999,
        seals: (0..EVERYBODY).map(|n| (key(n), line(n))).collect(),
        pledges: (0..MAX_WITNESSES).map(|n| (key(n), line(n))).collect(),
        basis: basis(),
    })
}

fn largest_settlements() -> [Settle; 2] {
    let result = |n| (key(n), MAX_INT, line(n), 1 << 32);
    let score = |n| (key(n), key(n).to_string(), MAX_INT, line(n));
    let paid: Vec<_> = (0..EVERYBODY).map(|n| (key(n), MAX_INT)).collect();
    [
        Settle::Paid(Paid {
            game: line(0),
            round: 9_999,
            results: (0..MAX_BUDGET as usize).map(result).collect(),
            missed: Vec::new(),
            missing: Vec::new(),
            paid: paid.clone(),
            late: false,
            upto: upto(),
        }),
        Settle::Scored(Scored {
            game: line(0),
            round: 9_999,
            void: None,
            drops: (0..MAX_WITNESSES).map(|n| (key(n), line(n))).collect(),
            struck: Vec::new(),
            seed: Some([255; 32]),
            scores: (0..EVERYBODY).map(score).collect(),
            missed: Vec::new(),
            missing: Vec::new(),
            paid,
            record: MAX_INT,
            upto: upto(),
        }),
    ]
}

#[test]
fn the_largest_pages_fit() {
    let mut sizes = Vec::new();
    for first in [largest_deal(), largest_lock()] {
        let (name, raw) = page::write(&first.json()).expect("a page that fits");
        assert_eq!(
            First::read(&page::read(&raw, &name).unwrap()).unwrap(),
            first
        );
        sizes.push(raw.len());
    }
    for settle in largest_settlements() {
        let (name, raw) = page::write(&settle.json()).expect("a page that fits");
        assert_eq!(
            Settle::read(&page::read(&raw, &name).unwrap()).unwrap(),
            settle
        );
        sizes.push(raw.len());
    }
    println!("deal, lock, paid, scored: {sizes:?} of {}", page::MAX_PAGE);
}

const CROWD: usize = 20_000;

/// How many names somebody has put into stamps so far.
fn stamped(world: &World, name: &str) -> usize {
    let seen = |line: &Entry| {
        let seen = line.body.get("seen").and_then(Json::as_array);
        seen.map_or(0, <[Json]>::len)
    };
    world.people[name].feed.iter().map(seen).sum()
}

/// Ana has earned a seat, Ben is new. The crowd comes just before they ask.
fn asks(crowd: usize) -> (World, Terms, Dealt) {
    let mut world = World::new();
    let setup = Setup { bar: 6, ..sweep() };
    let game = world.open("host", &setup);
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2)]);
    finish(&mut world, &game, 0);
    let before = ["host", "wit"].map(|name| stamped(&world, name));
    world.now = window(&game, 2).start - 10;
    for n in 0..crowd {
        let body = object! {"game" => game.id, "round" => 2, "units" => 90};
        world.stranger(key(n), 0, "ask", body);
    }
    let dealt = sweep_round(&mut world, &game, 2, PLAIN, &[("ana", 3), ("ben", 1)]);
    for (name, before) in ["host", "wit"].into_iter().zip(before) {
        assert!(
            stamped(&world, name) - before <= 1_024 + 8,
            "{name} is flooded"
        );
    }
    finish(&mut world, &game, 2);
    (world, game, dealt)
}

#[test]
fn a_flood_of_requests_takes_nothing_from_a_seat() {
    let (_, _, calm) = asks(0);
    let (world, game, wild) = asks(CROWD);
    assert_eq!((calm["ana"].len(), wild["ana"].len()), (3, 3));
    let got = world.read(&game);
    assert!(
        got.faults.is_empty() && got.needs.is_empty(),
        "{:?} {:?}",
        got.faults,
        got.needs
    );
    let First::Deal(page) = world.first(&game, 2) else {
        unreachable!()
    };
    assert_eq!(page.asks.len(), MOST_NEW + 1);
    assert!(got.rounds[2].settle.is_some());
}

#[test]
fn a_flood_of_sealed_answers_does_not_stop_a_record_run() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 4)]);
    world.now = window(&game, 1).start;
    for n in 0..CROWD {
        let body = object! {"game" => game.id, "round" => 1, "commit" => line(n)};
        world.stranger(key(n), 0, "seal", body);
    }
    relay_round(&mut world, &game, 1, PLAIN, &[("ana", 9)]);
    let got = world.read(&game);
    assert!(got.faults.is_empty());
    assert_eq!(got.owed, [(world.id("ana"), 900)].into());
    assert!(stamped(&world, "wit") < 1_024 + 20);
}

/// Eve has a seat and brings a crowd to it. She gets the share of one seat, and the others do not notice.
#[test]
fn a_crowd_of_guests_shares_one_seat() {
    let mut world = World::new();
    let setup = Setup { bar: 6, ..sweep() };
    let game = world.open("host", &setup);
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2), ("eve", 2)]);
    finish(&mut world, &game, 0);
    let before = stamped(&world, "wit");
    world.now = window(&game, 2).start - 10;
    let eve = world.id("eve");
    for n in 0..3_000 {
        world.invited.insert(key(n), eve);
        world.stranger(eve, 1_000 + n as u64, "vouch", object! {"key" => key(n)});
        world.stranger(key(n), 0, "vouch", object! {"key" => eve});
        let body = object! {"game" => game.id, "round" => 2, "units" => 90};
        world.stranger(key(n), 1, "ask", body);
    }
    let dealt = |world: &World, who: Key| {
        let First::Deal(page) = world.first(&game, 2) else {
            unreachable!()
        };
        let own = page.dealt.iter().find(|(name, _)| *name == who);
        (page.asks.len(), own.map_or(0, |(_, own)| own.len()))
    };
    ask(&mut world, &game, 2, &[("ana", 3), ("eve", 3)]);
    world.stamp(&game, &["host", "wit"]);
    assert!(stamped(&world, "wit") - before <= 1 + MOST_ON_SEAT);
    world.now = window(&game, 2).start;
    world.check_in(&game, &["wit"]);
    assert_eq!(world.host(&game, "host"), ["deal 2"]);
    let ana = world.id("ana");
    assert_eq!(dealt(&world, ana), (1 + MOST_ON_SEAT, 3));
    let got = world.read(&game);
    assert!(got.faults.is_empty() && got.needs.is_empty());
}

#[test]
fn one_key_is_confirmed_a_few_times_a_round() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    world.now = window(&game, 0).start - 10;
    for n in 0..100 {
        let body = object! {"game" => game.id, "round" => 0, "units" => n + 1};
        world.stranger(key(1), n, "ask", body);
    }
    // However often it is asked, and with some of them confirmed already.
    for _ in 0..3 {
        world.stamp(&game, &["wit"]);
        assert_eq!(stamped(&world, "wit"), MOST_TRIES);
    }
}
