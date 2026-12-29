//! Several computers in one thread, with a clock that only moves when everybody is done. Real stores, real lines and
//! real child processes, but no sockets, so that every run takes the same steps.
//!
//! This file has its own `main`, because the helper starts this very program again as its child.

use clap::Parser as _;
use popperpad_commons::credit::State;
use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::rounds::window;
use popperpad_commons::seats::MOST_NEW;
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Json};
use popperpad_kernels::templates::Pay;
use popperpad_kernels::Family;
use popperpad_net::store::names;
use popperpad_net::{open_home, Me};
use popperpad_play::checks::SLICE;
use popperpad_play::clock::Clock;
use popperpad_play::counter;
use popperpad_play::crew::{Crew, Purpose};
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::{Best, Engine, View};
use popperpad_play::say::Desk;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Virtual seconds of one step. Every phase of the games below is several steps long.
const STEP: u64 = 10;
/// Real time after which waiting for the helpers is an error.
const PATIENCE: Duration = Duration::from_secs(300);

/// What the command line reads.
#[derive(clap::Parser)]
struct Words {
    #[command(subcommand)]
    what: popperpad_play::cli::Commons,
}

struct Puddle {
    folder: tempfile::TempDir,
    clock: Arc<AtomicU64>,
    awake: BTreeMap<&'static str, Arc<Engine>>,
    began: Instant,
}

impl Puddle {
    fn of(names: &[&'static str]) -> Self {
        let mut puddle = Self {
            folder: tempfile::tempdir().expect("a folder"),
            clock: Arc::new(AtomicU64::new(1_790_000_000)),
            awake: BTreeMap::new(),
            began: Instant::now(),
        };
        names.iter().for_each(|name| puddle.wake(name));
        puddle
    }

    fn wake(&mut self, name: &'static str) {
        let store = Arc::new(open_home(&self.folder.path().join(name)).expect("a home"));
        if store.unsure().expect("a store").is_some() {
            store.confirm().expect("a store");
        }
        let clock = self.clock.clone();
        let crew = Crew::new(&store).expect("a crew");
        crew.change(&store, |rules| {
            (rules.on, rules.unwatched, rules.quiet) = (true, true, None)
        })
        .expect("settings");
        crew.page(true);
        let engine = Engine::new(store, Clock::of(move || clock.load(Ordering::SeqCst)), crew)
            .expect("an engine");
        engine
            .store
            .set_setting("last-sync", Some("99999999999"))
            .expect("a store");
        self.awake.insert(name, Arc::new(engine));
    }

    fn sleep(&mut self, name: &str) {
        self.awake
            .remove(name)
            .expect("somebody who is awake")
            .crew
            .close();
    }

    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn key(&self, name: &str) -> Key {
        self.awake[name].me()
    }

    fn keys(&self, names: &[&str]) -> Vec<Key> {
        let mut keys: Vec<Key> = names.iter().map(|name| self.key(name)).collect();
        keys.sort_unstable();
        keys
    }

    /// Everybody who is awake gets every line and every file of everybody else who is awake.
    fn mix(&self) -> usize {
        let mut news = 0;
        for (to, engine) in &self.awake {
            if self.awake.len() > 1 {
                engine.heard(Some(0)); // they all have the same clock
            }
            for (from, other) in &self.awake {
                if to == from {
                    continue;
                }
                for head in other.store.heads().expect("heads") {
                    let next = engine
                        .store
                        .head(&head.feed)
                        .expect("a head")
                        .map_or(0, |mine| mine.seq + 1);
                    if next <= head.seq {
                        let raws = other.store.raws(&head.feed, next, 4 << 20).expect("lines");
                        let taken = engine
                            .store
                            .take(raws.iter().map(Vec::as_slice), self.now())
                            .expect("valid lines");
                        news += taken.added.len();
                    }
                }
                for name in engine.store.missing(1_000).expect("a list") {
                    if let Some(data) = other.store.blob(&name).expect("a store") {
                        news += usize::from(
                            engine
                                .store
                                .put_blob(&name, &data, self.now())
                                .expect("a store"),
                        );
                    }
                }
            }
        }
        news
    }

    /// Let everybody work until nothing changes at this moment, then move the clock.
    fn step(&self) {
        loop {
            assert!(self.began.elapsed() < PATIENCE, "the helpers take too long");
            let before: u64 = self.awake.values().map(|engine| engine.said()).sum();
            for (name, engine) in &self.awake {
                engine
                    .tick()
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            }
            let said = self.awake.values().map(|engine| engine.said()).sum::<u64>() - before;
            // A search for a record goes on until its round closes, so only its first find is waited for.
            let busy = self.awake.values().any(|engine| {
                let look = engine.crew.look();
                look.jobs
                    .iter()
                    .any(|job| !matches!(job.purpose, Purpose::Record { .. }) || job.best.is_none())
            });
            if said == 0 && self.mix() == 0 {
                if !busy {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.clock.fetch_add(STEP, Ordering::SeqCst);
    }

    fn until(&self, what: &str, mut holds: impl FnMut(&Self) -> bool) {
        for _ in 0..1_000 {
            if holds(self) {
                return;
            }
            self.step();
        }
        panic!("waited in vain for {what}");
    }

    /// Everybody named as a witness agrees to be one.
    fn open(&self, host: &str, witnesses: &[&str], body: Json) -> Ref {
        let game = self.awake[host].host(body).expect("a valid game").id;
        for name in witnesses {
            self.awake[name].watch(&game, true).expect("a store");
        }
        game
    }

    fn view(&self, name: &str, game: &Ref) -> Arc<View> {
        self.awake[name]
            .game(game)
            .and_then(|known| known.view.clone())
            .expect("a game that was read")
    }

    fn settled(&self, name: &str, game: &Ref) -> usize {
        let view = self.awake[name]
            .game(game)
            .and_then(|known| known.view.clone());
        view.map_or(0, |view| {
            view.game
                .rounds
                .iter()
                .filter(|round| round.settle.is_some())
                .count()
        })
    }

    fn honest(&self, name: &str, game: &Ref) {
        let view = self.view(name, game);
        assert!(
            view.game.faults.iter().all(|fault| !fault.what.stops()),
            "{name} sees {:?}",
            view.game.faults
        );
        assert!(
            view.game.needs.is_empty(),
            "{name} lacks {:?}",
            view.game.needs
        );
    }
}

struct Body {
    play: &'static str,
    family: &'static dyn Family,
    params: Json,
    size: u64,
    count: u64,
    reward: Json,
    witnesses: Vec<Key>,
    rounds: u64,
}

impl Body {
    fn json(self, now: u64) -> Json {
        let clock = object! {
            "opens" => now + 60, "ask" => 60_u64, "work" => 120_u64, "open" => 60_u64, "rounds" => self.rounds,
        };
        object! {
            "title" => "A game among friends", "about" => "", "play" => self.play,
            "task" => object! {
                "family" => self.family.name(), "params" => self.params, "size" => self.size, "count" => self.count,
            },
            "reward" => self.reward, "clock" => clock, "witnesses" => self.witnesses,
            "seats" => object! {"lobby" => 4_u64, "bar" => self.size, "honors" => Vec::<Key>::new()},
        }
    }
}

fn family(name: &str) -> &'static dyn Family {
    popperpad_kernels::get(name).expect("a family of problems")
}

fn sweep(count: u64, budget: u64, rounds: u64, witnesses: Vec<Key>) -> Body {
    let family = family("erdos-straus");
    let cut = family.cut(&family.example()).expect("it can be dealt");
    let reward = object! {"unit" => "credits", "rate" => 1_u64, "budget" => budget};
    Body {
        play: "sweep",
        family,
        params: family.example(),
        size: cut.size,
        count: cut.count.min(count),
        reward,
        witnesses,
        rounds,
    }
}

const WITNESSES: [&str; 3] = ["wit1", "wit2", "wit3"];

/// Three helpers share a frontier, two computers are switched off and on, and in the end everybody reads the same.
fn a_frontier_is_shared_and_everybody_agrees() {
    let mut puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben", "cleo"]);
    let body = sweep(27, 9, 4, puddle.keys(&WITNESSES));
    let size = body.size;
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    for name in ["ana", "ben", "cleo"] {
        puddle.awake[name].join(&game, 3).expect("joined");
    }
    puddle.until("a dealt round", |puddle| {
        puddle.awake["ben"]
            .game(&game)
            .and_then(|known| known.view.clone())
            .is_some_and(|view| !view.game.rounds.is_empty())
    });
    puddle.sleep("ben");
    puddle.sleep("wit2");
    puddle.step();
    puddle.wake("ben");
    puddle.wake("wit2");
    puddle.until("four settled rounds", |puddle| {
        puddle.settled("host", &game) == 4
    });
    puddle.step();

    let reference = puddle.view("host", &game);
    for name in ["host", "ana", "ben", "cleo", "wit1"] {
        puddle.honest(name, &game);
        assert_eq!(
            puddle.view(name, &game).game.owed,
            reference.game.owed,
            "{name} reads the same record"
        );
    }
    let paid: u64 = reference.game.owed.values().sum();
    let done = reference.game.history.low + reference.game.history.done.len() as u64;
    assert_eq!(paid, done * size, "one unit for every checked case");
    assert_eq!(done, 27, "the whole frontier is settled");
    let earned: Vec<u64> = ["ana", "ben", "cleo"]
        .iter()
        .map(|name| reference.game.owed[&puddle.key(name)] / size)
        .collect();
    assert!(
        earned.iter().all(|shards| *shards == 9),
        "equal wishes give equal work: {earned:?}"
    );

    let ana = puddle.key("ana");
    assert_eq!(
        puddle.awake["ana"].book().owes(puddle.key("host"), ana),
        reference.game.owed[&ana]
    );
}

/// Sealed answers stay sealed until the lock, the best one is paid for the distance, and its record opens the next round.
fn a_record_run_pays_the_best_answer() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let reward =
        object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64};
    let body = Body {
        play: "relay",
        family: family("golomb"),
        params: family("golomb").example(),
        size: 1,
        count: 1,
        reward,
        witnesses: puddle.keys(&WITNESSES),
        rounds: 2,
    };
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    for name in ["ana", "ben"] {
        puddle.awake[name].join(&game, 1).expect("joined");
    }
    puddle.until("two sealed answers", |puddle| {
        let view = puddle.awake["host"]
            .game(&game)
            .and_then(|known| known.view.clone());
        view.is_some_and(|view| {
            ["ana", "ben"].iter().all(|name| {
                view.facts
                    .sealed
                    .values()
                    .any(|said| said.mark.by == puddle.key(name))
            })
        })
    });
    assert!(
        puddle.view("host", &game).facts.opened.is_empty(),
        "nothing is open while answers still go in"
    );
    puddle.until("a settled round", |puddle| {
        puddle.settled("ben", &game) >= 1
    });
    puddle.step();
    for name in ["host", "ana", "ben", "wit3"] {
        puddle.honest(name, &game);
    }
    let view = puddle.view("ben", &game);
    let Some(Settle::Scored(first)) = &view.game.rounds[0].settle else {
        panic!("a sealed round")
    };
    assert!(first.record > 0, "somebody found a better answer:");
    let paid: u64 = first.paid.iter().map(|(_, amount)| amount).sum();
    assert_eq!(paid, 900 * first.record.min(9) / 9);
}

/// Keys that ask for everything and answer with rubbish. Returns them.
fn flood(engine: &Engine, terms: &Terms, from: u64, count: u64) -> Vec<Key> {
    let rubbish = Ref::of(b"[1,2,3]\n");
    let (mut keys, mut raws) = (Vec::new(), Vec::new());
    for n in 0..count {
        let mut secret = [7; 16];
        secret[..8].copy_from_slice(&n.to_be_bytes());
        let me = Me::for_tests(secret);
        keys.push(me.id);
        let mut last: Option<(u64, Ref)> = None;
        for round in from..terms.clock.rounds {
            let span = window(terms, round);
            let ask = object! {"game" => terms.id, "round" => round, "units" => 1_000_u64};
            let result = object! {"game" => terms.id, "round" => round, "shard" => n % terms.count, "answer" => rubbish};
            for (kind, at, body) in [("ask", span.asks_from, ask), ("result", span.start, result)] {
                let (seq, prev) = last.map_or((0, None), |(seq, id)| (seq + 1, Some(id)));
                let line = write(
                    Draft {
                        keys: me.keys,
                        seq,
                        prev,
                        at,
                        kind,
                        body,
                    },
                    |message| me.sign(message),
                )
                .expect("a line");
                last = Some((seq, line.id));
                raws.push(line.raw);
            }
        }
    }
    let far = window(terms, terms.clock.rounds).due;
    let taken = engine
        .store
        .take(raws.iter().map(Vec::as_slice), far)
        .expect("a store");
    assert_eq!(
        taken.added.len(),
        raws.len(),
        "made-up keys are allowed to speak"
    );
    keys
}

/// Two hundred made-up keys change nothing for a player who earned a seat.
fn a_flood_gains_nothing() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = sweep(60, 8, 4, puddle.keys(&WITNESSES));
    let size = body.size;
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 4).expect("joined");
    puddle.until("a first settled round", |puddle| {
        puddle.settled("wit1", &game) == 1
    });
    let terms = puddle.awake["wit1"]
        .game(&game)
        .expect("just seen")
        .terms
        .clone();
    let from =
        popperpad_commons::rounds::round_at(&terms, puddle.now()).expect("an open round") + 1;
    let flood = flood(&puddle.awake["wit1"], &terms, from, 200);
    puddle.until("four settled rounds", |puddle| {
        puddle.settled("host", &game) == 4
    });
    puddle.step();
    puddle.honest("ana", &game);
    let (view, ana) = (puddle.view("ana", &game), puddle.key("ana"));
    for key in flood {
        assert_eq!(
            view.game.owed.get(&key),
            None,
            "a wrong answer earns nothing"
        );
    }
    let given: Vec<usize> = view
        .game
        .rounds
        .iter()
        .map(|round| match &round.first {
            First::Deal(deal) => deal
                .dealt
                .iter()
                .find(|(key, _)| *key == ana)
                .map_or(0, |(_, shards)| shards.len()),
            First::Lock(_) => panic!("a dealt round"),
        })
        .collect();
    println!("ana was dealt {given:?} of 8 a round, with 200 made-up keys from round {from} on");
    assert!(
        given[3] >= 1,
        "whoever has a seat keeps getting work: {given:?}"
    );
    assert_eq!(
        view.game.owed[&ana],
        given.iter().sum::<usize>() as u64 * size
    );
}

/// Ana's computer checked patches in a frontier. The same host then posts a problem with a prize from the page, and a
/// thousand made-up keys send something. They share the 256 places for newcomers with Ben, who is new. Ana has a place
/// of her own, and Ben's page tells him if there was no room.
fn checked_work_earns_a_place_in_sealed_games() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let vouch = |from: &str, to: &str| {
        let body = object! {"key" => puddle.key(to)};
        puddle.awake[from]
            .say("vouch", body, &[], &[])
            .expect("a line");
    };
    for name in WITNESSES {
        vouch("host", name);
        vouch(name, "host");
    }
    let body = sweep(8, 8, 4, puddle.keys(&WITNESSES));
    let frontier = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&frontier, 8).expect("joined");
    puddle.until("a settled round", |puddle| {
        puddle.settled("host", &frontier) == 1
    });

    let page = |name: &str| LocalDesk::new(puddle.awake[name].clone(), false);
    let draft = object! {
        "play" => "relay", "family" => "golomb", "params" => family("golomb").example(), "title" => "A short ruler",
        "about" => "", "cause" => "", "work" => 120_u64, "rounds" => 3_u64, "pot" => 900_u64, "start" => 0_u64,
        "target" => 9_u64,
    };
    let made = page("host").post("/api/games", &object! {"draft" => draft});
    let made = made.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    let game = made.get("ref").and_then(Json::as_str).expect("its name");
    let game = Ref::parse(game).expect("a name");
    puddle.step();
    for name in WITNESSES {
        puddle.awake[name].watch(&game, true).expect("a store");
    }
    let terms = puddle.awake["host"]
        .game(&game)
        .expect("its own")
        .terms
        .clone();
    assert_eq!(terms.honors, [puddle.key("host")]);
    let span = window(&terms, 0);
    puddle.until("the start", |puddle| puddle.now() >= span.start);
    let seal = object! {"game" => game, "round" => 0_u64, "commit" => Ref([3; 32])};
    for n in 0..1_000_u64 {
        let mut secret = [9; 16];
        secret[..8].copy_from_slice(&n.to_be_bytes());
        let me = Me::for_tests(secret);
        let line = craft(&me, span.start, "seal", seal.clone());
        let taken = puddle.awake["wit1"]
            .store
            .take([&line.raw[..]], puddle.now());
        assert_eq!(taken.expect("a store").added.len(), 1);
    }
    puddle.mix();
    puddle.awake["ana"].join(&game, 1).expect("joined");
    puddle.awake["ben"].join(&game, 1).expect("joined");
    puddle.until("a settled round", |puddle| {
        puddle.settled("host", &game) == 1
    });
    puddle.step();
    let view = puddle.view("ben", &game);
    let First::Lock(lock) = &view.game.rounds[0].first else {
        panic!("a sealed round")
    };
    let entered = |who: Key| lock.seals.iter().any(|(key, _)| *key == who);
    let place = |name: &str, field: &str| {
        let shown = page(name).get(&format!("/api/games/{game}"), &[]);
        let shown = shown.unwrap_or_else(|refuse| panic!("{}", refuse.say));
        shown.get(field).cloned().expect("a field")
    };
    assert!(entered(puddle.key("ana")));
    assert_eq!(lock.seals.len(), MOST_NEW + 1, "newcomers and her");
    assert_eq!(place("ana", "place"), object! {"kind" => "own"});
    assert!(place("ana", "no_room").is_null());
    let left_out = !entered(puddle.key("ben"));
    let no_room = place("ben", "no_room");
    let round = no_room.get("round").and_then(Json::as_u64);
    assert_eq!(round, left_out.then_some(0));
    if left_out {
        // Had he come in, his share of the prize could have earned him a place.
        let bens = place("ben", "place");
        assert_eq!(bens.get("kind").and_then(Json::as_str), Some("new"));
        assert_eq!(bens.get("counts"), Some(&Json::Bool(true)));
    }
    puddle.honest("ben", &game);
}

/// The pages of a finished game are here, but the answers of its later rounds are not. Then nobody can say what is owed,
/// and neither the page nor the command may name a sum that is too small.
fn half_a_game_names_no_sum() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = sweep(9, 3, 3, puddle.keys(&WITNESSES));
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 3).expect("joined");
    puddle.until("three settled rounds", |puddle| {
        puddle.settled("host", &game) == 3
    });
    let host = &puddle.awake["host"].store;
    let results = puddle.view("host", &game).facts.results.clone();
    let late = results.range(1..).flat_map(|(_, rows)| rows.values());
    let late: Vec<Ref> = late.flatten().map(|said| said.what).collect();
    assert!(!late.is_empty());

    let home = puddle.folder.path().join("dora");
    let store = open_home(&home).expect("a home");
    let mut wanted = Vec::new();
    for head in host.heads().expect("heads") {
        let raws = host.raws(&head.feed, 0, 4 << 20).expect("lines");
        let taken = store.take(raws.iter().map(Vec::as_slice), puddle.now());
        wanted.extend(
            taken
                .expect("a store")
                .added
                .iter()
                .flat_map(|line| names(&line.body)),
        );
    }
    let sizes: Vec<_> = wanted.iter().map(|name| (*name, 1 << 20)).collect();
    store.want(&sizes).expect("a store");
    for name in wanted.iter().filter(|name| !late.contains(name)) {
        if let Some(data) = host.blob(name).expect("a store") {
            store.put_blob(name, &data, puddle.now()).expect("a store");
        }
    }
    let (now, store) = (puddle.now(), Arc::new(store));
    let dora = |store: &Arc<popperpad_net::Store>| {
        let crew = Crew::new(store).expect("a crew");
        Engine::new(store.clone(), Clock::of(move || now), crew).expect("an engine")
    };
    let engine = Arc::new(dora(&store));
    engine.tick().expect("a turn"); // it learns of the game
    engine.follow(&game).expect("a store");
    engine.tick().expect("a turn");
    let view = engine.game(&game).and_then(|known| known.view.clone());
    assert!(!view.expect("a game that was read").whole());
    let page = LocalDesk::new(engine, false).get(&format!("/api/games/{game}"), &[]);
    let page = page.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    assert_eq!(page.get("waiting"), Some(&Json::Bool(true)));
    drop(store);
    let command = |words: &[&str]| {
        let (home, game) = (home.display().to_string(), game.to_string());
        let args = ["commons", "payouts", "--home", home.as_str()];
        let args = args.iter().chain(words).copied();
        let words = Words::parse_from(args.chain([game.as_str()]));
        popperpad_play::cli::commons(&words.what, &mut Vec::new()).map_err(|error| error.message)
    };
    for words in [&["--csv"][..], &[]] {
        let error = command(words).expect_err("no sum");
        assert!(error.contains("not here yet"), "{error}");
    }
}

/// The computer of a host is off when a round should begin, and comes back in the middle of it. It hands out the work
/// all the same, to the people who asked in time, whether it hears the others before its first turn or after it.
fn a_host_that_wakes_up_deals_to_whoever_asked() {
    for hears_first in [true, false] {
        let mut puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
        let body = sweep(27, 3, 5, puddle.keys(&WITNESSES));
        let size = body.size;
        let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
        puddle.awake["ana"].join(&game, 3).expect("joined");
        puddle.until("a settled round", |puddle| {
            puddle.settled("host", &game) == 1
        });
        let terms = puddle.view("host", &game).facts.terms.clone();
        let round = popperpad_commons::rounds::round_at(&terms, puddle.now());
        let n = round.expect("an open round") + 2;
        let span = window(&terms, n);
        puddle.until("its requests", |puddle| puddle.now() >= span.asks_from);
        puddle.sleep("host");
        puddle.until("the round", |puddle| puddle.now() >= span.start + 20);
        puddle.wake("host");
        if hears_first {
            puddle.mix();
        }
        puddle.until("five settled rounds", |puddle| {
            puddle.settled("host", &game) == 5
        });
        puddle.step();
        let view = puddle.view("ana", &game);
        let missed = |round: &popperpad_commons::replay::Round| match &round.first {
            First::Deal(page) => page.dealt.is_empty(),
            First::Lock(_) => true,
        };
        let empty = view
            .game
            .rounds
            .iter()
            .filter(|round| missed(round))
            .count();
        assert!(empty <= 1, "only the first round, before anybody could ask");
        let given = 5 - empty as u64;
        assert_eq!(view.game.owed[&puddle.key("ana")], given * 3 * size);
        puddle.honest("ana", &game);
    }
}

/// A command that only reads runs next to the open page and sees the news first. The page still tells them.
fn a_command_takes_no_news_away() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = sweep(6, 3, 2, puddle.keys(&WITNESSES));
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 3).expect("joined");
    let spy = || {
        let store = Arc::new(open_home(&puddle.folder.path().join("ana")).expect("a home"));
        let (crew, now) = (Crew::new(&store).expect("a crew"), puddle.now());
        let engine = Engine::new(store, Clock::of(move || now), crew).expect("an engine");
        assert!(!engine.acts(), "somebody else holds the pen");
        engine.tick().expect("a turn");
        if engine.game(&game).is_some() {
            engine.follow(&game).expect("a store");
            engine.tick().expect("a turn");
        }
    };
    // The command runs again and again between any two turns of the page.
    for _ in 0..100 {
        if puddle.settled("ana", &game) == 2 {
            break;
        }
        puddle.step();
        for (name, engine) in puddle.awake.iter().filter(|(name, _)| **name != "ana") {
            engine
                .tick()
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        puddle.mix();
        spy();
    }
    puddle.step();
    let news = puddle.awake["ana"].events.latest(10);
    let checked = news
        .iter()
        .filter(|event| event.text.contains("Your computer checked"));
    assert!(checked.count() > 0, "{} pieces of news", news.len());
}

/// Ana has a poor answer and Ben's better one is the record. Her computer goes on from his.
fn a_search_goes_on_from_the_record() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let code = family("constant-weight-code");
    let params =
        object! {"length" => 18_u64, "distance" => 6_u64, "weight" => 5_u64, "beat" => 1_u64};
    let body = Body {
        play: "relay",
        family: code,
        params: params.clone(),
        size: 1,
        count: 1,
        reward: object! {"unit" => "credits", "pot" => 500_u64, "start" => 0_u64, "target" => 700_u64},
        witnesses: puddle.keys(&WITNESSES),
        rounds: 2,
    };
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.step();
    let mut search = code.find(&params, None, 1, None).expect("a search");
    let mut good = None;
    while good
        .as_ref()
        .is_none_or(|found: &popperpad_kernels::Found| found.score < 20)
    {
        good = search.step(100_000).best.or(good);
    }
    let good = good.expect("a code");
    let mut poor = good.answer.clone();
    if let Json::Array(words) = &mut poor {
        words.truncate(2);
    }
    let score = code.check(&params, None, &poor, None).expect("a code");
    assert!(score < good.score);
    for (name, score, answer) in [("ben", good.score, good.answer), ("ana", score, poor)] {
        let best = Best {
            score,
            by_hand: true,
            answer,
        };
        let engine = &puddle.awake[name];
        engine.follow(&game).expect("a store");
        engine.offer(&game, &best).expect("a store");
    }
    puddle.until("a settled round", |puddle| {
        puddle.settled("ana", &game) == 1
    });
    let ana = &puddle.awake["ana"];
    assert_eq!(
        puddle.view("ana", &game).game.history.record,
        Some(good.score)
    );
    ana.join(&game, 1).expect("joined");
    let began = Instant::now();
    let first = loop {
        assert!(began.elapsed() < PATIENCE);
        ana.tick().expect("a turn");
        let look = ana.crew.look();
        if let Some((score, _)) = look.jobs.iter().find_map(|job| job.best.clone()) {
            break score;
        }
        std::thread::sleep(Duration::from_millis(3));
    };
    assert!(first >= good.score, "it began again with {first}");
}

/// The frontier that pays, with rows that are short enough for a test. Two computers search for the rows they were
/// dealt, everybody checks them, and each row pays the same.
fn rows_that_take_a_search_are_paid() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let ready = popperpad_kernels::templates::all();
    let ready = ready.iter().find(|one| one.name == "quiet-rows");
    let Pay::Dealt { rate, .. } = ready.expect("a ready-made game").pay else {
        panic!("dealt work")
    };
    assert_eq!(rate, 150);
    let rows = family("labs-starts");
    let body = Body {
        play: "sweep",
        family: rows,
        params: rows.example(),
        size: 1,
        count: 4,
        reward: object! {"unit" => "credits", "rate" => rate, "budget" => 4_u64},
        witnesses: puddle.keys(&WITNESSES),
        rounds: 3,
    };
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    for name in ["ana", "ben"] {
        puddle.awake[name].join(&game, 2).expect("joined");
    }
    puddle.until("all four rows", |puddle| {
        puddle.settled("host", &game) > 0 && puddle.view("host", &game).game.history.low == 4
    });
    puddle.step();
    for name in ["host", "wit1", "ana", "ben"] {
        puddle.honest(name, &game);
        let view = puddle.view(name, &game);
        for who in ["ana", "ben"] {
            assert_eq!(
                view.game.owed[&puddle.key(who)],
                2 * rate,
                "{who}, says {name}"
            );
        }
    }
}

/// One asks, the other's computer does the work, a promise changes hands and is worked off.
fn two_friends_swap_work() {
    let puddle = Puddle::of(&["ana", "ben"]);
    let (ana, ben) = (&puddle.awake["ana"], &puddle.awake["ben"]);
    let family = family("golomb");
    let ask = |from: &Engine, to: Key, issuer: Key| {
        let body = object! {
            "to" => to, "task" => object! {"family" => family.name(), "params" => family.example(), "shard" => Json::Null},
            "price" => 5_u64, "issuer" => issuer, "due" => from.now() + 3_600, "text" => "",
        };
        from.ask(body, &[]).expect("a request")
    };
    let first = ask(ana, ben.me(), ana.me());
    puddle.until("the request", |_| ben.book().deals.contains_key(&first));
    // Ana never did anything for ben, so his computer does not go first unless he says so.
    ben.take_order(&first).expect_err("more than her line");
    assert!(!ben.took(&first));
    ben.go_first(&first).expect("his own yes");
    puddle.until("the answer", |_| ana.book().owes(ana.me(), ben.me()) == 5);

    // Other lines between the swaps, as in every real feed.
    ana.say("vouch", object! {"key" => ben.me()}, &[], &[])
        .expect("a line");
    ben.say("vouch", object! {"key" => ana.me()}, &[], &[])
        .expect("a line");

    // Ben spends ana's promise on work by ana, and it is gone.
    let second = ask(ben, ana.me(), ana.me());
    puddle.until("the second request", |_| {
        ana.book().deals.contains_key(&second)
    });
    ana.take_order(&second).expect("yes");
    puddle.until("the second answer", |_| {
        ben.book().owes(ana.me(), ben.me()) == 0
    });
    assert_eq!(ben.book().owes(ben.me(), ana.me()), 0);
}

/// With one core, a search for a record makes room for work that somebody waits for.
fn dealt_work_comes_before_a_record() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let ruler = Body {
        play: "relay",
        family: family("golomb"),
        params: family("golomb").example(),
        size: 1,
        count: 1,
        reward: object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64},
        witnesses: puddle.keys(&WITNESSES),
        rounds: 6,
    };
    let record = puddle.open("host", &WITNESSES, ruler.json(puddle.now()));
    puddle.awake["ana"].join(&record, 1).expect("joined");
    puddle.until("a search for a record", |puddle| {
        !puddle.awake["ana"].crew.look().jobs.is_empty()
    });
    let body = sweep(4, 4, 1, puddle.keys(&WITNESSES));
    let size = body.size;
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 4).expect("joined");
    puddle.until("a settled frontier", |puddle| {
        puddle.settled("host", &game) == 1
    });
    let owed = &puddle.view("host", &game).game.owed;
    assert_eq!(owed.get(&puddle.key("ana")), Some(&(4 * size)));
}

/// Somebody broke Ana's first signature. Whoever asks for the second one does not believe a word of it.
fn a_broken_signature_fools_nobody_who_is_strict() {
    let puddle = Puddle::of(&["ana", "ben"]);
    let (ana, ben) = (&puddle.awake["ana"], &puddle.awake["ben"]);
    let ask = || {
        let body = object! {
            "to" => ben.me(), "task" => object! {"family" => "golomb", "params" => family("golomb").example(), "shard" => Json::Null},
            "price" => 5_u64, "issuer" => ana.me(), "due" => ana.now() + 3_600, "text" => "",
        };
        ana.ask(body, &[]).expect("a request")
    };
    let honest = ask();
    ana.be_strict(true).expect("a store");
    let cover = || {
        ana.tick().expect("a turn"); // it sees its own line
        ana.heard(Some(0)); // and knows that its clock is right
        ana.cover().expect("a second signature");
    };
    cover();
    // This one could be a forgery: it carries the first signature alone.
    let forged = ask();
    puddle.mix();
    ben.tick().expect("a turn");
    assert!(
        ben.book().deals.contains_key(&forged),
        "trusting readers believe it"
    );
    ben.be_strict(true).expect("a store");
    let book = ben.book();
    assert!(book.deals.contains_key(&honest), "covered lines count");
    assert!(!book.deals.contains_key(&forged), "others do not");
    // The next one comes after a few minutes, however much is written until then.
    let binds = || ana.store.of_kind("bind").expect("a store").len();
    cover();
    assert_eq!(binds(), 1);
    puddle.clock.fetch_add(300, Ordering::SeqCst);
    cover();
    assert_eq!(binds(), 2);
    puddle.mix();
    ben.tick().expect("a turn");
    assert!(
        ben.book().deals.contains_key(&forged),
        "until they are covered"
    );
}

/// A line with a valid signature by a key that somebody made up.
fn craft(me: &Me, at: u64, kind: &str, body: Json) -> popperpad_commons::Entry {
    let draft = Draft {
        keys: me.keys,
        seq: 0,
        prev: None,
        at,
        kind,
        body,
    };
    write(draft, |message| me.sign(message)).expect("a line")
}

/// Somebody first fills the space that Ana's computer has for one key with contradictions. Then the same key seals an
/// ordinary answer that everybody else has, so the page of the honest host names it. Ana still reads the game: the host
/// passes the line on, and a line that a page names always finds room.
fn a_crowd_of_contradictions_blinds_nobody() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let eve = Me::for_tests([5; 16]);
    let reward =
        object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64};
    let body = Body {
        play: "relay",
        family: family("golomb"),
        params: family("golomb").example(),
        size: 1,
        count: 1,
        reward,
        witnesses: puddle.keys(&WITNESSES),
        rounds: 2,
    };
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 1).expect("joined");
    puddle.step();
    let hand = |name: &str, line: &popperpad_commons::Entry| {
        let taken = puddle.awake[name].store.take([&line.raw[..]], puddle.now());
        taken.expect("a store").added.len()
    };
    let sizes = [15_000, 1_500, 100, 0].iter().flat_map(|size| [*size; 30]);
    let junk = sizes.enumerate().map(|(n, size)| {
        let text = format!("{n:05}{}", "x".repeat(size));
        craft(&eve, puddle.now(), "note", object! {"text" => text})
    });
    let taken: usize = junk.map(|line| hand("ana", &line)).sum();
    assert!(taken < 120, "the space for contradictions is full");
    let seal = object! {"game" => game, "round" => 0_u64, "commit" => Ref([3; 32])};
    let seal = craft(&eve, puddle.now(), "seal", seal);
    for name in ["host", "wit1", "wit2", "wit3"] {
        assert_eq!(hand(name, &seal), 1);
    }
    assert_eq!(hand("ana", &seal), 0, "no room for it yet");
    // The host hears that this key contradicts itself, as it would from any meeting place.
    let other = craft(
        &eve,
        puddle.now(),
        "note",
        object! {"text" => "another story"},
    );
    assert_eq!(hand("host", &other), 1);
    puddle.until("two settled rounds", |puddle| {
        puddle.settled("host", &game) == 2
    });
    puddle.step();
    puddle.step();
    puddle.honest("ana", &game);
    assert_eq!(puddle.settled("ana", &game), 2);
    let paid: u64 = puddle.view("ana", &game).game.owed.values().sum();
    assert!(paid > 0, "her own answer was opened and paid");
    let copies = puddle.awake["host"].store.of_kind("copies");
    assert_eq!(copies.expect("a store").len(), 1, "once is enough");
}

/// The helper finds an answer while nothing can be signed, because the clock went back. The answer waits, and the search
/// does not start again.
fn an_answer_waits_until_it_can_be_signed() {
    let puddle = Puddle::of(&["ana", "ben"]);
    let ana = &puddle.awake["ana"];
    let folder = tempfile::tempdir().expect("a folder");
    let store = Arc::new(open_home(&folder.path().join("cleo")).expect("a home"));
    let crew = Crew::new(&store).expect("a crew");
    crew.change(&store, |rules| {
        (rules.on, rules.unwatched, rules.quiet) = (true, true, None)
    })
    .expect("settings");
    crew.page(true);
    let clock = Arc::new(AtomicU64::new(puddle.now()));
    let tell = clock.clone();
    let cleo = Engine::new(store, Clock::of(move || tell.load(Ordering::SeqCst)), crew);
    let cleo = cleo.expect("an engine");
    let body = object! {
        "to" => cleo.me(), "task" => object! {"family" => "golomb", "params" => family("golomb").example(), "shard" => Json::Null},
        "price" => 5_u64, "issuer" => ana.me(), "due" => ana.now() + 36_000, "text" => "",
    };
    let order = ana.ask(body, &[]).expect("a request");
    let raws = ana.store.raws(&ana.me(), 0, 1 << 20).expect("a store");
    let taken = cleo
        .store
        .take(raws.iter().map(Vec::as_slice), puddle.now());
    assert_eq!(taken.expect("a store").added.len(), 1);
    let profile = object! {"name" => "Cleo", "same" => Vec::<Key>::new()};
    cleo.say("profile", profile, &[], &[]).expect("a line");
    cleo.tick().expect("a turn");
    cleo.go_first(&order).expect("a yes");
    clock.fetch_sub(5_000, Ordering::SeqCst);
    let (mut starts, mut busy, mut after) = (0, false, 0);
    let began = Instant::now();
    while after < 5 {
        assert!(began.elapsed() < PATIENCE);
        // At first it doubts its clock. Later it believes it, and then the line before says that it is wrong.
        let _ = cleo.tick();
        if after == 2 {
            cleo.heard(Some(0));
        }
        let now = !cleo.crew.look().jobs.is_empty();
        starts += usize::from(now && !busy);
        after += usize::from(starts > 0 && !now);
        busy = now;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cleo.tick().is_err());
    let helped = || cleo.store.of_order(&order).expect("a store").len() - 1;
    assert_eq!(
        (starts, helped()),
        (1, 0),
        "one search, and nothing signed yet"
    );
    clock.fetch_add(5_000, Ordering::SeqCst);
    cleo.tick().expect("a turn");
    assert_eq!(helped(), 0, "the clock changed, so it may still be wrong");
    cleo.heard(Some(0));
    cleo.tick().expect("a turn");
    assert_eq!(helped(), 1);
    cleo.tick().expect("a turn");
    assert_eq!(helped(), 1, "and only once");
}

/// The pieces of a kept file are named in public. What is in them is not told, and the owner gets the file back.
fn a_kept_file_is_locked_and_comes_back() {
    let folder = tempfile::tempdir().expect("a folder");
    let store = Arc::new(open_home(&folder.path().join("home")).expect("a home"));
    let crew = Crew::new(&store).expect("a crew");
    let engine = Arc::new(Engine::new(store.clone(), Clock::real(), crew).expect("an engine"));
    let desk = LocalDesk::new(engine, false);
    let (diary, back) = (
        folder.path().join("diary.txt"),
        folder.path().join("back.txt"),
    );
    let text = b"dear diary, nobody may read this. ".repeat(9_000);
    std::fs::write(&diary, &text).expect("a file");
    let body = object! {
        "path" => diary.display().to_string(), "to" => Me::for_tests([9; 16]).id, "price" => 0_u64,
        "every" => 86_400_u64, "times" => 3_u64,
    };
    let said = desk.post("/api/swaps/keep", &body);
    let said = said.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    let id = said.get("ref").and_then(Json::as_str).expect("its name");
    let line = store.entry(&Ref::parse(id).expect("a name"));
    let line = line.expect("a store").expect("a line");
    let mut public = vec![line.raw.clone()];
    let pieces = line.body.get("task").and_then(|task| task.get("params"));
    let pieces = pieces
        .and_then(|keep| keep.get("blobs"))
        .and_then(Json::as_array);
    for name in pieces.expect("pieces").iter().filter_map(Json::as_str) {
        let piece = store.blob(&Ref::parse(name).expect("a name"));
        public.push(piece.expect("a store").expect("our own bytes").to_vec());
    }
    assert!(public.len() > 1, "at least one piece");
    let told = public
        .iter()
        .any(|raw| raw.windows(5).any(|part| part == b"diary"));
    assert!(!told, "neither what is in the file nor what it is called");
    let to = object! {"ref" => id, "path" => back.display().to_string()};
    let saved = desk.post("/api/swaps/save", &to);
    saved.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    assert_eq!(std::fs::read(&back).expect("the file"), text);
    assert!(
        desk.post("/api/swaps/save", &to).is_err(),
        "nothing is overwritten"
    );
}

/// A command in a terminal finds PopperPad open, and lets it do what it was asked for.
fn a_command_works_next_to_an_open_page() {
    let folder = tempfile::tempdir().expect("a folder");
    let open = |clock: Clock| {
        let store = Arc::new(open_home(&folder.path().join("home")).expect("a home"));
        let crew = Crew::new(&store).expect("a crew");
        Arc::new(Engine::new(store, clock, crew).expect("an engine"))
    };
    let page = open(Clock::real());
    let desk = Arc::new(LocalDesk::new(page.clone(), false));
    counter::open(&desk).expect("a counter");
    let command = open(Clock::real());
    assert!(!command.acts(), "only one of them writes");
    let ask = |what: &str, body: Json| counter::ask(&command.store, what, &body);

    let body = sweep(4, 4, 1, Vec::new()).json(page.now());
    let said = ask("host", object! {"body" => body}).expect("a game");
    let id = said.get("game").and_then(Json::as_str).expect("its name");
    ask("join", object! {"game" => id, "patches" => 2_u64}).expect("joined");
    assert_eq!(page.shards(&Ref::parse(id).expect("a name")), 2);
    let shown = ask("show", object! {"game" => id}).expect("a page");
    assert!(shown.get("terms").is_some());
    let error = ask("dance", Json::Null).expect_err("nobody can");
    assert!(error.message.contains("dance"), "{}", error.message);
    // Nothing is left lying about, and nothing is done twice.
    for kind in ["asked", "told"] {
        assert!(page.store.privates(kind).expect("a store").is_empty());
    }
}

/// A check that takes longer than the time for new checks in one turn, here and now.
fn slow_check() -> Json {
    let settings = |loops: u64| {
        let check = "def main(answer, piece, loops):\n    for i in range(loops):\n        pass\n    assert answer == max(piece, 0), \"no\"\n    return 1\n";
        let find = "def main(piece, loops):\n    return piece\n";
        object! {
            "check" => popperpad_kernels::program(check).expect("a program"),
            "find" => popperpad_kernels::program(find).expect("a program"),
            "args" => vec![loops], "work" => loops * 8 + 100, "search" => 1_000_u64, "memory" => 1_000_u64, "size" => 1_u64,
        }
    };
    let time = |params: &Json| {
        let began = Instant::now();
        let units = family("pocket").check(params, None, &Json::from(0_u64), None);
        assert_eq!(units.expect("a right answer"), 1);
        began.elapsed()
    };
    let mut loops = 1_000;
    while time(&settings(loops)) < SLICE + SLICE / 4 && loops < 2_000_000 {
        loops += loops / 4;
    }
    settings(loops)
}

/// Checks that take long are spread over many turns, and those between strangers are not run at all.
fn a_slow_check_holds_nobody_up() {
    let params = slow_check();
    let puddle = Puddle::of(&["ana", "eve", "mal"]);
    let (ana, eve, mal) = (
        &puddle.awake["ana"],
        &puddle.awake["eve"],
        &puddle.awake["mal"],
    );
    let ask = |from: &Engine| {
        let body = object! {
            "to" => Json::Null, "task" => object! {"family" => "pocket", "params" => params.clone(), "shard" => Json::Null},
            "price" => 0_u64, "issuer" => Json::Null, "due" => from.now() + 3_600, "text" => "",
        };
        from.ask(body, &[]).expect("a request")
    };
    let answer = |from: &Engine, order: Ref, value: u64| {
        let raw = popperpad_kernels::write_answer(&Json::from(value)).expect("an answer");
        let body = object! {"order" => order, "answer" => Ref::of(&raw), "window" => Json::Null};
        from.say("deliver", body, &[raw], &[]).expect("a line");
    };
    let (theirs, mine) = (ask(eve), ask(ana));
    puddle.mix();
    (0..4).for_each(|value| answer(mal, theirs, value));
    (1..5).for_each(|value| answer(mal, mine, value));
    answer(eve, mine, 0);
    puddle.mix();
    let mut turns = 0;
    while ana.book().deals[&mine].state != State::Done {
        ana.tick().expect("a turn");
        puddle.mix();
        turns += 1;
        assert!(turns < 100, "the right answer is found");
    }
    assert!(turns >= 2, "one turn does not do it all");
    ana.tick().expect("a turn");
    let state = &ana.book().deals[&theirs].state;
    assert_eq!(*state, State::Waiting, "what strangers do is not our work");
}

/// The same in a game: the host, the witnesses and the players need many turns to check a round, and nobody is blamed.
fn a_game_with_slow_checks_goes_on() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = Body {
        play: "sweep",
        family: family("pocket"),
        params: slow_check(),
        size: 1,
        count: 4,
        reward: object! {"unit" => "credits", "rate" => 1_u64, "budget" => 4_u64},
        witnesses: puddle.keys(&WITNESSES),
        rounds: 2,
    };
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.awake["ana"].join(&game, 4).expect("joined");
    let names = ["host", "ana", "wit1", "wit2", "wit3"];
    let paid = |puddle: &Puddle, name: &str| {
        let known = puddle.awake[name].game(&game);
        let view = known.and_then(|known| known.view.clone());
        view.map_or(0, |view| view.game.owed.values().sum::<u64>())
    };
    puddle.until("a round that everybody has checked", |puddle| {
        names.iter().all(|name| paid(puddle, name) == 4)
    });
    names.iter().for_each(|name| puddle.honest(name, &game));

    // Somebody who looks at the same folder for the first time is told the whole story, not the part checked so far.
    let folder = puddle.folder.path().join("ana");
    let store = Arc::new(open_home(&folder).expect("a home"));
    let now = puddle.now();
    let crew = Crew::new(&store).expect("a crew");
    for (name, _) in store.privates("checked").expect("a store") {
        store.drop_private("checked", &name).expect("a store");
    }
    let reader = Engine::reader(store, Clock::of(move || now), crew).expect("an engine");
    let before = puddle.awake["ana"].said();
    let desk = LocalDesk::new(Arc::new(reader), false);
    let told = counter::perform(&desk, "check", &object! {"game" => game}).expect("an answer");
    assert_eq!(told.get("complete"), Some(&Json::Bool(true)));
    let owed = told.get("owed").and_then(Json::as_array).expect("a list");
    assert_eq!(owed[0].get("amount"), Some(&4_u64.into()));
    assert_eq!(desk.engine.said() + before, before, "a look signs nothing");
}

fn vouch(puddle: &Puddle, one: &str, other: &str) {
    for (from, to) in [(one, other), (other, one)] {
        let body = object! {"key" => puddle.key(to)};
        let said = puddle.awake[from].say("vouch", body, &[], &[]);
        said.expect("a line");
    }
}

fn desk(puddle: &Puddle, name: &str) -> LocalDesk {
    LocalDesk::new(puddle.awake[name].clone(), false)
}

fn page(puddle: &Puddle, name: &str, game: &Ref) -> Json {
    let page = desk(puddle, name).get(&format!("/api/games/{game}"), &[]);
    page.unwrap_or_else(|refuse| panic!("{}", refuse.say))
}

fn place(puddle: &Puddle, name: &str, game: &Ref) -> String {
    let page = page(puddle, name, game);
    let kind = page
        .get("place")
        .and_then(|place| place.get("kind")?.as_str());
    kind.expect("a place").to_owned()
}

/// Posts what the form says, and the witnesses agree.
fn post(puddle: &Puddle, name: &str, draft: Json) -> Ref {
    let made = desk(puddle, name).post("/api/games", &object! {"draft" => draft});
    let made = made.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    let id = made.get("ref").and_then(Json::as_str).expect("its name");
    let id = Ref::parse(id).expect("a name");
    puddle.step();
    for name in WITNESSES {
        puddle.awake[name].watch(&id, true).expect("a store");
    }
    id
}

fn sealed_draft(rounds: u64) -> Json {
    object! {
        "play" => "relay", "family" => "golomb", "params" => family("golomb").example(), "title" => "A short ruler",
        "about" => "", "cause" => "", "work" => 300_u64, "rounds" => rounds, "pot" => 900_u64, "start" => 0_u64,
        "target" => 9_u64,
    }
}

fn ruler(target: &str, rounds: u64, puddle: &Puddle) -> Body {
    let reward =
        object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64};
    Body {
        play: match target {
            "relay" => "relay",
            _ => "duel",
        },
        family: family("golomb"),
        params: family("golomb").example(),
        size: 1,
        count: 1,
        reward,
        witnesses: puddle.keys(&WITNESSES),
        rounds,
    }
}

/// The patches of one frontier are hard and count one unit each, and those of another are easy and count a hundred. A
/// place in a sealed game costs the same part of the work in either. Whoever has done it is told that they have a place.
fn a_place_costs_as_much_in_any_frontier() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    WITNESSES
        .iter()
        .for_each(|name| vouch(&puddle, "host", name));
    let frontier = |name: &str, budget: u64| {
        object! {
            "play" => "sweep", "family" => name, "params" => family(name).example(), "title" => name, "about" => "",
            "cause" => "", "work" => 120_u64, "rounds" => 9_u64, "count" => 64_u64, "rate" => 1_u64, "budget" => budget,
        }
    };
    let hard = post(&puddle, "host", frontier("labs-starts", 8));
    let easy = post(&puddle, "host", frontier("erdos-straus", 40));
    let units = |game: &Ref, name: &str| {
        let earned = &puddle.view("host", game).game.history.earned;
        earned.get(&puddle.key(name)).copied().unwrap_or(0)
    };
    puddle.awake["ana"].join(&hard, 4).expect("joined");
    puddle.awake["ben"].join(&easy, 1).expect("joined");
    puddle.until("two hard patches and an easy one", |_| {
        units(&hard, "ana") >= 2 && units(&easy, "ben") > 0
    });
    puddle.awake["ben"].leave(&easy).expect("a store");
    assert!(units(&easy, "ben") > units(&hard, "ana"));
    let game = post(&puddle, "host", sealed_draft(6));
    for name in ["ana", "ben"] {
        puddle.awake[name].join(&game, 1).expect("joined");
    }
    puddle.step();
    assert_eq!(place(&puddle, "ana", &game), "own");
    assert_eq!(place(&puddle, "ben", &game), "new");
    puddle.until("a round", |puddle| puddle.settled("host", &game) > 1);
    let named = |name: &str| {
        let view = puddle.view("host", &game);
        let key = puddle.key(name);
        let mut firsts = view.game.rounds.iter().map(|round| round.first.basis());
        firsts.any(|basis| basis.elsewhere.iter().any(|(who, _)| *who == key))
    };
    assert_eq!((named("ana"), named("ben")), (true, false));
}

/// The host of a sealed game counts the frontier of a friend. It goes on reading that frontier, also when it has not
/// looked at it for more than a week.
fn a_host_goes_on_reading_the_frontiers_it_counts() {
    const DAY: u64 = 86_400;
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let friends = ["wit1", "wit2", "wit3", "ben"];
    friends.iter().for_each(|name| vouch(&puddle, "host", name));
    let store = &puddle.awake["host"].store;
    let known = store.know(&[puddle.key("ben")], "contact", puddle.now());
    known.expect("a store");
    let mut slow = sweep(27, 9, 40, puddle.keys(&WITNESSES)).json(puddle.now());
    if let Json::Object(map) = &mut slow {
        let clock = object! {
            "opens" => puddle.now() + 60, "ask" => DAY, "work" => DAY, "open" => DAY / 2, "rounds" => 40_u64,
        };
        map.insert("clock".into(), clock);
    }
    let frontier = puddle.open("ben", &WITNESSES, slow);
    puddle.step();
    puddle.awake["host"].follow(&frontier).expect("a store");
    puddle.awake["wit1"].join(&frontier, 1).expect("joined");
    let days = |half: u64| {
        for _ in 0..half {
            puddle.clock.fetch_add(DAY / 2, Ordering::SeqCst);
            for _ in 0..3 {
                puddle.step();
            }
        }
    };
    days(6);
    let mut draft = sealed_draft(8);
    if let Json::Object(map) = &mut draft {
        map.insert("work".into(), (2 * DAY).into());
    }
    let game = post(&puddle, "host", draft);
    let terms = &puddle.awake["host"].game(&game).expect("its own").terms;
    assert!(terms.honors.contains(&puddle.key("ben")));
    days(16);
    puddle.awake["ana"].join(&frontier, 9).expect("joined");
    days(6);
    let earned = |name: &str| {
        let view = puddle.view(name, &frontier);
        view.game.history.earned.get(&puddle.key("ana")).copied()
    };
    assert!(earned("ben").is_some());
    assert_eq!(earned("host"), earned("ben"));
}

/// Ana wins a prize with an answer she typed in, and leaves. More than a week later she starts PopperPad again. What the
/// host owes her is still in her book, and the game in her list.
fn a_prize_is_never_forgotten() {
    let mut puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = ruler("relay", 1, &puddle);
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.step();
    let start = window(&puddle.awake["host"].game(&game).expect("its own").terms, 0).start;
    puddle.until("the start", |puddle| puddle.now() >= start);
    let answer = object! {"answer" => vec![0_u64, 1, 4, 10, 18, 23, 25]};
    let sent = desk(&puddle, "ana").post(&format!("/api/games/{game}/enter"), &answer);
    sent.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    puddle.until("the end", |puddle| puddle.settled("ana", &game) == 1);
    let owes = |puddle: &Puddle| {
        let book = puddle.awake["ana"].book();
        book.owes(puddle.key("host"), puddle.key("ana"))
    };
    let prize = puddle.view("ana", &game).game.owed[&puddle.key("ana")];
    assert_eq!(owes(&puddle), prize, "it is in the book at once");
    puddle.awake["ana"].leave(&game).expect("a store");
    puddle.step();
    puddle.clock.fetch_add(9 * 86_400, Ordering::SeqCst);
    puddle.step();
    puddle.sleep("ana");
    puddle.wake("ana");
    for _ in 0..3 {
        let body = sweep(9, 3, 3, puddle.keys(&WITNESSES)).json(puddle.now());
        puddle.awake["host"].host(body).expect("a game");
        puddle.step();
    }
    assert_eq!(owes(&puddle), prize);
    let list = desk(&puddle, "ana").get("/api/games", &[]);
    let list = list.unwrap_or_else(|refuse| panic!("{}", refuse.say));
    let games = list.get("games").and_then(Json::as_array).expect("a list");
    let name = game.to_string();
    let mut names = games
        .iter()
        .filter_map(|row| row.get("ref").and_then(Json::as_str));
    assert!(names.any(|row| row == name));
}

/// Every patch is searched once and handed in once, however fast the helper is.
fn a_patch_is_handed_in_once() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let body = sweep(60, 12, 5, puddle.keys(&WITNESSES));
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    for name in ["ana", "ben"] {
        puddle.awake[name].join(&game, 6).expect("joined");
    }
    puddle.until("four rounds", |puddle| puddle.settled("host", &game) >= 4);
    let results = &puddle.view("host", &game).facts.results;
    let places = results.values().flat_map(BTreeMap::values);
    let lines: Vec<usize> = places.map(Vec::len).collect();
    assert!(
        lines.len() > 20 && lines.iter().all(|count| *count == 1),
        "{lines:?}"
    );
}

/// The last round has closed. Nobody is told that an answer goes in which never can.
fn nothing_goes_in_after_the_last_close() {
    let puddle = Puddle::of(&["host", "wit1", "wit2", "wit3", "ana"]);
    let body = ruler("relay", 2, &puddle);
    let game = puddle.open("host", &WITNESSES, body.json(puddle.now()));
    puddle.step();
    puddle.awake["ana"].follow(&game).expect("a store");
    let terms = puddle.awake["host"].game(&game).expect("its own");
    let close = |n| window(&terms.terms, n).close;
    let late = |puddle: &Puddle| {
        page(puddle, "ana", &game)
            .get("late")
            .and_then(Json::as_bool)
    };
    puddle.until("the first close", |puddle| puddle.now() >= close(0) + 10);
    assert_eq!(late(&puddle), Some(false));
    puddle.until("the last close", |puddle| puddle.now() >= close(1) + 10);
    assert_eq!(late(&puddle), Some(true));
    let answer = object! {"answer" => vec![0_u64, 1, 4, 10, 18, 23, 25]};
    let sent = desk(&puddle, "ana").post(&format!("/api/games/{game}/enter"), &answer);
    let refuse = sent.expect_err("it is too late");
    assert!(
        refuse.say.contains("last round has closed"),
        "{}",
        refuse.say
    );
}

fn main() {
    if popperpad_helper::child::is_child() {
        popperpad_helper::child::child_main();
    }
    let tests: [(&str, fn()); 23] = [
        (
            "a_frontier_is_shared_and_everybody_agrees",
            a_frontier_is_shared_and_everybody_agrees,
        ),
        (
            "a_record_run_pays_the_best_answer",
            a_record_run_pays_the_best_answer,
        ),
        ("a_flood_gains_nothing", a_flood_gains_nothing),
        (
            "checked_work_earns_a_place_in_sealed_games",
            checked_work_earns_a_place_in_sealed_games,
        ),
        ("half_a_game_names_no_sum", half_a_game_names_no_sum),
        (
            "a_host_that_wakes_up_deals_to_whoever_asked",
            a_host_that_wakes_up_deals_to_whoever_asked,
        ),
        ("a_command_takes_no_news_away", a_command_takes_no_news_away),
        (
            "a_search_goes_on_from_the_record",
            a_search_goes_on_from_the_record,
        ),
        (
            "rows_that_take_a_search_are_paid",
            rows_that_take_a_search_are_paid,
        ),
        ("two_friends_swap_work", two_friends_swap_work),
        (
            "dealt_work_comes_before_a_record",
            dealt_work_comes_before_a_record,
        ),
        (
            "a_broken_signature_fools_nobody_who_is_strict",
            a_broken_signature_fools_nobody_who_is_strict,
        ),
        (
            "a_crowd_of_contradictions_blinds_nobody",
            a_crowd_of_contradictions_blinds_nobody,
        ),
        (
            "an_answer_waits_until_it_can_be_signed",
            an_answer_waits_until_it_can_be_signed,
        ),
        (
            "a_kept_file_is_locked_and_comes_back",
            a_kept_file_is_locked_and_comes_back,
        ),
        (
            "a_command_works_next_to_an_open_page",
            a_command_works_next_to_an_open_page,
        ),
        ("a_slow_check_holds_nobody_up", a_slow_check_holds_nobody_up),
        (
            "a_game_with_slow_checks_goes_on",
            a_game_with_slow_checks_goes_on,
        ),
        (
            "a_place_costs_as_much_in_any_frontier",
            a_place_costs_as_much_in_any_frontier,
        ),
        (
            "a_host_goes_on_reading_the_frontiers_it_counts",
            a_host_goes_on_reading_the_frontiers_it_counts,
        ),
        ("a_prize_is_never_forgotten", a_prize_is_never_forgotten),
        ("a_patch_is_handed_in_once", a_patch_is_handed_in_once),
        (
            "nothing_goes_in_after_the_last_close",
            nothing_goes_in_after_the_last_close,
        ),
    ];
    let wanted: Vec<String> = std::env::args()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .collect();
    let chosen = tests.into_iter().filter(|(name, _)| {
        wanted.is_empty() || wanted.iter().any(|word| name.contains(word.as_str()))
    });
    let running: Vec<_> = chosen
        .map(|(name, test)| (name, std::thread::spawn(test)))
        .collect();
    let mut failed = false;
    for (name, thread) in running {
        let good = thread.join().is_ok();
        println!("test {name} ... {}", if good { "ok" } else { "FAILED" });
        failed |= !good;
    }
    std::process::exit(i32::from(failed));
}
