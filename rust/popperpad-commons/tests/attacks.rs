//! Attacks that worked once. Each was acted out by a reviewer, and each test fails if it works again.

mod common;
mod swaps;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::credit::{duties, State, Task};
use popperpad_commons::pages::{Deal, First, Paid, Settle};
use popperpad_commons::replay::{Broke, Game};
use popperpad_commons::rounds::{
    admitted, commitment, window, Counted, Elsewhere, History, Invited, Seating, Upto,
};
use popperpad_commons::seats::MOST_NEW;
use popperpad_commons::standing::{portrait, records, Deeds, Kind, Outcome, Reader};
use popperpad_commons::terms::Terms;
use popperpad_commons::{moves, object, plan, Entry, Json, Key, Ref};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const THREE: [&str; 3] = ["wit", "wit2", "wit3"];
const ALL: Cast<'static> = Cast {
    witnesses: &THREE,
    ..PLAIN
};

fn three(setup: Setup) -> Setup {
    Setup {
        witnesses: THREE.to_vec(),
        ..setup
    }
}

fn broke(game: &Game) -> Vec<Broke> {
    game.faults.iter().map(|fault| fault.what).collect()
}

/// A key that somebody made up.
fn fake(n: u64) -> Key {
    Key(Sha256::digest(n.to_be_bytes()).into())
}

fn crowd(world: &mut World, game: &Terms, keys: impl Iterator<Item = Key>, n: u64) {
    let answer = world.put(&object! {"score" => 0});
    for who in keys {
        let commit = commitment(&game.id, n, &who, &answer, &[1; 32]);
        let body = object! {"game" => game.id, "round" => n, "commit" => commit};
        world.stranger(who, 0, "seal", body);
    }
}

fn vouch(world: &mut World, a: &str, b: &str) {
    for (by, guest) in [(a, b), (b, a)] {
        let guest = world.id(guest);
        world.say(by, "vouch", object! {"key" => guest});
    }
}

/// Everybody confirms what they have, and the host locks the round.
fn lock(world: &mut World, game: &Terms, n: u64) -> BTreeSet<Key> {
    world.stamp(game, &["host"]);
    world.stamp(game, &THREE);
    world.now = window(game, n).close;
    world.check_in(game, &THREE);
    assert_eq!(world.host(game, "host"), [format!("lock {n}")]);
    let First::Lock(page) = world.first(game, n) else {
        unreachable!()
    };
    page.seals.into_iter().map(|(who, _)| who).collect()
}

// --- getting into a round -------------------------------------------------------------------------------------------

/// Eve tries thousands of keys for ones that are drawn before Ana, as well as she can before the round closes. She does
/// not know yet what the witnesses will write after the close, and that decides.
#[test]
fn nobody_can_make_up_keys_that_are_drawn_first() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    world.now = window(&game, 0).start + 5;
    world.check_in(&game, &THREE);
    let seats = |who: &[Key]| -> BTreeMap<Key, String> {
        who.iter().map(|who| (*who, "lobby".to_owned())).collect()
    };
    // What she would have to know is the last line of each witness. She has to do with those that are there.
    let guess: Upto = world.facts(&game).everything().upto;
    let before = |upto: &Upto, n: u64| {
        let mut rivals: Vec<Key> = (1 << 20..).take(MOST_NEW).map(fake).collect();
        rivals.push(fake(n));
        !admitted(&game, 0, &History::default(), &seats(&rivals), upto).contains(&fake(n))
    };
    // Whoever is not drawn in a full lobby under her guess is drawn all the same under what comes later.
    let losers: Vec<u64> = (0..200_000)
        .filter(|n| before(&guess, *n))
        .take(3)
        .collect();
    seal(&mut world, &game, 0, &[("ana", 1)]);
    let keys: Vec<Key> = (1 << 20..).take(MOST_NEW).map(fake).collect();
    crowd(&mut world, &game, keys.iter().copied(), 0);
    lock(&mut world, &game, 0);
    let later = world.first(&game, 0).basis().upto.clone();
    assert_ne!(later, guess);
    let still = losers.iter().filter(|n| before(&later, **n)).count();
    assert!(still < losers.len(), "the draw could be known before");
    assert!(
        world.read(&game).faults.is_empty(),
        "every reader draws alike"
    );
}

/// Ana knows one of the witnesses. A crowd of keys can take every place in the lobby, but not hers.
#[test]
fn whoever_knows_a_witness_has_a_place() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    let (ana, wit) = (world.id("ana"), world.id("wit"));
    vouch(&mut world, "ana", "wit");
    world.invited = [(ana, wit)].into();
    for n in 0..3 {
        world.now = window(&game, n).start + 5;
        seal(&mut world, &game, n, &[("ana", 0)]);
        crowd(&mut world, &game, (n * 1_000..).take(700).map(fake), n);
        let inside = lock(&mut world, &game, n);
        assert!(inside.contains(&ana) && inside.len() == 1 + MOST_NEW);
        world.now += 5;
        world.stamp(&game, &THREE);
        world.now = window(&game, n).due;
        world.check_in(&game, &THREE);
        assert_eq!(world.host(&game, "host"), [format!("settle {n}")]);
    }
    assert!(world.read(&game).faults.is_empty());
}

/// Ben came with Ana, who has a seat, and both said so before the round. A host who treats him as a stranger gets a mark
/// if there was room, and an honest host never does.
#[test]
fn an_invitation_is_not_passed_over_in_silence() {
    for honest in [true, false] {
        let mut world = World::new();
        let game = world.open("host", &three(Setup { bar: 6, ..sweep() }));
        sweep_round(&mut world, &game, 0, ALL, &[("ana", 2)]);
        world.now = window(&game, 0).due;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        vouch(&mut world, "ana", "ben");
        if honest {
            let facts = world.facts(&game);
            world.invited = moves::invitations(&facts, &world.read(&game).history);
        }
        // Whoever knows each other only since the requests began proves nothing about the host.
        world.now = window(&game, 2).asks_from + 1;
        vouch(&mut world, "ana", "late");
        sweep_round(
            &mut world,
            &game,
            2,
            ALL,
            &[("ana", 1), ("ben", 1), ("late", 1)],
        );
        let got = world.read(&game);
        assert!(!got.halted && got.rounds.len() == 3);
        let want: &[Broke] = if honest { &[] } else { &[Broke::Unheard] };
        assert_eq!(broke(&got), want);
        if let Some(fault) = got.faults.first() {
            let vouch = world.lines().find(|line| line.id == fault.lines[1]);
            assert_eq!(vouch.expect("the line it names").kind, "vouch");
        }
    }
}

// --- frontiers ------------------------------------------------------------------------------------------------------

/// The host works out the deal in time, tells only a friend, and publishes it with the old date when the time to work is
/// nearly over. Witnesses who were there say so. Those who slept say nothing against anybody.
#[test]
fn a_deal_that_is_shown_late_leaves_a_mark() {
    for (hidden_for, awake, marked) in [(99, true, true), (99, false, false), (0, true, false)] {
        let mut world = World::new();
        let game = world.open("host", &three(sweep()));
        let span = window(&game, 0);
        world.now = span.start - 10;
        ask(&mut world, &game, 0, &[("ana", 3), ("eve", 3)]);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.start;
        if awake {
            world.check_in(&game, &THREE);
        }
        world.now += 20 * u64::from(!awake);
        world.host(&game, "host");
        let deal = world.person("host").feed.pop().expect("a deal");
        assert_eq!(deal.kind, "deal");
        if hidden_for > 0 {
            world.now = span.start + hidden_for;
        }
        world.person("host").feed.push(deal);
        world.stamp(&game, &THREE);
        deliver(&mut world, &game, 0, &["ana"]);
        world.stamp(&game, &THREE);
        world.now = span.due;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        let got = world.read(&game);
        let want: &[Broke] = if marked { &[Broke::LateDeal] } else { &[] };
        assert_eq!(broke(&got), want, "hidden for {hidden_for}, awake {awake}");
        assert!(!got.halted && got.owed.contains_key(&world.id("eve")));
    }
}

/// A large computer earns seats under many keys. Then it only asks and never delivers, to keep work from Ana. Its seats
/// rest after one such round, and longer each time.
#[test]
fn a_seat_rests_when_its_work_does_not_come() {
    let mut world = World::new();
    let reward = object! {"unit" => "credits", "rate" => 1, "budget" => 12};
    let setup = Setup {
        reward,
        bar: 3,
        ..sweep()
    };
    let game = world.open("host", &setup);
    let ana = world.id("ana");
    let line =
        |who: &Key, n: u64| Ref(Sha256::digest([&who.0[..], &n.to_be_bytes()].concat()).into());
    let mut history = History::default();
    let giant: Vec<Key> = (0..11).map(fake).collect();
    history.earned = giant.iter().chain([&ana]).map(|who| (*who, 3)).collect();
    let mut hers = Vec::new();
    for n in 0..11 {
        let seating = Seating::new(&game, &history, n, Invited::new(), &Elsewhere::new());
        let everybody = giant.iter().chain([&ana]);
        let asks = everybody.map(|who| (*who, (12, line(who, n)))).collect();
        let deal: Deal = popperpad_commons::rounds::deal_page(&game, n, &asks, &history, &seating);
        history.dealt(&deal);
        let own = deal.dealt.iter().find(|(who, _)| *who == ana);
        let own = own.map(|(_, shards)| shards.clone()).unwrap_or_default();
        hers.push(own.len());
        let done = own.iter().map(|shard| Counted {
            who: ana,
            shard: *shard,
            line: line(&ana, 100 + shard),
            answer: line(&ana, n),
        });
        let paid = Paid {
            game: game.id,
            round: n,
            results: done.map(|row| (row.who, row.shard, row.line, 3)).collect(),
            missed: vec![],
            missing: vec![],
            paid: vec![],
            late: false,
            upto: Upto::default(),
        };
        history.settled(&First::Deal(deal), &Settle::Paid(paid), n + 1);
    }
    // One of twelve seats at first. While the eleven rest, they share the one place in the lobby.
    assert_eq!(hers, [1, 6, 1, 6, 6, 1, 6, 6, 6, 6, 1]);
    assert_eq!(history.resting.len(), giant.len());
}

/// Every shard is checked after the first round. Nobody asks, confirms or deals any more, and nobody is blamed for it.
#[test]
fn a_finished_frontier_falls_silent() {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            count: 2,
            ..sweep()
        },
    );
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2)]);
    world.now = window(&game, 1).close;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    finish(&mut world, &game, 0);
    let got = world.read(&game);
    assert!(got.finished(&game) && got.faults.is_empty());
    let count = world.lines().count();
    for n in 2..game.clock.rounds {
        world.now = window(&game, n).start - 5;
        let (facts, got) = (world.facts(&game), world.read(&game));
        assert!(plan::ask(&facts, &got, world.id("ana"), 1, world.now).is_none());
        world.now = window(&game, n).close;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
    }
    // The empty second round was dealt before anybody knew. The witness writes once more, and the host settles it.
    assert_eq!(world.lines().count() - count, 2);
    let got = world.read(&game);
    assert!(got.rounds.len() == 2 && got.next_round() == 2 && got.faults.is_empty());
}

// --- sealed games ---------------------------------------------------------------------------------------------------

/// `wit` is honest and always there. `wit2` is honest and sleeps until the round is over. `wit3` works with the host: it
/// confirms the list in time, so Ana opens her answer. Then the host calls the round off, as if it had not seen that.
#[test]
fn an_open_answer_is_not_passed_over_while_a_witness_sleeps() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    let span = window(&game, 0);
    world.now = span.start + 5;
    let sealed = seal(&mut world, &game, 0, &[("ana", 1)]);
    world.stamp(&game, &THREE);
    world.now = span.close;
    world.check_in(&game, &["wit", "wit3"]);
    let old: Entry = world.people["wit3"].last().clone();
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    world.now += 5;
    world.stamp(&game, &["wit", "wit3"]);
    world.now = span.drop;
    let (line, answer, salt) = sealed["ana"];
    let kept = |seal: &Ref| (*seal == line).then_some((answer, salt));
    let ana = world.id("ana");
    let due = plan::opening(
        &world.facts(&game),
        &world.read(&game),
        ana,
        world.now,
        kept,
    );
    world.publish("ana", due.expect("it is safe to open"));
    world.stamp(&game, &["wit"]);
    world.now = span.due;
    world.check_in(&game, &["wit", "wit2"]);
    // The honest page pays her.
    assert_eq!(world.host(&game, "host"), ["settle 0"]);
    assert_eq!(world.read(&game).owed, [(ana, 1_000)].into());
    lie(&mut world, "settle", |page| {
        rewrite_upto(page, &old);
        set(page, "void", "lock");
        for name in ["drops", "struck", "scores", "paid", "missed"] {
            set(page, name, Vec::<Json>::new());
        }
        set(page, "record", 0);
    });
    let got = world.read(&game);
    assert_eq!((broke(&got), got.halted), (vec![Broke::TooSoon], true));
    assert_eq!(got.faults[0].who, game.host);
}

// --- track records --------------------------------------------------------------------------------------------------

/// Ana asks anybody for help and Ben helps. The answer is public then, and a crowd hands it in again.
#[test]
fn a_copy_of_an_answer_makes_no_record() {
    let mut world = World::new();
    let anybody = swaps::Ask {
        to: None,
        price: 0,
        paid_with: None,
        within: 1_000,
    };
    let order = world.order("ana", anybody);
    world.now += 10;
    let line = world.reply("ben", order, Some(6));
    let answer = world.people["ben"].last().body.get("answer").cloned();
    let answer = answer.expect("an answer");
    world.now += 10;
    let copy = object! {"order" => order, "answer" => answer.clone(), "window" => Json::Null};
    world.say("copy", "deliver", copy);
    let thanks = object! {"order" => order, "line" => line, "answer" => answer};
    let kept = |world: &mut World, name: &str| {
        let deeds = Deeds::of([], &world.book());
        let (cleo, who) = (world.id("cleo"), world.id(name));
        let knows = BTreeSet::from([world.id("ana")]);
        let reader = Reader {
            me: cleo,
            knows: &knows,
        };
        let seen = portrait(&deeds, &BTreeMap::new(), who, &reader, world.now);
        seen.record.first().map_or(0, |row| row.kept)
    };
    assert_eq!((kept(&mut world, "ben"), kept(&mut world, "copy")), (0, 0));
    // Only the person who asked can say who helped, and only once.
    world.say("copy", "thanks", thanks.clone());
    assert_eq!(kept(&mut world, "ben"), 0);
    world.say("ana", "thanks", thanks);
    let other = world.people["copy"].feed[0].id;
    let again = object! {"order" => order, "line" => other, "answer" => world.people["copy"].feed[0].body.get("answer").cloned()};
    world.say("ana", "thanks", again);
    assert_eq!((kept(&mut world, "ben"), kept(&mut world, "copy")), (1, 0));
}

/// A program that was opened in the first round is handed in again by a crowd in the second. Ana may play hers again.
#[test]
fn a_copied_program_makes_no_record() {
    let mut world = World::new();
    let game = world.open("host", &three(field()));
    world.pledge(&game, &THREE);
    relay_round(&mut world, &game, 0, ALL, &[("ana", 8)]);
    let copies = [("copy1", 8), ("copy2", 8), ("ana", 8), ("ben", 7)];
    relay_round(&mut world, &game, 1, ALL, &copies);
    let deeds = Deeds::of(
        [(&world.facts(&game), &world.read(&game))],
        &Default::default(),
    );
    let knows = BTreeSet::from([game.host]);
    let reader = Reader {
        me: fake(1 << 40),
        knows: &knows,
    };
    let table = records(&deeds, &reader);
    let kept = |name: &str| {
        let row = table.get(&world.people[name].id);
        let row = row.and_then(|record| record.rows.get(&Kind::LevelField));
        row.map_or(0, |row| row.counts.kept)
    };
    assert_eq!(["ana", "ben", "copy1", "copy2"].map(kept), [2, 1, 0, 0]);
}

/// One proof under many new keys. They are paid like everybody else in the lobby, but it is no record for each of them,
/// and the card says how many had it.
#[test]
fn one_answer_under_many_keys_makes_no_record_for_each() {
    for (keys, counted) in [(3, 3), (30, 8)] {
        let mut world = World::new();
        let game = world.open("host", &three(duel()));
        let names: Vec<String> = (0..keys).map(|n| format!("eve{n}")).collect();
        let scores: Vec<(&str, u64)> = names.iter().map(|name| (name.as_str(), 1)).collect();
        relay_round(&mut world, &game, 0, ALL, &scores);
        let deeds = Deeds::of(
            [(&world.facts(&game), &world.read(&game))],
            &Default::default(),
        );
        let solved = deeds.deeds.iter().filter(|deed| deed.kind == Kind::BreakIt);
        assert_eq!(solved.count(), counted);
        assert_eq!(deeds.finds.len(), keys);
        let words = format!("{} other keys did the same", keys - 1);
        assert!(deeds.finds.iter().all(|find| find.text.contains(&words)));
    }
}

// --- kept files -----------------------------------------------------------------------------------------------------

/// Ana dates every question at the start of its window and sends it when the time to answer is over. Ben still has the
/// file and answers late. He is not paid for that window, but nobody can say that he lost the file.
#[test]
fn a_question_that_came_too_late_is_no_broken_promise() {
    for answers in [true, false] {
        let mut world = World::new();
        let times = 4;
        let kept = swaps::keep_file(&mut world, 3, times);
        kept.show(&mut world);
        let ben = world.id("ben");
        let mut late = 0;
        for now in kept.due..kept.due + (times + 1) * swaps::EVERY {
            let into = now - kept.due;
            if into > 0 && into % swaps::EVERY == 0 {
                world.now = now - swaps::EVERY;
                kept.ask(&mut world, into / swaps::EVERY - 1);
            }
            world.now = now;
            for duty in duties(&world.book(), ben, now) {
                assert_ne!(duty.task, Task::Answer, "the time was over already");
                if duty.task == Task::Late && answers {
                    let raw = kept.answer(
                        &duty.nonce.expect("a question"),
                        duty.window.expect("its window"),
                    );
                    kept.deliver(&mut world, duty.window, raw);
                    late += 1;
                }
            }
        }
        world.now += 2 * swaps::EVERY;
        world.note(&["ben"]);
        let book = world.book();
        let deal = &book.deals[&kept.order];
        assert_eq!((late, deal.paid()), (if answers { times } else { 0 }, 0));
        assert!(deal.windows.values().all(|state| *state == State::Missed));
        let deeds = Deeds::of([], &book).deeds;
        let mut blamed = deeds
            .iter()
            .filter(|deed| deed.by == ben && deed.outcome == Outcome::Missed);
        assert_eq!(blamed.next().is_none(), answers);
    }
}
