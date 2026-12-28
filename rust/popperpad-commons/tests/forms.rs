//! Lines and pages from strangers: every field changed in every way we could think of. Nothing may crash a reader, and
//! nothing that is not exactly right may count.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::entry::{self, Entry};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::replay::{replay, Game};
use popperpad_commons::rounds::{gather, window};
use popperpad_commons::terms::{self, Clock, Play, Terms, MAX_BUDGET};
use popperpad_commons::value::{encode, MAX_INT};
use popperpad_commons::{object, page, Json};
use std::collections::BTreeMap;

const THREE: [&str; 3] = ["wit", "wit2", "wit3"];
const ALL: Cast<'static> = Cast {
    witnesses: &THREE,
    ..PLAIN
};

// --- changing one thing at a time ----------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Way {
    Name(String),
    At(usize),
}

/// The way to every value inside a value, the containers included.
fn ways(value: &Json) -> Vec<Vec<Way>> {
    let mut out = vec![Vec::new()];
    let inside: Vec<(Way, &Json)> = match value {
        Json::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| (Way::At(i), item))
            .collect(),
        Json::Object(map) => map
            .iter()
            .map(|(name, item)| (Way::Name(name.clone()), item))
            .collect(),
        _ => Vec::new(),
    };
    for (step, item) in inside {
        out.extend(
            ways(item)
                .into_iter()
                .map(|rest| [&[step.clone()][..], &rest].concat()),
        );
    }
    out
}

fn at<'a>(value: &'a mut Json, way: &[Way]) -> &'a mut Json {
    way.iter().fold(value, |value, step| match (value, step) {
        (Json::Array(items), Way::At(i)) => &mut items[*i],
        (Json::Object(map), Way::Name(name)) => map.get_mut(name).unwrap(),
        _ => unreachable!(),
    })
}

fn odd_values() -> Vec<Json> {
    let hex = "ab".repeat(32);
    let mut deep = Json::Null;
    for _ in 0..11 {
        deep = Json::Array(vec![deep]);
    }
    vec![
        Json::Null,
        true.into(),
        0.into(),
        1.into(),
        (-1).into(),
        MAX_INT.into(),
        (MAX_INT + 1).into(),
        u128::MAX.into(),
        Json::Float(1.5),
        "".into(),
        "\u{0}".into(),
        "lobby".into(),
        hex.as_str().into(),
        hex.to_uppercase().into(),
        format!("sha256:{hex}").into(),
        "x".repeat(3_000).into(),
        Json::Array(Vec::new()),
        object! {},
        Json::Array(vec![Json::Array(Vec::new())]),
        deep,
    ]
}

/// The value with one thing in it replaced, taken away, doubled or added.
fn damaged(value: &Json) -> Vec<Json> {
    let mut out = Vec::new();
    for way in ways(value) {
        for odd in odd_values() {
            let mut copy = value.clone();
            *at(&mut copy, &way) = odd;
            out.push(copy);
        }
        let mut copy = value.clone();
        match at(&mut copy, &way) {
            Json::Int(number) => {
                *number += 1;
                out.push(copy);
            }
            Json::Object(map) => {
                map.insert("more".to_owned(), 1.into());
                out.push(copy);
            }
            Json::Array(rows) if rows.len() > 1 => {
                rows.reverse();
                out.push(copy);
            }
            _ => {}
        }
        let Some((last, parent)) = way.split_last() else {
            continue;
        };
        let (mut without, mut twice) = (value.clone(), value.clone());
        match (at(&mut without, parent), at(&mut twice, parent), last) {
            (Json::Array(rows), Json::Array(again), Way::At(i)) => {
                rows.remove(*i);
                again.insert(*i, again[*i].clone());
                out.push(twice);
            }
            (Json::Object(map), _, Way::Name(name)) => {
                map.shift_remove(name);
            }
            _ => unreachable!(),
        }
        out.push(without);
    }
    out
}

/// Two rounds of each kind of game, with one good and one wrong answer in each, a silent witness, a guest and a seat.
fn played(setup: Setup) -> (World, Terms) {
    let mut world = World::new();
    let setup = Setup {
        witnesses: THREE.to_vec(),
        ..setup
    };
    let game = world.open("host", &setup);
    for (who, whom) in [("ana", "ben"), ("ben", "ana")] {
        let key = world.id(whom);
        world.say(who, "vouch", object! {"key" => key});
    }
    world.invited = [(world.id("ben"), world.id("ana"))].into();
    if game.dealt() {
        let lazy = Cast {
            lazy: &["eve"],
            ..ALL
        };
        let wanted = [("ana", 2), ("ben", 1), ("eve", 1)];
        let dealt = sweep_round(&mut world, &game, 0, lazy, &wanted);
        let shard = dealt["eve"][0];
        answer(
            &mut world,
            &game,
            0,
            "eve",
            shard,
            &object! {"shard" => shard, "score" => 99},
        );
        world.stamp(&game, &THREE);
        for n in [0, 2] {
            if n == 2 {
                sweep_round(&mut world, &game, 2, ALL, &wanted);
            }
            world.now = window(&game, n).due;
            world.check_in(&game, &THREE);
            world.host(&game, "host");
        }
    } else {
        if game.drawn() {
            world.pledge(&game, &THREE);
        }
        let cast = Cast {
            silent: &["wit3"],
            ..ALL
        };
        // A duel is over after the first proof, so nobody has one before the second round.
        let first = if game.play == Play::Duel { 0 } else { 4 };
        let scores = [("ana", first), ("ben", first), ("eve", first.max(1) - 1)];
        relay_round(&mut world, &game, 0, cast, &scores);
        relay_round(&mut world, &game, 1, ALL, &[("ana", 9), ("ben", 7)]);
    }
    (world, game)
}

fn each_game() -> Vec<(World, Terms)> {
    [sweep(), relay(), duel(), field()].map(played).into()
}

/// The game as it is with one more line in it.
fn with_line(world: &World, game: &Terms, line: &Entry) -> Game {
    let lines = world.lines().chain([line]);
    replay(&gather(game.clone(), lines, &world.split), world)
}

// --- pages ---------------------------------------------------------------------------------------------------------

#[test]
fn every_page_reads_back_as_itself() {
    let mut pages = 0;
    for (world, game) in each_game() {
        let got = world.read(&game);
        assert!(got.needs.is_empty() && !got.halted, "{:?}", got.faults);
        for round in got.rounds {
            let json = round.first.json();
            assert_eq!(First::read(&json).unwrap(), round.first);
            let settle = round.settle.map(|settle| (settle.json(), settle));
            if let Some((json, settle)) = settle {
                assert_eq!(Settle::read(&json).unwrap().json(), json);
                assert_eq!(Settle::read(&json).unwrap(), settle);
                pages += 1;
            }
            assert!(First::read(&object! {}).is_err() && Settle::read(&json).is_err());
            pages += 1;
        }
    }
    assert!(pages >= 16);
}

/// One thing is wrong in one page, and the host signs it. Whatever it is, nobody is paid anything else than before.
#[test]
fn a_damaged_page_never_pays_anybody_differently() {
    let (mut tried, mut stopped, mut waiting) = (0, 0, 0);
    for (mut world, game) in each_game() {
        let whole = world.read(&game);
        for kind in [if game.dealt() { "deal" } else { "lock" }, "settle"] {
            let feed = world.people["host"].feed.clone();
            // The round before this page counts, whatever happens now.
            let line = feed.iter().rfind(|line| line.kind == kind).unwrap().clone();
            let right = world.page_of(&line);
            for wrong in damaged(&right) {
                let Ok(raw) = encode(&wrong) else { continue };
                let name = world.put_bytes(raw);
                let mut body = line.body.clone();
                set(&mut body, "page", name);
                lie_with(&mut world, kind, body);
                let got = world.read(&game);
                tried += 1;
                stopped += usize::from(got.halted);
                waiting += usize::from(!got.needs.is_empty());
                for (who, amount) in &got.owed {
                    assert!(*amount <= whole.owed[who], "{kind}: {wrong:?}");
                }
                if !got.halted && got.needs.is_empty() && kind == "settle" {
                    assert_eq!(got.owed, whole.owed, "{wrong:?}");
                }
                world.person("host").feed.clone_from(&feed);
                world.blobs.remove(&name);
            }
        }
    }
    println!("{tried} damaged pages: {stopped} stopped the game, {waiting} name something unknown");
    // What is left differs only in what the host may choose.
    assert!(tried > 4_000 && stopped + waiting > tried * 98 / 100);
}

/// Replace the last page of a kind and forget what the host said after it.
fn lie_with(world: &mut World, kind: &str, body: Json) {
    let line = loop {
        let last = world
            .person("host")
            .feed
            .pop()
            .expect("a page of that kind");
        if last.kind == kind {
            break last;
        }
    };
    let now = std::mem::replace(&mut world.now, line.at);
    world.say("host", kind, body);
    world.now = now;
}

// --- lines ---------------------------------------------------------------------------------------------------------

/// Strangers, players and witnesses write lines with one thing wrong in them, under the number of the right one or
/// after it. The host did nothing wrong, so nobody stops its game.
#[test]
fn a_damaged_line_stops_nobody() {
    let mut tried = 0;
    for (mut world, game) in each_game() {
        let whole = world.read(&game);
        let mut kinds: BTreeMap<String, Entry> = BTreeMap::new();
        for line in world.lines().filter(|line| line.feed != game.host) {
            kinds.insert(line.kind.clone(), line.clone());
        }
        for (kind, line) in kinds {
            let name = world.name_of(&line.feed);
            for body in damaged(&line.body) {
                if body.as_object().is_none() || encode(&body).is_err() {
                    continue;
                }
                for own in [line.seq as usize, world.people[&name].feed.len()] {
                    let rest = world.person(&name).feed.split_off(own);
                    let then = rest.first().map_or(world.now, |line| line.at);
                    let now = std::mem::replace(&mut world.now, then);
                    let kept = world.person(&name).feed.len();
                    world.say(&name, &kind, body.clone());
                    let wrong = world.person(&name).feed.split_off(kept).pop().unwrap();
                    world.person(&name).feed.extend(rest);
                    world.now = now;
                    let got = with_line(&world, &game, &wrong);
                    assert!(!got.halted, "{kind} by {name}: {body:?}: {:?}", got.faults);
                    assert_eq!(
                        (&got.owed, got.rounds.len()),
                        (&whole.owed, whole.rounds.len())
                    );
                    tried += 1;
                }
            }
        }
    }
    println!("{tried} damaged lines");
    assert!(tried > 1_500);
}

#[test]
fn a_line_with_any_byte_changed_is_refused() {
    let mut world = World::new();
    world.open("host", &sweep());
    let good = world.person("host").last().raw.clone();
    for i in 0..good.len() {
        for change in [1, 32, 128] {
            let mut wrong = good.clone();
            wrong[i] ^= change;
            assert!(entry::read(&wrong).is_err(), "byte {i}");
        }
        assert!(entry::read(&good[..i]).is_err() && entry::read(&good[i + 1..]).is_err());
    }
}

// --- terms ---------------------------------------------------------------------------------------------------------

fn announce(world: &mut World, body: Json) -> Option<popperpad_commons::Result<Terms>> {
    encode(&body).ok()?;
    body.as_object()?;
    world.say("host", "game", body);
    let line = world.person("host").feed.pop().unwrap();
    Some(terms::read(&line))
}

#[test]
fn damaged_terms_are_refused_or_can_be_played() {
    let (mut refused, mut fine) = (0, 0);
    for setup in [sweep(), relay(), duel(), field()] {
        let mut world = World::new();
        let body = world.body(&setup);
        for wrong in damaged(&body) {
            match announce(&mut world, wrong) {
                Some(Ok(game)) => {
                    fine += 1;
                    let last = game.clock.rounds - 1;
                    assert!(
                        window(&game, last).due <= MAX_INT && game.most_paid() <= MAX_INT.into()
                    );
                    assert!(world.read(&game).rounds.is_empty());
                }
                Some(Err(_)) => refused += 1,
                None => {}
            }
        }
    }
    println!("{refused} refused, {fine} fine");
    assert!(refused > 1_000 && fine > 50);
}

/// The largest numbers that the terms accept, and one more.
#[test]
fn the_largest_games_do_not_overflow() {
    let mut world = World::new();
    let reward =
        |rate: u64, budget: u64| object! {"unit" => "credits", "rate" => rate, "budget" => budget};
    let dealt = |rate, budget, size, count, rounds| Setup {
        reward: reward(rate, budget),
        size,
        count,
        clock: Clock {
            rounds,
            ..sweep().clock
        },
        ..sweep()
    };
    let size = 1 << 32;
    for (setup, good) in [
        (dealt(1, 1, size, MAX_INT, 10), true),
        (dealt(MAX_INT, 1, 1, 1, 1), true),
        (dealt(MAX_INT, 1, 1, 2, 1), true),
        (dealt(MAX_INT, 2, 1, 2, 1), false),
        (dealt(MAX_INT / size, 1, size, 1, 1), true),
        (dealt(MAX_INT / size + 1, 1, size, 1, 1), false),
        (dealt(1, MAX_BUDGET, 1, MAX_INT, 10_000), true),
        (dealt(1, MAX_BUDGET + 1, 1, MAX_INT, 1), false),
        (dealt(1, 1, size + 1, 1, 1), false),
        (dealt(1, 1, 1, 1, 10_001), false),
    ] {
        let body = world.body(&setup);
        assert_eq!(
            announce(&mut world, body).unwrap().is_ok(),
            good,
            "{setup:?}"
        );
    }
    // The last moment of the last round is the largest number there is.
    let clock = sweep().clock;
    let length = (clock.rounds + 1) * (clock.ask + clock.work + clock.open);
    for (opens, good) in [(MAX_INT - length, true), (MAX_INT - length + 1, false)] {
        let setup = Setup {
            clock: Clock { opens, ..clock },
            ..sweep()
        };
        let body = world.body(&setup);
        assert_eq!(announce(&mut world, body).unwrap().is_ok(), good);
    }
}

#[test]
fn a_game_with_the_largest_numbers_is_played_to_the_end() {
    let mut world = World::new();
    let reward = object! {"unit" => "credits", "rate" => MAX_INT / 6, "budget" => MAX_BUDGET};
    let setup = Setup {
        reward,
        size: 3,
        count: 2,
        bar: MAX_INT,
        lobby: 1_024,
        ..sweep()
    };
    let game = world.open("host", &setup);
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 1 << 20)]);
    finish(&mut world, &game, 0);
    let got = world.read(&game);
    assert_eq!(got.owed, [(world.id("ana"), MAX_INT / 6 * 6)].into());
    assert_eq!((got.history.low, got.faults.len()), (2, 0));

    let mut world = World::new();
    let reward = object! {"unit" => "credits", "pot" => MAX_INT, "start" => 0, "target" => MAX_INT};
    let game = world.open("host", &Setup { reward, ..relay() });
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", MAX_INT - 1)]);
    relay_round(&mut world, &game, 1, PLAIN, &[("ben", MAX_INT)]);
    let got = world.read(&game);
    assert_eq!(
        got.owed,
        [(world.id("ana"), MAX_INT - 1), (world.id("ben"), 1)].into()
    );
}

/// A page is its exact bytes under its name.
#[test]
fn pages_are_accepted_only_as_their_exact_bytes() {
    let (name, raw) = page::write(&object! {"a" => 1, "b" => vec!["x"]}).unwrap();
    assert!(page::read(&raw, &name).is_ok());
    for wrong in [
        &b"{\"b\":[\"x\"],\"a\":1}\n"[..],
        b"{\"a\":1,\"a\":1}\n",
        b"{\"a\":1.0}\n",
        b"{}",
        b"",
        b"\xff\n",
    ] {
        assert!(page::read(wrong, &name).is_err());
        assert!(page::read(wrong, &Ref::of(wrong)).is_err());
    }
    let long = object! {"a" => "x".repeat(page::MAX_PAGE)};
    assert!(page::write(&long).is_err());
    assert!(page::read(&encode(&long).unwrap(), &Ref::of(&encode(&long).unwrap())).is_err());
    assert!(Key::parse(&"AB".repeat(32)).is_err() && Key::parse(&"a".repeat(63)).is_err());
}

/// A deal has one spelling: the shards of everybody as few rising ranges.
#[test]
fn dealt_shards_are_written_in_one_way_only() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 4)]);
    let good = world.first(&game, 0).json();
    let read = |ranges: Vec<Vec<u64>>| {
        let mut page = good.clone();
        let row = vec![Json::from(world.people["ana"].id), ranges.into()];
        set(&mut page, "dealt", vec![row]);
        First::read(&page)
    };
    assert_eq!(read(vec![vec![0, 4]]), First::read(&good));
    assert!(read(vec![vec![0, 2], vec![3, 2]]).is_ok());
    for wrong in [
        vec![vec![0, 2], vec![2, 2]],
        vec![vec![0, 2], vec![1, 2]],
        vec![vec![3, 1], vec![0, 1]],
        vec![vec![0, 0]],
        vec![vec![0, MAX_BUDGET + 1]],
    ] {
        assert!(read(wrong).is_err());
    }
}

#[test]
fn a_host_cannot_be_its_own_witness() {
    let mut world = World::new();
    let mut body = world.body(&relay());
    let people = [world.id("wit"), world.id("host")];
    set(&mut body, "witnesses", vec![people[0]]);
    assert!(matches!(announce(&mut world, body.clone()), Some(Ok(_))));
    set(&mut body, "witnesses", people.to_vec());
    assert!(matches!(announce(&mut world, body), Some(Err(_))));
}
