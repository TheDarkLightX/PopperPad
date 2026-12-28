//! Attempts to make an honest host, or an honest witness, look guilty. Every one of them needs only free keys, or one
//! dishonest witness of three.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::replay::{replay, Broke, Game, Need};
use popperpad_commons::rounds::{gather, window};
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Entry, Json, Ref};
use std::collections::BTreeSet;

const THREE: [&str; 3] = ["wit", "wit2", "wit3"];
const ALL: Cast<'static> = Cast {
    witnesses: &THREE,
    ..PLAIN
};

fn broke(game: &Game) -> Vec<Broke> {
    game.faults.iter().map(|fault| fault.what).collect()
}

fn three(setup: Setup) -> Setup {
    Setup {
        witnesses: THREE.to_vec(),
        ..setup
    }
}

/// Eve hands in a line, and the dishonest third witness confirms it. The line itself stays with the two of them.
fn eve_answers(world: &mut World, game: &Terms) -> (Entry, Ref) {
    let lazy = Cast {
        lazy: &["eve"],
        ..ALL
    };
    let dealt = sweep_round(world, game, 0, lazy, &[("ana", 2), ("eve", 1)]);
    let shard = dealt["eve"][0];
    let right = object! {"shard" => shard, "score" => 3};
    let line = answer(world, game, 0, "eve", shard, &right);
    let entry = world.people["eve"].last().clone();
    (entry, line)
}

/// Whether the host settles a round when it is due.
fn settle(world: &mut World, game: &Terms, n: u64) -> bool {
    world.now = window(game, n).due;
    world.check_in(game, &THREE);
    settles(world, game, n)
}

fn settles(world: &mut World, game: &Terms, n: u64) -> bool {
    world.host(game, "host").contains(&format!("settle {n}"))
}

fn eve_is_paid(world: &World, got: &Game) -> bool {
    got.owed.contains_key(&world.people["eve"].id)
}

#[test]
fn an_answer_whose_bytes_come_after_the_settlement() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let (entry, _) = eve_answers(&mut world, &game);
    let name = Ref::parse(entry.body.get("answer").unwrap().as_str().unwrap()).unwrap();
    let raw = world.blobs.remove(&name).unwrap();
    // Honest witnesses confirm only what they have in full. The dishonest one confirms it all the same.
    world.stamp(&game, &["wit", "wit2"]);
    world.say(
        "wit3",
        "stamp",
        object! {"game" => game.id, "seen" => vec![entry.id]},
    );
    assert!(
        !settle(&mut world, &game, 0),
        "the bytes may still be on their way"
    );
    world.now += 10;
    assert!(settles(&mut world, &game, 0));
    let before = world.read(&game);
    world.blobs.insert(name, raw);
    let after = world.read(&game);
    assert_eq!(before, after);
    assert!(!after.halted && !eve_is_paid(&world, &after) && after.owed.len() == 1);
    let Settle::Paid(page) = world.settlement(&game, 0) else {
        unreachable!()
    };
    assert_eq!(page.missing, [entry.id]);
}

/// Eve hands in twice. Nobody has the first answer. The second is on its way, and two witnesses have it, so the host
/// waits for it however long that takes.
#[test]
fn an_answer_that_can_be_had_is_waited_for() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let (entry, first) = eve_answers(&mut world, &game);
    let name = Ref::parse(entry.body.get("answer").unwrap().as_str().unwrap()).unwrap();
    world.blobs.remove(&name);
    let seen = object! {"game" => game.id, "seen" => vec![first]};
    world.say("wit3", "stamp", seen);
    let shard = entry.body.get("shard").and_then(Json::as_u64).unwrap();
    let better = object! {"shard" => shard, "score" => 2};
    answer(&mut world, &game, 0, "eve", shard, &better);
    world.stamp(&game, &["wit", "wit2"]);
    let name = world.put(&better);
    let raw = world.blobs.remove(&name).unwrap();
    assert!(!settle(&mut world, &game, 0));
    world.now += 1_000;
    assert!(!settles(&mut world, &game, 0));
    world.blobs.insert(name, raw);
    assert!(settles(&mut world, &game, 0));
    let got = world.read(&game);
    assert!(got.faults.is_empty() && eve_is_paid(&world, &got));
}

#[test]
fn a_line_that_only_a_dishonest_witness_was_given() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let (entry, line) = eve_answers(&mut world, &game);
    world.stamp(&game, &["wit3"]);
    world.person("eve").feed.pop();
    assert!(settle(&mut world, &game, 0));
    let before = world.read(&game);
    world.person("eve").feed.push(entry);
    let after = world.read(&game);
    assert_eq!(
        (&before.owed, &before.history),
        (&after.owed, &after.history)
    );
    assert!(!after.halted && !eve_is_paid(&world, &after));
    assert_eq!(broke(&after), [Broke::Unheard]);
    assert!(after.faults[0].lines.contains(&line));
}

/// The honest first witness has the line too, but its stamp is slow. The host sees that the third one names something
/// it does not know, and waits until it cannot matter any more or arrives.
#[test]
fn a_line_that_one_honest_witness_got_in_the_last_second() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let (entry, _) = eve_answers(&mut world, &game);
    world.stamp(&game, &["wit3"]);
    world.stamp(&game, &["wit"]);
    let slow = world.person("wit").feed.pop().unwrap();
    world.person("eve").feed.pop();
    world.now = window(&game, 0).due;
    world.check_in(&game, &["wit2", "wit3"]);
    assert!(!settles(&mut world, &game, 0));
    world.now += 1_000;
    assert!(
        !settles(&mut world, &game, 0),
        "patience does not help here"
    );
    world.person("wit").feed.push(slow);
    world.person("eve").feed.push(entry);
    assert!(settles(&mut world, &game, 0));
    let got = world.read(&game);
    assert!(got.faults.is_empty() && eve_is_paid(&world, &got));
}

/// Two witnesses without the line are enough to know that it can never be proven against the host.
#[test]
fn junk_in_a_stamp_stops_nobody() {
    let mut world = World::new();
    let game = world.open("host", &three(relay()));
    for n in 0..2 {
        world.now = window(&game, n).start;
        let junk: Vec<Ref> = (0..50_u8).map(|i| Ref([i; 32])).collect();
        let body = object! {"game" => game.id, "seen" => junk};
        world.say("wit3", "stamp", body);
        relay_round(&mut world, &game, n, ALL, &[("ana", 4 + n)]);
    }
    let got = world.read(&game);
    assert_eq!(
        got.rounds
            .iter()
            .filter(|round| round.settle.is_some())
            .count(),
        2
    );
    assert!(got.faults.is_empty());
}

#[test]
fn a_player_who_signs_two_lines_with_one_number() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    world.now = 1_990;
    ask(&mut world, &game, 0, &[("eve", 2), ("ana", 1)]);
    world.stamp(&game, &["host", "wit"]);
    world.now = 2_000;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    let want = world.read(&game);
    let one = world.person("eve").feed.pop().unwrap();
    world.now = 1_990;
    for units in 3..23 {
        ask(&mut world, &game, 0, &[("eve", units)]);
        let two = world.person("eve").feed.pop().unwrap();
        for own in [vec![&one, &two], vec![&two, &one]] {
            let facts = gather(
                game.clone(),
                own.into_iter().chain(world.lines()),
                &world.split,
            );
            assert_eq!(replay(&facts, &world), want);
        }
        // A reader who has only the other line cannot check the page, and says so.
        let facts = gather(
            game.clone(),
            [&two].into_iter().chain(world.lines()),
            &world.split,
        );
        let got = replay(&facts, &world);
        assert!(!got.halted && got.faults.is_empty());
        assert_eq!(got.needs, [Need::Line(one.id)]);
    }
}

#[test]
fn a_pledge_that_is_shown_after_the_round() {
    let mut world = World::new();
    let game = world.open("host", &three(field()));
    world.pledge(&game, &THREE);
    let late = world.person("wit3").feed.pop().unwrap();
    let two = Cast {
        witnesses: &["wit", "wit2"],
        ..PLAIN
    };
    relay_round(&mut world, &game, 0, two, &[("ana", 8)]);
    let before = world.read(&game);
    assert_eq!(before.owed.len(), 1);
    world.person("wit3").feed.push(late);
    assert_eq!(world.read(&game), before);
}

/// Only the third witness confirmed the answer, and the host counted it. Then that witness tells some readers another
/// story, in which it never did.
#[test]
fn a_witness_who_tells_two_stories() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    eve_answers(&mut world, &game);
    world.stamp(&game, &["wit3"]);
    let at = world.people["wit3"].feed.len() - 1;
    assert!(settle(&mut world, &game, 0));
    let want = world.read(&game);
    assert!(eve_is_paid(&world, &want) && want.faults.is_empty());
    let first = world.person("wit3").feed.split_off(at);
    for _ in 0..first.len() {
        world.say(
            "wit3",
            "stamp",
            object! {"game" => game.id, "seen" => Vec::<Ref>::new()},
        );
    }
    // Readers of the other story lack a line that the page rests on.
    let got = world.read(&game);
    assert!(got.faults.is_empty() && matches!(got.needs[..], [Need::Line(_)]));
    // Readers of both follow the page.
    let both = gather(
        game.clone(),
        first.iter().chain(world.lines()),
        &world.split,
    );
    assert!(both.split.contains(&world.people["wit3"].id));
    let got = replay(&both, &world);
    assert_eq!((got.owed, got.faults), (want.owed, want.faults));
}

/// The honest first witness is slow. Without it one stamp proves nothing against the host. The dishonest third witness
/// hides from the host that it confirmed the same line, and tells the others later.
#[test]
fn a_hidden_story_of_a_witness_proves_nothing() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let (entry, _) = eve_answers(&mut world, &game);
    world.stamp(&game, &["wit", "wit3"]);
    let slow = world.person("wit").feed.pop().unwrap();
    let hidden = world.person("wit3").feed.pop().unwrap();
    world.person("eve").feed.pop();
    let nothing = object! {"game" => game.id, "seen" => Vec::<Ref>::new()};
    world.say("wit3", "stamp", nothing);
    world.now = window(&game, 0).due;
    world.check_in(&game, &["wit2", "wit3"]);
    assert!(settles(&mut world, &game, 0));
    let before = world.read(&game);
    world.person("wit").feed.push(slow);
    world.person("eve").feed.push(entry);
    let lines = world.lines().chain([&hidden]);
    let after = replay(&gather(game.clone(), lines, &world.split), &world);
    assert_eq!((broke(&after), after.halted), (vec![Broke::Unheard], false));
    assert_eq!(before.owed, after.owed);
}

/// The first witness confirms a lock, the second gets it too late, and the third tells two stories: in one it confirmed
/// the lock in time, in the other it never saw it. Gives the line of the first story.
fn half_seen(world: &mut World, game: &Terms) -> (Sealed, Entry) {
    let span = window(game, 0);
    world.now = span.start;
    let sealed = seal(world, game, 0, &[("ana", 5)]);
    world.stamp(game, &THREE);
    world.now = span.close;
    world.check_in(game, &THREE);
    assert_eq!(world.host(game, "host"), ["lock 0"]);
    world.now = span.shown - 1;
    world.stamp(game, &["wit", "wit3"]);
    let story = world.person("wit3").feed.pop().unwrap();
    world.now = span.shown;
    let nothing = object! {"game" => game.id, "seen" => Vec::<Ref>::new()};
    world.say("wit2", "stamp", nothing.clone());
    world.say("wit3", "stamp", nothing);
    (sealed, story)
}

/// What somebody makes of the game who has both stories.
fn with_both(world: &World, game: &Terms, story: &Entry) -> Game {
    let facts = gather(game.clone(), world.lines().chain([story]), &world.split);
    replay(&facts, world)
}

/// The host knew only the story in which the lock came too late, and nobody opened an answer.
#[test]
fn a_second_story_does_not_stop_a_host_who_called_a_round_off() {
    let mut world = World::new();
    let game = world.open("host", &three(relay()));
    let (sealed, story) = half_seen(&mut world, &game);
    // Eve works with the third witness and opens hers too early. Honest programs do not confirm that.
    world.now = window(&game, 0).drop;
    open_all(&mut world, &game, 0, &sealed);
    let early = world.people["ana"].last().id;
    world.stamp(&game, &["wit", "wit2"]);
    world.say(
        "wit3",
        "stamp",
        object! {"game" => game.id, "seen" => vec![early]},
    );
    assert!(settle(&mut world, &game, 0));
    let before = world.read(&game);
    let after = with_both(&world, &game, &story);
    for got in [&before, &after] {
        assert!(!got.halted && got.rounds[0].settle.is_some());
        assert!(broke(got).contains(&Broke::LateLock));
    }
    assert_eq!(before.rounds[0].settle, after.rounds[0].settle);
}

/// Ana saw the story in which most had the lock in time, opened her answer, and passed both on. An honest host counts
/// it. A host who works with the third witness and calls the round off is stopped.
#[test]
fn a_second_story_does_not_take_an_open_answer_back() {
    let mut world = World::new();
    let game = world.open("host", &three(relay()));
    let (sealed, story) = half_seen(&mut world, &game);
    world.now = window(&game, 0).drop;
    open_all(&mut world, &game, 0, &sealed);
    world.crowd.push(story);
    let lines = world.people["wit"].feed.len();
    world.stamp(&game, &["wit", "wit2"]);
    assert_eq!(world.people["wit"].feed.len(), lines + 1);
    assert!(settle(&mut world, &game, 0));
    let got = world.read(&game);
    assert!(got.faults.is_empty() && got.owed.len() == 1);
    let told = world.people["wit3"].last().clone();
    lie(&mut world, "settle", |page| {
        rewrite_upto(page, &told);
        set(page, "void", "lock");
        for name in ["scores", "paid"] {
            set(page, name, Vec::<Json>::new());
        }
        set(page, "record", 0);
    });
    let got = world.read(&game);
    assert_eq!((broke(&got), got.halted), (vec![Broke::TooSoon], true));
}

/// Whatever a reader lacks, it never blames anybody, and what it accepts is what everybody accepts.
#[test]
fn a_reader_who_lacks_lines_blames_nobody() {
    for setup in [three(sweep()), three(relay()), three(field())] {
        let mut world = World::new();
        let game = world.open("host", &setup);
        if game.dealt() {
            for n in 0..2 {
                sweep_round(&mut world, &game, n, ALL, &[("ana", 2), ("ben", 9)]);
            }
            settle(&mut world, &game, 1);
        } else {
            if game.drawn() {
                world.pledge(&game, &THREE);
            }
            relay_round(&mut world, &game, 0, ALL, &[("ana", 4), ("ben", 7)]);
            relay_round(&mut world, &game, 1, ALL, &[("ana", 9)]);
        }
        let whole = world.read(&game);
        assert!(whole.faults.is_empty() && whole.needs.is_empty() && !whole.owed.is_empty());
        let mut seen = BTreeSet::new();
        for (name, person) in &world.people {
            for cut in 0..person.feed.len() {
                let short = person.feed[..cut].iter();
                let others = world.people.iter().filter(|(other, _)| *other != name);
                let lines = short.chain(others.flat_map(|(_, other)| &other.feed));
                let got = replay(&gather(game.clone(), lines, &world.split), &world);
                assert!(
                    got.faults.is_empty(),
                    "{name} up to {cut}: {:?}",
                    got.faults
                );
                assert!(!got.halted);
                for (mine, all) in got.rounds.iter().zip(&whole.rounds) {
                    assert_eq!(mine.first, all.first);
                    assert!(mine.settle.is_none() || mine.settle == all.settle);
                }
                seen.insert(got.needs.len());
            }
        }
        assert_eq!(seen, BTreeSet::from([0, 1]));
    }
}

/// The host quotes one honest and one dishonest witness, and says it never heard of Ana. The other honest one tells.
#[test]
fn an_honest_player_is_counted_or_the_host_is_stopped() {
    let mut world = World::new();
    let game = world.open("host", &three(relay()));
    relay_round(&mut world, &game, 0, ALL, &[("ana", 8)]);
    let opened = world.facts(&game).opened[&0].values().next().unwrap()[0]
        .mark
        .id;
    let wit = Json::from(world.id("wit"));
    lie(&mut world, "settle", |page| {
        let upto = page.get("upto").and_then(Json::as_array).unwrap();
        let others = upto.iter().filter(|row| row.as_array().unwrap()[0] != wit);
        let others: Vec<Json> = others.cloned().collect();
        set(page, "upto", others);
        for name in ["scores", "paid"] {
            set(page, name, Vec::<Json>::new());
        }
        set(page, "record", 0);
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.halted && got.faults[0].lines.contains(&opened));
}

/// Work is dealt although most witnesses have not been heard, and in one case the third says there is a line that the
/// host does not have. That is allowed, and costs the host only a mark.
#[test]
fn a_host_that_deals_while_witnesses_sleep_is_not_stopped() {
    for awake in [&[][..], &["wit3"]] {
        let mut world = World::new();
        let game = world.open("host", &three(sweep()));
        world.now = 1_990;
        ask(&mut world, &game, 0, &[("ana", 1), ("eve", 1)]);
        let hidden = world.person("eve").feed.pop().unwrap();
        world.stamp(&game, &["host"]);
        world.person("eve").feed.push(hidden.clone());
        world.stamp(&game, awake);
        world.stamp(&game, &["wit", "wit2"]);
        let slow = ["wit", "wit2"].map(|name| world.person(name).feed.pop().unwrap());
        world.person("eve").feed.pop();
        world.now = 2_004;
        assert!(world.host(&game, "host").is_empty());
        world.now = 2_005;
        assert_eq!(world.host(&game, "host"), ["deal 0"]);
        world.person("eve").feed.push(hidden);
        for (name, line) in ["wit", "wit2"].into_iter().zip(slow) {
            world.person(name).feed.push(line);
        }
        let got = world.read(&game);
        assert!(!got.halted);
        assert_eq!(broke(&got), [Broke::Unheard]);
        let First::Deal(page) = &got.rounds[0].first else {
            unreachable!()
        };
        assert_eq!(page.asks.len(), 1);
    }
}

/// Ana opens under a lock that most witnesses saw in time. The host works with the third witness and quotes an honest
/// one from before it stamped the lock, so that the lock looks unclear and the round void. It tries that in the first
/// round, and in the second after a real one.
#[test]
fn a_host_cannot_call_a_round_off_after_an_answer_is_open() {
    for setup in [three(relay()), three(field()), three(duel())] {
        for bad in 0..2 {
            let mut world = World::new();
            let game = world.open("host", &setup);
            if game.drawn() {
                world.pledge(&game, &THREE);
            }
            if bad == 1 {
                relay_round(&mut world, &game, 0, ALL, &[("ben", 0)]);
            }
            relay_round(&mut world, &game, bad, ALL, &[("ana", 1)]);
            let paid = world.read(&game);
            assert!(paid.faults.is_empty() && !paid.owed.is_empty());
            let lock = paid.rounds.last().unwrap().first_line;
            let shows = |line: &Entry| {
                let seen = line.body.get("seen").and_then(Json::as_array);
                seen.is_some_and(|seen| seen.contains(&lock.into()))
            };
            // The third witness says it never saw the lock.
            world.person("wit3").feed.retain(|line| !shows(line));
            let at = world.people["wit2"].feed.iter().position(shows).unwrap();
            let old = world.people["wit2"].feed[at - 1].clone();
            lie(&mut world, "settle", |page| {
                rewrite_upto(page, &old);
                set(page, "void", "lock");
                set(page, "seed", Json::Null);
                for name in ["drops", "struck", "scores", "paid", "missed"] {
                    set(page, name, Vec::<Json>::new());
                }
                set(page, "record", 0);
            });
            let got = world.read(&game);
            assert_eq!(
                broke(&got),
                [Broke::TooSoon],
                "{:?} in round {bad}",
                game.play
            );
            assert!(got.halted && got.owed.is_empty());
        }
    }
}
