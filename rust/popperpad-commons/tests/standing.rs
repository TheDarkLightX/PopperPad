//! What people see of each other, and what an owner of many keys can and cannot do to it.

mod common;
mod swaps;

use common::games::{duel, relay, sweep};
use common::world::World;
use popperpad_commons::credit::{self, Ledger};
use popperpad_commons::replay::{self, Game};
use popperpad_commons::rounds::Facts;
use popperpad_commons::shelf::DAY;
use popperpad_commons::standing::{
    calibration, level, marks, needs, neighbours, next_mark, points, portrait, records, score,
    Broke, Deed, Deeds, Kind, Outcome, Portrait, Reader, Tally, Tool, FULL, LEVELS, SECOND_LOOK,
};
use popperpad_commons::terms::Terms;
use popperpad_commons::{Json, Key, Ref};
use std::collections::{BTreeMap, BTreeSet};
use swaps::{ask, keep_file, later, relay_round, sweep_round, Ask, EVERY};

const WEEK: u64 = 7 * DAY;
/// A Monday in 2026, at midnight.
const MONDAY: u64 = 1_767_571_200;

/// Everything a reader makes of a world and its games.
fn deeds(world: &World, games: &[Terms]) -> Deeds {
    let read: Vec<(Facts, Game)> = games
        .iter()
        .map(|game| (world.facts(game), world.read(game)))
        .collect();
    let paying: Vec<(&Terms, &Game)> = read
        .iter()
        .map(|(facts, game)| (&facts.terms, game))
        .collect();
    let book = world.book_with(world.all(), &paying);
    Deeds::of(read.iter().map(|(facts, game)| (facts, game)), &book)
}

fn seen(deeds: &Deeds, who: Key, me: Key, knows: &[Key], now: u64) -> Portrait {
    let knows = knows.iter().copied().collect();
    let reader = Reader { me, knows: &knows };
    portrait(deeds, &BTreeMap::new(), who, &reader, now)
}

fn key(n: u8) -> Key {
    Key([n; 32])
}

/// Something that held, done for one person.
fn deed(by: Key, whom: Key, kind: Kind, at: u64) -> Deed {
    Deed {
        by,
        whom: [whom].into(),
        kind,
        family: "toy".into(),
        outcome: Outcome::Kept,
        times: 1,
        units: 3,
        at,
        line: Ref([0; 32]),
    }
}

fn of(mut all: Vec<Deed>) -> Deeds {
    all.sort_by_key(|deed| deed.at);
    Deeds {
        deeds: all,
        ..Deeds::default()
    }
}

// --- from games and orders -----------------------------------------------------------------------------------------

#[test]
fn games_and_orders_become_deeds() {
    let mut world = World::new();
    let mut games = vec![world.open("host", &sweep())];
    sweep_round(
        &mut world,
        &games[0].clone(),
        0,
        &[("ana", 2), ("ben", 1), ("host", 1)],
    );
    world.now = 3_000;
    let runs = world.open("host", &later(relay(), 3_100));
    relay_round(&mut world, &runs, 0, &[("ana", 4), ("ben", 2)]);
    // The second round starts at 4. Ben gets no further, Ana does.
    relay_round(&mut world, &runs, 1, &[("ana", 7), ("ben", 4)]);
    // Reaching the record again moves nothing, and what a host does in its own game is no find.
    relay_round(&mut world, &runs, 2, &[("ben", 7)]);
    relay_round(&mut world, &runs, 3, &[("host", 9)]);
    assert_eq!(world.read(&runs).history.record, Some(9));
    world.now = 4_000;
    let claim = world.open("host", &later(duel(), 4_100));
    relay_round(&mut world, &claim, 0, &[("ben", 1), ("ana", 0)]);
    games.extend([runs.clone(), claim.clone()]);
    let slip = world.order("host", ask("ben", 5));
    world.reply("ben", slip, Some(7));
    world.reply("ben", slip, Some(6));
    let wrong = world.order("host", ask("ana", 5));
    world.reply("ana", wrong, Some(7));

    let all = deeds(&world, &games);
    let [host, ana, ben, wit] = ["host", "ana", "ben", "wit"].map(|name| world.id(name));
    let kept = |who, kind| -> u64 {
        let mine = all
            .deeds
            .iter()
            .filter(|deed| deed.by == who && deed.kind == kind);
        mine.filter(|deed| deed.outcome == Outcome::Kept)
            .map(|deed| deed.times)
            .sum()
    };
    assert_eq!(
        (kept(ana, Kind::Frontier), kept(ben, Kind::Frontier)),
        (2, 1)
    );
    // An answer below the record is no help, and neither is one that only repeats it.
    assert_eq!(
        (kept(ana, Kind::RecordRun), kept(ben, Kind::RecordRun)),
        (2, 1)
    );
    assert_eq!((kept(ana, Kind::BreakIt), kept(ben, Kind::BreakIt)), (0, 1));
    assert_eq!((kept(ben, Kind::Help), kept(host, Kind::Asked)), (1, 1));
    assert_eq!((kept(wit, Kind::Witness), kept(host, Kind::Host)), (4, 4));
    // The host dealt itself a shard. That was for nobody.
    assert_eq!(kept(host, Kind::Frontier), 0);
    assert!(all.deeds.iter().all(|deed| !deed.whom.contains(&deed.by)));

    // A slip that was put right is no mark. A wrong answer that was all there is, is one.
    let reader = Reader {
        me: host,
        knows: &BTreeSet::new(),
    };
    let table = records(&all, &reader);
    assert_eq!(
        table[&ben].rows[&Kind::Help].counts,
        Tally {
            kept: 1,
            missed: 0,
            wrong: 0
        }
    );
    assert_eq!(
        table[&ana].rows[&Kind::Help].counts,
        Tally {
            kept: 0,
            missed: 0,
            wrong: 1
        }
    );

    // One card for each game, with the best that was reached.
    let cards = |who| -> Vec<(Ref, String)> {
        let portrait = seen(&all, who, who, &[], world.now);
        portrait
            .finds
            .iter()
            .map(|find| (find.game, find.text.clone()))
            .collect()
    };
    assert_eq!(
        cards(ana),
        [(runs.id, "Moved the record from 4 to 7.".to_owned())]
    );
    let [(game, text)] = &cards(ben)[..] else {
        panic!("Ben settled the claim, and his first record was never the best");
    };
    assert_eq!((*game, text.starts_with("Settled it.")), (claim.id, true));
    assert!(cards(host).is_empty() && cards(wit).is_empty());
}

#[test]
fn a_witness_counts_only_with_stamps_from_the_time_of_the_round() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    sweep_round(&mut world, &game, 0, &[("ana", 2)]);
    let (wit, facts, read) = (world.id("wit"), world.facts(&game), world.read(&game));
    let rounds = |facts: &Facts| {
        let all = Deeds::of([(facts, &read)], &Ledger::default());
        all.deeds.iter().filter(|deed| deed.by == wit).count()
    };
    assert_eq!(rounds(&facts), 1);
    let mut late = facts.clone();
    for mark in late
        .stamps
        .values_mut()
        .flatten()
        .filter(|mark| mark.by == wit)
    {
        mark.at = 2_110;
    }
    assert_eq!(rounds(&late), 0);
}

#[test]
fn only_proven_faults_count_and_every_reader_counts_them() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    let (host, wit) = (world.id("host"), world.id("wit"));
    let fault = |who, what| replay::Fault {
        who,
        what,
        round: 0,
        lines: vec![Ref([1; 32])],
    };
    let read = Game {
        faults: vec![
            fault(host, replay::Broke::Unheard),
            fault(host, replay::Broke::LateLock),
            fault(wit, replay::Broke::NoDraw),
        ],
        ..Game::default()
    };
    let facts = world.facts(&game);
    let mild = Deeds::of([(&facts, &read)], &Ledger::default());
    assert!(mild.faults.is_empty() && mild.deeds.is_empty());
    let read = Game {
        faults: vec![fault(host, replay::Broke::WrongSettlement)],
        ..read
    };
    let mut book = Ledger::default();
    book.faults.push(credit::Fault {
        who: host,
        what: credit::Broke::TwoStories,
        lines: vec![Ref([2; 32]), Ref([3; 32])],
    });
    let proven = Deeds::of([(&facts, &read)], &book);
    assert_eq!(proven.faults.len(), 2);
    assert_eq!(
        proven.faults[0].what,
        Broke::Game(replay::Broke::WrongSettlement)
    );
    let stranger = seen(&proven, host, key(9), &[], world.now);
    let rows: Vec<(&str, u64)> = stranger
        .record
        .iter()
        .map(|row| (row.skill, row.faults))
        .collect();
    assert_eq!(rows, [("Hosting", 1), ("Telling one story", 1)]);
}

#[test]
fn a_broken_promise_shows_once_until_one_is_kept_again() {
    let mut world = World::new();
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    world.give("ana", "ben", "ana", 50);
    let spend = Ask {
        paid_with: Some("ana"),
        within: DAY,
        ..ask("ana", 5)
    };
    let mut tell = |answer: Option<Option<u64>>, ask: &Ask<'_>| {
        world.now += 10;
        let order = world.order("ben", ask.clone());
        match answer {
            Some(answer) => {
                world.reply("ana", order, answer);
            }
            None => {
                world.now += ask.within;
                world.note(&["ana"]);
            }
        }
        let all = deeds(&world, &[]);
        let knows = BTreeSet::new();
        let table = records(
            &all,
            &Reader {
                me: ben,
                knows: &knows,
            },
        );
        table
            .get(&ana)
            .and_then(|record| record.rows.get(&Kind::PayBack))
            .map_or((0, 0), |row| (row.counts.kept, row.counts.missed))
    };
    // Less than a day's notice is no fair test, new promises are not owed, and nobody has to accept a gift of work.
    let short = Ask {
        within: DAY - 1,
        ..spend.clone()
    };
    assert_eq!(tell(None, &short), (0, 0));
    assert_eq!(tell(Some(None), &ask("ana", 5)), (0, 0));
    assert_eq!(tell(Some(None), &ask("ana", 0)), (0, 0));
    assert_eq!(tell(None, &spend), (0, 1));
    assert_eq!(tell(Some(None), &spend), (0, 1));
    assert_eq!(tell(None, &spend), (0, 1));
    assert_eq!(tell(Some(Some(6)), &spend), (1, 1));
    assert_eq!(tell(Some(None), &spend), (1, 2));
    // Somebody who holds none of her promises cannot make her break one.
    let mut world = World::new();
    world.order("ben", spend);
    world.now += 2 * DAY;
    world.note(&["ana", "ben"]);
    assert!(deeds(&world, &[]).deeds.is_empty());
}

/// (kept, missed) for a keeper who shows the file, answers the questions in `kept` and none of those in `failed`.
fn keeper(kept: &[u64], failed: &[u64]) -> (u64, u64) {
    let mut world = World::new();
    let file = keep_file(&mut world, 3, 9);
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    file.show(&mut world);
    for window in 0..9 {
        world.now = file.due + window * EVERY;
        if kept.contains(&window) {
            let nonce = file.ask(&mut world, window);
            let raw = file.answer(&nonce, window);
            file.deliver(&mut world, Some(window), raw);
        } else if failed.contains(&window) {
            file.ask(&mut world, window);
        }
    }
    world.now = file.due + 9 * EVERY;
    world.note(&["ben"]);
    let knows = BTreeSet::new();
    let table = records(
        &deeds(&world, &[]),
        &Reader {
            me: ana,
            knows: &knows,
        },
    );
    let counts = table[&ben].rows[&Kind::Shelf].counts;
    (counts.kept, counts.missed)
}

#[test]
fn a_lost_file_is_one_broken_promise() {
    assert_eq!(keeper(&[0], &[1, 2, 3, 4, 5]), (2, 1));
    assert_eq!(keeper(&[], &[0]), (1, 1));
    assert_eq!(keeper(&[0, 2, 4], &[1, 3]), (4, 1));
    assert_eq!(keeper(&[0, 1, 2], &[]), (4, 0));
    // One skipped question is no excuse. After two, the keeper may have given the space away, and nothing that is asked
    // later changes that.
    assert_eq!(keeper(&[0], &[2]), (2, 1));
    assert_eq!(keeper(&[0], &[3]), (2, 0));
    assert_eq!(keeper(&[0], &[3, 4, 5, 6]), (2, 0));
    // Still having it then, and losing it after that, counts again.
    assert_eq!(keeper(&[0, 3], &[4]), (3, 1));
    assert_eq!(keeper(&[], &[2]), (1, 0));
}

// --- many keys -----------------------------------------------------------------------------------------------------

/// A farmer hosts games and posts requests for keys of their own, as many as they like.
fn farm(world: &mut World, games: &mut Vec<Terms>) {
    let socks = ["sock1", "sock2", "sock3"];
    for host in ["farmer", "sock1", "farmer", "sock1"] {
        let game = world.open(host, &later(sweep(), world.now + 100));
        sweep_round(
            world,
            &game,
            0,
            &[("farmer", 2), ("sock2", 2), ("sock3", 2)],
        );
        assert_eq!(world.read(&game).next_round(), 1);
        games.push(game);
    }
    for sock in socks.iter().cycle().take(12) {
        world.work(sock, "farmer", 100, None);
        world.work("farmer", sock, 100, None);
    }
}

#[test]
fn farming_on_your_own_jobs_changes_nobody_elses_view() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    sweep_round(
        &mut world,
        &game,
        0,
        &[("ana", 2), ("farmer", 1), ("cleo", 1)],
    );
    world.work("host", "ana", 5, None);
    let mut games = vec![game];
    let people = ["host", "ana", "cleo", "wit"].map(|name| world.id(name));
    let [host, ana, cleo, _] = people;
    let farmer = world.id("farmer");
    let now = 1 << 30;
    let views = |all: &Deeds| -> Vec<Portrait> {
        let readers = [(host, vec![ana]), (ana, vec![host, cleo]), (cleo, vec![])];
        let views = readers.iter().flat_map(|(me, knows)| {
            people
                .iter()
                .chain([&farmer])
                .map(|who| seen(all, *who, *me, knows, now))
        });
        // How many strangers there are may change. They are shown apart and nothing is computed from them.
        let calm = views.map(|mut view| {
            view.record
                .retain(|row| (row.kept, row.missed, row.faults) != (0, 0, 0));
            view.record.iter_mut().for_each(|row| row.unknown = 0);
            view
        });
        calm.collect()
    };
    let before = views(&deeds(&world, &games));
    farm(&mut world, &mut games);
    let all = deeds(&world, &games);
    assert_eq!(views(&all), before);

    // The tempting score that everybody shares would have crowned the farmer.
    let shared = |who: Key| all.deeds.iter().filter(|deed| deed.by == who).count();
    assert!(shared(farmer) > 20 && shared(farmer) > 5 * shared(ana));
    // So would a reader's mistake of trusting whoever their friends' keys claim to know.
    let sock = world.id("sock2");
    assert!(seen(&all, farmer, ana, &[host, sock], now).experience > before[4].experience);
    // The farmer sees a fine portrait of themselves, and that is all they get.
    assert!(
        seen(&all, farmer, farmer, &[], now).level > seen(&all, farmer, cleo, &[host], now).level
    );
    let unknown = seen(&all, farmer, cleo, &[], now);
    assert_eq!(
        (
            unknown.level,
            unknown.experience,
            unknown.weeks_helped,
            unknown.glow
        ),
        (1, 0, 0, false)
    );
    assert!(unknown.practice.is_empty() && unknown.finds.is_empty());
}

/// Work for several hosts over half a year, as one person did it.
fn half_a_year() -> Vec<Deed> {
    let kinds = [Kind::Frontier, Kind::Help, Kind::Shelf, Kind::Witness];
    let one = |n: u64| Deed {
        family: format!("family {}", n % 7).into(),
        outcome: if n % 11 == 0 {
            Outcome::Wrong
        } else {
            Outcome::Kept
        },
        ..deed(
            key(1),
            key(100 + (n % 5) as u8),
            kinds[(n * n % 4) as usize],
            MONDAY + n * DAY / 2,
        )
    };
    (0..300).map(one).collect()
}

#[test]
fn many_keys_make_no_single_record_better() {
    let whole = half_a_year();
    let hosts: Vec<Key> = (100..104).map(key).collect();
    let now = MONDAY + 150 * DAY;
    let view = |all: &[Deed], who| seen(&of(all.to_vec()), who, key(50), &hosts, now);
    let sums = |view: &Portrait| {
        let add = |of: fn(&popperpad_commons::standing::Skill) -> u64| {
            view.record.iter().map(of).sum::<u64>()
        };
        (add(|row| row.kept), add(|row| row.missed))
    };
    let one = view(&whole, key(1));
    assert!(one.level > 4 && one.weeks_helped == 22 && one.glow);
    for split in 2..9_u64 {
        let parts: Vec<Deed> = whole
            .iter()
            .enumerate()
            .map(|(i, deed)| Deed {
                by: key(1 + (i as u64 * 7 / 3 % split) as u8),
                ..deed.clone()
            })
            .collect();
        let views: Vec<Portrait> = (0..split).map(|n| view(&parts, key(1 + n as u8))).collect();
        for part in &views {
            assert!(part.experience <= one.experience && part.level <= one.level);
            assert!(part.weeks_helped <= one.weeks_helped && sums(part).0 <= sums(&one).0);
        }
        // The other way round: whoever puts several people's work under one key shows their sum and no more, faults
        // included.
        let all = views
            .iter()
            .map(sums)
            .fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1));
        assert_eq!(all, sums(&one));
        assert!(one.experience <= views.iter().map(|part| part.experience).sum());
    }
    // A rule that paid for volume squared, or that gave every key a welcome bonus, would fail one of the two.
    let squared = |view: &Portrait| sums(view).0.pow(2);
    let half: Vec<Deed> = whole.iter().step_by(2).cloned().collect();
    assert!(squared(&one) > 2 * squared(&view(&half, key(1))));
}

// --- experience ----------------------------------------------------------------------------------------------------

#[test]
fn a_point_for_the_first_time_and_for_every_doubling() {
    let list: Vec<u64> = (0..=9).chain([1_000, 1_024, u64::MAX]).map(marks).collect();
    assert_eq!(list, [0, 1, 2, 2, 3, 3, 3, 3, 4, 4, 10, 11, 64]);
    for have in 0..2_000 {
        let next = next_mark(have);
        assert_eq!(
            (marks(next), marks(next - 1)),
            (marks(have) + 1, marks(have))
        );
    }
    assert!(next_mark(u64::MAX) > 0);
    // Splitting a count never gives one part more, and joining two never gives more than both.
    for (a, b) in (1..200).flat_map(|a| (1..200).map(move |b| (a, b))) {
        assert!(marks(a) <= marks(a + b) && marks(a + b) <= marks(a) + marks(b));
    }
}

#[test]
fn twelve_levels_that_anybody_can_reach() {
    let starts: Vec<u64> = (1..=12).map(needs).collect();
    assert_eq!(starts, [0, 2, 6, 12, 20, 30, 42, 56, 72, 90, 110, 132]);
    assert_eq!(LEVELS[0], "Cygnet");
    assert_eq!(LEVELS.iter().collect::<BTreeSet<_>>().len(), 12);
    for experience in 0..300 {
        let now = level(experience);
        assert!((1..=12).contains(&now) && needs(now) <= experience);
        assert!(now == 12 || experience < needs(now + 1));
    }
    assert_eq!(level(u64::MAX), 12);
    // Every step gets longer by two points, and weeks alone make the longest within half a year.
    assert!(starts
        .windows(3)
        .all(|step| step[2] - step[1] == step[1] - step[0] + 2));
    assert!(starts.windows(2).all(|step| step[1] - step[0] <= 26));
    assert!([Tool::Post, Tool::Circle, Tool::Program]
        .iter()
        .all(|tool| (2..=12).contains(&tool.level())));
    // One useful evening: a first piece of work, of a kind that is new, in a week of its own.
    let evening = of(vec![deed(key(1), key(2), Kind::Frontier, MONDAY)]);
    let after = seen(&evening, key(1), key(1), &[], MONDAY);
    assert_eq!(
        (after.experience, after.level, after.level_name),
        (3, 2, "Paddler")
    );
    assert_eq!(after.next, 6);
}

#[test]
fn a_thousand_of_the_same_is_worth_less_than_a_little_of_everything() {
    let me = key(1);
    let busy = of((0..1_000)
        .map(|n| deed(me, key(2), Kind::Frontier, MONDAY + n))
        .collect());
    let kinds = [
        Kind::Frontier,
        Kind::RecordRun,
        Kind::BreakIt,
        Kind::Help,
        Kind::Shelf,
        Kind::Witness,
    ];
    let curious: Vec<Deed> = (0..12)
        .map(|n| Deed {
            family: format!("{}", n % 6).into(),
            ..deed(me, key(2), kinds[n % 6], MONDAY)
        })
        .collect();
    let view = |all: &Deeds| seen(all, me, me, &[], MONDAY + DAY).experience;
    assert_eq!(view(&busy), 10 + 1 + 1);
    assert_eq!(view(&of(curious)), 6 * 2 + 3 + 1);
}

#[test]
fn weeks_only_add_up_and_the_glow_forgives() {
    let me = key(1);
    let helped = [0, 1, 4, 5, 9, 30];
    let all: Vec<Deed> = helped
        .iter()
        .flat_map(|week| {
            [0, 6 * DAY, WEEK - 1].map(|at| deed(me, key(2), Kind::Help, MONDAY + week * WEEK + at))
        })
        .collect();
    let all = of(all);
    let mut before = (0, 0);
    let mut glows = Vec::new();
    for week in 0..36 {
        let view = seen(&all, me, me, &[], MONDAY + (week + 1) * WEEK - 1);
        let now = (view.weeks_helped, view.experience);
        assert!(now >= before, "week {week}");
        before = now;
        glows.extend(view.glow.then_some(week));
        let past = helped.iter().filter(|at| **at <= week).count() as u64;
        assert_eq!(view.weeks_helped, past);
        assert_eq!(view.weeks.len(), 26);
        assert!(view
            .weeks
            .windows(2)
            .all(|pair| pair[1].start == pair[0].start + WEEK));
        let last = view.weeks[25];
        assert_eq!(
            (last.start, last.helped),
            (MONDAY + week * WEEK, helped.contains(&week))
        );
        assert_eq!(last.units, if last.helped { 9 } else { 0 });
    }
    // Two of the last four weeks. A holiday costs the glow for a while and nothing else.
    assert_eq!(glows, [1, 2, 3, 4, 5, 6, 7]);
    // A week begins at midnight on Monday, and what is dated in the future has to wait.
    let view = |now| seen(&all, me, me, &[], now);
    assert_eq!(
        (view(MONDAY - 1).weeks_helped, view(MONDAY).weeks_helped),
        (0, 1)
    );
    assert_eq!(view(MONDAY).weeks[25].start, MONDAY);
    assert_eq!(view(MONDAY + WEEK - 1).weeks[25].start, MONDAY);
    assert_eq!(view(MONDAY + 5 * WEEK).past(), (9 + 3, 18));
    // At the beginning of time there are not yet 26 weeks to show.
    assert!(!view(0).weeks.is_empty() && view(0).weeks[0].start == 0);
}

#[test]
fn asking_and_puzzles_are_remembered_but_help_nobody() {
    let me = key(1);
    let all = of(vec![deed(me, key(2), Kind::Asked, MONDAY)]);
    let solved: BTreeMap<String, u64> =
        [("beads", 3), ("ruler", 2), (SECOND_LOOK, 4), ("never", 0)]
            .map(|(kind, n)| (kind.to_owned(), n))
            .into();
    let knows = BTreeSet::from([key(2)]);
    let mine = portrait(&all, &solved, me, &Reader { me, knows: &knows }, MONDAY);
    assert_eq!(
        (mine.weeks_helped, mine.record.len(), mine.glow),
        (0, 0, false)
    );
    let have: BTreeMap<&str, (u64, u64)> = mine
        .practice
        .iter()
        .map(|row| (row.id, (row.have, row.next)))
        .collect();
    assert_eq!(
        (have["hand"], have["look"], have["asked"]),
        ((5, 8), (4, 8), (1, 2))
    );
    assert_eq!(have["new"], (4, 8));
    assert_eq!(mine.experience, 3 + 3 + 1 + 3);
    // Two things to try next, and no wall of zeros.
    assert_eq!(mine.practice.iter().filter(|row| row.have == 0).count(), 2);
    let new = seen(&Deeds::default(), me, me, &[], MONDAY);
    assert!(new.practice.is_empty() && new.record.is_empty() && new.finds.is_empty());
    assert_eq!(
        (new.level, new.level_name, new.experience, new.next),
        (1, "Cygnet", 0, 2)
    );
    // Nobody else can know what I solved at my own desk.
    let other = portrait(
        &all,
        &solved,
        me,
        &Reader {
            me: key(3),
            knows: &knows,
        },
        MONDAY,
    );
    assert_eq!(
        other
            .practice
            .iter()
            .map(|row| row.id)
            .collect::<BTreeSet<_>>(),
        ["asked", "new"].into()
    );
}

#[test]
fn the_page_gets_the_shapes_it_reads() {
    let me = key(1);
    let mut all = of(half_a_year());
    all.finds.push(popperpad_commons::standing::Find {
        by: me,
        host: key(100),
        game: Ref([5; 32]),
        line: Ref([6; 32]),
        title: "5,777".into(),
        text: "Settled it.".into(),
        at: MONDAY,
    });
    let view = seen(&all, me, me, &[key(100)], MONDAY + 200 * DAY);
    let names =
        |value: &Json| -> Vec<String> { value.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(
        names(&view.brief()),
        ["level", "level_name", "xp", "xp_next", "weeks", "glow"]
    );
    let page = view.json();
    let first = |part: &str| page.get(part).unwrap().as_array().unwrap()[0].clone();
    assert_eq!(names(&page), ["experience", "record", "finds", "weeks"]);
    assert_eq!(
        names(&first("experience")),
        ["id", "title", "text", "have", "next", "at"]
    );
    assert_eq!(
        names(&first("record")),
        ["skill", "kept", "missed", "faults", "known", "unknown"]
    );
    assert_eq!(
        names(&first("finds")),
        ["ref", "title", "text", "at", "claim"]
    );
    assert_eq!(names(&first("weeks")), ["start", "helped", "units"]);
    // My own record holds everything I did, and says for how many people I know.
    let sum = |name: &str| {
        view.record
            .iter()
            .map(|row| if name == "kept" { row.kept } else { row.missed })
            .sum::<u64>()
    };
    assert_eq!((sum("kept"), sum("missed")), (272, 28));
    assert!(view
        .record
        .iter()
        .all(|row| row.known <= 1 && row.unknown <= 4));
}

#[test]
fn no_rule_about_pay_or_seats_looks_at_standing() {
    for source in [
        include_str!("../src/pay.rs"),
        include_str!("../src/seats.rs"),
        include_str!("../src/rounds.rs"),
        include_str!("../src/replay.rs"),
        include_str!("../src/moves.rs"),
        include_str!("../src/plan.rs"),
        include_str!("../src/credit.rs"),
    ] {
        assert!(!source.contains("standing::"));
    }
}

// --- boards --------------------------------------------------------------------------------------------------------

#[test]
fn a_board_shows_who_is_near() {
    let amounts: BTreeMap<Key, u64> = (1..=9).map(|n| (key(n), 10 * u64::from(n / 2))).collect();
    let near = |me: u8, around| -> Vec<(u64, u8, u64)> {
        let rows = neighbours(&amounts, key(me), around);
        rows.iter()
            .map(|row| (row.place, row.who.0[0], row.amount))
            .collect()
    };
    // 9 and 8 have 40, 7 and 6 have 30, 5 and 4 have 20, 3 and 2 have 10, 1 has nothing.
    assert_eq!(near(5, 1), [(3, 7, 30), (5, 5, 20), (5, 4, 20)]);
    assert_eq!(near(4, 1), [(3, 7, 30), (5, 4, 20), (5, 5, 20)]);
    assert_eq!(near(8, 2), [(1, 8, 40), (1, 9, 40), (3, 6, 30)]);
    assert_eq!(near(1, 1), [(7, 3, 10), (9, 1, 0)]);
    assert_eq!(near(77, 1), [(9, 1, 0)]);
    assert_eq!(near(5, 0), [(5, 5, 20)]);
    assert!(neighbours(&BTreeMap::new(), key(1), 3).is_empty());
    assert_eq!(near(5, 100).len(), 9);
}

// --- how sure to be ------------------------------------------------------------------------------------------------

/// The best thing to say for somebody who believes that `belief` of 1,000 such results are right.
fn best(belief: u64, rule: impl Fn(u64, bool) -> u64) -> Vec<u64> {
    let expects = |sure| belief * rule(sure, true) + (1_000 - belief) * rule(sure, false);
    let most = (0..=100).map(expects).max().unwrap();
    (0..=100).filter(|sure| expects(*sure) == most).collect()
}

#[test]
fn saying_what_you_believe_is_the_only_best_answer() {
    let rule = |sure, right| points(sure, right).unwrap();
    for percent in 0..=100 {
        assert_eq!(best(10 * percent, rule), [percent]);
    }
    // In between, the nearest percent, and exactly halfway both of them.
    for belief in 0..=1_000_u64 {
        let wanted: Vec<u64> = (0..=100)
            .filter(|sure: &u64| (10 * sure).abs_diff(belief) <= 5)
            .collect();
        assert_eq!(best(belief, rule), wanted);
    }
    // Tempting rules that teach people to exaggerate, or to say nothing.
    let straight = |sure: u64, right| if right { sure } else { 100 - sure };
    assert_eq!(best(600, straight), [100]);
    let brave = |sure: u64, right| {
        if right {
            sure * sure
        } else {
            10_000 - sure * sure
        }
    };
    assert_eq!(best(600, brave), [100]);
    let shy = |sure: u64, _| 100 - sure.abs_diff(50);
    assert_eq!(best(900, shy), [50]);
}

#[test]
fn points_go_from_nothing_to_full() {
    assert_eq!((points(100, true), points(0, false)), (Ok(FULL), Ok(FULL)));
    assert_eq!((points(100, false), points(0, true)), (Ok(0), Ok(0)));
    assert_eq!(
        (points(50, true), points(50, false)),
        (Ok(7_500), Ok(7_500))
    );
    assert!(points(101, true).is_err());
    assert_eq!(score(&[(50, true); 5]), 75);
    assert_eq!(score(&[(100, true), (0, false)]), 100);
    assert_eq!((score(&[]), score(&[(100, false)])), (0, 0));
}

#[test]
fn calibration_compares_words_with_what_came_true() {
    let mut said = vec![(95, true); 7];
    said.extend([(95, false); 3]);
    said.extend([
        (5, false),
        (9, false),
        (10, true),
        (60, true),
        (61, false),
        (90, true),
    ]);
    let groups: Vec<_> = calibration(&said)
        .iter()
        .map(|one| (one.count, one.said, one.right))
        .collect();
    assert_eq!(
        groups,
        [
            (2, 7, 0),
            (1, 10, 100),
            (1, 60, 100),
            (2, 76, 50),
            (10, 95, 70)
        ]
    );
    assert!(calibration(&[]).is_empty());
}

#[test]
fn an_order_between_two_keys_of_one_person_is_for_a_stranger() {
    let mut world = World::new();
    world.work("ana", "ben", 5, None);
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    let all = deeds(&world, &[]);
    let stranger = seen(&all, ben, key(9), &[], world.now);
    assert_eq!(
        (stranger.record[0].kept, stranger.record[0].unknown),
        (0, 1)
    );
    let friend = seen(&all, ben, key(9), &[ana], world.now);
    assert_eq!((friend.record[0].kept, friend.record[0].known), (1, 1));
}
