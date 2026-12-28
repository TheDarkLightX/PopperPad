//! What a person is told about an answer, from real lines. The table itself is checked in `popperpad-models`.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::pages::Settle;
use popperpad_commons::rounds::{gather, window};
use popperpad_commons::terms::Terms;
use popperpad_commons::verdicts::{of_answer, on_record, Outcome};
use popperpad_commons::{object, Entry, Json, Ref};

const THREE: [&str; 3] = ["wit", "wit2", "wit3"];

/// Ana's answer to a dealt shard, or her sealed one.
fn told(world: &World, game: &Terms, shard: Option<u64>) -> Outcome {
    told_without(world, game, shard, |_| false)
}

fn told_without(
    world: &World,
    game: &Terms,
    shard: Option<u64>,
    hide: impl Fn(&Entry) -> bool,
) -> Outcome {
    let lines = world.lines().filter(|line| !hide(line));
    let facts = gather(game.clone(), lines, &world.split);
    let read = popperpad_commons::replay::replay(&facts, world);
    of_answer(
        &facts,
        &read,
        world,
        &world.people["ana"].id,
        0,
        shard,
        world.now,
    )
}

fn check_in(world: &mut World, game: &Terms) {
    world.now = window(game, 0).due;
    world.check_in(game, &THREE);
}

/// Ana was dealt a shard, and the host and all witnesses are ready.
fn dealt_to_ana() -> (World, Terms, u64) {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: THREE.to_vec(),
            ..sweep()
        },
    );
    let nobody = Cast {
        witnesses: &THREE,
        lazy: &["ana"],
        ..PLAIN
    };
    let dealt = sweep_round(&mut world, &game, 0, nobody, &[("ana", 1)]);
    let shard = dealt["ana"][0];
    (world, game, shard)
}

fn hand_in(world: &mut World, game: &Terms, shard: u64, score: u64) -> Ref {
    let what = object! {"shard" => shard, "score" => score};
    answer(world, game, 0, "ana", shard, &what)
}

#[test]
fn dealt_work_from_the_first_moment_to_the_last() {
    let (mut world, game, shard) = dealt_to_ana();
    let mine = Some(shard);
    assert_eq!(told(&world, &game, mine), Outcome::Unconfirmed);
    hand_in(&mut world, &game, shard, 3);
    assert_eq!(told(&world, &game, mine), Outcome::Unconfirmed);
    world.stamp(&game, &THREE);
    assert_eq!(told(&world, &game, mine), Outcome::Waiting);
    // The time is over, but only a clock says so.
    world.now = window(&game, 0).due;
    assert_eq!(told(&world, &game, mine), Outcome::Waiting);
    check_in(&mut world, &game);
    assert_eq!(told(&world, &game, mine), Outcome::Owed);
    let (facts, read, ana) = (world.facts(&game), world.read(&game), world.id("ana"));
    let record = on_record(&facts, &read, &world, world.now);
    assert_eq!(record.into_iter().collect::<Vec<_>>(), [(ana, 6)]);
    world.host(&game, "host");
    assert_eq!(told(&world, &game, mine), Outcome::Paid);
    let (facts, read) = (world.facts(&game), world.read(&game));
    assert!(on_record(&facts, &read, &world, world.now).is_empty());
    // Work that somebody else has.
    assert_eq!(told(&world, &game, Some(shard + 1)), Outcome::Unasked);
}

#[test]
fn work_that_does_not_count() {
    let settle = |world: &mut World, game: &Terms| {
        check_in(world, game);
        world.host(game, "host");
    };
    let (mut world, game, shard) = dealt_to_ana();
    hand_in(&mut world, &game, shard, 0);
    world.stamp(&game, &THREE);
    settle(&mut world, &game);
    assert_eq!(told(&world, &game, Some(shard)), Outcome::Wrong);

    let (mut world, game, shard) = dealt_to_ana();
    hand_in(&mut world, &game, shard, 3);
    settle(&mut world, &game);
    assert_eq!(told(&world, &game, Some(shard)), Outcome::Late);

    // One witness says that it has the answer. Nobody else ever gets it.
    let (mut world, game, shard) = dealt_to_ana();
    let line = hand_in(&mut world, &game, shard, 3);
    let body = object! {"game" => game.id, "seen" => vec![line]};
    world.say("wit3", "stamp", body);
    let said = world.people["ana"]
        .last()
        .body
        .get("answer")
        .and_then(Json::as_str)
        .unwrap();
    let name = Ref::parse(said).unwrap();
    world.blobs.remove(&name);
    check_in(&mut world, &game);
    world.now += 100;
    world.host(&game, "host");
    assert_eq!(told(&world, &game, Some(shard)), Outcome::Missing);
}

#[test]
fn a_host_that_denies_an_answer_or_quotes_lines_we_lack() {
    let (mut world, game, shard) = dealt_to_ana();
    hand_in(&mut world, &game, shard, 3);
    world.stamp(&game, &THREE);
    check_in(&mut world, &game);
    world.host(&game, "host");
    // A reader who has not heard of the third witness yet waits and blames nobody.
    let third = world.id("wit3");
    let wit3 = |line: &Entry| line.feed == third;
    assert_eq!(
        told_without(&world, &game, Some(shard), wit3),
        Outcome::NeedsBytes
    );
    lie(&mut world, "settle", |page| {
        set(page, "results", Json::Array(Vec::new()));
        set(page, "paid", Json::Array(Vec::new()));
    });
    assert_eq!(told(&world, &game, Some(shard)), Outcome::HostAtFault);
    let (facts, read, ana) = (world.facts(&game), world.read(&game), world.id("ana"));
    assert_eq!(
        on_record(&facts, &read, &world, world.now).get(&ana),
        Some(&6)
    );
}

#[test]
fn a_sealed_answer_waits_through_a_round_that_did_not_count() {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: THREE.to_vec(),
            ..relay()
        },
    );
    let cast = Cast {
        witnesses: &THREE,
        ..PLAIN
    };
    let hidden = Cast {
        hide_lock: true,
        ..cast
    };
    let sealed = relay_round(&mut world, &game, 0, hidden, &[("ana", 8)]);
    let page = world.settlement(&game, 0);
    assert!(matches!(page, Settle::Scored(page) if page.void.is_some()));
    assert_eq!(told(&world, &game, None), Outcome::Waiting);
    relay_round_with(&mut world, &game, 1, cast, sealed, &[]);
    assert_eq!(told(&world, &game, None), Outcome::Paid);
}

#[test]
fn a_game_can_end_before_a_sealed_answer_counts() {
    let mut world = World::new();
    let setup = Setup {
        witnesses: THREE.to_vec(),
        ..relay()
    };
    let game = world.open("host", &setup);
    let hidden = Cast {
        witnesses: &THREE,
        hide_lock: true,
        ..PLAIN
    };
    let sealed = relay_round(&mut world, &game, 0, hidden, &[("ana", 8)]);
    for n in 1..game.clock.rounds {
        relay_round_with(&mut world, &game, n, hidden, sealed.clone(), &[]);
    }
    assert_eq!(told(&world, &game, None), Outcome::Stopped);
}
