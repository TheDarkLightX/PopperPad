//! The model in `formal/commons` and this crate give the same answers.
//!
//! The proofs are about the model. This is what ties them to the program: Lean worked out `vectors.json` from the
//! definitions that the theorems name. Write it again with `tools/check_commons_proofs.py MATHLIB --write-vectors`.

use popperpad_commons::credit::{feeds, fold, Judge, Memo, Order};
use popperpad_commons::entry::{self, Draft, Entry};
use popperpad_commons::facts::{gather, Facts, Mark, Reach, Shown, World};
use popperpad_commons::pages::Deal;
use popperpad_commons::pay::{per_unit, relay, share, Prices};
use popperpad_commons::rounds::{admitted, History, Upto};
use popperpad_commons::seats::{deal, level, LOBBY, MOST_SEATED};
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::once_in;
use popperpad_commons::terms::{Clock, Play, Reward, Terms};
use popperpad_commons::{object, Json, Key, Keys, Ref, Result};
use popperpad_core::json::loads_bytes;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

type Row = Vec<Json>;

const VECTORS: &[u8] = include_bytes!("../../../formal/commons/vectors.json");

/// The rows of one part, so many that a file cut short is noticed.
fn rows(part: &str, count: usize) -> Vec<Row> {
    let all = loads_bytes(VECTORS).expect("JSON");
    let rows: Vec<Row> = list(all.get(part).expect("a part of that name"))
        .iter()
        .map(|row| list(row).to_vec())
        .collect();
    assert_eq!(rows.len(), count, "{part}");
    rows
}

fn list(value: &Json) -> &[Json] {
    value.as_array().expect("a list")
}

fn number(value: &Json) -> u64 {
    value.as_u64().expect("a number")
}

fn maybe(value: &Json) -> Option<u64> {
    (!value.is_null()).then(|| number(value))
}

fn yes(value: &Json) -> bool {
    value.as_bool().expect("yes or no")
}

fn text(value: &Json) -> &str {
    value.as_str().expect("a word")
}

fn numbers(value: &Json) -> Vec<u64> {
    list(value).iter().map(number).collect()
}

fn pair(value: &Json) -> (&Json, &Json) {
    let [a, b] = list(value) else {
        panic!("not a pair")
    };
    (a, b)
}

fn pairs(value: &Json) -> Vec<(u64, u64)> {
    let read = |row| {
        let (a, b) = pair(row);
        (number(a), number(b))
    };
    list(value).iter().map(read).collect()
}

fn key(n: u64) -> Key {
    Key([u8::try_from(n).expect("a small number"); 32])
}

/// The model lists everybody. The program leaves out whoever gets nothing.
fn paid(rows: &[(u64, u64)]) -> BTreeMap<Key, u64> {
    let some = rows.iter().filter(|(_, units)| *units > 0);
    some.map(|(who, units)| (key(*who), *units)).collect()
}

// --- seats ---------------------------------------------------------------------------------------------------------

/// Where each key sits. `None` in the model is the lobby.
fn seating(places: &Json) -> BTreeMap<Key, String> {
    let seat = |place| maybe(place).map_or(LOBBY.to_owned(), |seat| format!("s{seat}"));
    let places = list(places).iter().map(seat);
    (0..).map(key).zip(places).collect()
}

fn order(asks: &Json) -> (BTreeMap<Key, u64>, Vec<Key>) {
    let asks: Vec<(Key, u64)> = pairs(asks).into_iter().map(|(k, n)| (key(k), n)).collect();
    (
        asks.iter().copied().collect(),
        asks.iter().map(|(who, _)| *who).collect(),
    )
}

/// Everybody has a seat of their own and nobody has waited longer than anybody else.
#[test]
fn one_table_is_dealt_as_in_the_model() {
    for row in rows("fill", 1290) {
        let (asks, pot) = (numbers(&row[0]), number(&row[1]));
        assert_eq!(level(&asks, pot), number(&row[2]), "{row:?}");
        let people: Vec<Key> = (0..asks.len() as u64).map(key).collect();
        let seats = people.iter().map(|who| (*who, who.to_string())).collect();
        let asks = people.iter().copied().zip(asks).collect();
        let dealt = deal(&asks, &seats, pot, &people, 1, |_| 0);
        let units: Vec<u64> = dealt.iter().map(|(.., units)| *units).collect();
        assert_eq!(units, numbers(&row[3]), "{row:?}");
        assert!(dealt.iter().map(|(who, ..)| who).eq(&people));
    }
}

type Dealt = Vec<(Key, String, u64)>;

/// Shared seats, lobby seats, and whoever was served longest ago first.
fn a_deal(row: &Row, wrong: Option<&str>) -> (Dealt, Dealt) {
    let (seats, lasts) = (seating(&row[1]), [numbers(&row[2]), numbers(&row[3])]);
    let (asks, mut people) = order(&row[5]);
    let mut lobby = number(&row[0]);
    match wrong {
        Some("order") => people.reverse(),
        Some("one lobby seat") => lobby = 1,
        _ => {}
    }
    let last = |seat: &str| {
        let of = |name, table: &Vec<u64>| {
            let place: usize = seat.strip_prefix(name)?.parse().ok()?;
            Some(table[place])
        };
        let served = of("lobby:", &lasts[1]).or_else(|| of("s", &lasts[0]));
        let served = served.expect("a seat of the model");
        if wrong == Some("no memory") {
            0
        } else {
            served
        }
    };
    let mine = deal(&asks, &seats, number(&row[4]), &people, lobby, last);
    let theirs = list(&row[6]).iter().map(|item| {
        let (who, rest) = pair(item);
        let (seat, units) = pair(rest);
        (key(number(who)), text(seat).to_owned(), number(units))
    });
    (mine, theirs.collect())
}

#[test]
fn a_whole_deal_is_the_same_row_by_row() {
    for row in rows("deal", 300) {
        let (mine, theirs) = a_deal(&row, None);
        assert_eq!(mine, theirs, "{row:?}");
    }
}

/// Otherwise the rows above would prove little.
#[test]
fn a_wrong_deal_would_be_noticed() {
    for wrong in ["order", "one lobby seat", "no memory"] {
        let differs = |row: &Row| {
            let (mine, theirs) = a_deal(row, Some(wrong));
            mine != theirs
        };
        assert!(rows("deal", 300).iter().any(differs), "{wrong}");
    }
}

/// Five rounds in a row. What a history remembers decides who comes first in the next one.
#[test]
fn a_history_remembers_who_was_served() {
    let places = ["s0", "s1", "s2", "lobby:0", "lobby:1", "lobby:2"];
    for row in rows("wait", 60) {
        let (lobby, seats, pot) = (number(&row[0]), seating(&row[1]), number(&row[2]));
        let mut history = History::default();
        for (n, (asks, after)) in list(&row[3]).iter().zip(list(&row[4])).enumerate() {
            let n = n as u64;
            let (asks, people) = order(asks);
            let last = |seat: &str| history.served.get(seat).copied().unwrap_or(n);
            let dealt = deal(&asks, &seats, pot, &people, lobby, last);
            let sits = dealt.iter().map(|(who, seat, _)| (*who, seat.clone()));
            let served = dealt.iter().filter(|(.., units)| *units > 0);
            history.dealt(&Deal {
                game: Ref([0; 32]),
                round: n,
                asks: Vec::new(),
                seats: sits.collect(),
                dealt: served
                    .map(|(who, _, units)| (*who, (0..*units).collect()))
                    .collect(),
                basis: Default::default(),
            });
            let mine = places.map(|place| history.served.get(place).copied());
            let theirs: Vec<Option<u64>> = list(after).iter().map(maybe).collect();
            assert_eq!(mine[..], theirs, "round {n} of {row:?}");
        }
    }
}

/// The limit that `a_full_house_can_keep_a_newcomer_out` proves for a page with room for one, at full size. Only people
/// on a page are remembered, so somebody who never got onto one has waited since this very round, every time.
#[test]
fn twice_as_many_seats_as_fit_can_keep_a_newcomer_out() {
    let person = |n: usize| {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&(n as u64).to_be_bytes());
        Key(bytes)
    };
    let (terms, known) = (game(1), 2 * MOST_SEATED);
    let newcomer = person(known);
    let mut history = History::default();
    let mut round = |n: u64, people: Range<usize>| {
        let seats: BTreeMap<Key, String> =
            people.map(|i| (person(i), person(i).to_string())).collect();
        let page = admitted(&terms, n, &history, &seats, &Upto::new());
        history.dealt(&Deal {
            game: terms.id,
            round: n,
            asks: Vec::new(),
            seats: page.iter().map(|who| (*who, who.to_string())).collect(),
            dealt: page.iter().map(|who| (*who, vec![0])).collect(),
            basis: Default::default(),
        });
        page
    };
    // Half of the known seats ask first and the other half next. From then on they all do, and the newcomer too.
    assert_eq!(round(0, 0..MOST_SEATED).len(), MOST_SEATED);
    assert_eq!(round(1, MOST_SEATED..known).len(), MOST_SEATED);
    for n in 2..8 {
        let page = round(n, 0..known + 1);
        assert_eq!(page.len(), MOST_SEATED);
        assert!(!page.contains(&newcomer), "round {n}");
    }
}

// --- pay -----------------------------------------------------------------------------------------------------------

#[test]
fn an_amount_is_shared_as_in_the_model() {
    for row in rows("share", 150) {
        let claims: Vec<(Key, String)> = pairs(&row[1])
            .into_iter()
            .map(|(who, seat)| (key(who), format!("s{seat}")))
            .collect();
        assert_eq!(
            share(number(&row[0]), &claims),
            paid(&pairs(&row[2])),
            "{row:?}"
        );
    }
}

#[test]
fn a_record_is_paid_as_in_the_model() {
    for row in rows("relay", 300) {
        let [start, target, pot] = numbers(&row[0])[..] else {
            panic!("three numbers")
        };
        let prices = Prices::new(start, target, pot).expect("a price list");
        let record = number(&row[1]);
        assert_eq!(prices.at(record), number(&row[3]), "{row:?}");
        let score = |entry| {
            let (who, rest) = pair(entry);
            let (seat, score) = pair(rest);
            (
                key(number(who)),
                format!("s{}", number(seat)),
                number(score),
            )
        };
        let scores: Vec<_> = list(&row[2]).iter().map(score).collect();
        let theirs = (paid(&pairs(&row[4])), number(&row[5]));
        assert_eq!(relay(&prices, record, &scores), theirs, "{row:?}");
    }
}

#[test]
fn units_are_paid_as_in_the_model() {
    for row in rows("per_unit", 40) {
        let mut checked = BTreeMap::new();
        for (who, units) in pairs(&row[0]) {
            *checked.entry(key(who)).or_insert(0) += units;
        }
        let owed: Vec<(u64, u64)> = (0..).zip(numbers(&row[2])).collect();
        let mine: BTreeMap<Key, u64> = per_unit(&checked, number(&row[1])).into_iter().collect();
        assert_eq!(mine, paid(&owed), "{row:?}");
    }
}

// --- promises ------------------------------------------------------------------------------------------------------

/// Nobody answers anything here.
struct Silence;

impl World for Silence {
    fn blob(&self, _: &Ref) -> Option<Arc<[u8]>> {
        None
    }

    fn score(&self, _: &Terms, _: Option<u64>, _: &[u8], _: Option<&Bytes>) -> Result<u64> {
        unreachable!("no answers")
    }

    /// These tests give a reader every line.
    fn gap(&self, _: &Ref) -> Option<Ref> {
        None
    }
}

impl Judge for Silence {
    fn check(&self, _: &Order, _: &[u8]) -> Option<Result<u64>> {
        unreachable!("no answers")
    }
}

/// Lines whose keys and signature nobody looks at.
#[derive(Default)]
struct Feeds(BTreeMap<Key, Vec<Arc<Entry>>>);

impl Feeds {
    fn say(&mut self, who: Key, kind: &str, body: Json) -> Ref {
        let feed = self.0.entry(who).or_default();
        let draft = Draft {
            keys: Keys {
                line: who.0,
                bind: who.0,
            },
            seq: feed.len() as u64,
            prev: feed.last().map(|line| line.id),
            at: 1_000,
            kind,
            body,
        };
        let line = entry::write(draft, |_| [0; 64]).expect("a line");
        feed.push(Arc::new(Entry { feed: who, ..line }));
        feed.last().expect("the line just written").id
    }

    fn lines(self) -> impl Iterator<Item = Arc<Entry>> {
        self.0.into_values().flatten()
    }
}

/// Four people hold promises of a fifth. They give them away, or set them aside for an order that stays open.
#[test]
fn a_ledger_accepts_what_the_model_accepts() {
    let issuer = key(9);
    for row in rows("cover", 250) {
        let (issued, items) = (numbers(&row[0]), list(&row[1]));
        let mut feeds_ = Feeds::default();
        for (who, amount) in (0..).map(key).zip(&issued).filter(|(_, n)| **n > 0) {
            let body = object! {"to" => who, "issuer" => issuer, "amount" => *amount, "text" => ""};
            feeds_.say(issuer, "give", body);
        }
        // (holder, amount, whether it moves, the line)
        let mut said: Vec<Vec<(u64, bool, Ref)>> = Vec::new();
        for (who, items) in (0..).map(key).zip(items) {
            let mut mine = Vec::new();
            for item in list(items) {
                let (to, rest) = pair(item);
                let (amount, given) = pair(rest);
                let (to, amount) = (maybe(to).map_or(issuer, key), number(amount));
                let (kind, body) = if yes(given) {
                    let gift =
                        object! {"to" => to, "issuer" => issuer, "amount" => amount, "text" => ""};
                    ("give", gift)
                } else {
                    let task =
                        object! {"family" => "toy", "params" => object! {}, "shard" => Json::Null};
                    let order = object! {
                        "to" => to, "task" => task, "price" => amount, "issuer" => issuer, "due" => 2_000_u64, "text" => "",
                    };
                    ("order", order)
                };
                mine.push((amount, yes(given), feeds_.say(who, kind, body)));
            }
            said.push(mine);
        }
        let lines: Vec<Arc<Entry>> = feeds_.lines().collect();
        assert!(feeds(lines.clone()).values().all(|feed| !feed.ended));
        let book = fold(lines, [], &Silence, &mut Memo::new());
        let (accepted, owed, back) = (numbers(&row[2]), numbers(&row[3]), numbers(&row[4]));
        for (n, items) in said.iter().enumerate() {
            let (who, upto) = (
                key(n as u64),
                usize::try_from(accepted[n]).expect("a count"),
            );
            let (taken, waiting) = items.split_at(upto);
            let sum = |items: &[(u64, bool, Ref)]| items.iter().map(|item| item.0).sum::<u64>();
            let aside: u64 = taken.iter().filter(|item| !item.1).map(|item| item.0).sum();
            let free = owed[n] - aside;
            assert_eq!(book.owes(issuer, who), owed[n], "{who} in {row:?}");
            assert_eq!(book.reserved(who, issuer), aside, "{who} in {row:?}");
            assert_eq!(
                book.short(who, issuer),
                sum(waiting).saturating_sub(free),
                "{who} in {row:?}"
            );
            let spendable = if waiting.is_empty() { free } else { 0 };
            assert_eq!(book.spendable(who, issuer), spendable, "{who} in {row:?}");
            for (i, (_, given, line)) in items.iter().enumerate() {
                if !given {
                    assert_eq!(book.deals[line].covered, i < upto, "{who} in {row:?}");
                }
            }
        }
        assert_eq!(book.issued(issuer), issued.iter().sum::<u64>());
        assert_eq!(book.redeemed(issuer), back.iter().sum::<u64>());
        // What `conservation` proves.
        assert_eq!(owed.iter().chain(&back).sum::<u64>(), issued.iter().sum());
    }
}

// --- kept files ----------------------------------------------------------------------------------------------------

#[test]
fn damage_is_missed_as_often_as_in_the_model() {
    for row in rows("miss", 60) {
        let [leaves, damaged, questions] = [0, 1, 2].map(|i| number(&row[i]));
        assert_eq!(
            once_in(leaves, damaged, questions),
            Ok(maybe(&row[3])),
            "{row:?}"
        );
    }
}

// --- witnesses -----------------------------------------------------------------------------------------------------

fn id(who: u64, seq: u64) -> Ref {
    let mut out = [7; 32];
    (out[0], out[1]) = (who as u8, seq as u8);
    Ref(out)
}

fn game(witnesses: u64) -> Terms {
    Terms {
        id: Ref([1; 32]),
        host: key(99),
        title: String::new(),
        about: String::new(),
        play: Play::Relay,
        family: "toy".to_owned(),
        params: object! {},
        size: 1,
        count: 1,
        unit: "thanks".to_owned(),
        reward: Reward::Sealed(Prices::new(0, 1, 0).expect("a price list")),
        clock: Clock {
            opens: 0,
            ask: 1,
            work: 1,
            open: 1,
            rounds: 1,
        },
        witnesses: (0..witnesses).map(key).collect(),
        lobby: 1,
        bar: 1,
        honors: Vec::new(),
    }
}

/// Up to six witnesses with feeds of their own, and a page that rests on the first lines of each.
#[test]
fn witnesses_are_counted_as_in_the_model() {
    let line = Ref([200; 32]);
    let mut seen = BTreeMap::new();
    for row in rows("witness", 300) {
        let (moment, cuts) = (number(&row[0]), numbers(&row[2]));
        let mut facts: Facts = gather(game(cuts.len() as u64), [], &BTreeSet::new());
        let mut reach = Reach {
            upto: BTreeMap::new(),
            own: 0,
        };
        for (who, (feed, cut)) in (0..).zip(list(&row[1]).iter().zip(&cuts)) {
            for (seq, item) in (0..).zip(list(feed)) {
                let (at, stamps) = pair(item);
                let mark = Mark {
                    id: id(who, seq),
                    by: key(who),
                    seq,
                    at: number(at),
                };
                facts.lines.insert(mark.id, mark);
                if yes(stamps) {
                    facts.stamps.entry(line).or_default().push(mark);
                }
                if seq < *cut {
                    reach.upto.insert(key(who), (seq, mark.id));
                }
            }
        }
        assert_eq!(facts.terms.most() as u64, number(&row[3]), "{row:?}");
        assert_eq!(facts.terms.few() as u64, number(&row[4]), "{row:?}");
        assert_eq!(facts.quorum(moment, &reach), yes(&row[5]), "{row:?}");
        assert_eq!(
            facts.may_be_wanted(&line, moment, &reach),
            yes(&row[6]),
            "{row:?}"
        );
        let shown = match facts.shown(&line, moment, &reach) {
            Shown::InTime => "InTime",
            Shown::Late => "Late",
            Shown::Unclear => "Unclear",
        };
        assert_eq!(shown, text(&row[7]), "{row:?}");
        let stampers = facts.witnesses_of(&line, moment).len() as u64;
        assert_eq!(stampers, number(&row[8]), "{row:?}");
        // What `never_blamed_later` proves: the feeds here only grow.
        if facts.quorum(moment, &reach) && !facts.may_be_wanted(&line, moment, &reach) {
            assert!(stampers < number(&row[4]), "{row:?}");
        }
        *seen.entry((shown, yes(&row[5]), yes(&row[6]))).or_insert(0) += 1;
    }
    // Every kind of page is among them, and most kinds with a quorum too.
    assert!(seen.len() >= 9, "{seen:?}");
}
