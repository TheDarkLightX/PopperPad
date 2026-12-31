//! People who swap work, on top of the network in memory that all tests share.
#![allow(dead_code)]

use crate::common::games;
use crate::common::world::{Setup, World};
use popperpad_commons::credit::{fold, Judge, Ledger, Memo, Order};
use popperpad_commons::replay::Game;
use popperpad_commons::rounds::{self, window};
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::{pieces, Keep, Tree, LEAF};
use popperpad_commons::terms::Terms;
use popperpad_commons::value::{bad, decode, encode, Bounds};
use popperpad_commons::{object, Entry, Json, Key, Keys, Ref, Result};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::sync::Arc;

/// The answer to a toy order is its number doubled, and it is worth that many units. Nobody can tell for the family
/// `odd`.
pub struct Checker<'a> {
    pub world: &'a World,
    pub checks: Cell<u64>,
}

impl rounds::World for Checker<'_> {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        self.world.blob(name)
    }

    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64> {
        self.world.score(terms, shard, answer, seed)
    }

    /// These tests give a reader every line.
    fn gap(&self, _: &Ref) -> Option<Ref> {
        None
    }
}

impl Judge for Checker<'_> {
    fn check(&self, order: &Order, answer: &[u8]) -> Option<Result<u64>> {
        self.checks.set(self.checks.get() + 1);
        if order.family == "odd" {
            return None;
        }
        let bounds = Bounds {
            bytes: 100,
            depth: 1,
            nodes: 3,
        };
        let got = decode(answer, bounds).map(|value| value.get("double").and_then(Json::as_u64));
        let wanted = order.params.get("number").and_then(Json::as_u64);
        Some(match got {
            Ok(Some(got)) if Some(got) == wanted.map(|number| 2 * number) => Ok(got),
            _ => bad("wrong answer"),
        })
    }
}

/// What an order says besides who it is for.
#[derive(Clone)]
pub struct Ask<'a> {
    pub to: Option<&'a str>,
    pub price: u64,
    /// `None`: new promises by whoever asks.
    pub paid_with: Option<&'a str>,
    /// Seconds from now.
    pub within: u64,
}

pub fn ask(to: &str, price: u64) -> Ask<'_> {
    Ask {
        to: Some(to),
        price,
        paid_with: None,
        within: 100,
    }
}

impl World {
    pub fn all(&self) -> Vec<Arc<Entry>> {
        self.lines().cloned().map(Arc::new).collect()
    }

    pub fn book(&self) -> Ledger {
        self.book_of(self.all())
    }

    pub fn book_of(&self, lines: Vec<Arc<Entry>>) -> Ledger {
        self.book_with(lines, &[])
    }

    pub fn book_with(&self, lines: Vec<Arc<Entry>>, games: &[(&Terms, &Game)]) -> Ledger {
        let judge = Checker {
            world: self,
            checks: Cell::new(0),
        };
        fold(lines, games.iter().copied(), &judge, &mut Memo::new())
    }

    pub fn order_body(&mut self, who: &str, ask: &Ask<'_>, task: Json) -> Json {
        let to = ask.to.map(|to| self.id(to));
        let issuer = (ask.price > 0).then(|| self.id(ask.paid_with.unwrap_or(who)));
        object! {
            "to" => to, "task" => task, "price" => ask.price, "issuer" => issuer, "due" => self.now + ask.within,
            "text" => "",
        }
    }

    /// `who` asks for the double of a number.
    pub fn order(&mut self, who: &str, ask: Ask<'_>) -> Ref {
        self.order_in("toy", who, ask)
    }

    pub fn order_in(&mut self, family: &str, who: &str, ask: Ask<'_>) -> Ref {
        let params = object! {"number" => 3};
        let task = object! {"family" => family, "params" => params, "shard" => Json::Null};
        let body = self.order_body(who, &ask, task);
        self.say(who, "order", body)
    }

    /// Someone publishes an answer. `None` is a plain no.
    pub fn reply(&mut self, who: &str, order: Ref, double: Option<u64>) -> Ref {
        let answer = double.map(|double| self.put(&object! {"double" => double}));
        let body = object! {"order" => order, "answer" => answer, "window" => Json::Null};
        self.say(who, "deliver", body)
    }

    /// Asked and answered.
    pub fn work(&mut self, who: &str, helper: &str, price: u64, paid_with: Option<&str>) -> Ref {
        let order = self.order(
            who,
            Ask {
                paid_with,
                ..ask(helper, price)
            },
        );
        self.reply(helper, order, Some(6));
        order
    }

    pub fn give(&mut self, who: &str, to: &str, issuer: &str, amount: u64) -> Ref {
        let body = object! {"to" => self.id(to), "issuer" => self.id(issuer), "amount" => amount, "text" => ""};
        self.say(who, "give", body)
    }

    pub fn circle(
        &mut self,
        who: &str,
        debts: &[(&str, &str, u64)],
        closer: &str,
        until: u64,
    ) -> Ref {
        let edges: Vec<Json> = debts
            .iter()
            .map(|(debtor, creditor, amount)| {
                let (debtor, creditor) = (self.id(debtor), self.id(creditor));
                let row: Vec<Json> = vec![
                    debtor.into(),
                    creditor.into(),
                    debtor.into(),
                    (*amount).into(),
                ];
                row.into()
            })
            .collect();
        let closer = self.id(closer);
        self.say(
            who,
            "circle",
            object! {"edges" => edges, "closer" => closer, "until" => until},
        )
    }

    pub fn agree(&mut self, who: &str, circle: Ref) -> Ref {
        self.say(who, "circle", object! {"agree" => circle})
    }

    pub fn close(&mut self, who: &str, circle: Ref, done: bool) -> Ref {
        self.say(who, "circle", object! {"close" => circle, "done" => done})
    }

    /// A second line with the number of `who`'s last one: the start of another story. It is not in their feed here.
    pub fn other_story(&mut self, who: &str, kind: &str, body: Json) -> Arc<Entry> {
        let last = self.person(who).feed.pop().expect("a line to contradict");
        self.say(who, kind, body);
        let other = self.person(who).feed.pop().expect("the line above");
        self.person(who).feed.push(last);
        Arc::new(other)
    }
}

// --- games ---------------------------------------------------------------------------------------------------------

/// Everybody here answers in time, and the witness is awake.
pub fn sweep_round(world: &mut World, game: &Terms, n: u64, wanted: &[(&str, u64)]) {
    let span = window(game, n);
    world.now = span.start - 10;
    games::ask(world, game, n, wanted);
    world.stamp(game, &["host", "wit"]);
    world.now = span.start;
    turn(world, game);
    world.now += 40;
    games::deliver(world, game, n, &[]);
    world.stamp(game, &["wit"]);
    world.now = span.due;
    turn(world, game);
}

pub fn relay_round(world: &mut World, game: &Terms, n: u64, scores: &[(&str, u64)]) {
    let span = window(game, n);
    world.now = span.start + 5;
    let sealed = games::seal(world, game, n, scores);
    world.stamp(game, &["wit"]);
    world.now = span.close;
    turn(world, game);
    world.drop(game, &["host", "wit"]);
    world.stamp(game, &["wit"]);
    world.now = span.drop;
    games::open_all(world, game, n, &sealed);
    world.stamp(game, &["wit"]);
    world.now = span.due;
    turn(world, game);
}

/// The witness shows that it is awake, and the host does what is due.
fn turn(world: &mut World, game: &Terms) {
    world.check_in(game, &["wit"]);
    world.host(game, &world.name_of(&game.host));
}

/// A setup that pays `opens` seconds after the start of the world.
pub fn later(setup: Setup, opens: u64) -> Setup {
    let clock = popperpad_commons::terms::Clock {
        opens,
        ..setup.clock
    };
    Setup { clock, ..setup }
}

// --- kept files ----------------------------------------------------------------------------------------------------

pub const EVERY: u64 = 10;

/// A file that `ana` asks `ben` to keep.
pub struct Kept {
    pub file: Vec<u8>,
    pub tree: Tree,
    pub order: Ref,
    pub due: u64,
}

pub fn keep_file(world: &mut World, price: u64, times: u64) -> Kept {
    // More leaves than one question asks for.
    let file: Vec<u8> = (0..30 * LEAF as u32)
        .flat_map(|i| [(i / 7) as u8])
        .collect();
    let tree = Tree::of(&file).unwrap();
    let keep = Keep {
        root: tree.root(),
        size: file.len() as u64,
        every: EVERY,
        times,
        blobs: pieces(&file).map(|(name, _)| name).collect(),
    };
    let task = object! {"family" => "keep", "params" => keep.json(), "shard" => Json::Null};
    let body = world.order_body("ana", &ask("ben", price), task);
    let due = world.now + 100;
    let order = world.say("ana", "order", body);
    Kept {
        file,
        tree,
        order,
        due,
    }
}

pub fn nonce(n: u64) -> Bytes {
    Sha256::digest(n.to_be_bytes()).into()
}

impl Kept {
    pub fn answer(&self, nonce: &Bytes, window: u64) -> Vec<u8> {
        let leaf = |i: u64| -> Result<Vec<u8>> {
            Ok(self.file[i as usize * LEAF..(i as usize + 1) * LEAF].to_vec())
        };
        popperpad_commons::shelf::answer(&self.tree, nonce, window, leaf).unwrap()
    }

    pub fn deliver(&self, world: &mut World, window: Option<u64>, raw: Vec<u8>) -> Ref {
        let answer = world.put_bytes(raw);
        let body = object! {"order" => self.order, "answer" => answer, "window" => window};
        world.say("ben", "deliver", body)
    }

    /// The first proof that the keeper has the file.
    pub fn show(&self, world: &mut World) {
        let raw = self.answer(&popperpad_commons::shelf::opening(&self.order), 0);
        self.deliver(world, None, raw);
    }

    pub fn ask(&self, world: &mut World, window: u64) -> Bytes {
        let nonce = nonce(window);
        let body =
            object! {"order" => self.order, "window" => window, "nonce" => hex::encode(nonce)};
        world.say("ana", "challenge", body);
        nonce
    }
}

/// A line that only a benchmark believes in: nobody ever checks these keys and this signature.
pub fn unsigned(
    feed: Key,
    seq: u64,
    prev: Option<Ref>,
    at: u64,
    kind: &str,
    body: Json,
) -> Arc<Entry> {
    let draft = popperpad_commons::entry::Draft {
        keys: Keys {
            line: feed.0,
            bind: feed.0,
        },
        seq,
        prev,
        at,
        kind,
        body,
    };
    let line = popperpad_commons::entry::write(draft, |_| [0; 64]).expect("a line");
    Arc::new(Entry { feed, ..line })
}

pub fn bytes(value: &Json) -> Vec<u8> {
    encode(value).expect("a value for a test")
}
