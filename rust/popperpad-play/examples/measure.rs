//! How long the engine and the page take on a busy pond: `cargo run --release -p popperpad-play --example measure`.
//!
//! One game with many players, many swaps and many strangers, all with real signatures. Times are for one thread.

use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::rounds::window;
use popperpad_commons::{object, Json};
use popperpad_net::{open_home, Me};
use popperpad_play::clock::Clock;
use popperpad_play::crew::Crew;
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::Engine;
use popperpad_play::say::Desk;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

struct Person {
    me: Me,
    last: Option<(u64, Ref)>,
}

impl Person {
    fn new(n: u64) -> Self {
        let mut secret = [9; 16];
        secret[..8].copy_from_slice(&n.to_be_bytes());
        Self {
            me: Me::for_tests(secret),
            last: None,
        }
    }

    fn say(&mut self, at: u64, kind: &str, body: Json) -> (Ref, Vec<u8>) {
        let (seq, prev) = self.last.map_or((0, None), |(seq, id)| (seq + 1, Some(id)));
        let line = write(
            Draft {
                keys: self.me.keys,
                seq,
                prev,
                at,
                kind,
                body,
            },
            |m| self.me.sign(m),
        )
        .expect("a line");
        self.last = Some((seq, line.id));
        (line.id, line.raw)
    }
}

fn timed<T>(what: &str, times: u32, mut work: impl FnMut() -> T) -> T {
    let began = Instant::now();
    let mut last = work();
    for _ in 1..times {
        last = work();
    }
    println!(
        "{what:<58} {:>10.2} ms",
        began.elapsed().as_secs_f64() * 1e3 / f64::from(times)
    );
    last
}

fn main() {
    if popperpad_helper::child::is_child() {
        popperpad_helper::child::child_main();
    }
    let mut numbers = std::env::args()
        .skip(1)
        .filter_map(|word| word.parse::<u64>().ok());
    let (players, swappers, strangers) = (
        numbers.next().unwrap_or(1_000),
        numbers.next().unwrap_or(1_000),
        numbers.next().unwrap_or(3_000),
    );
    println!(
        "{players} players in one game, {swappers} people with 5 swaps each, {strangers} strangers"
    );
    let folder = tempfile::tempdir().expect("a folder");
    let start = 1_790_000_000;
    let now = Arc::new(AtomicU64::new(start));
    let store = Arc::new(open_home(&folder.path().join("home")).expect("a home"));
    let clock = {
        let now = now.clone();
        Clock::of(move || now.load(Ordering::SeqCst))
    };
    let crew = Crew::new(&store).expect("a crew");
    let engine = Arc::new(Engine::new(store.clone(), clock, crew).expect("an engine"));

    let family = popperpad_kernels::get("erdos-straus").expect("a family");
    let cut = family.cut(&family.example()).expect("it can be dealt");
    let body = object! {
        "title" => "A crowded frontier", "about" => "", "play" => "sweep",
        "task" => object! {
            "family" => family.name(), "params" => family.example(), "size" => cut.size, "count" => cut.count.min(4_000),
        },
        "reward" => object! {"unit" => "credits", "rate" => 1_u64, "budget" => cut.count.min(1_000)},
        "clock" => object! {"opens" => start + 60, "ask" => 60_u64, "work" => 600_u64, "open" => 60_u64, "rounds" => 3_u64},
        "witnesses" => Vec::<Key>::new(),
        "seats" => object! {"lobby" => 4_u64, "bar" => cut.size, "honors" => Vec::<Key>::new()},
    };
    let game = engine.host(body).expect("a game").id;
    engine.tick().expect("a turn");
    let terms = engine.game(&game).expect("a game").terms.clone();

    let mut raws = Vec::new();
    let mut people: Vec<Person> = (0..players + swappers + strangers)
        .map(Person::new)
        .collect();
    let span = window(&terms, 0);
    for person in &mut people {
        raws.push(
            person
                .say(
                    start,
                    "profile",
                    object! {"name" => "Somebody", "same" => Vec::<Key>::new()},
                )
                .1,
        );
    }
    for person in &mut people[..usize::try_from(players).expect("small")] {
        raws.push(
            person
                .say(
                    span.asks_from,
                    "ask",
                    object! {"game" => game, "round" => 0_u64, "units" => 4_u64},
                )
                .1,
        );
    }
    let first = usize::try_from(players).expect("small");
    let count = usize::try_from(swappers).expect("small");
    for i in 0..count {
        let (to, issuer) = (
            people[first + (i + 1) % count].me.id,
            people[first + i].me.id,
        );
        for _ in 0..5 {
            let task = object! {"family" => "golomb", "params" => popperpad_kernels::get("golomb").expect("a family").example(), "shard" => Json::Null};
            let order = object! {"to" => to, "task" => task, "price" => 2_u64, "issuer" => issuer, "due" => start + 9_000, "text" => ""};
            raws.push(people[first + i].say(start + 1, "order", order).1);
        }
    }
    println!(
        "{} lines, {} bytes",
        raws.len(),
        raws.iter().map(Vec::len).sum::<usize>()
    );
    now.store(span.asks_from + 5, Ordering::SeqCst);
    let taken = timed("take all lines in, with every signature", 1, || {
        store
            .take(raws.iter().map(Vec::as_slice), span.asks_from + 5)
            .expect("valid lines")
    });
    println!(
        "  taken in: {}, refused: {}",
        taken.added.len(),
        taken.refused
    );
    timed("first turn after that", 1, || {
        engine.tick().expect("a turn")
    });
    timed("a turn with nothing new", 50, || {
        engine.tick().expect("a turn")
    });
    let mut one = Person::new(u64::MAX);
    timed("a turn after one new line in the game", 10, || {
        let ask = object! {"game" => game, "round" => 0_u64, "units" => 1_u64};
        let line = one.say(span.asks_from + 1, "ask", ask).1;
        store
            .take([line.as_slice()], span.asks_from + 5)
            .expect("a line");
        engine.tick().expect("a turn");
    });
    timed("a turn after one new line about swaps", 10, || {
        let line = one
            .say(
                span.asks_from + 1,
                "trust",
                object! {"to" => people[0].me.id, "limit" => 5_u64, "share" => 10_u64},
            )
            .1;
        store
            .take([line.as_slice()], span.asks_from + 5)
            .expect("a line");
        engine.tick().expect("a turn");
    });
    now.store(span.start + 61, Ordering::SeqCst);
    timed("deal a round", 1, || engine.tick().expect("a turn"));
    let view = engine
        .game(&game)
        .and_then(|known| known.view.clone())
        .expect("a view");
    println!(
        "  rounds: {}, faults: {:?}",
        view.game.rounds.len(),
        view.game.faults
    );
    now.store(span.due + 61, Ordering::SeqCst);
    timed("settle a round", 1, || engine.tick().expect("a turn"));
    let desk = LocalDesk::new(engine.clone(), false);
    for path in [
        "/api/home",
        "/api/games",
        "/api/swaps",
        "/api/people",
        "/api/library",
        "/api/you",
    ] {
        timed(&format!("the page asks for {path}"), 5, || {
            desk.get(path, &[])
                .map_err(|refuse| refuse.say)
                .expect("an answer")
        });
    }
    timed("the page asks for the crowded game", 5, || {
        desk.get(&format!("/api/games/{game}"), &[])
            .map_err(|refuse| refuse.say)
            .expect("an answer")
    });
    drop(desk);
    drop(engine);
    drop(store);
    timed("start again from the disk, with the first turn", 1, || {
        let store = Arc::new(open_home(&folder.path().join("home")).expect("a home"));
        let crew = Crew::new(&store).expect("a crew");
        let engine = Engine::new(store, Clock::of(move || span.due + 70), crew).expect("an engine");
        engine.tick().expect("a turn");
        assert!(engine.acts());
    });
}
