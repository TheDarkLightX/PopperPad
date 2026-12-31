//! Whole games, honest and not, judged by a reader who trusts nobody.

mod common;

use common::dice::Dice;
use common::games::*;
use common::world::{Setup, World};
use popperpad_commons::entry::{self, follows, told_two_stories, Draft};
use popperpad_commons::pages::{First, Settle, Void};
use popperpad_commons::replay::{replay, Broke, Game, Need};
use popperpad_commons::rounds::{
    commitment, deal_page, gather, window, Elsewhere, History, Invited, Seating, Step,
};
use popperpad_commons::terms::{Clock, Terms};
use popperpad_commons::{moves, object, plan, Json, Key, Ref};
use std::collections::{BTreeMap, BTreeSet};

const THREE: [&str; 3] = ["wit", "wit2", "wit3"];

fn broke(game: &Game) -> Vec<Broke> {
    game.faults.iter().map(|fault| fault.what).collect()
}

fn scored(game: &Game, n: usize) -> &popperpad_commons::pages::Scored {
    match &game.rounds[n].settle {
        Some(Settle::Scored(page)) => page,
        other => panic!("not a sealed settlement: {other:?}"),
    }
}

fn owed(world: &mut World, amounts: &[(&str, u64)]) -> BTreeMap<Key, u64> {
    amounts
        .iter()
        .map(|(name, amount)| (world.id(name), *amount))
        .collect()
}

#[test]
fn a_sweep_pays_the_same_for_every_checked_unit() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let dealt = sweep_round(
        &mut world,
        &game,
        0,
        PLAIN,
        &[("ana", 2), ("ben", 1), ("giant", 500)],
    );
    finish(&mut world, &game, 0);
    let got = world.read(&game);
    // All three are new and share the one lobby seat, so six shards go one at a time round the table.
    let counts: Vec<_> = dealt
        .iter()
        .map(|(name, shards)| (name.as_str(), shards.len()))
        .collect();
    assert_eq!(counts, [("ana", 2), ("ben", 1), ("giant", 3)]);
    assert_eq!(
        got.owed,
        owed(&mut world, &[("ana", 12), ("ben", 6), ("giant", 18)])
    );
    assert!(got.faults.is_empty());
    assert!(u128::from(got.owed.values().sum::<u64>()) <= game.most_paid());
}

#[test]
fn an_earned_seat_is_not_crowded_out() {
    let mut world = World::new();
    let game = world.open("host", &Setup { bar: 6, ..sweep() });
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2)]);
    finish(&mut world, &game, 0);
    let crowd: Vec<String> = (0..30).map(|i| format!("fake{i}")).collect();
    let mut wanted = vec![("ana", 3)];
    wanted.extend(crowd.iter().map(|name| (name.as_str(), 90)));
    // Round 1 was dealt to nobody while round 0 was settled.
    let dealt = sweep_round(&mut world, &game, 2, PLAIN, &wanted);
    assert_eq!(dealt["ana"].len(), 3);
    assert_eq!(dealt.values().map(Vec::len).sum::<usize>(), 6);
}

#[test]
fn unfinished_work_goes_out_again() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let lazy = Cast {
        lazy: &["ben"],
        ..PLAIN
    };
    let first = sweep_round(&mut world, &game, 0, lazy, &[("ana", 2), ("ben", 2)]);
    // Round 0 is not settled yet, so nothing is dealt twice.
    let second = sweep_round(&mut world, &game, 1, PLAIN, &[("ana", 2)]);
    assert!(second["ana"]
        .iter()
        .all(|shard| !first["ana"].contains(shard) && !first["ben"].contains(shard)));
    finish(&mut world, &game, 0);
    let third = sweep_round(&mut world, &game, 2, PLAIN, &[("ana", 4)]);
    assert!(first["ben"]
        .iter()
        .all(|shard| third["ana"].contains(shard)));
    assert!(world.read(&game).faults.is_empty());
}

#[test]
fn wrong_late_and_unasked_results_earn_nothing() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let lazy = Cast {
        lazy: &["ana", "ben"],
        ..PLAIN
    };
    let dealt = sweep_round(&mut world, &game, 0, lazy, &[("ana", 2), ("ben", 1)]);
    let (a, b, c) = (dealt["ana"][0], dealt["ana"][1], dealt["ben"][0]);
    let one = answer(
        &mut world,
        &game,
        0,
        "ana",
        a,
        &object! {"shard" => a, "score" => 3, "bad" => 1},
    );
    answer(
        &mut world,
        &game,
        0,
        "eve",
        b,
        &object! {"shard" => b, "score" => 3},
    );
    let two = answer(
        &mut world,
        &game,
        0,
        "ben",
        c,
        &object! {"shard" => c, "score" => 4},
    );
    world.stamp(&game, &["wit"]);
    world.now = window(&game, 0).due;
    answer(
        &mut world,
        &game,
        0,
        "ana",
        b,
        &object! {"shard" => b, "score" => 3},
    );
    world.stamp(&game, &["wit", "host"]);
    finish(&mut world, &game, 0);
    let got = world.read(&game);
    assert!(got.owed.is_empty() && got.faults.is_empty());
    let mut missed = vec![(world.id("ana"), one), (world.id("ben"), two)];
    missed.sort_unstable();
    assert_eq!(got.rounds[0].settle.as_ref().unwrap().missed(), missed);
}

#[test]
fn a_host_who_favours_a_friend_is_caught() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    world.now = 1_990;
    ask(&mut world, &game, 0, &[("ana", 6), ("friend", 1)]);
    world.stamp(&game, &["host"]);
    world.now = 2_000;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    let friend = Json::from(world.id("friend"));
    let line = lie(&mut world, "deal", |page| {
        let rows = page.get("dealt").and_then(Json::as_array).unwrap();
        let favoured: Vec<Json> = rows
            .iter()
            .map(|row| {
                let who = row.as_array().unwrap()[0].clone();
                let shard = u64::from(who == friend);
                Json::Array(vec![who, vec![shard].into()])
            })
            .collect();
        set(page, "dealt", favoured);
    });
    let got = world.read(&game);
    assert!(got.halted);
    assert_eq!(broke(&got), [Broke::WrongStart]);
    assert_eq!(
        (got.faults[0].who, &got.faults[0].lines),
        (game.host, &vec![line])
    );
}

#[test]
fn a_host_who_ignores_a_request_it_stamped_is_caught() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    world.now = 1_990;
    ask(&mut world, &game, 0, &[("ana", 1), ("ben", 1)]);
    world.stamp(&game, &["host"]);
    world.now = 2_000;
    world.check_in(&game, &["wit"]);
    let hidden = world.person("ben").feed.pop().unwrap();
    world.host(&game, "host");
    let ignored = hidden.id;
    world.person("ben").feed.push(hidden);
    let got = world.read(&game);
    assert!(got.halted && got.rounds.is_empty());
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.faults[0].lines.contains(&ignored));
}

/// The witnesses never got Ben's sealed answer, but the host has said itself that it did.
#[test]
fn a_host_who_ignores_a_sealed_answer_it_stamped_is_caught() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..relay()
        },
    );
    world.now = window(&game, 0).start;
    seal(&mut world, &game, 0, &[("ana", 5)]);
    world.stamp(&game, &THREE);
    seal(&mut world, &game, 0, &[("ben", 6)]);
    world.stamp(&game, &["host"]);
    world.now = window(&game, 0).close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    assert!(world.read(&game).faults.is_empty());
    let ben = Json::from(world.id("ben"));
    lie(&mut world, "lock", |page| {
        let mut rows = page.get("seals").and_then(Json::as_array).unwrap().to_vec();
        rows.retain(|row| row.as_array().unwrap()[0] != ben);
        assert_eq!(rows.len(), 1);
        set(page, "seals", rows);
    });
    assert_eq!(broke(&world.read(&game)), [Broke::LeftOut]);
    // Whatever else is missing here, that much is certain.
    for name in THREE {
        let last = world.people[name].last().id;
        world.gaps.insert(last, Ref([7; 32]));
    }
    assert_eq!(broke(&world.read(&game)), [Broke::LeftOut]);
}

/// The host counts a request, a result, a sealed answer or an opened one that nobody has confirmed.
#[test]
fn a_host_who_counts_an_unconfirmed_line_is_caught() {
    let wrong = [
        (sweep(), "ask", Broke::WrongStart),
        (sweep(), "result", Broke::WrongSettlement),
        (relay(), "seal", Broke::WrongStart),
        (relay(), "open", Broke::WrongSettlement),
    ];
    for (setup, kind, what) in wrong {
        let mut world = World::new();
        let game = world.open("host", &setup);
        if game.dealt() {
            sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 1), ("ben", 1)]);
            finish(&mut world, &game, 0);
        } else {
            relay_round(&mut world, &game, 0, PLAIN, &[("ana", 5), ("ben", 6)]);
        }
        assert!(world.read(&game).faults.is_empty());
        let line = world.people["ben"]
            .feed
            .iter()
            .find(|line| line.kind == kind);
        let line = Json::from(line.unwrap().id);
        for name in ["host", "wit"] {
            // As if they had never confirmed it.
            world.person(name).feed.retain(|entry| {
                let seen = entry.body.get("seen").and_then(Json::as_array);
                !seen.is_some_and(|seen| seen.contains(&line))
            });
        }
        assert_eq!(broke(&world.read(&game)), [what], "{kind}");
    }
}

/// Without witnesses only the date of a page tells whether the host waited for everybody.
#[test]
fn a_page_before_its_time_is_caught() {
    for kind in ["deal", "settle"] {
        let mut world = World::new();
        let witnesses = Vec::new();
        let game = world.open(
            "host",
            &Setup {
                witnesses,
                ..sweep()
            },
        );
        let alone = Cast {
            witnesses: &["host"],
            ..PLAIN
        };
        sweep_round(&mut world, &game, 0, alone, &[("ana", 2)]);
        finish(&mut world, &game, 0);
        let got = world.read(&game);
        assert!(got.faults.is_empty() && !got.owed.is_empty());
        let host = &mut world.person("host").feed;
        let at = host.iter().position(|line| line.kind == kind).unwrap();
        let body = host.split_off(at)[0].body.clone();
        let span = window(&game, 0);
        world.now = if kind == "deal" { span.close } else { span.due } - 1;
        world.say("host", kind, body);
        assert_eq!(broke(&world.read(&game)), [Broke::OutOfOrder]);
    }
}

/// Everybody has confirmed Ana's first sealed answer and her better one. The host locks the first.
#[test]
fn a_host_who_locks_an_older_answer_is_caught() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..relay()
        },
    );
    let span = window(&game, 0);
    world.now = span.start;
    let old = seal(&mut world, &game, 0, &[("ana", 4)])["ana"].0;
    world.stamp(&game, &THREE);
    world.now += 20;
    let new = seal(&mut world, &game, 0, &[("ana", 9)])["ana"].0;
    world.stamp(&game, &THREE);
    world.now = span.close;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["lock 0"]);
    assert!(world.read(&game).faults.is_empty());
    let ana = world.id("ana");
    lie(&mut world, "lock", |page| {
        set(page, "seals", vec![vec![Json::from(ana), old.into()]]);
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.halted && got.faults[0].lines.contains(&new));
}

/// Ana corrects a slip in time, and everybody confirms both. The host names the slip. Or it deals what she asked first.
#[test]
fn a_host_who_ignores_a_correction_is_caught() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..sweep()
        },
    );
    world.now = window(&game, 0).start - 10;
    let mut asked = Vec::new();
    for units in [1, 2] {
        ask(&mut world, &game, 0, &[("ana", units)]);
        asked.push(world.people["ana"].last().id);
        world.stamp(&game, &["host", "wit", "wit2", "wit3"]);
    }
    world.now = window(&game, 0).start;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["deal 0"]);
    let ana = world.id("ana");
    let honest = world.person("host").feed.clone();
    lie(&mut world, "deal", |page| {
        let row = vec![Json::from(ana), 1.into(), asked[0].into()];
        set(page, "asks", vec![row]);
        let row = vec![Json::from(ana), vec![vec![0, 1]].into()];
        set(page, "dealt", vec![row]);
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.faults[0].lines.contains(&asked[1]));

    world.person("host").feed = honest;
    let slip = object! {"shard" => 0, "bad" => 1};
    let slip = answer(&mut world, &game, 0, "ana", 0, &slip);
    world.stamp(&game, &THREE);
    let right = object! {"shard" => 0, "score" => 3};
    let right = answer(&mut world, &game, 0, "ana", 0, &right);
    world.stamp(&game, &THREE);
    world.now = window(&game, 0).due;
    world.check_in(&game, &THREE);
    world.host(&game, "host");
    let got = world.read(&game);
    assert!(got.faults.is_empty() && got.owed == owed(&mut world, &[("ana", 6)]));
    lie(&mut world, "settle", |page| {
        set(page, "results", Vec::<Json>::new());
        set(page, "paid", Vec::<Json>::new());
        set(page, "missed", vec![vec![Json::from(ana), slip.into()]]);
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.faults[0].lines.contains(&right));
}

/// One witness could be dishonest and say nothing about a line it has. So the host waits for most of them, and nobody
/// accepts a page that rests on fewer.
#[test]
fn a_page_rests_on_most_of_the_witnesses() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..relay()
        },
    );
    let span = window(&game, 0);
    world.now = span.start;
    let sealed = seal(&mut world, &game, 0, &[("ana", 5)]);
    world.stamp(&game, &THREE);
    for (moment, kind) in [(span.close, "lock"), (span.due, "settle")] {
        world.now = moment;
        world.check_in(&game, &["wit"]);
        assert!(world.host(&game, "host").is_empty());
        world.check_in(&game, &["wit2"]);
        assert_eq!(world.host(&game, "host"), [format!("{kind} 0")]);
        assert!(world.read(&game).faults.is_empty());
        let honest = world.person("host").feed.clone();
        let second = Json::from(world.id("wit2"));
        lie(&mut world, kind, |page| {
            let mut rows = page.get("upto").and_then(Json::as_array).unwrap().to_vec();
            rows.retain(|row| row.as_array().unwrap()[0] != second);
            set(page, "upto", rows);
        });
        assert_eq!(broke(&world.read(&game)), [Broke::TooSoon]);
        world.person("host").feed = honest;
        if kind == "lock" {
            world.stamp(&game, &THREE);
            world.now = span.drop;
            open_all(&mut world, &game, 0, &sealed);
            world.stamp(&game, &THREE);
        }
    }
}

#[test]
fn a_host_who_pays_the_wrong_amount_is_caught() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2)]);
    finish(&mut world, &game, 0);
    let ana = world.id("ana");
    lie(&mut world, "settle", |page| {
        set(page, "paid", vec![vec![Json::from(ana), 99.into()]])
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::WrongSettlement]);
    assert!(got.owed.is_empty());
}

#[test]
fn a_page_of_nonsense_is_a_fault_and_not_a_crash() {
    let nobody: Vec<u64> = Vec::new();
    let pages = [
        object! {},
        object! {"upto" => 5},
        object! {"upto" => vec![vec!["x"]], "invites" => Json::Null},
        object! {"asks" => vec![nobody.clone()], "upto" => nobody.clone(), "invites" => nobody.clone(), "elsewhere" => nobody},
    ];
    for junk in pages {
        let mut world = World::new();
        let game = world.open(
            "host",
            &Setup {
                witnesses: vec![],
                ..sweep()
            },
        );
        world.now = 2_000;
        let page = world.put(&junk);
        world.say(
            "host",
            "deal",
            object! {"game" => game.id, "round" => 0, "page" => page},
        );
        assert_eq!(broke(&world.read(&game)), [Broke::WrongStart]);
    }
}

// --- sealed --------------------------------------------------------------------------------------------------------

#[test]
fn a_relay_pays_for_the_rise_and_a_lead_only_once() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 4), ("lab", 7)]);
    // The lab's method is public now, so nobody is paid for it again.
    relay_round(&mut world, &game, 1, PLAIN, &[("ana", 7), ("lab", 7)]);
    relay_round(&mut world, &game, 2, PLAIN, &[("ana", 9), ("lab", 7)]);
    let got = world.read(&game);
    assert_eq!(got.owed, owed(&mut world, &[("ana", 200), ("lab", 700)]));
    assert_eq!(got.history.record, Some(9));
    assert!(got.faults.is_empty());
}

#[test]
fn a_duel_pays_the_first_valid_proof_and_nobody_after_it() {
    let mut world = World::new();
    let game = world.open("host", &duel());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 0)]);
    relay_round(&mut world, &game, 1, PLAIN, &[("ben", 1), ("ana", 1)]);
    // Nothing is left to win, so nobody seals, confirms or locks any more.
    let got = world.read(&game);
    assert!(got.finished(&game));
    world.now = window(&game, 2).start + 5;
    assert!(plan::sealing(&world.facts(&game), &got, world.id("eve"), world.now).is_none());
    seal(&mut world, &game, 2, &[("eve", 1)]);
    world.now = window(&game, 2).close;
    assert!(moves::check_in(&world.facts(&game), &got, world.id("wit"), world.now).is_none());
    world.check_in(&game, &["wit"]);
    assert!(world.host(&game, "host").is_empty());
    let got = world.read(&game);
    assert_eq!(got.owed.values().sum::<u64>(), 1_000);
    assert!(!got.owed.contains_key(&world.id("eve")) && got.faults.is_empty());
}

#[test]
fn a_copied_seal_is_worthless() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    world.now = 2_005;
    let mut sealed = seal(&mut world, &game, 0, &[("ana", 8)]);
    let copied = world
        .person("ana")
        .last()
        .body
        .get("commit")
        .unwrap()
        .clone();
    let line = world.say(
        "eve",
        "seal",
        object! {"game" => game.id, "round" => 0, "commit" => copied},
    );
    let (_, answer, salt) = sealed["ana"];
    sealed.insert("eve".to_owned(), (line, answer, salt));
    relay_round_with(&mut world, &game, 0, PLAIN, sealed, &[]);
    let got = world.read(&game);
    assert_eq!(got.owed, owed(&mut world, &[("ana", 800)]));
    let missed = &scored(&got, 0).missed;
    assert_eq!((missed.len(), missed[0].0), (1, world.id("eve")));
}

#[test]
fn a_silent_drawer_is_struck_and_the_round_goes_on() {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: THREE.to_vec(),
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    let cast = Cast {
        witnesses: &THREE,
        silent: &["wit"],
        ..PLAIN
    };
    relay_round(&mut world, &game, 0, cast, &[("ana", 8)]);
    let got = world.read(&game);
    assert_eq!(got.owed, owed(&mut world, &[("ana", 800)]));
    assert_eq!(got.history.struck, BTreeSet::from([world.id("wit")]));
    assert_eq!(scored(&got, 0).drops.len(), 2);
    relay_round(&mut world, &game, 1, cast, &[("eve", 10)]);
    let got = world.read(&game);
    assert_eq!(got.owed, owed(&mut world, &[("ana", 800), ("eve", 200)]));
    assert_eq!(broke(&got), [Broke::NoDraw]);
}

/// With one value of three, a dishonest witness could be the only one who had a say. So nobody opens an answer.
#[test]
fn a_draw_with_too_few_values_costs_nobody_anything() {
    for (silent, safe) in [(&["wit"][..], true), (&["wit", "wit2"][..], false)] {
        let mut world = World::new();
        let game = world.open(
            "host",
            &Setup {
                witnesses: THREE.to_vec(),
                ..field()
            },
        );
        world.pledge(&game, &THREE);
        let (span, ana) = (window(&game, 0), world.id("ana"));
        world.now = span.start;
        let sealed = seal(&mut world, &game, 0, &[("ana", 8)]);
        world.stamp(&game, &THREE);
        world.now = span.close;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        world.stamp(&game, &THREE);
        for name in THREE.iter().filter(|name| !silent.contains(name)) {
            world.drop(&game, &[name]);
        }
        world.stamp(&game, &THREE);
        let kept = |_: &Ref| Some((sealed["ana"].1, sealed["ana"].2));
        let due = plan::opening(
            &world.facts(&game),
            &world.read(&game),
            ana,
            span.drop,
            kept,
        );
        assert_eq!(due.is_some(), safe);
        world.now = span.due;
        world.check_in(&game, &THREE);
        world.host(&game, "host");
        let got = world.read(&game);
        assert_eq!(scored(&got, 0).void, (!safe).then_some(Void::Draw));
        assert_eq!(got.history.carried.len(), usize::from(!safe));
        assert!(got.owed.is_empty() && !got.halted);
    }
}

#[test]
fn a_lock_shown_too_late_does_not_count() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    let sealed = relay_round(
        &mut world,
        &game,
        0,
        Cast {
            hide_lock: true,
            ..PLAIN
        },
        &[("ana", 8)],
    );
    let got = world.read(&game);
    assert!(got.owed.is_empty());
    assert_eq!(scored(&got, 0).void, Some(Void::Lock));
    assert_eq!(broke(&got), [Broke::LateLock]);
    // The repeat takes the same answers. Nobody confirmed what was opened too early, so it is opened again.
    relay_round_with(&mut world, &game, 1, PLAIN, sealed, &[]);
    assert_eq!(world.read(&game).owed, owed(&mut world, &[("ana", 800)]));
}

#[test]
fn a_request_only_the_witness_had_leaves_a_mark() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    world.now = 1_990;
    ask(&mut world, &game, 0, &[("ana", 1)]);
    world.stamp(&game, &["wit"]);
    world.now = 2_000;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    // The host says it has heard nothing from the witness. That can be true, so the game goes on.
    lie(&mut world, "deal", |page| {
        for name in ["asks", "seats", "dealt", "upto"] {
            set(page, name, Vec::<Json>::new());
        }
    });
    let got = world.read(&game);
    assert!(!got.halted && got.rounds.len() == 1);
    assert_eq!(broke(&got), [Broke::Unheard]);
}

fn pay_nothing(page: &mut Json) {
    set(page, "scores", Vec::<Json>::new());
    set(page, "paid", Vec::<Json>::new());
    set(page, "record", 0);
}

/// The host settles without the opened answer although the witness feed it cites contains the stamp.
#[test]
fn a_host_cannot_deny_what_a_witness_stamped() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 8)]);
    let opened = world.facts(&game).opened[&0].values().next().unwrap()[0]
        .mark
        .id;
    lie(&mut world, "settle", pay_nothing);
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::LeftOut]);
    assert!(got.halted && got.faults[0].who == game.host && got.faults[0].lines.contains(&opened));
}

#[test]
fn the_seed_needs_every_drop_and_changes_with_each() {
    let mut world = World::new();
    let game = world.open("host", &field());
    world.pledge(&game, &["wit"]);
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 1)]);
    relay_round(&mut world, &game, 1, PLAIN, &[("ana", 2)]);
    let got = world.read(&game);
    let seeds: BTreeSet<_> = (0..2)
        .map(|n| scored(&got, n).seed.expect("a draw"))
        .collect();
    assert_eq!(seeds.len(), 2);
}

#[test]
fn every_missing_page_or_answer_is_named_and_never_blamed() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 8)]);
    let whole = world.read(&game);
    let facts = world.facts(&game);
    let opened = facts.opened.values().flat_map(BTreeMap::values).flatten();
    let answers: BTreeMap<Ref, Ref> = opened
        .map(|said| (said.what.answer, said.mark.id))
        .collect();
    for name in world.blobs.keys().copied().collect::<Vec<_>>() {
        let raw = world.blobs.remove(&name).unwrap();
        let got = world.read(&game);
        assert!(!got.halted && got.faults.is_empty());
        let mut waiting = got.rounds.iter().flat_map(|round| &round.waiting_for);
        assert!(
            got.needs.contains(&Need::Bytes(name))
                || waiting.any(|line| answers.get(&name) == Some(line))
        );
        world.blobs.insert(name, raw);
    }
    assert_eq!(world.read(&game), whole);
}

#[test]
fn a_forked_feed_proves_itself() {
    let mut world = World::new();
    world.say("eve", "note", object! {"a" => 1});
    let one = world.person("eve").feed.pop().unwrap();
    world.say("eve", "note", object! {"a" => 2});
    let two = world.person("eve").last().clone();
    assert!(
        told_two_stories(&one, &two)
            && told_two_stories(&two, &one)
            && !told_two_stories(&one, &one)
    );
    assert!(!follows(Some(&one), &two));
    // The next number without following the line before it is a second story too.
    world.say("eve", "note", object! {"a" => 3});
    let three = world.person("eve").last();
    assert!(told_two_stories(&one, three) && !told_two_stories(&two, three));
}

// --- hosts who cheat with what they claim not to know --------------------------------------------------------------

#[test]
fn a_host_cannot_hide_behind_an_old_copy_of_a_witness() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 8)]);
    let facts = world.facts(&game);
    let lock = facts.host[&(Step::Lock, 0)].mark.id;
    let seen = facts.stamps[&lock][0].id;
    let old = world.lines().find(|line| line.id == seen).unwrap().clone();
    lie(&mut world, "settle", |page| {
        rewrite_upto(page, &old);
        pay_nothing(page);
    });
    let got = world.read(&game);
    assert_eq!(broke(&got), [Broke::TooSoon]);
    assert!(got.halted && got.owed.is_empty());
}

/// The host quotes one witness only up to its pledge, says it showed no value, and scores with the others.
#[test]
fn a_host_cannot_choose_a_draw_by_denying_a_value() {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: THREE.to_vec(),
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    relay_round(
        &mut world,
        &game,
        0,
        Cast {
            witnesses: &THREE,
            ..PLAIN
        },
        &[("ana", 8)],
    );
    let (wit, old) = (world.id("wit"), world.people["wit"].feed[0].clone());
    lie(&mut world, "settle", |page| {
        rewrite_upto(page, &old);
        let drops = page.get("drops").and_then(Json::as_array).unwrap();
        let others = drops
            .iter()
            .filter(|row| row.as_array().unwrap()[0] != Json::from(wit));
        let others: Vec<Json> = others.cloned().collect();
        set(page, "drops", others);
        set(page, "struck", vec![wit]);
    });
    let got = world.read(&game);
    assert_eq!(
        (broke(&got), got.faults[0].who),
        (vec![Broke::LeftOut], game.host)
    );
}

fn vouch(world: &mut World, who: &str, for_whom: &str) -> Ref {
    let guest = world.id(for_whom);
    world.say(who, "vouch", object! {"key" => guest})
}

/// A one-sided word does nothing. Otherwise a crowd could put itself on somebody's seat, or put a stranger on theirs.
#[test]
fn an_invitation_needs_both_halves() {
    for (hers, his) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut world = World::new();
        let game = world.open("host", &sweep());
        world.invited = [(world.id("ben"), world.id("ana"))].into();
        let [mut one, mut two] = [Ref([1; 32]), Ref([2; 32])];
        if hers {
            two = vouch(&mut world, "ana", "ben");
        }
        if his {
            one = vouch(&mut world, "ben", "ana");
        }
        world.now = 1_990;
        ask(&mut world, &game, 0, &[("ana", 2), ("ben", 2)]);
        world.stamp(&game, &["host"]);
        world.now = 2_000;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
        let First::Deal(page) = world.first(&game, 0) else {
            unreachable!()
        };
        // Nobody has a seat yet, so an honest host names no invitation at all.
        assert!(page.basis.invites.is_empty());
        let (ana, ben) = (world.id("ana"), world.id("ben"));
        // A page names both lines. Whoever lacks one asks for it and blames nobody. If the lines say something else, the
        // host has lied.
        let name = |guests: Ref, theirs: Ref| {
            move |page: &mut Json| {
                let row: Vec<Json> = vec![ben.into(), ana.into(), guests.into(), theirs.into()];
                set(page, "invites", vec![row]);
            }
        };
        lie(&mut world, "deal", name(one, two));
        let got = world.read(&game);
        if hers && his {
            assert_eq!((got.rounds.len(), got.halted), (1, false));
            lie(&mut world, "deal", name(two, one));
            assert_eq!(broke(&world.read(&game)), [Broke::WrongStart]);
            continue;
        }
        assert!(got.rounds.is_empty() && got.faults.is_empty() && !got.halted);
        let missing = if his { two } else { one };
        assert_eq!(got.needs, [Need::Line(missing)]);
    }
}

#[test]
fn a_guest_sits_with_whoever_brought_them() {
    let mut world = World::new();
    let game = world.open("host", &Setup { bar: 6, ..sweep() });
    sweep_round(&mut world, &game, 0, PLAIN, &[("ana", 2)]);
    finish(&mut world, &game, 0);
    vouch(&mut world, "ana", "ben");
    vouch(&mut world, "ben", "ana");
    // Zoe has only her own word for it, and the host does not count that.
    vouch(&mut world, "zoe", "ana");
    let (ana, ben) = (world.id("ana"), world.id("ben"));
    world.invited = [(ben, ana)].into();
    let dealt = sweep_round(
        &mut world,
        &game,
        2,
        PLAIN,
        &[("ana", 9), ("ben", 9), ("zoe", 9)],
    );
    // Ana's seat and the lobby get three each, and Ana shares hers with Ben.
    assert_eq!(dealt["zoe"].len(), 3);
    assert_eq!(dealt["ana"].len() + dealt["ben"].len(), 3);
    let First::Deal(page) = world.first(&game, 2) else {
        unreachable!()
    };
    let invites = page.basis.invites.iter();
    assert_eq!(
        invites
            .map(|(guest, bond)| (*guest, bond.by))
            .collect::<Vec<_>>(),
        [(ben, ana)]
    );
    assert_eq!(world.read(&game).rounds.len(), 3);
}

#[test]
fn work_elsewhere_counts_only_for_honored_hosts_and_real_settlements() {
    for honored in [true, false] {
        let mut world = World::new();
        let other = world.open("other", &sweep());
        world.now = 1_990;
        ask(&mut world, &other, 0, &[("ana", 2)]);
        world.stamp(&other, &["other", "wit"]);
        world.now = 2_000;
        world.check_in(&other, &["wit"]);
        world.host(&other, "other");
        deliver(&mut world, &other, 0, &[]);
        world.stamp(&other, &["wit"]);
        world.now = 2_110;
        world.check_in(&other, &["wit"]);
        world.host(&other, "other");
        let settled = world.facts(&other).host[&(Step::Settle, 0)].mark.id;
        let ana = world.id("ana");
        assert_eq!(world.read(&other).owed, BTreeMap::from([(ana, 12)]));

        let honors = if honored {
            vec![world.id("other")]
        } else {
            vec![]
        };
        let clock = Clock {
            opens: world.now + 100,
            ..sweep().clock
        };
        let game = world.open(
            "host",
            &Setup {
                clock,
                bar: 6,
                honors,
                ..sweep()
            },
        );
        world.settlements = [(ana, vec![settled])].into();
        world.now = game.clock.opens - 10;
        ask(&mut world, &game, 0, &[("ana", 2)]);
        world.stamp(&game, &["host"]);
        world.now = game.clock.opens;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
        let First::Deal(page) = world.first(&game, 0) else {
            unreachable!()
        };
        let seat = if honored {
            ana.to_string()
        } else {
            "lobby:0".to_owned()
        };
        assert_eq!(page.seats, [(ana, seat)]);
        assert_eq!(page.basis.elsewhere.len(), usize::from(honored));
        assert_eq!(world.read(&game).rounds.len(), 1);
    }
}

#[test]
fn a_sealed_game_ends_when_no_witness_is_left() {
    let mut world = World::new();
    let game = world.open("host", &field());
    world.pledge(&game, &["wit"]);
    relay_round(
        &mut world,
        &game,
        0,
        Cast {
            silent: &["wit"],
            ..PLAIN
        },
        &[("ana", 8)],
    );
    world.now = window(&game, 1).close;
    world.check_in(&game, &["wit"]);
    world.host(&game, "host");
    let got = world.read(&game);
    assert!(got.halted);
    assert_eq!(broke(&got), [Broke::NoDraw]);
}

// --- the order in which a reader learns things ---------------------------------------------------------------------

#[test]
fn reading_in_any_order_gives_the_same_answer() {
    let mut world = World::new();
    let game = world.open(
        "host",
        &Setup {
            witnesses: THREE.to_vec(),
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    let cast = Cast {
        witnesses: &THREE,
        silent: &["wit2"],
        ..PLAIN
    };
    relay_round(
        &mut world,
        &game,
        0,
        cast,
        &[("ana", 4), ("lab", 7), ("ben", 7)],
    );
    relay_round(&mut world, &game, 1, cast, &[("ana", 8)]);
    let want = world.read(&game);
    assert_eq!(
        (want.rounds.len(), want.owed.len(), want.faults.len()),
        (2, 3, 1)
    );
    let mut lines: Vec<_> = world.lines().collect();
    for i in 0..20 {
        let mut dice = Dice::new(i);
        for at in (1..lines.len()).rev() {
            lines.swap(at, dice.below(at + 1));
        }
        let facts = gather(game.clone(), lines.iter().copied(), &world.split);
        assert_eq!(replay(&facts, &world), want);
    }
}

#[test]
fn the_first_pledge_in_a_feed_counts_whatever_comes_in_first() {
    let mut world = World::new();
    let game = world.open("host", &field());
    world.pledge(&game, &["wit"]);
    world.say(
        "wit",
        "pledge",
        object! {"game" => game.id, "top" => hex::encode([7; 32])},
    );
    let feed: Vec<Ref> = world.people["wit"]
        .feed
        .iter()
        .map(|line| line.id)
        .collect();
    let forward: Vec<_> = world.lines().collect();
    let backward: Vec<_> = forward.iter().rev().copied().collect();
    for lines in [forward, backward] {
        let facts = gather(game.clone(), lines, &world.split);
        let pledges = facts.pledges[&world.people["wit"].id].iter();
        assert_eq!(pledges.map(|said| said.mark.id).collect::<Vec<_>>(), feed);
    }
    relay_round(&mut world, &game, 0, PLAIN, &[("ana", 8)]);
    let got = world.read(&game);
    let First::Lock(lock) = &got.rounds[0].first else {
        unreachable!()
    };
    assert_eq!(lock.pledges[0].1, feed[0]);
    assert_eq!((got.owed.len(), got.faults.len()), (1, 0));
}

#[test]
fn a_seal_is_bound_to_its_player_and_its_round() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    let (ana, eve, answer) = (world.id("ana"), world.id("eve"), Ref([1; 32]));
    let one = commitment(&game.id, 0, &ana, &answer, &[2; 32]);
    let others = [
        commitment(&Ref([0; 32]), 0, &ana, &answer, &[2; 32]),
        commitment(&game.id, 1, &ana, &answer, &[2; 32]),
        commitment(&game.id, 0, &eve, &answer, &[2; 32]),
        commitment(&game.id, 0, &ana, &Ref([3; 32]), &[2; 32]),
        commitment(&game.id, 0, &ana, &answer, &[4; 32]),
    ];
    assert!(others.iter().all(|other| *other != one));
}

#[test]
fn lines_are_accepted_only_as_their_exact_bytes() {
    let mut world = World::new();
    world.say("ana", "note", object! {"n" => 1});
    let good = world.person("ana").last().raw.clone();
    assert_eq!(entry::read(&good).unwrap().body, object! {"n" => 1});
    let text = String::from_utf8(good.clone()).unwrap();
    let wrong = [
        good[..good.len() - 1].to_vec(),
        [&good[..], b" "].concat(),
        text.replace("\"n\":1", "\"n\":2").into_bytes(),
        text.replace("\"n\":1", "\"n\": 1").into_bytes(),
        b"{}\n".to_vec(),
        Vec::new(),
    ];
    for raw in wrong {
        assert!(entry::read(&raw).is_err());
    }
    // Nor can a line be written that nobody could read.
    let keys = world.person("ana").last().keys;
    let draft = |seq, kind, body| Draft {
        keys,
        seq,
        prev: None,
        at: 0,
        kind,
        body,
    };
    assert!(entry::write(draft(1, "note", object! {}), |_| [0; 64]).is_err());
    assert!(entry::write(draft(0, "NOTE", object! {}), |_| [0; 64]).is_err());
    assert!(entry::write(draft(0, "note", Json::Null), |_| [0; 64]).is_err());
    assert!(entry::write(
        draft(0, "note", object! {"x" => "y".repeat(entry::MAX_BYTES)}),
        |_| [0; 64]
    )
    .is_err());
}

/// Ana seals an answer, and the host has just published the lock.
fn locked(world: &mut World, game: &Terms, witnesses: &[&str]) -> Sealed {
    let span = window(game, 0);
    world.now = span.start;
    let sealed = seal(world, game, 0, &[("ana", 8)]);
    world.stamp(game, witnesses);
    world.now = span.close;
    world.check_in(game, witnesses);
    assert_eq!(world.host(game, "host"), ["lock 0"]);
    sealed
}

/// The host shows a lock only when the time for draws is nearly over, so nobody could confirm a value in time. The lock
/// comes too late then, and no witness is struck for it.
#[test]
fn a_lock_shown_too_late_for_the_draw_strikes_nobody() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    let span = window(&game, 0);
    locked(&mut world, &game, &THREE);
    for now in [span.drop - 1, span.drop] {
        world.now = now;
        world.stamp(&game, &THREE);
        world.drop(&game, &THREE);
    }
    world.now = span.due;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["settle 0"]);
    let got = world.read(&game);
    let page = scored(&got, 0);
    assert_eq!((page.void, page.struck.len()), (Some(Void::Lock), 0));
    assert_eq!(broke(&got), [Broke::LateLock]);
}

/// The host has to count what most witnesses confirmed, so they confirm an answer only when they have it in full.
#[test]
fn nobody_confirms_an_answer_without_its_bytes() {
    let mut world = World::new();
    let game = world.open("host", &relay());
    let sealed = locked(&mut world, &game, &["wit"]);
    world.stamp(&game, &["wit"]);
    world.now = window(&game, 0).drop;
    open_all(&mut world, &game, 0, &sealed);
    let (answer, lines) = (sealed["ana"].1, world.people["wit"].feed.len());
    let raw = world.blobs.remove(&answer).unwrap();
    world.stamp(&game, &["wit"]);
    assert_eq!(world.people["wit"].feed.len(), lines);
    world.blobs.insert(answer, raw);
    world.stamp(&game, &["wit"]);
    assert_eq!(world.people["wit"].feed.len(), lines + 1);
}

/// The first witness showed its value and the second confirmed it, but the second is slow. The third says it never saw
/// one. The first cannot speak for itself, so the host waits, or it would strike an honest witness.
#[test]
fn a_host_strikes_nobody_before_others_have_spoken() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    let sealed = locked(&mut world, &game, &THREE);
    world.stamp(&game, &THREE);
    let heard = world.people["wit2"].feed.len();
    world.drop(&game, &THREE);
    world.stamp(&game, &["wit2"]);
    world.now = window(&game, 0).drop;
    open_all(&mut world, &game, 0, &sealed);
    world.stamp(&game, &["wit2"]);
    let slow = world.person("wit2").feed.split_off(heard);
    world.stamp(&game, &["wit", "host"]);
    world.now = window(&game, 0).due;
    world.check_in(&game, &["wit", "wit3"]);
    assert!(world.host(&game, "host").is_empty());
    world.person("wit2").feed.extend(slow);
    world.check_in(&game, &["wit2"]);
    assert_eq!(world.host(&game, "host"), ["settle 0"]);
    let got = world.read(&game);
    let wit = world.id("wit");
    assert!(scored(&got, 0).drops.iter().any(|(who, _)| *who == wit));
    assert!(!got.halted && !got.history.struck.contains(&wit));
}

/// A witness waits until the answers are open, then adds a value with an old date and confirms it itself.
#[test]
fn a_value_that_nobody_else_saw_in_time_does_not_count() {
    let mut world = World::new();
    let witnesses = THREE.to_vec();
    let game = world.open(
        "host",
        &Setup {
            witnesses,
            ..field()
        },
    );
    world.pledge(&game, &THREE);
    let two = ["wit", "wit2"];
    let sealed = locked(&mut world, &game, &THREE);
    world.stamp(&game, &THREE);
    world.drop(&game, &two);
    world.stamp(&game, &two);
    world.now = window(&game, 0).drop;
    open_all(&mut world, &game, 0, &sealed);
    world.stamp(&game, &two);
    world.now = window(&game, 0).drop - 1;
    world.drop(&game, &["wit3"]);
    let late = world.people["wit3"].last().id;
    let seen = object! {"game" => game.id, "seen" => vec![late]};
    world.say("wit3", "stamp", seen);
    world.now = window(&game, 0).due;
    world.check_in(&game, &THREE);
    assert_eq!(world.host(&game, "host"), ["settle 0"]);
    let got = world.read(&game);
    assert_eq!(scored(&got, 0).drops.len(), 2);
    assert_eq!(got.history.struck, BTreeSet::from([world.id("wit3")]));
    assert_eq!(broke(&got), [Broke::NoDraw]);
}

// --- waiting -------------------------------------------------------------------------------------------------------

/// There is work for one. Ana asked in the round before and got nothing, and Eve asks for the first time.
#[test]
fn somebody_new_never_goes_ahead_of_somebody_who_waits() {
    let mut world = World::new();
    let reward = object! {"unit" => "credits", "rate" => 2, "budget" => 1};
    let game = world.open("host", &Setup { reward, ..sweep() });
    let (ana, eve) = (world.id("ana"), world.id("eve"));
    let earned = BTreeMap::from([(ana, 9), (eve, 9)]);
    let new = History {
        earned,
        ..History::default()
    };
    let deal = |history: &History, n: u64, people: &[Key], luck: u8| {
        let seating = Seating::new(&game, history, n, Invited::new(), &Elsewhere::new());
        let ask = |who: &Key| (*who, (1, Ref([luck ^ who.0[0]; 32])));
        let asks = people.iter().map(ask).collect();
        deal_page(&game, n, &asks, history, &seating)
    };
    let first = |history: &History| -> BTreeSet<Key> {
        let lots = (0..50).map(|luck| deal(history, 3, &[ana, eve], luck));
        lots.map(|page| page.dealt[0].0).collect()
    };
    let mut page = deal(&new, 2, &[ana], 0);
    // Whoever just had work has no better claim than somebody new.
    let mut served = new.clone();
    served.dealt(&page);
    assert_eq!(first(&served), BTreeSet::from([ana, eve]));
    let mut waits = new;
    page.dealt.clear();
    waits.dealt(&page);
    assert_eq!(first(&waits), BTreeSet::from([ana]));
}

/// There is work for one a round. A rival comes with a new key every time, as a guest on the seat it earned last. New
/// names must not go ahead of somebody who waits, so Ana gets her turn again and again.
#[test]
fn a_fresh_name_does_not_jump_the_queue() {
    let mut world = World::new();
    let reward = object! {"unit" => "credits", "rate" => 2, "budget" => 1};
    let clock = Clock {
        rounds: 40,
        ..sweep().clock
    };
    let setup = Setup {
        reward,
        clock,
        ..sweep()
    };
    let game = world.open("host", &setup);
    let mut served: Vec<String> = Vec::new();
    for n in 0..40 {
        let rival = format!("rival{n}");
        // Work of the last round is not checked yet, so it gives no seat.
        let mut checked = served.iter().rev().skip(1);
        if let Some(seat) = checked.find(|who| *who != "ana") {
            vouch(&mut world, &rival, seat);
            vouch(&mut world, seat, &rival);
            let pair = (world.id(&rival), world.id(seat));
            world.invited.extend([pair]);
        }
        let wanted = [("ana", 1), (rival.as_str(), 1)];
        let dealt = sweep_round(&mut world, &game, n, PLAIN, &wanted);
        served.extend(dealt.into_keys());
        world.now = window(&game, n).start + 60;
        world.check_in(&game, &["wit"]);
        world.host(&game, "host");
    }
    assert!(world.read(&game).faults.is_empty());
    let turns: Vec<usize> = (0..40).filter(|n| served[*n] == "ana").collect();
    let longest = turns.windows(2).map(|pair| pair[1] - pair[0]).max();
    let fair = turns[0] <= 2 && longest <= Some(2) && turns.len() >= 19;
    assert!(fair, "{turns:?}");
}

/// One witness saw the lock, one is asleep, and the third says it did not see it. Nobody can tell whether most of them
/// saw it in time, so nobody should open. Then the round is tried again and nobody has lost anything.
#[test]
fn an_unclear_lock_is_tried_again_unless_somebody_has_opened() {
    for opened in [false, true] {
        for setup in [relay(), field()] {
            let mut world = World::new();
            let game = world.open(
                "host",
                &Setup {
                    witnesses: THREE.to_vec(),
                    ..setup
                },
            );
            if game.drawn() {
                world.pledge(&game, &THREE);
            }
            let (span, two) = (window(&game, 0), ["wit", "wit3"]);
            let sealed = locked(&mut world, &game, &THREE);
            world.stamp(&game, &["wit"]);
            world.now = span.shown;
            world.drop(&game, &two);
            world.stamp(&game, &two);
            world.now = span.drop;
            if opened {
                open_all(&mut world, &game, 0, &sealed);
                let early = world.people["ana"].last().id;
                // Honest programs do not confirm an answer under such a lock.
                let lines = world.people["wit"].feed.len();
                world.stamp(&game, &["wit"]);
                assert_eq!(world.people["wit"].feed.len(), lines);
                let seen = object! {"game" => game.id, "seen" => vec![early]};
                world.say("wit3", "stamp", seen);
            }
            world.now = span.due;
            world.check_in(&game, &two);
            let done = world.host(&game, "host");
            if opened {
                // Whether that answer counts has to wait for the witness who sleeps.
                assert!(done.is_empty());
                world.check_in(&game, &["wit2"]);
                assert_eq!(world.host(&game, "host"), ["settle 0"]);
            } else {
                assert_eq!(done, ["settle 0"]);
            }
            let got = world.read(&game);
            assert_eq!(scored(&got, 0).void, Some(Void::Lock));
            assert!(got.owed.is_empty() && !got.halted);
        }
    }
}

/// A host who makes one round void has to pay the same in the next.
#[test]
fn a_void_round_gains_a_host_nothing() {
    let owed = [false, true].map(|late| {
        let mut world = World::new();
        let game = world.open("host", &relay());
        let cast = Cast {
            hide_lock: late,
            ..PLAIN
        };
        let first = relay_round(&mut world, &game, 0, cast, &[("ana", 8), ("ben", 5)]);
        let again = if late { first } else { Sealed::new() };
        relay_round_with(&mut world, &game, 1, PLAIN, again, &[("eve", 10)]);
        world.read(&game).owed[&world.id("ana")]
    });
    assert_eq!(owed, [800, 800]);
}
