//! Promises between people, read by readers who know different parts of the same lines.

mod common;
mod swaps;

use common::games::sweep;
use common::world::World;
use popperpad_commons::credit::{
    checked, closed_both_ways, duties, feeds, find_circles, fold, fold_feeds, Broke, Circle,
    Closing, Give, Ledger, Memo, Offer, Order, Proposal, State, Task, Trust, Why, KINDS, MAX_TRIES,
};
use popperpad_commons::standing::{records, Deeds, Reader};
use popperpad_commons::value::MAX_INT;
use popperpad_commons::{object, Entry, Json, Key, Ref};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use swaps::{ask, keep_file, sweep_round, unsigned, Ask, Checker, EVERY};

const NAMES: [&str; 5] = ["ana", "ben", "cleo", "dan", "eva"];

/// The same numbers in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % below as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.roll(i + 1));
        }
    }
}

/// (who owes, who is owed, how much)
type Owed<'a> = (&'a str, &'a str, u64);

// --- promises ------------------------------------------------------------------------------------------------------

#[test]
fn a_promise_is_made_moved_and_kept() {
    let mut world = World::new();
    let [ana, ben, cleo] = ["ana", "ben", "cleo"].map(|name| world.id(name));
    world.work("ana", "ben", 10, None);
    assert_eq!(world.book().owes(ana, ben), 10);
    world.work("ben", "cleo", 4, Some("ana"));
    let book = world.book();
    assert_eq!((book.owes(ana, ben), book.owes(ana, cleo)), (6, 4));
    // Cleo spends what Ana owes her on work by Ana. That promise is kept and gone.
    world.work("cleo", "ana", 3, Some("ana"));
    world.give("ben", "ana", "ana", 1);
    let book = world.book();
    assert_eq!((book.owes(ana, ben), book.owes(ana, cleo)), (5, 1));
    assert_eq!((book.issued(ana), book.redeemed(ana)), (10, 4));
    assert_eq!(
        (
            book.worked(ana, ben),
            book.worked(ben, cleo),
            book.worked(cleo, ana)
        ),
        (10, 4, 3)
    );
    assert_eq!(book.position(ana), -6);
    assert!(book.faults.is_empty());
}

#[test]
fn promises_are_set_aside_until_the_order_is_over() {
    let mut world = World::new();
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    world.work("ana", "ben", 10, None);
    let pay = |to| Ask {
        paid_with: Some("ana"),
        ..ask(to, 7)
    };
    let order = world.order("ben", pay("cleo"));
    let book = world.book();
    let sums = |book: &Ledger| {
        (
            book.owes(ana, ben),
            book.reserved(ben, ana),
            book.spendable(ben, ana),
            book.short(ben, ana),
        )
    };
    assert_eq!(sums(&book), (10, 7, 3, 0));
    // A second one is not covered while the first is open.
    let second = world.order("ben", pay("dan"));
    let book = world.book();
    assert_eq!(sums(&book), (10, 7, 0, 4));
    assert!(book.deals[&order].covered && !book.deals[&second].covered);
    // Cleo says no, so the second one is.
    world.reply("cleo", order, None);
    let book = world.book();
    assert_eq!(book.deals[&order].state, State::Refused);
    assert!(book.deals[&second].covered);
    assert_eq!(sums(&book), (10, 7, 3, 0));
    // Dan lets the time pass. Only his own feed can tell.
    world.now += 100;
    world.note(&["ben", "cleo"]);
    assert_eq!(world.book().deals[&second].state, State::Open);
    world.note(&["dan"]);
    let book = world.book();
    assert_eq!(book.deals[&second].state, State::Missed);
    assert_eq!(sums(&book), (10, 0, 10, 0));
}

#[test]
fn an_answer_counts_only_in_time_and_only_from_the_one_who_was_asked() {
    let mut world = World::new();
    let start = world.now;
    let cases: [(&str, u64, State); 4] = [
        ("ben", 99, State::Done),
        ("ben", 100, State::Missed),
        ("cleo", 50, State::Open),
        ("ana", 50, State::Open),
    ];
    for (who, after, wanted) in cases {
        let mut world = World::new();
        world.now = start;
        let order = world.order("ana", ask("ben", 5));
        world.now += after;
        world.reply(who, order, Some(6));
        assert_eq!(world.book().deals[&order].state, wanted, "{who} {after}");
    }
    // A wrong answer can be corrected, a no is final, and bytes that did not arrive are nobody's fault.
    let order = world.order("ana", ask("ben", 5));
    let slip = world.reply("ben", order, Some(7));
    let good = world.reply("ben", order, Some(6));
    let deal = world.book().deals[&order].clone();
    assert_eq!(
        (deal.state, deal.paid(), deal.helps[0].line),
        (State::Done, 1, good)
    );
    assert_eq!(deal.wrong, [(world.id("ben"), slip)]);
    let order = world.order("ana", ask("ben", 5));
    world.reply("ben", order, None);
    world.reply("ben", order, Some(6));
    assert_eq!(world.book().deals[&order].state, State::Refused);
    let order = world.order("ana", ask("ben", 5));
    let body = object! {"order" => order, "answer" => Ref([7; 32]), "window" => Json::Null};
    world.say("ben", "deliver", body);
    world.now += 200;
    world.note(&["ben"]);
    let deal = world.book().deals[&order].clone();
    assert_eq!((deal.state, deal.lost()), (State::Waiting, 0));
}

#[test]
fn a_reader_who_cannot_tell_blames_nobody() {
    let mut world = World::new();
    let order = world.order_in("odd", "ana", ask("ben", 5));
    world.reply("ben", order, Some(6));
    world.now += 200;
    world.note(&["ben"]);
    let deal = world.book().deals[&order].clone();
    assert_eq!((deal.state, deal.wrong.len()), (State::Waiting, 0));
}

#[test]
fn anybody_may_help_for_thanks_and_nobody_twice() {
    let mut world = World::new();
    let open = Ask {
        to: None,
        ..ask("", 0)
    };
    let order = world.order("ana", open);
    for (who, double) in [("ben", 6), ("ben", 6), ("cleo", 7), ("dan", 6), ("ana", 6)] {
        world.reply(who, order, Some(double));
    }
    let book = world.book();
    let deal = &book.deals[&order];
    let helped: BTreeSet<Key> = deal.helps.iter().map(|help| help.by).collect();
    assert_eq!(deal.state, State::Done);
    assert_eq!(helped, ["ben", "dan"].map(|name| world.id(name)).into());
    assert_eq!((deal.helps.len(), deal.wrong.len()), (2, 1));
    assert_eq!(book.balances().count(), 0);
}

#[test]
fn games_that_pay_in_promises_make_debts_of_their_hosts() {
    let mut world = World::new();
    let game = world.open("host", &sweep());
    sweep_round(&mut world, &game, 0, &[("ana", 2), ("ben", 1), ("host", 1)]);
    let read = world.read(&game);
    let [host, ana, ben] = ["host", "ana", "ben"].map(|name| world.id(name));
    let owed = (read.owed[&ana], read.owed[&ben]);
    assert!(owed.0 > 0 && owed.1 > 0 && read.owed[&host] > 0);
    let twice = [(&game, &read), (&game, &read)];
    let book = world.book_with(world.all(), &twice);
    assert_eq!((book.owes(host, ana), book.owes(host, ben)), owed);
    assert_eq!(book.worked(host, ana), owed.0);
    // What the host paid itself is nothing, and a game in another unit is settled somewhere else.
    assert_eq!(book.issued(host), owed.0 + owed.1);
    let mut other = game.clone();
    other.unit = "euros".into();
    let book = world.book_with(world.all(), &[(&other, &read)]);
    assert_eq!(book.balances().count(), 0);
}

#[test]
fn what_people_say_to_themselves_makes_nothing_for_others() {
    let mut world = World::new();
    let ana = world.id("ana");
    for (kind, body) in [
        ("order", {
            let task = object! {"family" => "toy", "params" => object! {}, "shard" => Json::Null};
            world.order_body("ana", &ask("ana", 5), task)
        }),
        (
            "give",
            object! {"to" => ana, "issuer" => ana, "amount" => 5, "text" => ""},
        ),
        (
            "give",
            object! {"to" => world.id("ben"), "issuer" => world.id("cleo"), "amount" => 5, "text" => ""},
        ),
    ] {
        world.say("ana", kind, body);
    }
    let book = world.book();
    assert!(book.deals.is_empty() && book.gives.len() == 1);
    assert_eq!(book.balances().count(), 0);
    assert_eq!(book.short(ana, world.id("cleo")), 5);
}

#[test]
fn a_ring_of_payments_out_of_nothing_stays_uncovered() {
    let mut world = World::new();
    for (from, to) in [("ben", "cleo"), ("cleo", "dan"), ("dan", "ben")] {
        world.give(from, to, "ana", 100);
    }
    assert_eq!(world.book().balances().count(), 0);
    // One real promise moves once around the ring, and it is still one promise.
    world.give("ana", "ben", "ana", 100);
    let book = world.book();
    let ana = world.id("ana");
    let all: Vec<_> = book.balances().collect();
    assert_eq!(all, [(ana, world.id("ben"), 100)]);
}

// --- every history -------------------------------------------------------------------------------------------------

/// People who order, answer, refuse, stay silent, give away more than they have, and close circles, at random.
fn history(seed: u64, steps: usize) -> World {
    let (mut dice, mut world) = (Dice(seed), World::new());
    let mut orders: Vec<(&str, Ref)> = Vec::new();
    let mut circles: Vec<(Vec<&str>, &str, Ref)> = Vec::new();
    for _ in 0..steps {
        world.now += dice.roll(12) as u64;
        let mut cast = NAMES;
        dice.shuffle(&mut cast);
        let [who, to, ..] = cast;
        // Few people whose promises go round, so that many lines spend from the same pot.
        let issuer = NAMES[dice.roll(2)];
        let amount = 1 + dice.roll(9) as u64;
        match dice.roll(13) {
            0..=2 => {
                let made = world.order(who, ask(to, amount));
                orders.push((to, made));
            }
            3 | 4 => {
                let paid_with = [issuer, to][dice.roll(2)];
                let made = world.order(
                    who,
                    Ask {
                        paid_with: Some(paid_with),
                        ..ask(to, amount)
                    },
                );
                orders.push((to, made));
            }
            5..=7 if !orders.is_empty() => {
                let (to, order) = orders.swap_remove(dice.roll(orders.len()));
                world.reply(
                    to,
                    order,
                    [Some(6), Some(6), Some(6), Some(7), None][dice.roll(5)],
                );
            }
            8 => {
                world.give(who, to, [issuer, to][dice.roll(2)], amount);
            }
            9 => {
                world.give(who, to, who, amount);
            }
            10 => {
                let size = 2 + dice.roll(3);
                let ring: Vec<&str> = cast[..size].to_vec();
                let debts: Vec<_> = (0..size)
                    .map(|i| (ring[i], ring[(i + 1) % size], amount))
                    .collect();
                let until = world.now + 5 + dice.roll(60) as u64;
                let circle = world.circle(who, &debts, to, until);
                circles.push((ring, to, circle));
            }
            11 if !circles.is_empty() => {
                let (ring, closer, circle) = circles[dice.roll(circles.len())].clone();
                for who in ring {
                    if dice.roll(3) > 0 {
                        world.agree(who, circle);
                    }
                }
                if dice.roll(2) == 0 {
                    world.close(closer, circle, dice.roll(5) > 0);
                }
            }
            _ => world.note(&[who]),
        }
    }
    world
}

#[test]
fn no_promise_is_ever_lost_or_made_out_of_nothing() {
    let mut seen = BTreeSet::new();
    for seed in 0..30 {
        let mut world = history(seed, 150);
        let ids = NAMES.map(|name| world.id(name));
        let book = world.book();
        for issuer in ids {
            let held: u64 = ids.iter().map(|holder| book.owes(issuer, *holder)).sum();
            assert_eq!(
                held + book.redeemed(issuer),
                book.issued(issuer),
                "seed {seed}"
            );
            assert_eq!(book.owes(issuer, issuer), 0);
            for holder in ids {
                let (owed, aside) = (book.owes(issuer, holder), book.reserved(holder, issuer));
                assert!(aside <= owed);
                assert!(book.spendable(holder, issuer) <= owed - aside);
                // The reasons add up to the balance.
                let sum: i128 = book.items(holder, issuer).iter().fold(0, |sum, item| {
                    let sign = if item.why.adds() { 1 } else { -1 };
                    sum + sign * i128::from(item.amount)
                });
                assert_eq!(sum, i128::from(owed));
                seen.extend(book.items(holder, issuer).iter().map(|item| item.why));
            }
        }
        assert_eq!(ids.iter().map(|who| book.position(*who)).sum::<i128>(), 0);
        seen.extend(
            book.circles
                .values()
                .filter(|ring| ring.state == Closing::Done)
                .map(|_| Why::Circle),
        );
    }
    // Every reason but games came up, or the test would show less than it says.
    assert_eq!(seen.len(), 9, "{seen:?}");
}

/// Everything a reader has accepted: spending that counts, orders that are over, circles that are closed.
#[derive(Default)]
struct Accepted {
    spent: BTreeMap<(Ref, Key), u64>,
    orders: BTreeMap<Ref, State>,
    circles: BTreeMap<Ref, Closing>,
    came: BTreeMap<(Key, Key), u64>,
}

fn accepted(book: &Ledger, ids: &[Key]) -> Accepted {
    let mut out = Accepted::default();
    for (id, deal) in &book.deals {
        if deal.covered && deal.order.price > 0 {
            out.spent.insert((*id, deal.order.author), deal.paid());
        }
        if matches!(deal.state, State::Done | State::Refused | State::Missed) {
            out.orders.insert(*id, deal.state);
        }
    }
    let rings = book
        .circles
        .iter()
        .filter(|(_, ring)| ring.state != Closing::Open);
    out.circles = rings.map(|(id, ring)| (*id, ring.state)).collect();
    for (holder, issuer) in ids.iter().flat_map(|a| ids.iter().map(move |b| (*a, *b))) {
        let items = book.items(holder, issuer);
        for item in items.iter().filter(|item| !item.why.adds()) {
            out.spent.insert((item.line, issuer), item.amount);
        }
        let came = items
            .iter()
            .filter(|item| item.why.adds())
            .map(|item| item.amount)
            .sum();
        out.came.insert((holder, issuer), came);
    }
    out
}

fn still_holds(before: &Accepted, after: &Accepted, when: &str) {
    for (line, amount) in &before.spent {
        assert!(
            after.spent.get(line).is_some_and(|now| now >= amount),
            "{when}: spending was refused later"
        );
    }
    for (id, state) in &before.orders {
        assert_eq!(
            after.orders.get(id),
            Some(state),
            "{when}: an order changed its mind"
        );
    }
    for (id, state) in &before.circles {
        assert_eq!(
            after.circles.get(id),
            Some(state),
            "{when}: a circle changed its mind"
        );
    }
    for (pair, amount) in &before.came {
        assert!(
            after.came[pair] >= *amount,
            "{when}: a payment was taken back"
        );
    }
}

#[test]
fn what_one_reader_accepts_every_reader_who_knows_more_accepts() {
    for seed in 0..25 {
        let mut world = history(1_000 + seed, 90);
        let ids = NAMES.map(|name| world.id(name));
        let mut lines = world.all();
        Dice(seed).shuffle(&mut lines);
        let mut before = Accepted::default();
        for known in (0..=lines.len()).step_by(3).chain([lines.len()]) {
            let after = accepted(&world.book_of(lines[..known].to_vec()), &ids);
            still_holds(&before, &after, &format!("seed {seed}, {known} lines"));
            before = after;
        }
        // The order in which lines arrive changes nothing at all.
        let (all, other) = (world.book(), world.book_of(lines));
        assert_eq!(
            all.balances().collect::<Vec<_>>(),
            other.balances().collect::<Vec<_>>()
        );
        assert_eq!(all.deals, other.deals);
    }
}

/// The tempting other rule: pass over what is not covered and take the next.
fn skipping(spends: &[(&str, u64)], have: u64) -> Vec<String> {
    let mut left = have;
    let mut out = Vec::new();
    for (line, amount) in spends {
        if *amount <= left {
            left -= amount;
            out.push((*line).to_owned());
        }
    }
    out
}

#[test]
fn skipping_what_is_not_covered_would_take_accepted_payments_back() {
    // Ben was promised 5 and later 5 more. He gives 8 to Cleo, then 4 to Dan.
    let mut world = World::new();
    let [ana, ben, cleo, dan] = ["ana", "ben", "cleo", "dan"].map(|name| world.id(name));
    world.give("ana", "ben", "ana", 5);
    let news = world.give("cleo", "ben", "ana", 5);
    world.give("ben", "cleo", "ana", 8);
    world.give("ben", "dan", "ana", 4);
    let spends = [("cleo", 8), ("dan", 4)];
    assert_eq!(skipping(&spends, 5), ["dan"]);
    // One more payment becomes known, and the one to Dan that was accepted is refused.
    assert_eq!(skipping(&spends, 10), ["cleo"]);

    // Here, the first one holds back the second, so news only ever adds.
    world.give("ana", "cleo", "ana", 5);
    let without = |line: Ref| {
        world
            .all()
            .into_iter()
            .filter(move |entry| entry.id != line)
            .collect()
    };
    let before = world.book_of(without(news));
    assert_eq!(
        (
            before.owes(ana, cleo),
            before.owes(ana, dan),
            before.owes(ana, ben)
        ),
        (5, 0, 5)
    );
    let after = world.book();
    assert_eq!(
        (
            after.owes(ana, cleo),
            after.owes(ana, dan),
            after.owes(ana, ben)
        ),
        (8, 0, 2)
    );
    assert_eq!(after.short(ben, ana), 2);
}

// --- two stories ---------------------------------------------------------------------------------------------------

#[test]
fn a_feed_ends_where_its_two_stories_part() {
    let mut world = World::new();
    let [ana, ben, cleo, dan] = ["ana", "ben", "cleo", "dan"].map(|name| world.id(name));
    world.give("ana", "ben", "ana", 10);
    world.note(&["ben"]);
    world.give("ben", "cleo", "ana", 10);
    let body = object! {"to" => dan, "issuer" => ana, "amount" => 10, "text" => ""};
    let other = world.other_story("ben", "give", body);
    world.now += 5;
    world.give("ben", "cleo", "ana", 1);
    let mut lines = world.all();
    assert_eq!(world.book_of(lines.clone()).owes(ana, cleo), 10);
    lines.push(other.clone());
    let book = world.book_of(lines);
    // Neither story counts, and everybody can check the proof.
    assert_eq!(
        (
            book.owes(ana, ben),
            book.owes(ana, cleo),
            book.owes(ana, dan)
        ),
        (10, 0, 0)
    );
    let [fault] = &book.faults[..] else {
        panic!("one fault");
    };
    assert_eq!(
        (fault.who, fault.what, fault.lines.contains(&other.id)),
        (ben, Broke::TwoStories, true)
    );
    assert!(book.feeds[&ben].ended && book.feeds[&ben].lines.len() == 1);
    assert!(book
        .explain(ben, ana, None, |_| "X".into())
        .iter()
        .any(|line| line.contains("contradicts itself")));
}

#[test]
fn a_store_that_checked_every_chain_can_leave_out_other_lines() {
    for seed in 0..10 {
        let mut world = history(2_000 + seed, 90);
        let ids = NAMES.map(|name| world.id(name));
        let heads = ids.map(|who| {
            let feed = world
                .people
                .values()
                .find(|person| person.id == who)
                .map(|person| &person.feed);
            (
                who,
                feed.and_then(|feed| feed.last()).map_or(0, |last| last.at),
            )
        });
        let mut swaps: Vec<Arc<Entry>> = world.all();
        swaps.retain(|line| KINDS.contains(&line.kind.as_str()));
        assert!(swaps.len() < world.all().len());
        Dice(seed).shuffle(&mut swaps);
        let judge = Checker {
            world: &world,
            checks: Cell::new(0),
        };
        let some = fold_feeds(checked(swaps.clone(), heads), [], &judge, &mut Memo::new());
        let all = world.book();
        assert_eq!(
            some.balances().collect::<Vec<_>>(),
            all.balances().collect::<Vec<_>>()
        );
        assert!(some.deals == all.deals && some.circles == all.circles);
        for who in ids {
            assert_eq!(duties(&some, who, world.now), duties(&all, who, world.now));
        }
        // Without the heads, a line that is left out is a gap, and what stands behind it is not believed.
        assert!(fold(swaps, [], &judge, &mut Memo::new()).deals.len() < all.deals.len());
    }
}

#[test]
fn a_feed_counts_up_to_its_first_gap_or_wrong_date() {
    let key = Key([1; 32]);
    let line =
        |seq, prev: Option<Ref>, at| unsigned(key, seq, prev, at, "note", object! {"n" => seq});
    let first = line(0, None, 50);
    let second = line(1, Some(first.id), 60);
    let third = line(2, Some(second.id), 60);
    let read = |lines: &[&Arc<Entry>]| {
        let feed = feeds(lines.iter().map(|line| Arc::clone(line)))
            .remove(&key)
            .unwrap();
        (feed.lines.len(), feed.ended, feed.proof.is_some())
    };
    assert_eq!(read(&[&third, &first, &second, &first]), (3, false, false));
    assert_eq!(read(&[&third, &first]), (1, false, false));
    assert_eq!(read(&[&third]), (0, false, false));
    let early = line(1, Some(first.id), 49);
    assert_eq!(read(&[&first, &early]), (1, true, true));
    // Not following the last line is another story, even without two lines of one number.
    let stray = line(1, Some(Ref([9; 32])), 60);
    assert_eq!(read(&[&first, &stray]), (0, true, true));
    let twin = line(1, Some(first.id), 61);
    assert_eq!(read(&[&first, &second, &third, &twin]), (1, true, true));
}

// --- circles -------------------------------------------------------------------------------------------------------

/// Ana owes Ben, Ben owes Cleo, Cleo owes Ana, and somebody proposes to cancel five of each.
fn debts(world: &mut World) -> Ref {
    for (from, to, amount) in [("ana", "ben", 5), ("ben", "cleo", 8), ("cleo", "ana", 6)] {
        world.give(from, to, from, amount);
    }
    let edges = [("ana", "ben", 5), ("ben", "cleo", 5), ("cleo", "ana", 5)];
    world.circle("ana", &edges, "cleo", world.now + 50)
}

#[test]
fn a_circle_changes_what_people_owe_and_nobodys_position() {
    let mut world = World::new();
    let circle = debts(&mut world);
    let ids = ["ana", "ben", "cleo"].map(|name| world.id(name));
    let [ana, ben, cleo] = ids;
    let before = world.book();
    let close = |book: &Ledger, now| {
        let all = duties(book, cleo, now);
        all.iter()
            .any(|duty| duty.task == Task::Close && duty.id == circle)
    };
    world.agree("ben", circle);
    assert!(!close(&world.book(), world.now));
    // An outsider's yes is not one of the three.
    world.agree("dan", circle);
    let agreed = world.book().circles[&circle].agreed.clone();
    assert_eq!(
        agreed.into_keys().collect::<BTreeSet<_>>(),
        [ana, ben].into()
    );
    world.agree("cleo", circle);
    assert!(close(&world.book(), world.now) && !close(&world.book(), world.now + 50));
    assert_eq!(world.book().reserved(ben, ana), 5);
    world.close("cleo", circle, true);
    let after = world.book();
    assert_eq!(after.circles[&circle].state, Closing::Done);
    assert_eq!(
        (
            after.owes(ana, ben),
            after.owes(ben, cleo),
            after.owes(cleo, ana)
        ),
        (0, 3, 1)
    );
    for who in ids {
        assert_eq!(before.position(who), after.position(who));
        assert_eq!(after.redeemed(who), 5);
    }
    assert!(!close(&after, world.now));
}

#[test]
fn a_circle_needs_every_yes_and_ends_with_a_no_or_with_silence() {
    let story = |tell: &dyn Fn(&mut World, Ref)| {
        let mut world = World::new();
        let circle = debts(&mut world);
        tell(&mut world, circle);
        let book = world.book();
        let held: u64 = [("ben", "ana"), ("cleo", "ben"), ("ana", "cleo")]
            .map(|(holder, issuer)| book.reserved(world.id(holder), world.id(issuer)))
            .iter()
            .sum();
        (book.circles[&circle].state, held)
    };
    let all = |world: &mut World, circle| {
        world.agree("ben", circle);
        world.agree("cleo", circle);
    };
    assert_eq!(story(&|_, _| {}), (Closing::Open, 5));
    assert_eq!(
        story(&|world, circle| all(world, circle)),
        (Closing::Open, 15)
    );
    let refused = |world: &mut World, circle| {
        all(world, circle);
        world.close("cleo", circle, false);
    };
    assert_eq!(story(&refused), (Closing::Off, 0));
    // Only the closer closes.
    let meddler = |world: &mut World, circle| {
        all(world, circle);
        world.close("ben", circle, true);
        world.close("dan", circle, false);
    };
    assert_eq!(story(&meddler), (Closing::Open, 15));
    let missing = |world: &mut World, circle| {
        world.agree("cleo", circle);
        world.close("cleo", circle, true);
    };
    assert_eq!(story(&missing), (Closing::Open, 10));
    let silent = |world: &mut World, circle| {
        missing(world, circle);
        world.now += 50;
        world.agree("ben", circle);
    };
    assert_eq!(story(&silent), (Closing::Off, 0));
    let sleepy = |world: &mut World, circle| {
        all(world, circle);
        world.now += 50;
        world.close("cleo", circle, true);
    };
    assert_eq!(story(&sleepy), (Closing::Off, 0));
}

#[test]
fn a_closer_who_says_yes_and_no_is_caught() {
    // Both lines in one feed: the first one counts, and the pair is the proof.
    let mut world = World::new();
    let circle = debts(&mut world);
    world.agree("ben", circle);
    world.agree("cleo", circle);
    let yes = world.close("cleo", circle, true);
    let no = world.close("cleo", circle, false);
    let (book, cleo) = (world.book(), world.id("cleo"));
    assert_eq!(book.circles[&circle].state, Closing::Done);
    assert_eq!(book.faults.len(), 1);
    assert_eq!(
        (book.faults[0].who, book.faults[0].what),
        (cleo, Broke::ClosedBothWays)
    );
    assert_eq!(book.faults[0].lines, [yes, no]);
    let feed = &world.people["cleo"].feed;
    let (yes, no) = (&feed[feed.len() - 2], &feed[feed.len() - 1]);
    assert!(closed_both_ways(yes, no) && closed_both_ways(no, yes));
    assert!(!closed_both_ways(yes, yes) && !closed_both_ways(yes, &feed[0]));

    // A yes for some and a no for others: two stories, so neither counts for whoever has seen both.
    let mut world = World::new();
    let circle = debts(&mut world);
    world.agree("ben", circle);
    world.agree("cleo", circle);
    world.close("cleo", circle, true);
    let other = world.other_story(
        "cleo",
        "circle",
        object! {"close" => circle, "done" => false},
    );
    let mut lines = world.all();
    lines.push(other);
    let book = world.book_of(lines);
    assert_eq!(
        (book.faults[0].who, book.faults[0].what),
        (cleo, Broke::TwoStories)
    );
    assert_eq!(book.circles[&circle].state, Closing::Off);
    assert_eq!(book.owes(world.id("ana"), world.id("ben")), 5);
}

#[test]
fn a_circle_in_which_somebody_wins_is_refused() {
    let mut world = World::new();
    let until = world.now + 50;
    let good: [Owed<'_>; 3] = [("ana", "ben", 5), ("ben", "cleo", 5), ("cleo", "ana", 5)];
    let mut read = |debts: &[Owed<'_>], until| {
        world.circle("ana", debts, "cleo", until);
        Circle::read(world.people["ana"].last())
    };
    assert!(read(&good, until).is_ok());
    let bad: [&[Owed<'_>]; 7] = [
        &[("ana", "ben", 5), ("ben", "cleo", 5), ("cleo", "ana", 4)],
        &[("ana", "ben", 5), ("ben", "cleo", 5)],
        &[("ana", "ben", 5)],
        &[("ana", "ana", 5), ("ben", "ben", 5)],
        &[("ana", "ben", 0), ("ben", "ana", 0)],
        &[("ana", "ben", 5), ("ana", "ben", 5), ("ben", "ana", 10)],
        &[],
    ];
    for debts in bad {
        assert!(read(debts, until).is_err(), "{debts:?}");
    }
    assert!(read(&good, 1_000).is_err());
    // Somebody else's promise in place of the debtor's own.
    let mut body = world.people["ana"].feed[0].body.clone();
    let text = popperpad_commons::value::encode(&body).unwrap();
    let (ana, ben) = (world.id("ana").to_string(), world.id("ben").to_string());
    let row = format!("[\"{ana}\",\"{ben}\",\"{ana}\",5]");
    let changed = String::from_utf8(text)
        .unwrap()
        .replace(&row, &format!("[\"{ana}\",\"{ben}\",\"{ben}\",5]"));
    body = popperpad_core::json::loads(&changed).unwrap();
    world.say("ana", "circle", body);
    assert!(Circle::read(world.people["ana"].last()).is_err());
    // Two circles may share people.
    let mut read = |debts: &[Owed<'_>]| {
        world.circle("ana", debts, "cleo", until);
        Circle::read(world.people["ana"].last())
    };
    assert!(read(&[
        ("ana", "ben", 5),
        ("ben", "ana", 2),
        ("ben", "cleo", 3),
        ("cleo", "ana", 3)
    ])
    .is_ok());
}

#[test]
fn a_yes_without_the_promise_behind_it_closes_nothing() {
    let mut world = World::new();
    let circle = debts(&mut world);
    // Ben gives away what he would have to give up, just before he agrees.
    world.give("ben", "dan", "ana", 1);
    world.agree("ben", circle);
    world.agree("cleo", circle);
    world.close("cleo", circle, true);
    let book = world.book();
    assert_eq!(book.circles[&circle].state, Closing::Open);
    let cleo = world.id("cleo");
    assert!(!duties(&book, cleo, world.now)
        .iter()
        .any(|duty| duty.task == Task::Close));
    // Once more has come in, everybody who sees it agrees that it is closed.
    world.give("ana", "ben", "ana", 1);
    assert_eq!(world.book().circles[&circle].state, Closing::Done);
}

#[test]
fn circles_are_found_and_clear_what_they_say() {
    let mut world = World::new();
    let debts = [
        ("ana", "ben", 10),
        ("ben", "cleo", 7),
        ("cleo", "ana", 9),
        ("cleo", "dan", 5),
        ("dan", "ana", 5),
        ("ben", "ana", 2),
        ("eva", "ana", 50),
    ];
    for (from, to, amount) in debts {
        world.give(from, to, from, amount);
    }
    let ids: BTreeMap<Key, &str> = NAMES.map(|name| (world.id(name), name)).into();
    let mut seen: BTreeMap<Key, u64> = ids.keys().map(|who| (*who, 100)).collect();
    seen.insert(world.id("cleo"), 200);
    let named = |all: &[Proposal]| -> Vec<(Vec<Owed<'_>>, &str)> {
        let rows = all.iter().map(|one| {
            let mut debts: Vec<_> = one
                .debts
                .iter()
                .map(|debt| (ids[&debt.debtor], ids[&debt.creditor], debt.amount))
                .collect();
            debts.sort_unstable();
            (debts, ids[&one.closer])
        });
        rows.collect()
    };
    let book = world.book();
    let found = find_circles(&book, &seen, 50, 4, None);
    assert_eq!(
        named(&found),
        [
            (
                vec![("ana", "ben", 7), ("ben", "cleo", 7), ("cleo", "ana", 7)],
                "cleo"
            ),
            (
                vec![("ana", "ben", 2), ("ben", "ana", 2)],
                named(&found)[1].1
            ),
        ]
    );
    // Longer ones only if they are wanted, and nobody who is asleep.
    assert_eq!(find_circles(&book, &seen, 50, 2, None).len(), 1);
    assert_eq!(named(&find_circles(&book, &seen, 150, 4, None)).len(), 0);
    let dan = world.id("dan");
    let mine = find_circles(&book, &seen, 50, 4, Some(dan));
    assert_eq!(
        named(&mine),
        [(
            vec![
                ("ana", "ben", 5),
                ("ben", "cleo", 5),
                ("cleo", "dan", 5),
                ("dan", "ana", 5)
            ],
            "cleo"
        )]
    );

    // Everybody takes up what was found. Positions stay, debts shrink, nothing more is left to find.
    let before: Vec<i128> = ids.keys().map(|who| book.position(*who)).collect();
    let until = world.now + 10;
    for one in &found {
        let line = world.say("eva", "circle", one.json(until));
        for debt in &one.debts {
            world.agree(ids[&debt.creditor], line);
        }
        world.close(ids[&one.closer], line, true);
    }
    let after = world.book();
    assert!(after
        .circles
        .values()
        .all(|ring| ring.state == Closing::Done));
    assert_eq!(
        ids.keys()
            .map(|who| after.position(*who))
            .collect::<Vec<_>>(),
        before
    );
    let total = |book: &Ledger| book.balances().map(|(_, _, units)| units).sum::<u64>();
    assert_eq!(total(&book) - total(&after), 3 * 7 + 2 * 2);
    assert!(find_circles(&after, &seen, 50, 4, None).is_empty());
}

// --- kept files ----------------------------------------------------------------------------------------------------

#[test]
fn a_kept_file_is_paid_for_each_window_that_was_answered_or_quiet_after_a_right_answer() {
    let mut world = World::new();
    let kept = keep_file(&mut world, 3, 5);
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    let deal = |world: &World| world.book().deals[&kept.order].clone();
    let todo = |world: &World, who, now| -> Vec<(Task, Option<u64>, u64)> {
        let all = duties(&world.book(), who, now);
        all.iter()
            .map(|duty| (duty.task, duty.window, duty.before))
            .collect()
    };
    assert_eq!(todo(&world, ben, world.now), [(Task::Show, None, kept.due)]);
    kept.show(&mut world);
    assert_eq!(deal(&world).state, State::Running);
    assert_eq!(world.book().coming(ana, ben), 15);

    // Window 0: asked and answered.
    world.now = kept.due;
    assert_eq!(
        todo(&world, ana, world.now),
        [(Task::Ask, Some(0), kept.due + EVERY)]
    );
    let nonce = kept.ask(&mut world, 0);
    assert_eq!(todo(&world, ana, world.now), []);
    assert_eq!(
        todo(&world, ben, world.now),
        [(Task::Answer, Some(0), kept.due + EVERY)]
    );
    let raw = kept.answer(&nonce, 0);
    kept.deliver(&mut world, Some(0), raw);
    assert_eq!(world.book().owes(ana, ben), 3);

    // Window 1: the owner stays silent, and it counts once her feed has passed it.
    world.now = kept.due + 2 * EVERY - 1;
    world.note(&["ana"]);
    assert_eq!(world.book().owes(ana, ben), 3);
    world.now += 1;
    world.note(&["ana"]);
    assert_eq!(world.book().owes(ana, ben), 6);

    // Window 2: the wrong leaves, then nothing. The keeper's own feed shows that the time is over.
    kept.ask(&mut world, 2);
    let mut wrong = kept.answer(&swaps::nonce(2), 2);
    wrong[5] ^= 1;
    kept.deliver(&mut world, Some(2), wrong);
    world.now += EVERY;
    world.note(&["ana"]);
    assert_eq!(deal(&world).windows[&2], State::Open);
    world.note(&["ben"]);
    let book = world.book();
    assert_eq!(book.deals[&kept.order].windows[&2], State::Missed);
    assert_eq!((book.owes(ana, ben), book.coming(ana, ben)), (6, 6));

    // Window 3: right, but one second late.
    let nonce = kept.ask(&mut world, 3);
    world.now += EVERY;
    let raw = kept.answer(&nonce, 3);
    kept.deliver(&mut world, Some(3), raw);
    assert_eq!(deal(&world).windows[&3], State::Missed);

    // Window 4 passes in silence. The last question failed, so it does not count: two of five were paid.
    world.now += EVERY;
    world.note(&["ana"]);
    let book = world.book();
    let deal = &book.deals[&kept.order];
    assert_eq!(
        (deal.state, deal.paid(), deal.lost(), deal.silent),
        (State::Done, 2, 3, 1)
    );
    assert_eq!((book.owes(ana, ben), book.coming(ana, ben)), (6, 0));
    assert_eq!(book.worked(ana, ben), 6);
}

#[test]
fn a_file_that_was_never_shown_is_never_paid() {
    let mut world = World::new();
    let kept = keep_file(&mut world, 3, 5);
    let mut raw = kept.answer(&kept.order.0, 0);
    raw[0] ^= 1;
    kept.deliver(&mut world, None, raw);
    world.now = kept.due + 20 * EVERY;
    world.note(&["ana", "ben"]);
    let book = world.book();
    let deal = &book.deals[&kept.order];
    assert_eq!(
        (deal.state, deal.paid(), deal.lost()),
        (State::Missed, 0, 5)
    );
    assert!(duties(&book, world.id("ana"), kept.due + 1).is_empty());
}

/// The keeper fails window 0. The owner is away for windows 1 to 3 and asks again in window 4.
#[test]
fn silence_after_a_failed_question_earns_nothing() {
    let after = |answers: bool| {
        let mut world = World::new();
        let kept = keep_file(&mut world, 3, 10);
        kept.show(&mut world);
        world.now = kept.due;
        kept.ask(&mut world, 0);
        world.now = kept.due + 4 * EVERY;
        world.note(&["ben"]);
        let asked = kept.ask(&mut world, 4);
        if answers {
            let raw = kept.answer(&asked, 4);
            kept.deliver(&mut world, Some(4), raw);
        }
        world.now = kept.due + 7 * EVERY;
        world.note(&["ana", "ben"]);
        let deal = world.book().deals[&kept.order].clone();
        (deal.silent, deal.void, deal.paid(), deal.lost())
    };
    // The last windows count again only if the question before them was answered.
    assert_eq!(after(true), (2, 3, 3, 4));
    assert_eq!(after(false), (0, 5, 0, 7));
}

#[test]
fn a_question_counts_only_once_and_only_in_its_own_window() {
    let mut world = World::new();
    let kept = keep_file(&mut world, 3, 5);
    kept.show(&mut world);
    world.now = kept.due + EVERY;
    for window in [0, 2, 7] {
        kept.ask(&mut world, window);
    }
    assert!(world.book().deals[&kept.order].asked.is_empty());
    let first = kept.ask(&mut world, 1);
    let body = object! {"order" => kept.order, "window" => 1, "nonce" => hex::encode([9; 32])};
    world.say("ana", "challenge", body.clone());
    world.say("cleo", "challenge", body);
    let asked = &world.book().deals[&kept.order].asked;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[&1].nonce, first);
}

/// Every way to ask in time, not at all, or with the right date and too late, in the order of the owner's diary: for each
/// window the one in which its question arrives.
fn ways_to_ask(windows: u64) -> Vec<Vec<Option<u64>>> {
    let mut all: Vec<Vec<Option<u64>>> = vec![vec![]];
    for window in 0..windows {
        let mut longer = Vec::new();
        for way in &all {
            let first = way
                .iter()
                .flatten()
                .last()
                .map_or(window, |last| window.max(*last));
            let next = (first..=windows).map(Some).chain([None]);
            longer.extend(next.map(|arrives| [&way[..], &[arrives]].concat()));
        }
        all = longer;
    }
    all
}

/// Ben keeps a file and does what `duties` tells him. From window `lost` on the file is gone. Returns what is paid, and
/// how many promises he broke.
fn keeps(way: &[Option<u64>], lost: Option<u64>) -> (u64, u64) {
    keeps_seen(way, lost, false)
}

/// The same, as somebody sees it who gets all lines and, if `blind`, no answer to a question about the file.
fn keeps_seen(way: &[Option<u64>], lost: Option<u64>, blind: bool) -> (u64, u64) {
    let mut world = World::new();
    let times = way.len() as u64;
    let kept = keep_file(&mut world, 3, times);
    let ben = world.id("ben");
    let mut hidden = Vec::new();
    kept.show(&mut world);
    for now in 0..=times {
        for window in (0..times).filter(|window| way[*window as usize] == Some(now)) {
            world.now = kept.due + window * EVERY + 1;
            kept.ask(&mut world, window);
        }
        world.now = kept.due + now * EVERY + EVERY / 2;
        world.note(&["ben"]);
        let book = world.book();
        for duty in duties(&book, ben, world.now) {
            assert!(matches!(duty.task, Task::Answer | Task::Late));
            if lost.is_none_or(|lost| now < lost) {
                let window = duty.window.expect("a window");
                let raw = kept.answer(&duty.nonce.expect("a question"), window);
                let name = Ref::of(&raw);
                kept.deliver(&mut world, Some(window), raw);
                hidden.push(name);
            }
        }
    }
    world.now = kept.due + (times + 1) * EVERY;
    world.note(&["ana", "ben"]);
    for name in hidden.iter().filter(|_| blind) {
        world.blobs.remove(name);
    }
    let book = world.book();
    let (me, knows) = (world.id("ana"), BTreeSet::new());
    let table = records(
        &Deeds::of(std::iter::empty(), &book),
        &Reader { me, knows: &knows },
    );
    let total = table.get(&ben).map(|record| record.total());
    (
        book.deals[&kept.order].paid(),
        total.map_or(0, |total| total.missed),
    )
}

/// Whatever an owner does with their questions, whoever still has the file breaks no promise. Questions that arrive in
/// time are paid.
#[test]
fn whoever_has_the_file_is_never_blamed() {
    let ways = ways_to_ask(4);
    assert_eq!(ways.len(), 197);
    for way in ways {
        let (paid, broken) = keeps(&way, None);
        let in_time = way
            .iter()
            .zip(0..)
            .filter(|(arrives, n)| **arrives == Some(*n));
        assert_eq!(broken, 0, "{way:?}");
        assert!(paid >= in_time.count() as u64, "{way:?}");
        // Somebody who does not have the bytes cannot tell, and does not blame them either.
        assert_eq!(keeps_seen(&way, None, true).1, 0, "{way:?}");
    }
}

/// Only so many answers to one question are looked at. After that a keeper is not told to write another late one, because
/// nobody would read it.
#[test]
fn nobody_writes_an_answer_that_no_one_reads() {
    for wrong in [0, MAX_TRIES - 1, MAX_TRIES] {
        let mut world = World::new();
        let kept = keep_file(&mut world, 3, 4);
        let ben = world.id("ben");
        kept.show(&mut world);
        world.now = kept.due + EVERY + 1;
        kept.ask(&mut world, 1);
        for n in 0..wrong {
            kept.deliver(&mut world, Some(1), vec![b'0' + n as u8]);
        }
        world.now = kept.due + 2 * EVERY + 5;
        world.note(&["ben"]);
        let book = world.book();
        assert_eq!(book.deals[&kept.order].windows[&1], State::Missed);
        let late = duties(&book, ben, world.now);
        let late = late.iter().filter(|duty| duty.task == Task::Late);
        assert_eq!(late.count(), usize::from(wrong < MAX_TRIES), "{wrong}");
    }
}

/// Whoever has lost it breaks one promise as soon as they are asked in time, unless the owner had asked too late twice in
/// a row before. Silence of the owner is no excuse.
#[test]
fn whoever_lost_the_file_is_blamed_once() {
    let asks = |arrive: &[Option<u64>], lost| keeps(arrive, Some(lost)).1;
    let on_time: Vec<Option<u64>> = (0..5).map(Some).collect();
    for lost in 0..5 {
        assert_eq!(asks(&on_time, lost), 1);
    }
    assert_eq!(asks(&[Some(0), None, None, None, Some(4)], 1), 1);
    assert_eq!(asks(&[Some(0), Some(2), None, None, Some(4)], 3), 1);
    assert_eq!(asks(&[Some(0), Some(2), Some(3), None, Some(4)], 4), 0);
    assert_eq!(asks(&[None, None, None, None, None], 0), 0);
    // An answer in time in between shows that everything is well again.
    let again = [Some(2), Some(2), Some(2), Some(3), Some(4)];
    assert_eq!(asks(&again, 3), 1);
}

// --- lines from strangers ------------------------------------------------------------------------------------------

/// Change one field of a good body and see whether it is still read.
fn refuses<T>(
    kind: &str,
    good: &Json,
    read: impl Fn(&Entry) -> popperpad_commons::Result<T>,
    changes: &[(&str, Json)],
) {
    // Some of these could not even be written, so they are put into a line that could.
    let line = |body: &Json| Entry {
        body: body.clone(),
        ..(*unsigned(Key([1; 32]), 0, None, 1_000, kind, object! {})).clone()
    };
    assert!(read(&line(good)).is_ok(), "{kind}");
    let same = unsigned(Key([1; 32]), 0, None, 1_000, "note", good.clone());
    assert!(read(&same).is_err(), "{kind} by another name");
    let Json::Object(map) = good else {
        panic!("a body has names");
    };
    for (name, value) in changes {
        let mut bad = map.clone();
        bad.insert((*name).to_owned(), value.clone());
        assert!(read(&line(&bad.into())).is_err(), "{kind} {name} {value:?}");
    }
    for name in map.keys() {
        let mut bad = map.clone();
        bad.shift_remove(name);
        assert!(read(&line(&bad.into())).is_err(), "{kind} without {name}");
    }
    let mut more = map.clone();
    more.insert("more".into(), Json::Null);
    assert!(read(&line(&more.into())).is_err(), "{kind} with more");
}

#[test]
fn only_exact_lines_say_anything() {
    let (me, you) = (Json::from(Key([1; 32])), Json::from(Key([2; 32])));
    let (none, long) = (Json::Null, Json::from("x".repeat(2_001)));
    let task = |family: &str, params: Json, shard: Json| object! {"family" => family, "params" => params, "shard" => shard};
    let toy = task("toy", object! {}, 5.into());
    let order = object! {
        "to" => you.clone(), "task" => toy.clone(), "price" => 5, "issuer" => you.clone(), "due" => 1_001, "text" => "",
    };
    let order_changes = [
        ("to", me.clone()),
        ("to", none.clone()),
        ("to", "somebody".into()),
        ("price", (-1).into()),
        ("price", (MAX_INT + 1).into()),
        ("price", true.into()),
        ("issuer", none.clone()),
        ("issuer", 5.into()),
        ("due", 1_000.into()),
        ("text", long.clone()),
        ("text", "\u{7}".into()),
        ("task", none.clone()),
        ("task", task("", object! {}, none.clone())),
        ("task", task("toy", Json::Array(vec![]), none.clone())),
        ("task", task("toy", object! {}, (-1).into())),
        ("task", task("keep", object! {}, none.clone())),
    ];
    refuses("order", &order, Order::read, &order_changes);
    let free = object! {
        "to" => none.clone(), "task" => toy, "price" => 0, "issuer" => you.clone(), "due" => 1_001, "text" => "",
    };
    refuses("order", &free, Order::read, &[("price", 1.into())]);
    let line = unsigned(Key([1; 32]), 0, None, 1_000, "order", free);
    assert_eq!(Order::read(&line).unwrap().issuer, None);

    let give =
        object! {"to" => you.clone(), "issuer" => me.clone(), "amount" => 5, "text" => "for you"};
    let give_changes = [
        ("to", me.clone()),
        ("amount", 0.into()),
        ("amount", (MAX_INT + 1).into()),
        ("amount", "5".into()),
        ("issuer", none.clone()),
        ("text", long.clone()),
    ];
    refuses("give", &give, Give::read, &give_changes);
    let trust = object! {"to" => you.clone(), "limit" => 5, "share" => 100};
    refuses(
        "trust",
        &trust,
        Trust::read,
        &[
            ("share", 101.into()),
            ("limit", (-1).into()),
            ("to", none.clone()),
        ],
    );
    let offer = object! {"what" => "computer", "text" => "", "units" => 5, "until" => 9};
    refuses(
        "offer",
        &offer,
        Offer::read,
        &[("what", "".into()), ("text", long), ("units", none.clone())],
    );
}

#[test]
fn a_kept_file_cannot_cost_more_than_a_number_holds() {
    let mut world = World::new();
    let kept = keep_file(&mut world, 3, 3_660);
    let line = world.people["ana"].last().clone();
    let read = |price: u64| {
        let Json::Object(mut body) = line.body.clone() else {
            unreachable!("a body has names")
        };
        body.insert("price".into(), price.into());
        Order::read(&unsigned(line.feed, 0, None, line.at, "order", body.into()))
    };
    assert_eq!(
        read(MAX_INT / 3_660).unwrap().total(),
        MAX_INT / 3_660 * 3_660
    );
    assert!(read(MAX_INT / 3_660 + 1).is_err());
    assert_eq!(world.book().deals[&kept.order].order.times(), 3_660);
}

#[test]
fn absurd_amounts_stay_numbers_that_json_can_hold() {
    let mut world = World::new();
    for _ in 0..3 {
        world.give("ana", "ben", "ana", MAX_INT);
        world.work("ana", "cleo", MAX_INT, None);
    }
    for _ in 0..3 {
        world.give("ben", "dan", "ana", MAX_INT);
    }
    let [ana, ben, dan] = ["ana", "ben", "dan"].map(|name| world.id(name));
    let book = world.book();
    assert_eq!((book.owes(ana, dan), book.owes(ana, ben)), (MAX_INT, 0));
    assert_eq!((book.issued(ana), book.line(ana, dan)), (MAX_INT, 0));
    // Inside, nothing was cut off: the last of six payments is still covered exactly.
    assert_eq!(book.items(dan, ana).len(), 3);
}

#[test]
fn an_order_nobody_could_pay_for_was_never_covered() {
    let mut world = World::new();
    let pay = |to| Ask {
        paid_with: Some("ana"),
        ..ask(to, 5)
    };
    // Ben holds four of Ana's promises and asks for work worth five. Everybody ignores him or says no.
    world.give("ana", "ben", "ana", 4);
    let ignored = world.order("ben", pay("ana"));
    let refused = world.order("ben", pay("cleo"));
    world.reply("cleo", refused, None);
    let covered =
        |world: &World| [ignored, refused].map(|order| world.book().deals[&order].covered);
    assert_eq!(covered(&world), [false, false]);
    world.now += 200;
    world.note(&["ana"]);
    // Neither holds anything back any more, and that is not the same as having been covered.
    assert_eq!(covered(&world), [false, false]);
    assert_eq!(world.book().spendable(world.id("ben"), world.id("ana")), 4);
    let mut world = World::new();
    world.give("ana", "ben", "ana", 5);
    let order = world.order("ben", pay("ana"));
    world.now += 200;
    world.note(&["ana"]);
    let deal = world.book().deals[&order].clone();
    assert_eq!((deal.state, deal.covered), (State::Missed, true));
}

// --- limits and duties ---------------------------------------------------------------------------------------------

#[test]
fn a_flood_of_answers_costs_a_few_checks_and_none_of_them_twice() {
    let mut world = World::new();
    let order = world.order("ana", ask("ben", 5));
    for double in 100..150 {
        world.reply("ben", order, Some(double));
    }
    world.reply("ben", order, Some(6));
    for double in 200..250 {
        world.reply("cleo", order, Some(double));
    }
    let judge = Checker {
        world: &world,
        checks: Cell::new(0),
    };
    let mut memo = Memo::new();
    let book = fold(world.all(), [], &judge, &mut memo);
    assert_eq!(judge.checks.get(), MAX_TRIES as u64);
    assert_eq!(book.deals[&order].wrong.len(), MAX_TRIES);
    assert_eq!(book.deals[&order].state, State::Open);
    let again = fold(world.all(), [], &judge, &mut memo);
    assert_eq!(judge.checks.get(), MAX_TRIES as u64);
    assert_eq!(again.deals, book.deals);
    // He has used up his tries, so nobody asks him to go on.
    let ben = book.deals[&order].order.to.unwrap();
    assert!(duties(&book, ben, world.now).is_empty());
}

#[test]
fn work_is_a_duty_while_it_is_open_and_paid_for() {
    let mut world = World::new();
    let [ben, cleo] = ["ben", "cleo"].map(|name| world.id(name));
    let first = world.order("ana", ask("ben", 5));
    world.now += 10;
    let second = world.order("ana", ask("ben", 5));
    let broke = Ask {
        paid_with: Some("dan"),
        ..ask("ben", 5)
    };
    world.order("ana", broke);
    let ids = |world: &World, who, now| -> Vec<Ref> {
        duties(&world.book(), who, now)
            .iter()
            .map(|duty| duty.id)
            .collect()
    };
    assert_eq!(ids(&world, ben, world.now), [first, second]);
    assert_eq!(ids(&world, ben, world.now + 95), [second]);
    assert!(ids(&world, cleo, world.now).is_empty());
    world.reply("ben", first, Some(7));
    assert_eq!(ids(&world, ben, world.now), [first, second]);
    world.reply("ben", first, Some(6));
    world.reply("ben", second, None);
    assert!(ids(&world, ben, world.now).is_empty());
}

#[test]
fn what_i_can_lose_is_a_share_of_what_i_got() {
    let mut world = World::new();
    let [ana, ben] = ["ana", "ben"].map(|name| world.id(name));
    // Nobody who never worked for me has a line, whatever they give me or say about themselves.
    world.give("ben", "ana", "ben", 1_000);
    let start = world.book();
    assert_eq!((start.line(ana, ben), start.room(ana, ben)), (0, 0));
    world.work("ana", "ben", 500, None);
    let book = world.book();
    assert_eq!((book.line(ana, ben), book.room(ana, ben)), (50, 0));
    let trust = |world: &mut World, limit: u64, share: u64| {
        world.say(
            "ana",
            "trust",
            object! {"to" => ben, "limit" => limit, "share" => share},
        );
        world.book().line(ana, ben)
    };
    assert_eq!(trust(&mut world, 30, 100), 30);
    assert_eq!(trust(&mut world, 9_999, 50), 250);
    assert_eq!(trust(&mut world, 9_999, 0), 0);
    // An offer of new promises uses the room up before the work is done.
    let mut world = World::new();
    world.work("ana", "ben", 500, None);
    assert_eq!(world.book().room(ana, ben), 50);
    world.order("ben", ask("ana", 20));
    assert_eq!(
        (world.book().coming(ben, ana), world.book().room(ana, ben)),
        (20, 30)
    );
}

/// `who` asks ben for work and pays with promises of quinn.
fn with_quinns(world: &mut World, who: &str, price: u64) -> Ref {
    let paid_with = Some("quinn");
    world.order(
        who,
        Ask {
            paid_with,
            ..ask("ben", price)
        },
    )
}

/// Everything ben sees: all feeds and the second stories.
fn seen(world: &World, stories: &[Arc<Entry>]) -> Ledger {
    world.book_of(world.all().into_iter().chain(stories.to_vec()).collect())
}

/// How much ben would do for this order, if he took the others in `taken`.
fn room_for(book: &Ledger, ben: Key, order: &Ref, taken: &BTreeSet<Ref>) -> u64 {
    book.room_for(ben, &book.deals[order].order, |id| taken.contains(id))
}

#[test]
fn a_payment_that_vanished_still_fills_the_line() {
    let mut world = World::new();
    let [ben, quinn] = ["ben", "quinn"].map(|name| world.id(name));
    world.work("ben", "quinn", 1_000, None);
    let (mut stories, mut done, none) = (Vec::new(), 0, BTreeSet::new());
    for n in 0..5 {
        // Each key has worked for ben as well, so only quinn's line can stop them.
        let name = format!("throwaway{n}");
        world.work("ben", &name, 1_000, None);
        world.give("quinn", &name, "quinn", 100);
        let order = with_quinns(&mut world, &name, 100);
        let book = seen(&world, &stories);
        assert!(book.deals[&order].covered);
        assert_eq!(
            room_for(&book, ben, &order, &none),
            if n == 0 { 100 } else { 0 }
        );
        if room_for(&book, ben, &order, &none) < 100 {
            continue;
        }
        let story = world.other_story(&name, "note", object! {});
        world.reply("ben", order, Some(6));
        done += 100;
        stories.push(story);
        let book = seen(&world, &stories);
        let stake = book.stake(ben, quinn, |_| false);
        assert_eq!((stake.owes, stake.at_risk, stake.line), (0, 100, 100));
        assert!(book.cut.contains_key(&order) && !book.deals.contains_key(&order));
    }
    assert_eq!(done, 100);
}

#[test]
fn whoever_pays_with_promises_of_others_needs_a_line_too() {
    let mut world = World::new();
    let [ben, quinn] = ["ben", "quinn"].map(|name| world.id(name));
    let none = BTreeSet::new();
    world.work("ben", "quinn", 1_000, None);
    world.work("ben", "sam", 300, None);
    for name in ["stranger", "sam"] {
        world.give("quinn", name, "quinn", 100);
    }
    let strange = with_quinns(&mut world, "stranger", 10);
    let known = with_quinns(&mut world, "sam", 30);
    let book = world.book();
    assert_eq!(book.room(ben, quinn), 60, "both requests are open");
    assert_eq!(room_for(&book, ben, &strange, &none), 0);
    assert_eq!(room_for(&book, ben, &known, &none), 30);
    // Sam could still take the first payment back, so there is no room for a second one.
    world.reply("ben", known, Some(6));
    let again = with_quinns(&mut world, "sam", 30);
    let book = world.book();
    assert_eq!(book.owes(quinn, ben), 30);
    assert_eq!(room_for(&book, ben, &again, &none), 0);
    // Ben passes the promises on. What they paid for is worth its work now.
    world.work("ben", "quinn", 30, Some("quinn"));
    assert_eq!(room_for(&world.book(), ben, &again, &none), 30);
}

#[test]
fn many_offers_at_once_share_one_line() {
    let mut world = World::new();
    let [ben, quinn] = ["ben", "quinn"].map(|name| world.id(name));
    world.work("ben", "quinn", 100, None);
    let mut offers = Vec::new();
    for n in 0..20 {
        let name = format!("friend{n}");
        world.work("ben", &name, 100, None);
        world.give("quinn", &name, "quinn", 10);
        offers.push(with_quinns(&mut world, &name, 10));
    }
    let (book, mut taken) = (world.book(), BTreeSet::new());
    assert_eq!(
        book.room(ben, quinn),
        0,
        "all of them together are too much"
    );
    for offer in &offers {
        if room_for(&book, ben, offer, &taken) >= 10 {
            taken.insert(*offer);
        }
    }
    assert_eq!(taken.len(), 1);
    // Asked again, the one that was taken still fits, because it does not stand in its own way.
    assert_eq!(room_for(&book, ben, &offers[0], &taken), 10);
}

/// An order somebody works on: its name, who pays, in whose promises, and how much.
type Job = (Ref, Key, Key, u64);

/// Ben says yes only to what fits. Everybody else is one attacker with as many keys as they like, who works for ben now
/// and then, hands promises around, pays with them and signs second stories.
///
/// Whatever they do: the work ben did for promises of one person, less the work he got for passing such promises on, is
/// at most a tenth of what that person did for him. The same holds for everybody who paid with promises of others.
#[test]
fn no_attacker_gets_more_than_a_tenth_ahead() {
    let (mut taken_in_all, mut vanished_in_all) = (0, 0);
    for seed in 0..24 {
        let (mut dice, mut world) = (Dice(seed), World::new());
        let ben = world.id("ben");
        let (mut names, mut stories) = (Vec::new(), Vec::new());
        let (mut did, mut got): (BTreeMap<Key, u64>, BTreeMap<Key, u64>) = Default::default();
        let (mut offers, mut taken) = (Vec::new(), BTreeSet::new());
        let mut jobs: Vec<Job> = Vec::new();
        for _ in 0..90 {
            world.now += 1;
            while names.len() < 4 {
                names.push(format!("key{seed}_{}", world.now * 10 + names.len() as u64));
                world.id(names.last().expect("the new one"));
            }
            let (one, two) = (names[dice.roll(4)].clone(), names[dice.roll(4)].clone());
            let (payer, issuer) = (world.id(&one), world.id(&two));
            let some = 1 + dice.roll(20) as u64;
            match dice.roll(9) {
                0 | 1 => {
                    world.work("ben", &one, 100 * some, None);
                    *did.entry(payer).or_default() += 100 * some;
                }
                2 | 3 => drop(world.give(&two, &one, &two, 20 * some)),
                4 | 5 => {
                    let paid_with = Some(two.as_str());
                    let order = world.order(
                        &one,
                        Ask {
                            paid_with,
                            ..ask("ben", 5 * some)
                        },
                    );
                    offers.push((order, payer, issuer, 5 * some));
                }
                6 => {
                    // The last line of this key gets a second story, and the key is of no use from now on.
                    // Best is one whose last line pays for something that ben has said yes to.
                    let pays = |world: &mut World, name: &str| {
                        let last = world.person(name).feed.last().map(|line| line.id);
                        last.is_some_and(|last| jobs.iter().any(|job| job.0 == last))
                    };
                    let best = names.iter().find(|name| pays(&mut world, name)).cloned();
                    let one = best.unwrap_or(one);
                    if world.person(&one).feed.is_empty() {
                        continue;
                    }
                    stories.push(world.other_story(&one, "note", object! {}));
                    names.retain(|name| *name != one);
                }
                // In every other run ben also passes on what he holds.
                7 if seed % 2 == 0 && seen(&world, &stories).spendable(ben, issuer) >= some => {
                    world.work("ben", &one, some, Some(&two));
                    *did.entry(payer).or_default() += some;
                    *got.entry(issuer).or_default() += some;
                }
                _ => {
                    for (order, payer, issuer, price) in std::mem::take(&mut offers) {
                        let book = seen(&world, &stories);
                        let open = book.deals.get(&order).is_some_and(|deal| deal.covered);
                        if open && price <= room_for(&book, ben, &order, &taken) {
                            taken.insert(order);
                            jobs.push((order, payer, issuer, price));
                        }
                    }
                }
            }
            // He finishes some of it, perhaps after the payment is gone.
            if !taken.is_empty() && dice.roll(3) == 0 {
                let order = *taken.first().expect("one at least");
                taken.remove(&order);
                world.reply("ben", order, Some(6));
            }
            let passed_on: u64 = got.values().sum();
            for who in jobs
                .iter()
                .flat_map(|job| [job.1, job.2])
                .collect::<BTreeSet<_>>()
            {
                let line = did.get(&who).copied().unwrap_or(0) / 10;
                let sum = |mine: &dyn Fn(&Job) -> bool| -> u64 {
                    let mine = jobs.iter().filter(|job| job.2 != ben && mine(job));
                    mine.map(|job| job.3).sum()
                };
                let made = sum(&|job| job.2 == who);
                assert!(
                    made <= line + got.get(&who).copied().unwrap_or(0),
                    "seed {seed}"
                );
                assert!(sum(&|job| job.1 == who) <= line + passed_on, "seed {seed}");
            }
        }
        let book = seen(&world, &stories);
        taken_in_all += jobs.len();
        vanished_in_all += jobs
            .iter()
            .filter(|job| book.cut.contains_key(&job.0))
            .count();
    }
    // The attacker did get something, or this would show nothing.
    assert!(
        taken_in_all > 50 && vanished_in_all > 5,
        "{taken_in_all} {vanished_in_all}"
    );
}

#[test]
fn a_balance_explains_itself() {
    let mut world = World::new();
    let ids = ["ana", "ben", "cleo"].map(|name| world.id(name));
    let [ana, ben, _] = ids;
    world.work("ana", "ben", 10, None);
    world.give("ana", "ben", "ana", 1);
    world.work("ben", "cleo", 4, Some("ana"));
    world.work("ben", "ana", 2, Some("ana"));
    world.order(
        "ben",
        Ask {
            paid_with: Some("ana"),
            ..ask("cleo", 3)
        },
    );
    let name =
        |who: &Key| ["Ana", "Ben", "Cleo"][ids.iter().position(|id| id == who).unwrap()].to_owned();
    let book = world.book();
    assert_eq!(
        book.explain(ben, ana, Some(ben), name),
        [
            "Ana owes you 5 units of computer time.",
            "10 came from work you did for Ana.",
            "1 came from Ana as a gift.",
            "4 went to Cleo, for work you asked for.",
            "2 were used: Ana did that much work.",
            "3 are set aside for requests that are still open.",
            "You can use 2 now.",
        ]
    );
    assert_eq!(
        book.explain(ben, ana, Some(ana), name)[0],
        "You owe Ben 5 units of computer time."
    );
    assert_eq!(
        book.explain(ana, ben, None, name),
        ["Ben owes Ana nothing."]
    );
}

/// 100,000 lines by 1,000 people: requests paid with new and with old promises, answers, gifts and circles.
fn crowd() -> (World, Vec<Arc<Entry>>) {
    let (mut dice, mut world, mut lines) = (Dice(7), World::new(), Vec::new());
    let ids: Vec<Key> = (0..1_000_u32)
        .map(|n| {
            let mut key = [0; 32];
            key[..4].copy_from_slice(&n.to_be_bytes());
            Key(key)
        })
        .collect();
    let mut heads: Vec<(u64, Option<Ref>)> = vec![(0, None); ids.len()];
    let mut say = |who: usize, at: u64, kind: &str, body: Json| {
        let (seq, prev) = heads[who];
        let line = unsigned(ids[who], seq, prev, at, kind, body);
        heads[who] = (seq + 1, Some(line.id));
        lines.push(Arc::clone(&line));
        line.id
    };
    let answer = world.put(&object! {"double" => 6});
    for at in 0..20_000_u64 {
        let who = dice.roll(1_000);
        let to = (who + 1 + dice.roll(8)) % 1_000;
        let next = (to + 1 + dice.roll(8)) % 1_000;
        let order = |to: usize, issuer: usize, price: u64| {
            let task = object! {"family" => "toy", "params" => object! {"number" => 3}, "shard" => Json::Null};
            object! {
                "to" => ids[to], "task" => task, "price" => price, "issuer" => ids[issuer], "due" => at + 100, "text" => "",
            }
        };
        let reply =
            |order: Ref| object! {"order" => order, "answer" => answer, "window" => Json::Null};
        let first = say(who, at, "order", order(to, who, 5));
        say(to, at, "deliver", reply(first));
        let second = say(to, at, "order", order(next, who, 3));
        say(next, at, "deliver", reply(second));
        let gift = object! {"to" => ids[who], "issuer" => ids[next], "amount" => 1, "text" => ""};
        say(next, at, "give", gift);
    }
    dice.shuffle(&mut lines);
    (world, lines)
}

#[test]
#[ignore = "a measurement, for a release build"]
#[allow(
    clippy::disallowed_types,
    reason = "measuring needs a clock, and the rules do not see it"
)]
fn how_long_a_hundred_thousand_lines_take() {
    let (world, lines) = crowd();
    assert_eq!(lines.len(), 100_000);
    let judge = Checker {
        world: &world,
        checks: Cell::new(0),
    };
    // The best of a few runs, because other programs share this computer.
    let best = |mut run: Box<dyn FnMut() + '_>| {
        let times = (0..7).map(|_| {
            let start = std::time::Instant::now();
            run();
            start.elapsed()
        });
        times.min().expect("seven runs")
    };
    let new = best(Box::new(|| {
        fold(lines.clone(), [], &judge, &mut Memo::new());
    }));
    let mut memo = Memo::new();
    let book = fold(lines.clone(), [], &judge, &mut memo);
    let checks = judge.checks.get();
    let again = best(Box::new(|| {
        fold(lines.clone(), [], &judge, &mut memo);
    }));
    assert_eq!((checks, judge.checks.get()), (8 * 40_000, 8 * 40_000));
    println!(
        "{new:?} with every check, {again:?} without, {} debts",
        book.balances().count()
    );
    let people = book.feeds.keys().map(|who| (*who, 20_000)).collect();
    let circles = best(Box::new(|| {
        assert!(!find_circles(&book, &people, 0, 4, None).is_empty());
    }));
    let found = find_circles(&book, &people, 0, 4, None).len();
    println!("{found} circles found in {circles:?}");
    let who = *book.feeds.keys().next().expect("a thousand people");
    let todo = best(Box::new(|| {
        std::hint::black_box(duties(&book, who, 0));
    }));
    println!("the duties of one person in {todo:?}");
    assert!(new.as_millis() < 1_000);
}
