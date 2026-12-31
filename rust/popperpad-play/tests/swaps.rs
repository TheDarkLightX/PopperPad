//! What strangers write among themselves changes nothing in the swaps of the owner, however much it is, and a kept file is
//! kept as long as was agreed. An independent reviewer acted out most of these, and each of them worked at that time.

use popperpad_commons::credit::{self, Circle, Judge, Ledger, Order, State};
use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::rounds::World;
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::{self, Keep};
use popperpad_commons::standing::{records, Deeds, Reader};
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Entry, Json, Result};
use popperpad_net::store::{open_home_with, Limits};
use popperpad_net::Me;
use popperpad_play::clock::Clock;
use popperpad_play::crew::Crew;
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::Engine;
use popperpad_play::say::Desk;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const NOW: u64 = 1_790_000_000;

struct Computer {
    engine: Arc<Engine>,
    clock: Arc<AtomicU64>,
    folder: tempfile::TempDir,
    limits: Limits,
}

fn computer() -> Computer {
    computer_with(Limits::default())
}

fn computer_with(limits: Limits) -> Computer {
    let folder = tempfile::tempdir().expect("a folder");
    let clock = Arc::new(AtomicU64::new(NOW));
    start(folder, clock, limits)
}

fn start(folder: tempfile::TempDir, clock: Arc<AtomicU64>, limits: Limits) -> Computer {
    let store = open_home_with(&folder.path().join("home"), limits).expect("a home");
    let store = Arc::new(store);
    let tell = clock.clone();
    let crew = Crew::new(&store).expect("a crew");
    let clock_of = Clock::of(move || tell.load(Ordering::SeqCst));
    let engine = Engine::new(store, clock_of, crew).expect("an engine");
    Computer {
        engine: Arc::new(engine),
        clock,
        folder,
        limits,
    }
}

impl Computer {
    fn at(&self, now: u64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn turn(&self) {
        self.engine.heard(Some(0));
        self.engine.tick().expect("a turn");
    }

    /// Several turns, a second apart.
    fn turns(&self, count: u64) {
        for _ in 0..count {
            self.turn();
            self.clock.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn take(&self, lines: &[Entry]) -> usize {
        let raws = lines.iter().map(|line| &line.raw[..]);
        let taken = self.engine.store.take(raws, self.engine.now());
        taken.expect("a store").added.len()
    }

    fn put(&self, raw: &[u8]) -> bool {
        let put = self.engine.store.put_blob(&Ref::of(raw), raw, NOW);
        put.expect("a store")
    }

    fn own(&self, kind: &str) -> Vec<Arc<Entry>> {
        let me = self.engine.me();
        let mut lines = self.engine.store.feed(&me, 0, 10_000).expect("a store");
        lines.retain(|line| line.kind == kind);
        lines
    }

    fn knows(&self, who: &[Key]) {
        let known = self.engine.store.know(who, "contact", NOW);
        known.expect("a store");
    }

    fn restart(self) -> Self {
        let Self {
            engine,
            clock,
            folder,
            limits,
        } = self;
        drop(engine);
        start(folder, clock, limits)
    }

    fn rows(&self, list: &str) -> Vec<Json> {
        let desk = LocalDesk::new(self.engine.clone(), false);
        let page = desk.get("/api/swaps", &[]);
        let page = page.unwrap_or_else(|refuse| panic!("{}", refuse.say));
        let rows = page.get(list).and_then(Json::as_array).expect("a list");
        rows.to_vec()
    }
}

/// A feed that grows by hand.
struct Pen {
    me: Me,
    lines: Vec<Entry>,
}

impl Pen {
    fn new(n: u8) -> Self {
        Self {
            me: Me::for_tests([n; 16]),
            lines: Vec::new(),
        }
    }

    fn write(&mut self, at: u64, kind: &str, body: Json) -> Entry {
        let last = self.lines.last();
        let draft = Draft {
            keys: self.me.keys,
            seq: last.map_or(0, |line| line.seq + 1),
            prev: last.map(|line| line.id),
            at,
            kind,
            body,
        };
        let line = write(draft, |message| self.me.sign(message)).expect("a line");
        self.lines.push(line.clone());
        line
    }
}

fn with(value: Json, more: Json) -> Json {
    let (Json::Object(mut map), Json::Object(more)) = (value, more) else {
        unreachable!("both are objects")
    };
    map.extend(more);
    Json::Object(map)
}

fn request(to: Key, issuer: Key, text: &str) -> Json {
    let family = popperpad_kernels::get("golomb").expect("a family");
    object! {
        "to" => to, "task" => object! {"family" => "golomb", "params" => family.example(), "shard" => Json::Null},
        "price" => 5_u64, "issuer" => issuer, "due" => NOW + 50_000, "text" => text,
    }
}

/// A request to anybody.
fn open_body(me: Key) -> Json {
    let none = object! {"to" => Json::Null, "issuer" => Json::Null, "price" => 0_u64};
    with(request(me, me, "Anybody?"), none)
}

fn give(to: Key, issuer: Key, amount: u64) -> Json {
    object! {"to" => to, "issuer" => issuer, "amount" => amount, "text" => ""}
}

fn answer(order: Ref, raw: &[u8]) -> Json {
    object! {"order" => order, "answer" => Ref::of(raw), "window" => Json::Null}
}

fn ruler() -> Vec<u8> {
    let ruler: Vec<u64> = vec![0, 1, 4, 10, 18, 23, 25];
    popperpad_kernels::write_answer(&ruler.into()).expect("an answer")
}

fn edge(from: Key, to: Key, amount: u64) -> Json {
    Json::Array(vec![from.into(), to.into(), from.into(), amount.into()])
}

/// A request between two others as long as it can be. The limit counts letters, and these take four bytes each.
fn long(to: Key, issuer: Key, i: usize) -> Json {
    let text = format!("{i}{}", "\u{1f40c}".repeat(1_990));
    with(request(to, issuer, ""), object! {"text" => text})
}

/// Six strangers ask each other for a lot, which has nothing to do with the owner. It is more than has room in memory.
fn flood(ana: &Computer, at: u64) {
    let written = flood_by(ana, 100, at, 260, &|to, i| ("order", long(to, to, i)));
    assert!(
        3 * written > 32 << 20,
        "it is too little to push anybody out"
    );
}

/// The same with lines that name the owner, and more of them.
fn flood_to(ana: &Computer, first: u8, at: u64) {
    let me = ana.engine.me();
    let written = flood_by(ana, first, at, 520, &|_, i| ("order", long(me, me, i)));
    assert!(
        3 * written > 64 << 20,
        "it is too little to push anybody out"
    );
}

/// Six strangers from number `first` on write so many lines each. Returns how many bytes that is.
fn flood_by(
    ana: &Computer,
    first: u8,
    at: u64,
    lines: usize,
    what: &dyn Fn(Key, usize) -> (&'static str, Json),
) -> usize {
    let next = Me::for_tests([first + 6; 16]).id;
    let mut written = 0;
    for n in first..first + 6 {
        let mut pen = Pen::new(n);
        for i in 0..lines {
            let (kind, body) = what(next, i);
            let line = pen.write(at, kind, body);
            let counts = popperpad_commons::credit::counts(&line);
            assert!(counts, "nonsense takes no room");
            written += line.raw.len();
        }
        let taken: usize = pen.lines.chunks(60).map(|part| ana.take(part)).sum();
        assert_eq!(taken, lines);
    }
    written
}

/// Ana owes Ben, Ben owes Cleo, Cleo owes Dan, and Dan owes Ana. Everybody agrees and Cleo closes the circle. It stays
/// closed, whatever others write.
#[test]
fn a_flood_does_not_open_a_closed_circle() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let (mut ben, mut cleo, mut dan) = (Pen::new(1), Pen::new(2), Pen::new(3));
    let (b, c, d) = (ben.me.id, cleo.me.id, dan.me.id);
    ana.knows(&[b, d]);
    let say = |kind: &str, body: Json| ana.engine.say(kind, body, &[], &[]).expect("a line").id;
    say("give", give(b, me, 10));
    ben.write(NOW, "give", give(c, b, 10));
    cleo.write(NOW, "give", give(d, c, 10));
    dan.write(NOW, "give", give(me, d, 10));
    let edges = vec![
        edge(me, b, 10),
        edge(b, c, 10),
        edge(c, d, 10),
        edge(d, me, 10),
    ];
    let until = NOW + 7_200;
    let circle = say(
        "circle",
        object! {"edges" => edges, "closer" => c, "until" => until},
    );
    for pen in [&mut ben, &mut cleo, &mut dan] {
        pen.write(NOW + 1, "circle", object! {"agree" => circle});
    }
    cleo.write(
        NOW + 2,
        "circle",
        object! {"close" => circle, "done" => true},
    );
    for pen in [&ben, &cleo, &dan] {
        assert_eq!(ana.take(&pen.lines), pen.lines.len());
    }
    ana.at(NOW + 10);
    let look = || {
        ana.turns(2);
        let book = ana.engine.book();
        let state = ana.rows("circles")[0].get("state").cloned();
        assert_eq!(state, Some("closed".into()));
        assert_eq!((book.owes(me, b), book.owes(d, me)), (0, 0));
    };
    look();
    flood(&ana, NOW + 5);
    look();
    flood_to(&ana, 110, NOW + 5);
    look();
    for pen in [&mut ben, &mut cleo, &mut dan] {
        let line = pen.write(until + 10, "note", object! {"text" => "hello"});
        ana.take(&[line]);
    }
    ana.at(until + 20);
    look();
}

/// A stranger answers Ana's request to anybody. Others write a lot before the bytes of the answer come, and in one case
/// she starts PopperPad again.
#[test]
fn a_flood_loses_no_answer() {
    for restarts in [false, true] {
        let mut ana = computer();
        ana.turn();
        let order = ana.engine.ask(open_body(ana.engine.me()), &[]);
        let (order, raw, mut ben) = (order.expect("a request"), ruler(), Pen::new(2));
        ben.write(NOW - 10, "deliver", answer(order, &raw));
        ana.take(&ben.lines);
        ana.turn();
        flood(&ana, NOW - 5);
        flood_to(&ana, 110, NOW - 5);
        ana.turn();
        if restarts {
            ana = ana.restart();
            ana.turns(2);
        }
        let state = |ana: &Computer| ana.engine.book().deals[&order].state;
        assert_eq!(state(&ana), State::Open, "whoever answered is not read yet");
        ana.turns(2);
        assert!(ana.put(&raw));
        ana.turns(3);
        assert_eq!(state(&ana), State::Done);
        assert_eq!(ana.own("thanks").len(), 1);
    }
}

/// Strangers flood the request itself, so that their lines have as much to do with it as the answer. They come in one go
/// with it, and long after everything else was read again.
#[test]
fn a_flooded_request_loses_no_answer() {
    let ana = computer();
    ana.turn();
    let order = ana.engine.ask(open_body(ana.engine.me()), &[]);
    let (order, raw, mut ben) = (order.expect("a request"), ruler(), Pen::new(2));
    flood(&ana, NOW - 50);
    ana.turns(3);
    ben.write(NOW - 10, "deliver", answer(order, &raw));
    ana.take(&ben.lines);
    assert!(ana.put(&raw));
    // Three hundred others say that they have answers. Some of them do, and those are wrong.
    let wrong = |i: usize| {
        let ruler: Vec<u64> = vec![0, 1, 2, 3 + i as u64 % 40];
        popperpad_kernels::write_answer(&ruler.into()).expect("an answer")
    };
    flood_by(&ana, 110, NOW - 20, 50, &|_, i| {
        ("deliver", answer(order, &wrong(i)))
    });
    (0..40).for_each(|i| assert!(ana.put(&wrong(i))));
    flood_to(&ana, 120, NOW - 5);
    ana.turns(4);
    assert_eq!(ana.engine.book().deals[&order].state, State::Done);
}

/// Strangers hand in wrong answers. Each is looked at once. Then they are strangers like all others, and the next crowd
/// takes their places in memory. Otherwise they would leave no room for somebody with a right one.
#[test]
fn whoever_was_wrong_is_a_stranger_again() {
    let ana = computer();
    ana.turn();
    let order = ana.engine.ask(open_body(ana.engine.me()), &[]);
    let (order, wrong) = (order.expect("a request"), b"not an answer".to_vec());
    flood_by(&ana, 110, NOW - 20, 1, &|_, _| {
        ("deliver", answer(order, &wrong))
    });
    assert!(ana.put(&wrong));
    ana.turns(3);
    let read = |n: u8| {
        let who = Me::for_tests([n; 16]).id;
        ana.engine.book().feeds.contains_key(&who)
    };
    assert_eq!(ana.engine.book().deals[&order].wrong.len(), 6);
    assert!((110..116).all(read));
    flood_to(&ana, 120, NOW - 5);
    ana.turns(3);
    assert!(!(110..116).any(read));
    assert!(read(125));
}

/// Xena gave Ben ten promises, and Ben gave them to Abe. After a flood Abe asks Ana for work and pays with them. That the
/// payment is there follows from lines that nobody near Ana wrote.
#[test]
fn a_flood_makes_no_payment_look_empty() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let (mut xena, mut ben, mut abe) = (Pen::new(1), Pen::new(2), Pen::new(3));
    let (x, b, a) = (xena.me.id, ben.me.id, abe.me.id);
    xena.write(NOW - 100, "give", give(b, x, 10));
    ben.write(NOW - 90, "give", give(a, x, 10));
    ana.take(&xena.lines);
    ana.take(&ben.lines);
    ana.turn();
    flood(&ana, NOW - 50);
    ana.turn();
    let order = abe.write(NOW - 5, "order", request(me, x, "Please")).id;
    ana.take(&abe.lines);
    ana.turns(3);
    assert!(ana.engine.book().deals[&order].covered);
    ana.engine.go_first(&order).expect("a yes");
    ana.engine
        .deliver(&order, Some(ruler()), None)
        .expect("a line");
    ana.turns(2);
    let book = ana.engine.book();
    assert!(book.deals[&order].covered);
    assert_eq!(book.owes(x, me), 5);
}

/// The same with a small disk. The crowd fills the space for strangers, and whoever only passed promises on stays all the
/// same, for as long as those promises matter.
#[test]
fn whoever_passed_a_promise_on_is_kept_on_the_disk() {
    let small = Limits {
        disk: 64 << 20,
        ..Limits::default()
    };
    let ana = computer_with(small);
    ana.turn();
    let me = ana.engine.me();
    let mut pens: Vec<Pen> = (1..=5).map(Pen::new).collect();
    let keys: Vec<Key> = pens.iter().map(|pen| pen.me.id).collect();
    ana.knows(&[keys[0], keys[3]]);
    // Ten promises of the first go through three hands to Ana, and she knows only the last one.
    for (from, to) in [(0, keys[1]), (1, keys[2]), (2, keys[3]), (3, me)] {
        pens[from].write(NOW - 90 + from as u64, "give", give(to, keys[0], 10));
    }
    // Somebody else whom nothing of hers depends on.
    pens[4].write(NOW - 90, "give", give(keys[1], keys[4], 10));
    pens.iter()
        .for_each(|pen| assert_eq!(ana.take(&pen.lines), pen.lines.len()));
    ana.turns(3);
    assert_eq!(ana.engine.book().owes(keys[0], me), 10);
    // Nobody may write more than half a megabyte here, so it takes many of them.
    for first in (100..130).step_by(6) {
        flood_by(&ana, first, NOW - 50, 55, &|to, i| {
            ("order", long(to, to, i))
        });
        ana.turns(1);
    }
    let here = |who: usize| {
        ana.engine
            .store
            .head(&keys[who])
            .expect("a store")
            .is_some()
    };
    assert_eq!([0, 1, 2, 3, 4].map(here), [true, true, true, true, false]);
    assert_eq!(ana.engine.book().owes(keys[0], me), 10);
    // Two are kept for the promises alone. The others are people she knows.
    let holders = || ana.engine.store.known(Some("holder")).expect("a store");
    assert_eq!(holders().len(), 2);
    // Whoever is not kept for that any more leaves the list.
    ana.knows(&[keys[1]]);
    ana.turns(2);
    assert_eq!(holders(), [keys[2]]);
}

/// Ben gives Ana promises of fifteen people she has never heard of. Each of them has written a lot, though little about swaps.
/// Their promises count, but the disk keeps what they write only as far as there is room for such people.
#[test]
fn a_friend_cannot_fill_the_disk_with_made_up_people() {
    let small = Limits {
        disk: 256 << 20,
        ..Limits::default()
    };
    let ana = computer_with(small);
    ana.turn();
    let (me, mut ben) = (ana.engine.me(), Pen::new(1));
    ana.knows(&[ben.me.id]);
    let mut others = Vec::new();
    for n in 2..17 {
        let mut other = Pen::new(n);
        other.write(NOW - 90, "give", give(ben.me.id, other.me.id, 5));
        for i in 0..120 {
            let text = object! {"text" => format!("{i}{}", "x".repeat(15_000))};
            other.write(NOW - 90, "note", text);
        }
        assert_eq!(ana.take(&other.lines), 121);
        ben.write(NOW - 80, "give", give(me, other.me.id, 5));
        others.push(other.me.id);
    }
    ana.take(&ben.lines);
    ana.turns(3);
    let book = ana.engine.book();
    assert!(others.iter().all(|other| book.owes(*other, me) == 5));
    let known = |why| ana.engine.store.known(Some(why)).expect("a store").len();
    // An eighth of 128 MB, and each of them wrote almost two.
    assert_eq!((known("holder"), known("player")), (8, 0));
}

/// Zed gave ten promises to Kim, and they went through two more hands to Ben, who paid Ana. Mallory was given two of Zed's
/// once. She passes one after the other through hundreds of made-up hands and back, and all of them write far more about
/// swaps than there is room for. Ana still sees that Zed owes her ten, and the same after a restart.
#[test]
fn whoever_has_two_promises_hides_no_payment_of_ten() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let mut pens: Vec<Pen> = (1..=5).map(Pen::new).collect();
    let keys: Vec<Key> = pens.iter().map(|pen| pen.me.id).collect();
    ana.knows(&[keys[0], keys[4]]);
    let mut mallory = Pen::new(6);
    let zed = keys[0];
    pens[0].write(NOW - 95, "give", give(mallory.me.id, zed, 2));
    for (from, to) in [
        (0, keys[1]),
        (1, keys[2]),
        (2, keys[3]),
        (3, keys[4]),
        (4, me),
    ] {
        pens[from].write(NOW - 90 + from as u64, "give", give(to, zed, 10));
    }
    // Some of the honest ones write about swaps, too. Shorter diaries do not go first.
    let to = Me::for_tests([99; 16]).id;
    for i in 0..250 {
        pens[2].write(NOW - 80, "order", long(to, to, i));
    }
    let mut size = 0;
    for n in 10..40 {
        let mut other = Pen::new(n);
        mallory.write(NOW - 70, "give", give(other.me.id, zed, 2));
        other.write(NOW - 60, "give", give(mallory.me.id, zed, 2));
        for i in 0..240 {
            other.write(NOW - 60, "order", long(to, to, i));
        }
        size += other.lines.iter().map(|line| line.raw.len()).sum::<usize>();
        assert_eq!(ana.take(&other.lines), 241);
    }
    assert!(size > 56 << 20, "{size} is more than there is room for");
    ana.take(&mallory.lines);
    for pen in &pens {
        assert_eq!(ana.take(&pen.lines), pen.lines.len());
    }
    ana.turns(5);
    assert_eq!(ana.engine.book().owes(zed, me), 10);
    let ana = ana.restart();
    ana.turns(5);
    let book = ana.engine.book();
    assert_eq!(book.owes(zed, me), 10);
    let read = (10..40).filter(|n| book.feeds.contains_key(&Me::for_tests([*n; 16]).id));
    let read = read.count();
    assert!((1..30).contains(&read), "{read} of Mallory's were read");
}

/// Ana asked anybody. Three people with very long diaries and hundreds with short ones write answers that no rule looks at:
/// to a window that does not exist, or a ninth try. Together they take more room than there is. Whoever was looked at makes
/// room, and Ben, who came last, is thanked.
#[test]
fn answers_that_say_nothing_keep_no_place() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let order = ana.engine.ask(open_body(me), &[]).expect("a request");
    let late = NOW + 5;
    ana.at(late);
    let nowhere = with(answer(order, &ruler()), object! {"window" => 0_u64});
    let mut size = 0;
    for n in 0..3 {
        let mut other = Pen::new(20 + n);
        if n == 0 {
            for i in 0..8 {
                let wrong = format!("[{i}]").into_bytes();
                other.write(late, "deliver", answer(order, &wrong));
                ana.take(&other.lines[i..]);
                assert!(ana.put(&wrong));
            }
            other.write(late, "deliver", answer(order, &ruler()));
        } else {
            other.write(late, "deliver", nowhere.clone());
        }
        // Eleven megabytes, eleven and ten: the third fits as well, and the short ones take the rest.
        for i in 0..if n < 2 { 1_300 } else { 1_200 } {
            other.write(late, "order", long(me, me, i));
        }
        size += other.lines.iter().map(|line| line.raw.len()).sum::<usize>();
        other.lines.chunks(100).for_each(|part| {
            ana.take(part);
        });
    }
    // One person signs for all the others. Their names differ by the second key.
    let signer = Me::for_tests([30; 16]);
    let short = |n: u16| {
        let mut keys = signer.keys;
        keys.bind[..2].copy_from_slice(&n.to_be_bytes());
        let draft = Draft {
            keys,
            seq: 0,
            prev: None,
            at: late,
            kind: "deliver",
            body: nowhere.clone(),
        };
        write(draft, |message| signer.sign(message)).expect("a line")
    };
    let crowd: Vec<Entry> = (0..400).map(short).collect();
    size += crowd.len() * 10_000;
    assert!(size > 32 << 20, "{size} is more than there is room for");
    assert_eq!(ana.take(&crowd), crowd.len());
    let mut ben = Pen::new(1);
    ben.write(late, "deliver", answer(order, &ruler()));
    assert_eq!(ana.take(&ben.lines), 1);
    flood_to(&ana, 100, late);
    ana.turns(1);
    let read = |who| ana.engine.book().feeds.contains_key(&who);
    assert!(!read(ben.me.id), "nothing brings him back but his answer");
    assert!(ana.put(&ruler()));
    ana.turns(6);
    let deal = ana.engine.book().deals[&order].clone();
    assert_eq!(deal.state, State::Done);
    assert_eq!(deal.helps[0].by, ben.me.id);
    assert_eq!(ana.own("thanks").len(), 1);
}

/// Ben asked anybody for help when he was a stranger, and a flood pushed that out of memory. Then Ana gets to know him.
#[test]
fn what_a_new_friend_wrote_before_is_there() {
    let ana = computer();
    ana.turn();
    let mut ben = Pen::new(1);
    let order = ben.write(NOW - 100, "order", open_body(ben.me.id)).id;
    ana.take(&ben.lines);
    ana.turn();
    flood(&ana, NOW - 50);
    ana.turn();
    let there = || ana.engine.book().deals.contains_key(&order);
    assert!(!there(), "this is about what is not in memory");
    ana.knows(&[ben.me.id]);
    ana.turns(2);
    assert!(there());
}

/// Ana believes only what is signed twice. Eve promises her something, signs that twice, and later shows another diary
/// without the promise, signed twice as well. She cannot take it back in secret: as without the switch, the promises of
/// somebody who told two stories are worth nothing, and the page has the proof of what she did.
#[test]
fn nobody_takes_a_promise_back_in_secret() {
    let ana = computer();
    ana.engine.be_strict(true).expect("a store");
    ana.turn();
    let (me, mut eve, mut again) = (ana.engine.me(), Pen::new(1), Pen::new(1));
    let e = eve.me.id;
    ana.knows(&[e]);
    let bind = |pen: &mut Pen, at: u64| {
        let last = pen.lines.last().expect("a line").clone();
        let sign = |message: &[u8]| pen.me.bind(message);
        let body = popperpad_commons::bind::body(last.feed, last.seq, last.id, sign);
        pen.write(at, "bind", body);
    };
    let owed = |lines: &[Entry]| {
        ana.take(lines);
        ana.turns(2);
        ana.engine.book().owes(e, me)
    };
    eve.write(NOW - 100, "give", give(me, e, 40));
    assert_eq!(owed(&eve.lines), 0, "signed once");
    bind(&mut eve, NOW - 90);
    assert_eq!(owed(&eve.lines[1..]), 40);
    for text in ["a", "b", "c"] {
        again.write(NOW - 100, "note", object! {"text" => text});
    }
    bind(&mut again, NOW - 80);
    assert_eq!(owed(&again.lines), 0);
    let line = ana.engine.store.entry(&eve.lines[0].id);
    assert!(
        line.expect("a store").is_some(),
        "the promise is still there to be shown"
    );
    let told = ana.engine.store.forked().expect("a store");
    assert_eq!(told, [e]);
    let faults = &ana.engine.book().faults;
    assert!(faults.iter().any(|fault| fault.who == e));
    // The same as for somebody who never turned the switch on.
    let bob = computer();
    bob.turn();
    bob.knows(&[e]);
    bob.take(&eve.lines);
    bob.turns(2);
    assert_eq!(bob.engine.book().owes(e, me), 40);
    bob.take(&again.lines);
    bob.turns(2);
    let book = bob.engine.book();
    assert_eq!(book.owes(e, me), 0);
    assert_eq!(&book.faults, faults);
}

/// Ben answers. While Ana's computer is asleep, Eve copies the answer and writes an earlier date on it. The thanks go to
/// the one whose answer was there first.
#[test]
fn a_copy_with_an_old_date_gets_no_thanks() {
    let ana = computer();
    ana.turn();
    let order = ana.engine.ask(open_body(ana.engine.me()), &[]);
    let (order, raw) = (order.expect("a request"), ruler());
    let (mut ben, mut eve) = (Pen::new(2), Pen::new(3));
    ben.write(NOW + 100, "deliver", answer(order, &raw));
    eve.write(NOW - 1_000_000, "deliver", answer(order, &raw));
    ana.at(NOW + 8 * 3_600);
    ana.take(&ben.lines);
    ana.take(&eve.lines);
    ana.turns(2);
    assert!(ana.put(&raw));
    ana.turns(4);
    let book = ana.engine.book();
    assert_eq!(book.deals[&order].helps.len(), 2);
    let kept = |who: Key| record_of(&ana, who).0;
    assert_eq!((kept(ben.me.id), kept(eve.me.id)), (1, 0));
}

/// A stranger draws up hundreds of circles with Ana in them. No debt is behind any of them, so none is shown.
#[test]
fn made_up_circles_are_not_shown() {
    let ana = computer();
    ana.turn();
    let (me, mut eve) = (ana.engine.me(), Pen::new(1));
    let e = eve.me.id;
    for n in 1..=300 {
        let edges = vec![edge(me, e, n), edge(e, me, n)];
        let body = object! {"edges" => edges, "closer" => e, "until" => NOW + 86_400 * 3_000};
        eve.write(NOW - 100, "circle", body);
    }
    assert_eq!(ana.take(&eve.lines), 300);
    ana.turn();
    assert_eq!(ana.rows("circles"), []);
}

// --- kept files -----------------------------------------------------------------------------------------------------

const EVERY: u64 = 1_000;

fn bytes(size: u32) -> Vec<u8> {
    let byte = |i: u32| (i.wrapping_mul(i.wrapping_add(7)) >> 7) as u8;
    (0..size).map(byte).collect()
}

fn keep_of(data: &[u8], times: u64) -> Keep {
    Keep {
        root: shelf::Tree::of(data).expect("a file").root(),
        size: data.len() as u64,
        every: EVERY,
        times,
        blobs: shelf::pieces(data).map(|(name, _)| name).collect(),
    }
}

fn keep_body(keep: &Keep, to: Key, issuer: Key, due: u64) -> Json {
    object! {
        "to" => to, "task" => object! {"family" => "keep", "params" => keep.json(), "shard" => Json::Null},
        "price" => 1_u64, "issuer" => issuer, "due" => due, "text" => "",
    }
}

/// Olaf asks Kim to keep a file. She says yes, and her computer shows it. Returns the request, and when window 0 begins.
fn kept(kim: &Computer, olaf: &mut Pen, data: &[u8], times: u64) -> (Entry, Keep, u64) {
    let (keep, due) = (keep_of(data, times), NOW + EVERY);
    let body = keep_body(&keep, kim.engine.me(), olaf.me.id, due);
    let order = olaf.write(NOW - 1, "order", body);
    kim.take(std::slice::from_ref(&order));
    kim.turn();
    let missing = kim.engine.store.missing(100).expect("a store");
    assert_eq!(missing, [], "nothing is fetched before she says yes");
    kim.engine.go_first(&order.id).expect("a yes");
    for (_, piece) in shelf::pieces(data) {
        assert!(kim.put(piece));
    }
    kim.turn();
    kim.turn();
    let deal = kim.engine.book().deals[&order.id].clone();
    assert_eq!(deal.helps.len(), 1, "she showed it");
    (order, keep, due)
}

/// Olaf dates every question in time and sends it when its time is over. Kim's computer answers late, and stops after one
/// more window. Nobody blames her for that.
#[test]
fn a_keeper_who_is_always_asked_too_late_stops() {
    for size in [50_000, 500_000] {
        let kim = computer();
        kim.turn();
        let (mut olaf, data) = (Pen::new(1), bytes(size));
        let (order, keep, due) = kept(&kim, &mut olaf, &data, 12);
        let mut waits = BTreeMap::new();
        for window in 0..12_u8 {
            let at = due + u64::from(window) * EVERY + 1;
            let nonce = hex::encode([window + 1; 32]);
            let question =
                object! {"order" => order.id, "window" => u64::from(window), "nonce" => nonce};
            waits.insert(at + EVERY + 5, olaf.write(at, "challenge", question));
        }
        let mut now = NOW;
        while now < due + 14 * EVERY {
            now += 50;
            kim.at(now);
            while let Some((at, line)) = waits.pop_first() {
                if at > now {
                    waits.insert(at, line);
                    break;
                }
                kim.take(&[line]);
            }
            kim.turn();
        }
        // She goes on writing, so everybody can see which questions she left open.
        let hello = object! {"text" => "still here"};
        kim.engine.say("note", hello, &[], &[]).expect("a line");
        kim.turns(2);
        let missed = |state: &&State| **state == State::Missed;
        let windows = &kim.engine.book().deals[&order.id].windows;
        assert!(windows.values().filter(missed).count() > 5);
        let late = kim.engine.book().deals[&order.id].late.len();
        assert_eq!(late, 2, "one to notice it and one more");
        assert_eq!(record_of(&kim, kim.engine.me()).1, 0);
        // A small file is part of her public answer, so only a larger one can go.
        assert_eq!(kim.engine.kept_file(&keep).is_none(), size > 100_000);
        assert_eq!(kim.rows("shelf")[0].get("gone"), Some(&true.into()));
    }
}

/// The time of a file is over. Its space is free, and its owner can still be heard.
#[test]
fn a_file_goes_when_its_time_is_over() {
    let limits = Limits {
        disk: 64 << 20,
        ..Limits::default()
    };
    let kim = computer_with(limits);
    kim.turn();
    let mut olaf = Pen::new(1);
    kim.knows(&[olaf.me.id]);
    // More than one friend may take up here.
    let (order, keep, due) = kept(&kim, &mut olaf, &bytes(4 << 20), 1);
    kim.at(due + 3 * EVERY);
    kim.turns(3);
    assert!(kim.engine.kept_file(&keep).is_none());
    assert!(kim.engine.book().deals.contains_key(&order.id));
    let hello = olaf.write(
        due + 3 * EVERY,
        "give",
        give(kim.engine.me(), olaf.me.id, 5),
    );
    assert_eq!(kim.take(&[hello]), 1);
    let missing = kim.engine.store.missing(100).expect("a store");
    assert_eq!(missing, [], "it is not fetched again either");
}

/// Kept and broken promises of somebody, as this computer counts them.
fn record_of(computer: &Computer, who: Key) -> (u64, u64) {
    let (book, knows) = (computer.engine.book(), BTreeSet::new());
    let deeds = Deeds::of(std::iter::empty(), &book);
    let me = computer.engine.me();
    let records = records(&deeds, &Reader { me, knows: &knows });
    let total = records.get(&who).map(|record| record.total());
    total.map_or((0, 0), |total| (total.kept, total.missed))
}

type Shown<'a> = &'a dyn Fn(&Json) -> Vec<u8>;

/// Ana gives a file to Eve, who shows it once and then deletes it. `eve_does` says what Eve writes about each question.
fn lost_file(
    windows: u64,
    eve_does: impl Fn(&mut Pen, Ref, &Json, u64, Shown<'_>) -> Vec<Vec<u8>>,
) -> (Computer, Key) {
    let ana = computer();
    ana.turn();
    let (mut eve, data) = (Pen::new(1), bytes(500_000));
    let e = eve.me.id;
    ana.knows(&[e]);
    let (keep, due) = (keep_of(&data, windows), NOW + EVERY);
    let pieces: Vec<Vec<u8>> = shelf::pieces(&data)
        .map(|(_, piece)| piece.to_vec())
        .collect();
    let body = keep_body(&keep, e, ana.engine.me(), due);
    let id = ana.engine.ask(body, &pieces).expect("a request");
    let tree = shelf::Tree::of(&data).expect("a file");
    let show = |question: &Json| {
        let nonce = question.get("nonce").and_then(Json::as_str);
        let mut from = [0; 32];
        hex::decode_to_slice(nonce.expect("a nonce"), &mut from).expect("32 bytes");
        let window = question.get("window").and_then(Json::as_u64);
        let leaf = |i: u64| -> Result<Vec<u8>> {
            let start = usize::try_from(i).expect("a leaf") * shelf::LEAF;
            Ok(data[start..data.len().min(start + shelf::LEAF)].to_vec())
        };
        shelf::answer(&tree, &from, window.unwrap_or(0), leaf).expect("an answer")
    };
    let first = show(&object! {"nonce" => hex::encode(shelf::opening(&id))});
    let line = eve.write(NOW + 10, "deliver", answer(id, &first));
    ana.take(&[line]);
    assert!(ana.put(&first));
    let (mut now, mut seen) = (NOW + 20, 0);
    while now < due + (windows + 3) * EVERY {
        ana.at(now);
        ana.turn();
        let asked = ana.own("challenge");
        for line in &asked[seen..] {
            let from = eve.lines.len();
            let blobs = eve_does(&mut eve, id, &line.body, now + 1, &show);
            ana.take(&eve.lines[from..]);
            blobs.iter().for_each(|blob| assert!(ana.put(blob)));
        }
        seen = asked.len();
        now += 100;
    }
    let line = eve.write(now, "note", object! {"text" => "still here"});
    ana.at(now);
    ana.take(&[line]);
    ana.turns(4);
    (ana, e)
}

/// Eve has lost the file. She names an answer to every question and never shows its bytes. Nobody can prove anything, and
/// the page does not call that kept.
#[test]
fn answers_that_nobody_has_are_not_called_good() {
    let (ana, _) = lost_file(6, |eve, order, question, now, _| {
        let window = question.get("window").cloned();
        let nothing = Ref::of(format!("nothing {window:?}").as_bytes());
        let body = object! {"order" => order, "answer" => nothing, "window" => window};
        eve.write(now, "deliver", body);
        Vec::new()
    });
    let shelf = ana.rows("shelf");
    let count = |name: &str| shelf[0].get(name).and_then(Json::as_u64);
    assert_eq!((count("passed"), count("unseen")), (Some(0), Some(6)));
}

/// Eve has lost the file and misses every question. In the last window she fetches it from Ana again and answers all of
/// them. Whether the questions reached her late or she had to get the file back first looks the same to everybody, so it
/// breaks no promise. It earns nothing either.
#[test]
fn whatever_is_answered_months_late_earns_nothing() {
    let asked = RefCell::new(Vec::<Json>::new());
    let (ana, eve) = lost_file(20, |eve, order, question, now, show| {
        asked.borrow_mut().push(question.clone());
        if asked.borrow().len() < 20 {
            return Vec::new();
        }
        let asked = asked.borrow();
        let answers = asked
            .iter()
            .map(|question| late_answer(eve, order, question, now, show));
        answers.collect()
    });
    // She had shown it before, and the question of the last window came in time.
    assert_eq!(record_of(&ana, eve), (2, 0));
    let shelf = ana.rows("shelf");
    let count = |name: &str| shelf[0].get(name).and_then(Json::as_u64);
    assert_eq!((count("passed"), count("missed")), (Some(1), Some(19)));
}

fn late_answer(eve: &mut Pen, order: Ref, question: &Json, now: u64, show: Shown<'_>) -> Vec<u8> {
    let raw = show(question);
    let window = question.get("window").cloned();
    let body = object! {"order" => order, "answer" => Ref::of(&raw), "window" => window};
    eve.write(now, "deliver", body);
    raw
}

/// Eve misses the first questions, fetches the file again and goes on as if nothing had been. She had seen the old ones
/// when she answered new ones, so answering them months later mends nothing.
#[test]
fn who_answers_the_new_and_not_the_old_has_lost_the_file() {
    let asked = RefCell::new(Vec::<Json>::new());
    let (ana, eve) = lost_file(20, |eve, order, question, now, show| {
        asked.borrow_mut().push(question.clone());
        let asked = asked.borrow();
        match asked.len() {
            0..=5 => Vec::new(),
            20 => asked
                .iter()
                .map(|question| late_answer(eve, order, question, now, show))
                .collect(),
            _ => vec![late_answer(eve, order, question, now, show)],
        }
    });
    assert_eq!(record_of(&ana, eve).1, 1);
}

/// Olaf's questions have the right dates and arrive much later, because his computer was away or because he wants it to
/// look as if Kim had lost the file. She is there all the time and answers each one as soon as she sees it.
#[test]
fn questions_that_arrive_late_break_no_promise() {
    for (delay, asks) in [
        (0, 6),
        (EVERY + 5, 6),
        (2 * EVERY + 5, 6),
        (2 * EVERY + 5, 2),
        (5 * EVERY, 4),
    ] {
        let kim = computer();
        kim.turn();
        let (mut olaf, data) = (Pen::new(1), bytes(500_000));
        let (order, _, due) = kept(&kim, &mut olaf, &data, 12);
        let mut waits: Vec<(u64, Entry)> = Vec::new();
        for window in 0..asks {
            let at = due + window * EVERY + 1;
            let nonce = hex::encode([window as u8 + 1; 32]);
            let question = object! {"order" => order.id, "window" => window, "nonce" => nonce};
            // The first one comes at once. The next is late, and so is everything after it in his diary.
            let late = due + EVERY + 1 + delay;
            let shown = if window == 0 { at } else { at.max(late) };
            waits.push((shown, olaf.write(at, "challenge", question)));
        }
        let mut now = NOW;
        while now < due + 12 * EVERY {
            now += 50;
            kim.at(now);
            while waits.first().is_some_and(|(at, _)| *at <= now) {
                assert_eq!(kim.take(&[waits.remove(0).1]), 1);
            }
            kim.turn();
            if now.is_multiple_of(1_000) {
                let text = object! {"text" => "still here"};
                kim.engine.say("note", text, &[], &[]).expect("a line");
            }
        }
        let (kept, broken) = record_of(&kim, kim.engine.me());
        assert_eq!(broken, 0, "{asks} questions, {delay} seconds late");
        assert!(kept > 0);
        let deal = kim.engine.book().deals[&order.id].clone();
        let missed = deal
            .windows
            .values()
            .filter(|state| **state == State::Missed);
        assert_eq!(
            missed.count() > 0,
            delay > EVERY,
            "whether it was about late ones"
        );
    }
}

/// Kim's computer is off for two windows. The questions of that time were asked in time, so that is not their owner's
/// fault. She keeps the file, answers late what she missed, and goes on.
#[test]
fn a_keeper_who_was_away_goes_on() {
    let kim = computer();
    kim.turn();
    let (mut olaf, data) = (Pen::new(1), bytes(500_000));
    let (order, keep, due) = kept(&kim, &mut olaf, &data, 8);
    let ask = |olaf: &mut Pen, window: u64| {
        let nonce = hex::encode([window as u8 + 1; 32]);
        let question = object! {"order" => order.id, "window" => window, "nonce" => nonce};
        let when = if window == 3 {
            EVERY * 9 / 10
        } else {
            EVERY / 2
        };
        olaf.write(due + window * EVERY + when, "challenge", question)
    };
    let mut waits: BTreeMap<u64, Entry> = BTreeMap::new();
    for window in 0..8 {
        let line = ask(&mut olaf, window);
        waits.insert(line.at, line);
    }
    let mut now = NOW;
    while now < due + 9 * EVERY {
        now += 50;
        // Away from the end of window 0 until the middle of window 3, before its question.
        if (due + EVERY..due + 3 * EVERY + EVERY / 2 + 100).contains(&now) {
            continue;
        }
        kim.at(now);
        while waits.first_key_value().is_some_and(|(at, _)| *at <= now) {
            let (_, line) = waits.pop_first().expect("a question");
            assert_eq!(kim.take(&[line]), 1);
        }
        kim.turn();
        if now < due + 8 * EVERY {
            assert!(kim.engine.kept_file(&keep).is_some(), "at {}", now - due);
        }
    }
    let deal = kim.engine.book().deals[&order.id].clone();
    let done = |state: &&State| **state == State::Done;
    assert_eq!(
        (deal.windows.values().filter(done).count(), deal.late.len()),
        (6, 2)
    );
    assert_eq!(record_of(&kim, kim.engine.me()).1, 0);
}

/// Kim said yes, but the pieces never came before the file had to be shown. Her computer lets go of it, and her page says
/// so instead of waiting for ever.
#[test]
fn a_file_that_never_came_is_not_on_its_way_for_ever() {
    let kim = computer();
    kim.turn();
    let (mut olaf, data) = (Pen::new(1), bytes(500_000));
    let (keep, due) = (keep_of(&data, 12), NOW + EVERY);
    let body = keep_body(&keep, kim.engine.me(), olaf.me.id, due);
    let order = olaf.write(NOW - 1, "order", body);
    kim.take(std::slice::from_ref(&order));
    kim.turn();
    kim.engine.go_first(&order.id).expect("a yes");
    let look = || {
        let wanted = kim.engine.store.missing(100).expect("a store").len();
        let row = kim.rows("shelf")[0].clone();
        let flag = |name: &str| row.get(name).and_then(Json::as_bool);
        (wanted > 0, flag("here"), flag("gone"))
    };
    assert_eq!(look(), (true, Some(false), Some(false)));
    kim.at(due + 10);
    let text = object! {"text" => "hello"};
    kim.engine.say("note", text, &[], &[]).expect("a line");
    kim.turns(3);
    assert_eq!(look(), (false, Some(false), Some(true)));
}

// --- random histories ------------------------------------------------------------------------------------------------

/// Reads every line there is, with the rules alone.
struct Full<'a> {
    engine: &'a Engine,
    friend: Key,
}

impl World for Full<'_> {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        self.engine.blob(name)
    }

    fn score(&self, _: &Terms, _: Option<u64>, _: &[u8], _: Option<&Bytes>) -> Result<u64> {
        unreachable!("no games here")
    }

    fn gap(&self, _: &Ref) -> Option<Ref> {
        None
    }
}

impl Judge for Full<'_> {
    fn check(&self, order: &Order, answer: &[u8]) -> Option<Result<u64>> {
        let near = |who: &Key| *who == self.engine.me() || *who == self.friend;
        let named = [Some(order.author), order.to, order.issuer];
        let near = named.iter().flatten().any(near);
        near.then(|| popperpad_play::barter::judge(order, answer))
    }
}

/// What the owner sees or acts on, from one book.
fn view_of(book: &Ledger, me: Key, people: &[Key]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for who in people {
        let owed = (book.owes(*who, me), book.owes(me, *who));
        let mine = (book.spendable(me, *who), book.reserved(me, *who));
        out.insert(format!("balance {who}"), format!("{owed:?} {mine:?}"));
        let stake = book.stake(me, *who, |deal| deal.covered);
        out.insert(format!("limit {who}"), format!("{stake:?}"));
    }
    let mine = |order: &Order| {
        let known = |who: &Key| *who == me || people.contains(who);
        (order.author == me || order.to == Some(me)) && known(&order.author)
    };
    for (id, deal) in book.deals.iter().filter(|(_, deal)| mine(&deal.order)) {
        let helps: Vec<Ref> = deal.helps.iter().map(|help| help.line).collect();
        let what = (deal.state, deal.covered, helps, deal.thanked);
        out.insert(format!("deal {id}"), format!("{what:?}"));
    }
    let circles = book.circles.iter();
    for (id, ring) in circles.filter(|(_, ring)| ring.circle.people().contains(&me)) {
        let what = (ring.state, ring.agreed.len());
        out.insert(format!("circle {id}"), format!("{what:?}"));
    }
    out
}

/// Six people give, ask, answer and close circles as the dice fall. In a `late` history the strangers know each other
/// first and meet Ana after the flood.
fn random_history(seed: u64, late: bool) {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut dice = move |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % most
    };
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let mut pens: Vec<Pen> = (1..=5).map(Pen::new).collect();
    let friend = pens[0].me.id;
    ana.knows(&[friend]);
    let people: Vec<Key> = pens.iter().map(|pen| pen.me.id).chain([me]).collect();
    let raw = ruler();
    let mut orders: Vec<(Ref, Order)> = Vec::new();
    let mut circles: Vec<(Ref, Circle)> = Vec::new();
    for step in 0..90 {
        let now = NOW + 10 * (step + 1);
        ana.at(now);
        let by = dice(people.len());
        let who = people[by];
        let other = people[(by + 1 + dice(people.len() - 1)) % people.len()];
        if late && step <= 60 && (who == me || other == me) {
            continue;
        }
        let mut issuer = || match dice(2) {
            0 => who,
            _ => people[dice(people.len())],
        };
        let paid = issuer();
        let (kind, body) = match dice(8) {
            0 | 1 => ("give", give(other, paid, 1 + dice(9) as u64)),
            2 | 3 if dice(4) == 0 => ("order", open_body(who)),
            2 | 3 => {
                let price = object! {"price" => 1 + dice(4) as u64};
                ("order", with(request(other, paid, "x"), price))
            }
            4 | 5 => {
                let mine = |order: &Order| match order.to {
                    Some(to) => to == who,
                    None => order.author != who,
                };
                let mine: Vec<Ref> = orders
                    .iter()
                    .filter(|(_, order)| mine(order))
                    .map(|(id, _)| *id)
                    .collect();
                if mine.is_empty() {
                    continue;
                }
                ("deliver", answer(mine[dice(mine.len())], &raw))
            }
            6 if !circles.is_empty() && dice(3) > 0 => {
                let (id, circle) = &circles[dice(circles.len())];
                if circle.closer == who && dice(3) == 0 {
                    ("circle", object! {"close" => *id, "done" => true})
                } else if circle.people().contains(&who) {
                    ("circle", object! {"agree" => *id})
                } else {
                    continue;
                }
            }
            _ => {
                let mut ring = people.clone();
                for i in (1..ring.len()).rev() {
                    ring.swap(i, dice(i + 1));
                }
                ring.truncate(2 + dice(3));
                let amount = 1 + dice(3) as u64;
                let next = |i: usize| ring[(i + 1) % ring.len()];
                let edges = (0..ring.len()).map(|i| edge(ring[i], next(i), amount));
                let edges: Vec<Json> = edges.collect();
                let closer = ring[dice(ring.len())];
                let body = object! {"edges" => edges, "closer" => closer, "until" => NOW + 5_000};
                ("circle", body)
            }
        };
        let line = if who == me {
            let blobs = if kind == "deliver" {
                vec![raw.clone()]
            } else {
                vec![]
            };
            let said = ana.engine.say(kind, body, &blobs, &[]);
            (*said.expect("a line")).clone()
        } else {
            let line = pens[by].write(now, kind, body);
            assert_eq!(ana.take(std::slice::from_ref(&line)), 1);
            if kind == "deliver" {
                ana.put(&raw);
            }
            line
        };
        orders.extend(Order::read(&line).ok().map(|order| (line.id, order)));
        circles.extend(Circle::read(&line).ok().map(|circle| (line.id, circle)));
        if step % 5 == 0 {
            ana.turn();
        }
        if step == 60 {
            flood(&ana, now);
            if seed.is_multiple_of(4) {
                flood_to(&ana, 110, now);
            }
            ana.turn();
        }
    }
    ana.turns(5);
    let feed = |who: &Key| ana.engine.store.feed(who, 0, 100_000).expect("a store");
    let lines: Vec<Arc<Entry>> = people.iter().flat_map(feed).collect();
    let reader = Full {
        engine: &ana.engine,
        friend,
    };
    let full = credit::fold(
        lines,
        std::iter::empty(),
        &reader,
        &mut credit::Memo::default(),
    );
    let (all, seen) = (
        view_of(&full, me, &people[..5]),
        view_of(&ana.engine.book(), me, &people[..5]),
    );
    assert_eq!(all, seen, "history {seed}, late: {late}");
}

/// Whatever happened between six people and however much others wrote, the owner sees what somebody sees who reads every
/// line there is.
#[test]
fn a_flood_changes_nothing_in_a_book() {
    std::thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || {
                for seed in 0..5 {
                    random_history(4 * seed + part + 1, false);
                    random_history(4 * seed + part + 1, true);
                }
            });
        }
    });
}
