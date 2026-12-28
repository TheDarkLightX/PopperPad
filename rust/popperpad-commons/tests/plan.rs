//! Players who follow the planner, against the same worlds the readers judge.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::moves::MOST_TRIES;
use popperpad_commons::plan;
use popperpad_commons::rounds::window;
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Json, Ref};

#[test]
fn ask_once_per_round_and_only_while_it_is_open() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let (ana, mut asked) = (world.id("ana"), Vec::new());
    for now in 1_970..2_560 {
        world.now = now;
        if let Some(due) = plan::ask(&world.facts(&game), &world.read(&game), ana, 2, now) {
            asked.push((now, due.body.get("round").and_then(Json::as_u64).unwrap()));
            world.publish("ana", due);
        }
    }
    let every_round: Vec<_> = (0..5).map(|n| (1_980 + 100 * n, n)).collect();
    assert_eq!(asked, every_round);
    assert!(plan::ask(
        &world.facts(&game),
        &world.read(&game),
        world.people["host"].id,
        0,
        1_985
    )
    .is_none());
}

#[test]
fn work_lists_what_is_dealt_until_it_is_handed_in() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let lazy = Cast {
        lazy: &["ana"],
        ..PLAIN
    };
    let dealt = sweep_round(&mut world, &game, 0, lazy, &[("ana", 2), ("ben", 1)]);
    let (ana, ben) = (world.id("ana"), world.id("ben"));
    let left =
        |world: &World, who, now| plan::work(&world.facts(&game), &world.read(&game), who, now);
    let tasks = left(&world, ana, world.now);
    assert_eq!(
        tasks.iter().map(|task| task.shard).collect::<Vec<_>>(),
        dealt["ana"]
    );
    assert!(tasks
        .iter()
        .all(|task| task.due == 2_110 && task.round == 0));
    let first = tasks[0].shard;
    answer(
        &mut world,
        &game,
        0,
        "ana",
        first,
        &object! {"shard" => first, "score" => 3},
    );
    let rest: Vec<_> = left(&world, ana, world.now)
        .iter()
        .map(|task| task.shard)
        .collect();
    assert_eq!(rest, dealt["ana"][1..]);
    assert!(left(&world, ana, 2_110).is_empty() && left(&world, ben, world.now).is_empty());
}

/// A round that is locked, with the answer of Ana behind her seal.
fn lock_only(
    world: &mut World,
    game: &Terms,
    witnesses: &[&str],
    stamped: bool,
) -> (Ref, Ref, Bytes) {
    let span = window(game, 0);
    world.now = span.start;
    let sealed = seal(world, game, 0, &[("ana", 8)]);
    world.stamp(game, &["host"]);
    world.stamp(game, witnesses);
    world.now = span.close;
    world.check_in(game, witnesses);
    world.host(game, "host");
    if stamped {
        world.stamp(game, witnesses);
    }
    sealed["ana"]
}

#[test]
fn a_sealed_answer_opens_in_its_window() {
    for setup in [relay(), field(), duel()] {
        let mut world = World::new();
        let game = world.open("host", &setup);
        if game.drawn() {
            world.pledge(&game, &["wit"]);
        }
        let (line, answer, salt) = lock_only(&mut world, &game, &["wit"], true);
        let (ana, span) = (world.id("ana"), window(&game, 0));
        let open = |world: &World, now| {
            let kept = |seal: &Ref| (*seal == line).then_some((answer, salt));
            plan::opening(&world.facts(&game), &world.read(&game), ana, now, kept)
        };
        if game.drawn() {
            assert!(open(&world, span.drop).is_none(), "there is no draw yet");
            world.drop(&game, &["wit"]);
        }
        assert!(open(&world, span.drop - 1).is_none());
        let due = open(&world, span.drop).expect("time to open");
        assert!(open(&world, span.due).is_none());
        world.now = span.drop;
        world.publish("ana", due);
        assert!(open(&world, span.drop).is_none());
    }
}

#[test]
fn an_answer_stays_sealed_while_the_lock_could_still_change() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    let (_, answer, salt) = lock_only(&mut world, &game, &["wit"], false);
    let (ana, now) = (world.id("ana"), window(&game, 0).drop);
    let kept = |_: &Ref| Some((answer, salt));
    assert!(plan::opening(&world.facts(&game), &world.read(&game), ana, now, kept).is_none());
}

/// Most of the witnesses have to see the lock. One of three is not enough.
#[test]
fn one_witness_of_three_does_not_make_a_lock_safe() {
    let three = ["wit", "wit2", "wit3"];
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: three.to_vec(),
            ..relay()
        },
    );
    let (_, answer, salt) = lock_only(&mut world, &game, &three, false);
    let (ana, now) = (world.id("ana"), window(&game, 0).drop);
    let mut safe = Vec::new();
    for name in three {
        world.stamp(&game, &[name]);
        let kept = |_: &Ref| Some((answer, salt));
        safe.push(plan::opening(&world.facts(&game), &world.read(&game), ana, now, kept).is_some());
    }
    assert_eq!(safe, [false, true, true]);
}

#[test]
fn a_seal_can_be_replaced_until_the_round_closes() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    let ana = world.id("ana");
    let (facts, seen) = (world.facts(&game), world.read(&game));
    let open =
        [1_999, 2_000, 2_099, 2_100, 2_150].map(|now| plan::sealing(&facts, &seen, ana, now));
    assert_eq!(open, [None, Some(0), Some(0), None, Some(1)]);
    world.now = 2_000;
    for score in 1..=MOST_TRIES as u64 {
        assert_eq!(
            plan::sealing(&world.facts(&game), &seen, ana, 2_001),
            Some(0)
        );
        seal(&mut world, &game, 0, &[("ana", score)]);
    }
    assert_eq!(plan::sealing(&world.facts(&game), &seen, ana, 2_001), None);
}

/// Ana seals early and finds something better in the evening. The host locks the later one, and that is what she opens.
#[test]
fn the_latest_seal_is_the_one_that_opens() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    world.now = 2_001;
    let first = seal(&mut world, &game, 0, &[("ana", 4)]);
    world.stamp(&game, &["wit"]);
    world.now = 2_050;
    let better = seal(&mut world, &game, 0, &[("ana", 9)]);
    world.stamp(&game, &["wit"]);
    // This one is on its way when the round closes.
    seal(&mut world, &game, 0, &[("ana", 10)]);
    let span = window(&game, 0);
    world.now = span.close;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    world.stamp(&game, &["wit"]);
    let kept: Vec<_> = [&first, &better].map(|sealed| sealed["ana"]).into();
    let kept = |line: &Ref| {
        kept.iter()
            .find(|row| row.0 == *line)
            .map(|row| (row.1, row.2))
    };
    let ana = world.id("ana");
    world.now = span.drop;
    let due = plan::opening(
        &world.facts(&game),
        &world.read(&game),
        ana,
        world.now,
        kept,
    );
    world.publish("ana", due.expect("time to open"));
    world.stamp(&game, &["wit"]);
    world.now = span.due;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    assert_eq!(world.read(&game).owed, [(ana, 900)].into());
}

/// The lock comes too late, twice. Nobody else can join meanwhile, and the answer still counts in the end: the one that
/// was opened in time during a void round, and the one that was too late for its round and is opened again.
#[test]
fn a_seal_survives_several_void_rounds() {
    for too_early in [true, false] {
        let mut world = World::new();
        let game = world.open("host", &relay());
        let hidden = Cast {
            hide_lock: true,
            lazy: if too_early { &[] } else { &["ana"] },
            ..PLAIN
        };
        let sealed = relay_round(&mut world, &game, 0, hidden, &[("ana", 8)]);
        relay_round(&mut world, &game, 1, hidden, &[]);
        let (ana, eve, now) = (world.id("ana"), world.id("eve"), window(&game, 2).start);
        let (facts, seen) = (world.facts(&game), world.read(&game));
        assert_eq!((seen.history.carried.len(), seen.owed.len()), (1, 0));
        assert!([ana, eve]
            .iter()
            .all(|who| plan::sealing(&facts, &seen, *who, now).is_none()));
        let span = window(&game, 2);
        world.now = span.close;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
        world.stamp(&game, &["wit"]);
        world.now = span.drop;
        let kept = |_: &Ref| Some((sealed["ana"].1, sealed["ana"].2));
        // Nobody confirmed an answer that was opened under a late lock, so it opens again.
        let (facts, seen) = (world.facts(&game), world.read(&game));
        let due = plan::opening(&facts, &seen, ana, world.now, kept);
        world.publish("ana", due.expect("the lock is in time now"));
        world.stamp(&game, &["wit"]);
        world.now = span.due;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
        assert_eq!(world.read(&game).owed, [(ana, 800)].into());
    }
}

#[test]
fn a_player_who_follows_the_planner_gets_paid() {
    for setup in [relay(), field()] {
        let mut world = World::new();
        let game = world.open("host", &setup);
        if game.drawn() {
            world.pledge(&game, &["wit"]);
        }
        relay_round(&mut world, &game, 0, PLAIN, &[("ana", 8)]);
        assert_eq!(world.read(&game).owed, [(world.id("ana"), 800)].into());
    }
}
