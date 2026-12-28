//! Several computers in one thread, with a clock that only moves when everybody is done. Real stores, real lines and
//! real child processes, but no sockets, so that every run takes the same steps.
//!
//! This file has its own `main`, because the helper starts this very program again as its child.

use popperpad_commons::credit::State;
use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::rounds::window;
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Json};
use popperpad_kernels::Family;
use popperpad_net::{open_home, Me};
use popperpad_play::checks::SLICE;
use popperpad_play::clock::Clock;
use popperpad_play::counter;
use popperpad_play::crew::{Crew, Purpose};
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::{Engine, View};
use popperpad_play::say::Desk;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Virtual seconds of one step. Every phase of the games below is several steps long.
const STEP: u64 = 10;
/// Real time after which waiting for the helpers is an error.
const PATIENCE: Duration = Duration::from_secs(300);

struct Puddle {
    folder: tempfile::TempDir,
    clock: Arc<AtomicU64>,
    awake: BTreeMap<&'static str, Engine>,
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
        self.awake.insert(name, engine);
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
            let before: u64 = self.awake.values().map(Engine::said).sum();
            for (name, engine) in &self.awake {
                engine
                    .tick()
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            }
            let said = self.awake.values().map(Engine::said).sum::<u64>() - before;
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
    ana.tick().expect("a turn"); // it sees its own line
    ana.cover().expect("a second signature");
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
    ana.tick().expect("a turn");
    ana.cover().expect("a second signature");
    puddle.mix();
    ben.tick().expect("a turn");
    assert!(
        ben.book().deals.contains_key(&forged),
        "until they are covered"
    );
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

fn main() {
    if popperpad_helper::child::is_child() {
        popperpad_helper::child::child_main();
    }
    let tests: [(&str, fn()); 10] = [
        (
            "a_frontier_is_shared_and_everybody_agrees",
            a_frontier_is_shared_and_everybody_agrees,
        ),
        (
            "a_record_run_pays_the_best_answer",
            a_record_run_pays_the_best_answer,
        ),
        ("a_flood_gains_nothing", a_flood_gains_nothing),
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
