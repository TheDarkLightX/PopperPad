//! What a second round of reviewers acted out against the rules. Each test fails if the attack works again.

mod common;

use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::host::{seat_from, MOST_PROOFS};
use popperpad_commons::pages::{First, Settle, Void};
use popperpad_commons::replay::{Broke, Game, Need};
use popperpad_commons::rounds::{commitment, window, Seating, Step, SEAT};
use popperpad_commons::terms::{Clock, Terms};
use popperpad_commons::{moves, object, Entry, Json, Key, Ref};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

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

fn vouch(world: &mut World, a: &str, b: &str) {
    for (by, guest) in [(a, b), (b, a)] {
        let guest = world.id(guest);
        world.say(by, "vouch", object! {"key" => guest});
    }
}

fn settle(world: &mut World, game: &Terms, n: u64) {
    world.now = window(game, n).due;
    world.check_in(game, &THREE);
    world.host(game, "host");
}

fn meet(world: &mut World, game: &Terms) {
    let facts = world.facts(game);
    world.invited = moves::invitations(&facts, &world.read(game).history);
}

/// The host rests its lock on a line of a witness. A reader lacks what that witness wrote before, so it cannot tell why
/// the page looks as it does. It asks, and blames nobody. If only something is missing that does not matter for the page,
/// it is accepted. Otherwise a witness with a long second diary could stop everybody from reading the game.
#[test]
fn a_reader_who_lacks_what_a_witness_wrote_blames_nobody() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    world.now = window(&game, 0).start + 5;
    seal(&mut world, &game, 0, &[("ana", 1)]);
    world.stamp(&game, &["wit"]);
    let stamp = world.people["wit"].last().id;
    world.now = window(&game, 0).close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    assert_eq!(world.read(&game).rounds.len(), 1);
    let last = world.people["wit"].last().id;
    assert_ne!(stamp, last);
    // This reader has the last line and not the stamp.
    let feed = &mut world.person("wit").feed;
    let at = feed.iter().position(|line| line.id == stamp);
    let at = at.expect("the stamp");
    let hidden = feed.remove(at);
    assert_eq!(broke(&world.read(&game)), [Broke::WrongStart]);
    world.gaps.insert(last, stamp);
    let got = world.read(&game);
    assert!(got.rounds.is_empty() && !got.halted && got.faults.is_empty());
    assert_eq!(got.needs, [Need::Line(stamp)]);
    world.person("wit").feed.insert(at, hidden);
    world.gaps.insert(last, Ref([7; 32]));
    let got = world.read(&game);
    assert_eq!((got.rounds.len(), got.needs), (1, vec![]));
}

/// Ways in which a host can keep others from working its page out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Excuse {
    Nothing,
    /// The page names a line that nobody else has.
    Line,
    /// It rests on a line of a witness that nobody else has.
    Witness,
    /// It counts an answer of a friend, and nobody else gets its bytes.
    Bytes,
}

const EXCUSES: [Excuse; 4] = [
    Excuse::Nothing,
    Excuse::Line,
    Excuse::Witness,
    Excuse::Bytes,
];

/// Change the last settlement or first page, and then hide something.
fn hide(
    world: &mut World,
    game: &Terms,
    kind: &str,
    excuse: Excuse,
    lie_about: impl FnOnce(&mut Json),
) {
    let nobody = Ref([9; 32]);
    let (wit3, ben) = (world.id("wit3"), world.id("ben"));
    lie(world, kind, |page| {
        lie_about(page);
        match excuse {
            Excuse::Line if kind == "settle" => set(page, "missing", vec![Json::from(nobody)]),
            Excuse::Line => {
                let bond = vec![fake(1).into(), fake(2).into(), nobody.into(), nobody.into()];
                set(page, "invites", vec![Json::Array(bond)]);
            }
            Excuse::Witness => {
                let rows = page.get("upto").and_then(Json::as_array).expect("rows");
                let theirs = |row: &Json| row.as_array().expect("a row")[0] == Json::from(wit3);
                assert_eq!(rows.iter().filter(|row| theirs(row)).count(), 1);
                let row = |row: &Json| match theirs(row) {
                    true => Json::Array(vec![wit3.into(), 90_u64.into(), nobody.into()]),
                    false => row.clone(),
                };
                let rows: Vec<Json> = rows.iter().map(row).collect();
                set(page, "upto", rows);
            }
            Excuse::Nothing | Excuse::Bytes => {}
        }
    });
    if excuse == Excuse::Bytes {
        let facts = world.facts(game);
        let open = facts
            .opened
            .values()
            .flat_map(|rows| rows.values().flatten());
        let open = open.map(|said| (said.mark.by, said.what.answer));
        let done = facts
            .results
            .values()
            .flat_map(|rows| rows.values().flatten());
        let done = done.map(|said| (said.mark.by, said.what));
        let theirs: Vec<Ref> = open
            .chain(done)
            .filter(|row| row.0 == ben)
            .map(|row| row.1)
            .collect();
        assert!(!theirs.is_empty());
        for name in theirs {
            world.blobs.remove(&name);
        }
    }
}

type Change = fn(&mut Settle, Key);

/// The host says something wrong about the answer of somebody, and names a line or bytes that nobody else ever gets to
/// see. What the lines that are here prove by themselves needs no such line. If the page is right as far as anybody can
/// tell, they wait and blame nobody.
#[test]
fn nothing_that_a_host_hides_excuses_what_is_wrong_on_its_page() {
    fn scored(page: &mut Settle) -> &mut popperpad_commons::pages::Scored {
        let Settle::Scored(page) = page else {
            unreachable!()
        };
        page
    }
    fn paid(page: &mut Settle) -> &mut popperpad_commons::pages::Paid {
        let Settle::Paid(page) = page else {
            unreachable!()
        };
        page
    }
    let sealed: [(&str, Change); 5] = [
        ("a right answer is wrong", |page, who| {
            let page = scored(page);
            let line = page
                .scores
                .iter()
                .find(|row| row.0 == who)
                .expect("a row")
                .3;
            page.scores.retain(|row| row.0 != who);
            page.missed.push((who, line));
        }),
        ("it is worth less", |page, who| {
            let mut rows = scored(page).scores.iter_mut();
            rows.find(|row| row.0 == who).expect("a row").2 -= 1;
        }),
        ("it never came", |page, who| {
            scored(page).scores.retain(|row| row.0 != who)
        }),
        ("the list was late", |page, _| {
            let page = scored(page);
            page.void = Some(Void::Lock);
            (page.scores, page.paid) = (vec![], vec![]);
        }),
        ("a value never came", |page, _| {
            let page = scored(page);
            page.drops.pop().expect("a value");
        }),
    ];
    let dealt: [(&str, Change); 4] = [
        ("right work is wrong", |page, who| {
            let page = paid(page);
            let line = page
                .results
                .iter()
                .find(|row| row.0 == who)
                .expect("a row")
                .2;
            page.results.retain(|row| row.0 != who);
            page.missed.push((who, line));
        }),
        ("it is worth less", |page, who| {
            let mut rows = paid(page).results.iter_mut();
            rows.find(|row| row.0 == who).expect("a row").3 -= 1;
        }),
        ("somebody else did it", |page, who| {
            let mut rows = paid(page).results.iter_mut();
            rows.find(|row| row.0 == who).expect("a row").0 = fake(1);
        }),
        ("it never came", |page, who| {
            paid(page).results.retain(|row| row.0 != who)
        }),
    ];
    let games = [
        (relay(), &sealed[..4]),
        (field(), &sealed[..]),
        (sweep(), &dealt[..]),
    ];
    for (setup, lies) in games {
        let mut world = World::new();
        let game = world.open("host", &three(setup));
        let players = [("ana", 5), ("ben", 6)];
        if game.dealt() {
            sweep_round(&mut world, &game, 0, ALL, &players);
            settle(&mut world, &game, 0);
        } else {
            if game.drawn() {
                world.pledge(&game, &THREE);
            }
            relay_round(&mut world, &game, 0, ALL, &players);
        }
        let ana = world.id("ana");
        let (feed, blobs) = (world.person("host").feed.clone(), world.blobs.clone());
        assert!(broke(&world.read(&game)).is_empty());
        for excuse in EXCUSES {
            hide(&mut world, &game, "settle", excuse, |_| {});
            let got = world.read(&game);
            assert_eq!((broke(&got), got.halted), (vec![], false), "{excuse:?}");
            let waits = !got.needs.is_empty()
                || got.rounds.iter().any(|round| !round.waiting_for.is_empty());
            assert_eq!(waits, excuse != Excuse::Nothing, "{excuse:?}");
            for (what, change) in lies {
                (world.person("host").feed, world.blobs) = (feed.clone(), blobs.clone());
                hide(&mut world, &game, "settle", excuse, |page| {
                    let mut told = Settle::read(page).expect("a page");
                    change(&mut told, ana);
                    *page = told.json();
                });
                let got = world.read(&game);
                let fault = broke(&got);
                let caught = matches!(fault[..], [Broke::WrongSettlement | Broke::LeftOut]);
                assert!(caught && got.halted, "{what}, {excuse:?}: {fault:?}");
            }
            (world.person("host").feed, world.blobs) = (feed.clone(), blobs.clone());
        }
    }
}

/// The host pays the wrong sum. All lines that its page names are here, and only one before them is missing, in the diary of
/// a witness. That has nothing to do with the sum, so it excuses nothing.
#[test]
fn a_gap_in_a_diary_excuses_no_wrong_sum() {
    for lies in [false, true] {
        let mut world = World::new();
        let game = world.open("host", &three(relay()));
        relay_round(&mut world, &game, 0, ALL, &[("ana", 5), ("ben", 6)]);
        let last = world.people["wit3"].last().id;
        world.gaps.insert(last, Ref([7; 32]));
        lie(&mut world, "settle", |page| {
            let mut told = Settle::read(page).expect("a page");
            let Settle::Scored(sums) = &mut told else {
                unreachable!()
            };
            assert!(sums.upto.values().any(|(_, line)| *line == last));
            sums.paid[0].1 -= u64::from(lies);
            *page = told.json();
        });
        let got = world.read(&game);
        let fault = if lies {
            vec![Broke::WrongSettlement]
        } else {
            vec![]
        };
        assert_eq!((broke(&got), got.needs), (fault, vec![]));
    }
}

/// The host leaves somebody off the list of a round although there was room, and hides something.
#[test]
fn nothing_that_a_host_hides_excuses_a_name_that_is_missing() {
    for setup in [sweep(), relay()] {
        for excuse in &EXCUSES[..3] {
            for lies in [false, true] {
                let mut world = World::new();
                let game = world.open("host", &three(setup.clone()));
                let (kind, rows, first) = match game.dealt() {
                    true => ("deal", "asks", "deal 0"),
                    false => ("lock", "seals", "lock 0"),
                };
                let span = window(&game, 0);
                world.now = span.close - 5;
                if game.dealt() {
                    ask(&mut world, &game, 0, &[("ana", 1), ("ben", 1)]);
                } else {
                    seal(&mut world, &game, 0, &[("ana", 5), ("ben", 6)]);
                }
                world.stamp(&game, &["host"]);
                world.stamp(&game, &THREE);
                world.now = span.close;
                world.check_in(&game, &THREE);
                assert_eq!(world.host(&game, "host"), [first]);
                let ana = Json::from(world.id("ana"));
                hide(&mut world, &game, kind, *excuse, |page| {
                    let named = page.get(rows).and_then(Json::as_array).expect("rows");
                    let hers = |row: &&Json| row.as_array().expect("a row")[0] == ana;
                    let others: Vec<Json> =
                        named.iter().filter(|row| !hers(row)).cloned().collect();
                    assert_eq!(others.len(), 1);
                    if lies {
                        set(page, rows, others);
                    }
                });
                let got = world.read(&game);
                let fault = if lies { vec![Broke::LeftOut] } else { vec![] };
                assert_eq!(
                    (broke(&got), got.halted),
                    (fault, lies),
                    "{kind}, {excuse:?}"
                );
                let waits = !lies && *excuse != Excuse::Nothing;
                assert_eq!(!got.needs.is_empty(), waits, "{kind}, {excuse:?}");
            }
        }
    }
}

/// More people are on the list than fit on one seat, and nobody can tell what seats they have, because the page names an
/// invitation that is not here. Then there may have been no room for one more, and nobody is blamed.
#[test]
fn a_long_list_with_something_missing_blames_nobody() {
    for count in [7, 8] {
        let mut world = World::new();
        let game = world.open("host", &three(relay()));
        let span = window(&game, 0);
        world.now = span.close - 5;
        let names: Vec<String> = (0..count).map(|n| format!("p{n}")).collect();
        let mut wanted: Vec<(&str, u64)> = names.iter().map(|name| (&**name, 1)).collect();
        wanted.push(("ana", 5));
        seal(&mut world, &game, 0, &wanted);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.close;
        world.check_in(&game, &THREE);
        assert_eq!(world.host(&game, "host"), ["lock 0"]);
        let ana = Json::from(world.id("ana"));
        hide(&mut world, &game, "lock", Excuse::Line, |page| {
            let mut rows = page
                .get("seals")
                .and_then(Json::as_array)
                .expect("rows")
                .to_vec();
            rows.retain(|row| row.as_array().expect("a row")[0] != ana);
            assert_eq!(rows.len(), count);
            set(page, "seals", rows);
        });
        let got = world.read(&game);
        let sure = count < 8;
        assert_eq!(
            broke(&got),
            if sure { vec![Broke::LeftOut] } else { vec![] }
        );
        assert_eq!(got.needs.is_empty(), sure);
    }
}

/// The list of a round came too late, so the round is played again with the same answers. Carol seals one in between and
/// is not on the new list. That is right, also for somebody who lacks a line that the page rests on.
#[test]
fn a_round_that_is_played_again_takes_nobody_new() {
    let mut world = World::new();
    let game = world.open("host", &three(relay()));
    let cast = Cast {
        hide_lock: true,
        ..ALL
    };
    relay_round(&mut world, &game, 0, cast, &[("ana", 5)]);
    let span = window(&game, 1);
    world.now = span.start + 5;
    seal(&mut world, &game, 1, &[("carol", 6)]);
    // No honest program confirms that line, but somebody may.
    let hers = world.people["carol"].last().id;
    for name in ["wit", "wit2"] {
        world.say(
            name,
            "stamp",
            object! {"game" => game.id, "seen" => vec![hers]},
        );
    }
    world.now = span.close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 1"]);
    assert_eq!(broke(&world.read(&game)), [Broke::LateLock]);
    hide(&mut world, &game, "lock", Excuse::Witness, |_| {});
    let got = world.read(&game);
    assert_eq!((broke(&got), got.halted), (vec![Broke::LateLock], false));
    assert_eq!(got.needs.len(), 1);
}

/// The same trick as below with a value for a draw. The second witness showed its value in time and never reached the host,
/// and the third one tells the host that it saw nothing and others that it did.
#[test]
fn two_stories_about_a_value_blame_no_honest_host() {
    let mut world = World::new();
    let game = world.open("host", &three(field()));
    world.pledge(&game, &THREE);
    let span = window(&game, 0);
    world.now = span.start + 5;
    seal(&mut world, &game, 0, &[("ana", 5)]);
    world.stamp(&game, &["host"]);
    world.stamp(&game, &THREE);
    world.now = span.close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    world.stamp(&game, &THREE);
    world.drop(&game, &["wit", "wit3"]);
    world.stamp(&game, &["wit", "wit3"]);
    let before = world.person("wit3").feed.len();
    world.now = span.due;
    world.check_in(&game, &["wit", "wit3"]);
    assert_eq!(world.host(&game, "host"), ["settle 0"]);
    let Settle::Scored(page) = world.settlement(&game, 0) else {
        unreachable!()
    };
    assert_eq!(page.struck, [world.id("wit2")]);
    let told = world.person("wit3").feed.split_off(before);
    assert_eq!(told.len(), 1);
    // What the others know.
    world.now = span.drop - 5;
    world.drop(&game, &["wit2"]);
    let value = world.people["wit2"].last();
    assert_eq!(value.kind, "drop");
    let seen = object! {"game" => game.id, "seen" => vec![value.id]};
    world.say("wit3", "stamp", seen);
    let got = world.read(&game);
    assert_eq!((broke(&got), got.halted), (vec![], false));
    assert_eq!(got.needs, [Need::Line(told[0].id)]);
}

/// A witness tells the host that it saw nothing, and shows others that it confirmed an answer in time. The one honest
/// witness who has the answer never reached the host. Whoever lacks the line that the page names cannot tell that there
/// are two stories, and does not blame the host.
#[test]
fn two_stories_of_a_witness_blame_no_honest_host() {
    for near in [false, true] {
        let mut world = World::new();
        let game = world.open("host", &three(relay()));
        let span = window(&game, 0);
        world.now = span.start + 5;
        let sealed = seal(&mut world, &game, 0, &[("ana", 5)]);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.close;
        world.check_in(&game, &THREE);
        assert_eq!(world.host(&game, "host"), ["lock 0"]);
        world.stamp(&game, &THREE);
        let (before, wit2) = (
            world.person("wit3").feed.len(),
            world.person("wit2").feed.len(),
        );
        // The first witness and the liar check in, and the host settles by what they say.
        world.now = span.due;
        world.check_in(&game, &["wit", "wit3"]);
        assert_eq!(world.host(&game, "host"), ["settle 0"]);
        let told = world.person("wit3").feed.split_off(before);
        assert!(told.len() == 1 && world.person("wit2").feed.len() == wit2);
        // What the others know: she opened it in time, and two witnesses say so.
        world.now = span.drop + 1;
        open_all(&mut world, &game, 0, &sealed);
        for name in ["wit2", "wit3"] {
            let hers = world.people["ana"].last().id;
            let seen = object! {"game" => game.id, "seen" => vec![hers]};
            world.say(name, "stamp", seen);
        }
        world.now = span.due;
        let last = told[0].id;
        if near {
            // The line that the page names is here, and those before it are not.
            world.crowd.extend(told.iter().cloned().map(|line| Entry {
                seq: line.seq + 2,
                ..line
            }));
            let far = &mut world.person("host").feed;
            assert_eq!(far.last().expect("a page").kind, "settle");
            lie(&mut world, "settle", |page| {
                let line = Entry {
                    seq: told[0].seq + 2,
                    ..told[0].clone()
                };
                rewrite_upto(page, &line);
            });
            world.gaps.insert(last, Ref([7; 32]));
        }
        let got = world.read(&game);
        assert_eq!((broke(&got), got.halted), (vec![], false), "{near}");
        if !near {
            assert_eq!(got.needs, [Need::Line(last)]);
        }
    }
}

/// Ana has a seat and asks for work. The host shows the deal when a good part of the time is over, and she brings nothing
/// back. The host has to say itself that this was late, and then her seat does not rest. If it was shown in time, it does.
#[test]
fn work_that_was_shown_late_costs_nobody_a_seat() {
    for late in [false, true] {
        let mut world = World::new();
        let reward = object! {"unit" => "credits", "rate" => 1, "budget" => 12};
        let game = world.open(
            "host",
            &three(Setup {
                reward,
                bar: 3,
                ..sweep()
            }),
        );
        sweep_round(&mut world, &game, 0, ALL, &[("ana", 1)]);
        settle(&mut world, &game, 0);
        let (ana, span) = (world.id("ana"), window(&game, 2));
        world.now = span.start - 10;
        ask(&mut world, &game, 2, &[("ana", 4)]);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.start;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        world.now = if late { span.shown + 1 } else { span.start + 1 };
        world.stamp(&game, &THREE);
        settle(&mut world, &game, 2);
        let got = world.read(&game);
        let Some(Settle::Paid(page)) = &got.rounds[2].settle else {
            unreachable!()
        };
        assert_eq!((page.late, page.results.len()), (late, 0));
        assert_eq!(got.history.resting.contains_key(&ana), !late);
        assert_eq!(
            broke(&got),
            if late { vec![Broke::LateDeal] } else { vec![] }
        );
    }
}

/// Eve earned eleven seats. In one case their holders ask and bring nothing. In the other a second key sits with each of
/// them and does the same. The seats rest either way, because they belong to those who earned them.
#[test]
fn a_seat_rests_whoever_does_the_asking() {
    let mut seen = Vec::new();
    for guests_ask in [false, true] {
        let mut world = World::new();
        let reward = object! {"unit" => "credits", "rate" => 1, "budget" => 12};
        let mut setup = three(Setup {
            reward,
            bar: 3,
            ..sweep()
        });
        setup.clock.rounds = 20;
        let game = world.open("host", &setup);
        let holders: Vec<String> = (0..11).map(|n| format!("eve{n}")).collect();
        let guests: Vec<String> = (0..11).map(|n| format!("guest{n}")).collect();
        let first = holders.iter().map(|name| (name.as_str(), 1));
        let wanted: Vec<(&str, u64)> = first.chain([("ana", 1)]).collect();
        sweep_round(&mut world, &game, 0, ALL, &wanted);
        settle(&mut world, &game, 0);
        for (a, b) in holders.iter().zip(&guests) {
            vouch(&mut world, a, b);
        }
        let askers = if guests_ask { &guests } else { &holders };
        let lazy: Vec<&str> = askers.iter().map(String::as_str).collect();
        let mut hers = Vec::new();
        for n in (2..18).step_by(2) {
            meet(&mut world, &game);
            let greedy = askers.iter().map(|name| (name.as_str(), 12));
            let wanted: Vec<(&str, u64)> = greedy.chain([("ana", 12)]).collect();
            let cast = Cast { lazy: &lazy, ..ALL };
            let dealt = sweep_round(&mut world, &game, n, cast, &wanted);
            hers.push(dealt.get("ana").map_or(0, Vec::len));
            settle(&mut world, &game, n);
        }
        assert!(world.read(&game).faults.is_empty());
        seen.push(hers);
    }
    assert_eq!(seen[0], seen[1]);
    // Every rest is twice as long as the one before. Without resting all eight nights would be spoilt.
    let good = seen[1].iter().filter(|patches| **patches >= 6).count();
    assert_eq!((seen[1][0], good), (1, 4), "{seen:?}");
}

/// Ana earned a seat. One night her computer sleeps after it asked. From then on 128 free keys ask in every round.
#[test]
fn one_missed_night_does_not_cost_a_seat() {
    let mut world = World::new();
    let mut setup = three(Setup {
        bar: 3,
        lobby: 2,
        ..sweep()
    });
    setup.clock.rounds = 14;
    let game = world.open("host", &setup);
    let mut hers = Vec::new();
    for n in (0..12).step_by(2) {
        let span = window(&game, n);
        world.now = span.asks_from;
        for who in (0..128).filter(|_| n >= 4).map(fake) {
            for i in 0..8_u64 {
                let body = object! {"game" => game.id, "round" => n, "units" => 1 + i};
                world.stranger(who, n * 8 + i, "ask", body);
            }
        }
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        let ana = world.id("ana");
        world.now = span.start - 10;
        ask(&mut world, &game, n, &[("ana", 2)]);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.start;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        world.stamp(&game, &THREE);
        let First::Deal(page) = world.first(&game, n) else {
            unreachable!()
        };
        let own = page.dealt.iter().find(|(who, _)| *who == ana);
        let own = own.map(|(_, shards)| shards.clone()).unwrap_or_default();
        hers.push(own.len());
        for shard in own.iter().filter(|_| n != 2) {
            let what = object! {"shard" => *shard, "score" => game.size};
            answer(&mut world, &game, n, "ana", *shard, &what);
        }
        world.stamp(&game, &THREE);
        settle(&mut world, &game, n);
    }
    assert!(world.read(&game).faults.is_empty());
    // She misses the second night and may be out for the third. After that she is back for good.
    assert_eq!((hers[0], hers[1]), (2, 2));
    assert_eq!(hers[3..], [2, 2, 2]);
}

/// Finn has a seat. Gast vouched for him long ago. When the honest host has published, Finn vouches back and writes an
/// old date. Nobody can know when that line was written, so it proves nothing.
#[test]
fn an_invitation_with_an_old_date_marks_nobody() {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    sweep_round(&mut world, &game, 0, ALL, &[("finn", 1), ("ana", 1)]);
    let (finn, gast) = (world.id("finn"), world.id("gast"));
    world.now = window(&game, 2).asks_from - 1;
    world.check_in(&game, &THREE);
    world.host(&game, "host");
    let old = world.now;
    world.say("gast", "vouch", object! {"key" => finn});
    meet(&mut world, &game);
    sweep_round(&mut world, &game, 2, ALL, &[("ana", 1), ("gast", 1)]);
    let now = std::mem::replace(&mut world.now, old);
    world.say("finn", "vouch", object! {"key" => gast});
    world.now = now;
    let got = world.read(&game);
    assert_eq!((broke(&got), got.rounds.len()), (vec![], 3));
}

/// The host's computer comes back just before players open. One honest witness sees the list in time and the other one a
/// moment too late. The third works with Eve and says that it saw everything. The host still goes on.
#[test]
fn one_lying_witness_does_not_hold_the_host_up() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    let span = window(&game, 0);
    world.now = span.start + 5;
    let sealed = seal(&mut world, &game, 0, &[("ana", 1), ("eve", 0)]);
    world.stamp(&game, &["host", "wit", "wit2"]);
    world.now = span.close;
    world.check_in(&game, &["wit", "wit2"]);
    world.now = span.drop - 1;
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    world.stamp(&game, &["wit"]);
    let (line, answer, salt) = sealed["eve"];
    let body = object! {"game" => game.id, "round" => 0, "seal" => line, "answer" => answer, "salt" => hex::encode(salt)};
    let open = world.say("eve", "open", body);
    let seen = object! {"game" => game.id, "seen" => vec![open]};
    world.say("wit3", "stamp", seen);
    let mut done = Vec::new();
    for now in (span.drop..span.due + 200).step_by(10) {
        world.now = now;
        world.stamp(&game, &["host", "wit", "wit2"]);
        world.check_in(&game, &["wit", "wit2"]);
        done.extend(world.host(&game, "host"));
    }
    assert!(done.contains(&"settle 0".to_owned()), "{done:?}");
    assert!(!world.read(&game).halted);
}

/// 128 made-up keys with eight lines each come first. The people who come after them still get in.
#[test]
fn many_lines_of_a_few_keys_shut_nobody_out() {
    let mut world = World::new();
    let game = world.open("host", &three(duel()));
    let answer = world.put(&object! {"score" => 0});
    let span = window(&game, 0);
    world.now = span.start;
    for who in (0..128).map(fake) {
        for i in 0..8_u8 {
            let commit = commitment(&game.id, 0, &who, &answer, &[i; 32]);
            let body = object! {"game" => game.id, "round" => 0, "commit" => commit};
            world.stranger(who, u64::from(i), "seal", body);
        }
    }
    world.stamp(&game, &["host"]);
    world.stamp(&game, &THREE);
    world.now = span.start + 1;
    let names: Vec<String> = (0..20).map(|i| format!("new{i}")).collect();
    let scores: Vec<(&str, u64)> = names.iter().map(|name| (name.as_str(), 0)).collect();
    seal(&mut world, &game, 0, &scores);
    world.stamp(&game, &["host"]);
    world.stamp(&game, &THREE);
    world.now = span.close;
    world.check_in(&game, &THREE);
    world.host(&game, "host");
    let First::Lock(page) = world.first(&game, 0) else {
        unreachable!()
    };
    let inside: BTreeSet<Key> = page.seals.iter().map(|(who, _)| *who).collect();
    assert_eq!(inside.len(), 148);
    assert!(names.iter().all(|name| inside.contains(&world.id(name))));
}

/// Most witnesses are honest and awake, and the host shows the first page of a round late. It settles as if it had last
/// heard one of them before that, and names the third, who works with it. The mark goes by all that readers have.
#[test]
fn an_old_line_of_a_witness_does_not_hide_a_late_page() {
    // Dealt: the deal is shown when 99 of 100 seconds are over.
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    let span = window(&game, 0);
    world.now = span.start - 10;
    ask(&mut world, &game, 0, &[("ana", 3), ("eve", 3)]);
    world.stamp(&game, &["host"]);
    world.stamp(&game, &THREE);
    let old: Entry = world.people["wit2"].last().clone();
    world.now = span.start;
    world.check_in(&game, &["wit", "wit2"]);
    world.host(&game, "host");
    let deal = world.person("host").feed.pop().expect("a deal");
    world.now = span.start + 99;
    world.person("host").feed.push(deal);
    world.stamp(&game, &["wit", "wit2"]);
    deliver(&mut world, &game, 0, &["ana"]);
    world.stamp(&game, &["host", "wit", "wit2"]);
    settle(&mut world, &game, 0);
    let ana = world.id("ana");
    // Nobody is held to work they were shown too late.
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LateDeal]);
    assert!(!got.history.rests(&ana, 1));
    lie(&mut world, "settle", |page| rewrite_upto(page, &old));
    assert_eq!(broke(&world.read(&game)), [Broke::LateDeal]);

    // Sealed: nobody but the accomplice sees the list in time.
    let mut world = World::new();
    let mut setup = three(duel());
    setup.clock.rounds = 1;
    let game = world.open("host", &setup);
    world.now = window(&game, 0).start + 5;
    seal(&mut world, &game, 0, &[("ana", 1)]);
    world.stamp(&game, &THREE);
    world.now = window(&game, 0).close;
    world.check_in(&game, &THREE);
    let old: Entry = world.people["wit2"].last().clone();
    world.host(&game, "host");
    world.stamp(&game, &["wit3"]);
    settle(&mut world, &game, 0);
    assert_eq!(broke(&world.read(&game)), [Broke::LateLock]);
    lie(&mut world, "settle", |page| rewrite_upto(page, &old));
    assert_eq!(broke(&world.read(&game)), [Broke::LateLock]);
}

/// 1,100 people have a seat by work for another host, and thirty came with a witness. A page has no room to name them all
/// as guests, so some take part as somebody new. Nobody marks the host for that.
#[test]
fn a_very_full_house_marks_nobody() {
    let names: Vec<String> = (0..30).map(|n| format!("ben{n}")).collect();
    let mut world = World::new();
    let other = world.open("other", &sweep());
    let game = world.open(
        "host",
        &three(Setup {
            honors: vec![other.host],
            ..duel()
        }),
    );
    for (i, name) in names.iter().enumerate() {
        vouch(&mut world, name, THREE[i % 3]);
    }
    let mut people: Vec<Key> = (0..1_100).map(fake).collect();
    people.sort_unstable();
    let row = |(i, who): (usize, &Key)| {
        let cells: Vec<Json> = vec![
            (*who).into(),
            (i as u64).into(),
            Ref([1; 32]).into(),
            3_u64.into(),
        ];
        Json::Array(cells)
    };
    let none = Vec::<Json>::new;
    let page = world.put(&object! {
        "game" => other.id, "round" => 0, "results" => people.iter().enumerate().map(row).collect::<Vec<_>>(),
        "missed" => none(), "missing" => none(), "paid" => none(), "late" => false, "upto" => none(),
    });
    let line = world.say(
        "other",
        "settle",
        object! {"game" => other.id, "round" => 0, "page" => page},
    );
    for who in &people {
        world.settlements.insert(*who, vec![line]);
    }
    world.now = window(&game, 0).start + 5;
    let answer = world.put(&object! {"score" => 0});
    for who in people {
        let commit = commitment(&game.id, 0, &who, &answer, &[1; 32]);
        let body = object! {"game" => game.id, "round" => 0, "commit" => commit};
        world.stranger(who, 0, "seal", body);
    }
    let scores: Vec<(&str, u64)> = names.iter().map(|name| (name.as_str(), 1)).collect();
    seal(&mut world, &game, 0, &scores);
    meet(&mut world, &game);
    // Everybody is confirmed. Stampers take 1,024 newcomers at a time, so this says it for them.
    let facts = world.facts(&game);
    let sealed = facts
        .lines
        .values()
        .filter(|mark| facts.sealed.contains_key(&mark.id));
    let lines: Vec<Ref> = sealed.map(|mark| mark.id).collect();
    for part in lines.chunks(200) {
        world.say(
            "host",
            "stamp",
            object! {"game" => game.id, "seen" => part.to_vec()},
        );
    }
    world.now = window(&game, 0).close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    let got = world.read(&game);
    assert_eq!((broke(&got), got.rounds.len()), (vec![], 1));
}

/// Rounds are short, and round 0 is due when round 2 begins. A liar confirms a result without its bytes. The host waits for
/// them with the settlement and deals the new work in time.
#[test]
fn a_missing_answer_does_not_hold_up_new_work() {
    let mut world = World::new();
    let mut setup = three(sweep());
    // The patience of the host is 5 here and 60 in the program, so 16 stands for rounds of about three minutes.
    (setup.clock.ask, setup.clock.work, setup.clock.open) = (16, 16, 16);
    let game = world.open("host", &setup);
    let mut dealt_at = None;
    for now in window(&game, 0).asks_from..window(&game, 2).due + 20 {
        world.now = now;
        for n in (0..3).filter(|n| now == window(&game, *n).asks_from) {
            ask(&mut world, &game, n, &[("ana", 1), ("eve", 1)]);
        }
        if now == window(&game, 0).start + 2 {
            let own = dealt(&world, &game, 0)["eve"][0];
            let body =
                object! {"game" => game.id, "round" => 0, "shard" => own, "answer" => Ref([9; 32])};
            let line = world.say("eve", "result", body);
            let seen = object! {"game" => game.id, "seen" => vec![line]};
            world.say("wit3", "stamp", seen);
        }
        world.stamp(&game, &["host"]);
        world.stamp(&game, &["wit", "wit2"]);
        world.check_in(&game, &["wit", "wit2"]);
        if world.host(&game, "host").contains(&"deal 2".to_owned()) {
            dealt_at = Some(now - window(&game, 2).start);
        }
    }
    assert_eq!(dealt_at, Some(0));
    let got = world.read(&game);
    assert!(got.rounds[0].settle.is_some());
    // One witness had the line and the host says it never got the answer. Nobody can tell whose fault that is, and the
    // game goes on. The deals were in time.
    assert_eq!(broke(&got), [Broke::Unheard]);
}

/// Five rounds with an honest host. The honest wit2 checks in at the first close and sleeps through the time in which the
/// deal is shown, and wit3, who works against the host, asks for work and brings nothing.
fn with_one_asleep() -> (World, Terms) {
    let mut world = World::new();
    let game = world.open("host", &three(sweep()));
    for n in 0..5 {
        let span = window(&game, n);
        world.now = world.now.max(span.start - 10);
        ask(&mut world, &game, n, &[("ana", 2), ("ben", 2), ("wit3", 2)]);
        world.stamp(&game, &["host"]);
        world.stamp(&game, &THREE);
        world.now = span.start;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        world.stamp(&game, if n > 0 { &THREE } else { &["wit"] });
        world.now = span.shown + 5;
        deliver(&mut world, &game, n, if n > 0 { &[] } else { &["wit3"] });
        world.stamp(&game, &["wit", "wit2"]);
        world.now = world
            .now
            .max(span.due.min(window(&game, n + 1).start.saturating_sub(1)));
    }
    for n in 0..5 {
        world.now = world.now.max(window(&game, n).due);
        world.check_in(&game, &THREE);
        world.host(&game, "host");
    }
    (world, game)
}

/// Long after the last round a witness signs one more line with an old number. Whatever it says and whatever date it
/// has, every round stays as it was settled, and nobody stops the honest host.
#[test]
fn what_a_witness_says_afterwards_changes_no_round() {
    let (mut world, game) = with_one_asleep();
    let before = world.read(&game);
    let Some(Settle::Paid(page)) = &before.rounds[0].settle else {
        unreachable!()
    };
    assert!(
        page.late,
        "two of three had not seen the first deal, although they were there"
    );
    assert_eq!((before.next_round(), before.halted), (5, false));
    let (eve, span) = (world.id("wit3"), window(&game, 0));
    let first = world.people["host"].feed.iter();
    let first: Vec<Ref> = first.map(|line| line.id).collect();
    for at in [
        span.asks_from,
        span.start,
        span.start + 1,
        span.shown,
        span.due,
        world.now + 10_000,
    ] {
        for seen in [vec![], first.clone()] {
            world.now = at;
            let body = object! {"game" => game.id, "seen" => seen};
            world.stranger(eve, 1, "stamp", body);
            let after = world.read(&game);
            assert_eq!(
                (&after.rounds, &after.owed, after.halted),
                (&before.rounds, &before.owed, false),
                "a line of {at}"
            );
            world.crowd.pop();
        }
    }
}

/// A page has room for only so many settlements, so the best ones count first. What does not fit does not help.
#[test]
fn a_seat_is_made_of_what_a_page_has_room_for() {
    let rows = |parts: u64, count: u64| (0..count).map(|n| (parts, n)).collect::<Vec<_>>();
    let count = |rows| seat_from(0, rows).map(|rows| rows.len());
    let most = MOST_PROOFS as u64;
    let least = SEAT.div_ceil(most);
    assert_eq!(count(rows(SEAT, 5)), Some(1));
    assert_eq!(count(rows(least, 1_000)), Some(MOST_PROOFS));
    assert_eq!(count(rows(least - 1, 1_000)), None);
    assert_eq!(count([rows(1, 1_000), rows(SEAT / 2, 2)].concat()), Some(2));
    assert_eq!(seat_from(SEAT, rows(1, 3)), Some(vec![]));
}

/// A small computer earns a tenth of a seat in every round of a frontier. After ten rounds it has a seat there, and in the
/// sealed games of everybody who counts that frontier.
#[test]
fn slow_work_earns_a_place_as_well() {
    let mut world = World::new();
    let mut setup = Setup { bar: 30, ..sweep() };
    setup.clock.rounds = 12;
    let other = world.open("other", &setup);
    let ana = world.id("ana");
    for n in 0..12 {
        let start = window(&other, n).start;
        world.now = start - 10;
        ask(&mut world, &other, n, &[("ana", 1)]);
        world.stamp(&other, &["other", "wit"]);
        for now in [start, start + 20] {
            world.now = now;
            world.check_in(&other, &["wit"]);
            world.host(&other, "other");
            world.stamp(&other, &["wit"]);
        }
        world.now = start + 40;
        deliver(&mut world, &other, n, &[]);
        world.stamp(&other, &["wit"]);
    }
    world.now = window(&other, 11).due;
    world.check_in(&other, &["wit"]);
    world.host(&other, "other");
    let history = world.read(&other).history;
    let seating = Seating::new(
        &other,
        &history,
        12,
        Default::default(),
        &Default::default(),
    );
    assert!(seating.own.contains(&ana));
    let facts = world.facts(&other);
    let settled = (0..12).map(|n| facts.host[&(Step::Settle, n)].mark.id);
    let settled: Vec<Ref> = settled.collect();
    let clock = Clock {
        opens: world.now + 100,
        ..relay().clock
    };
    let honors = vec![world.id("other")];
    let game = world.open(
        "host",
        &Setup {
            clock,
            honors,
            ..relay()
        },
    );
    world.settlements.insert(ana, settled);
    world.now = game.clock.opens + 5;
    seal(&mut world, &game, 0, &[("ana", 4)]);
    world.stamp(&game, &["host", "wit"]);
    world.now = window(&game, 0).close;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    let First::Lock(page) = world.first(&game, 0) else {
        unreachable!()
    };
    // Ten rounds make up the seat, and no more are named.
    let named: Vec<(Key, usize)> = page
        .basis
        .elsewhere
        .iter()
        .map(|(who, lines)| (*who, lines.len()))
        .collect();
    assert_eq!(named, [(ana, 10)]);
    assert!(world.read(&game).faults.is_empty());
}
