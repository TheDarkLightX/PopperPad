//! Whole computers on loopback: real stores, real sockets, real child processes, and a clock that runs fast.
//!
//! This file has its own `main`, because the helper starts this very program again as its child.

use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::rounds::{round_at, window};
use popperpad_commons::{object, Json};
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::{Engine, View};
use popperpad_play::node::{Node, Pace};
use popperpad_play::say::Desk;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Real time after which a test gives up, on a very busy machine.
const PATIENCE: Duration = Duration::from_secs(400);

/// Virtual seconds in one real second: 30, so that a round takes eight, or fewer where many programs share a processor.
fn speed() -> u32 {
    let load = std::fs::read_to_string("/proc/loadavg").ok();
    let load = load
        .and_then(|text| text.split(' ').next()?.parse::<f64>().ok())
        .unwrap_or(0.0);
    let cores = std::thread::available_parallelism().map_or(1.0, |cores| cores.get() as f64);
    (30.0 / (load / cores).clamp(1.0, 5.0)) as u32
}
const ROUNDS: usize = 4;

struct Pond {
    folder: tempfile::TempDir,
    relay: Node,
    nodes: BTreeMap<&'static str, Node>,
    pace: Pace,
}

impl Pond {
    fn open(names: &[&'static str]) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let pace = Pace::fast(speed(), 0);
        let listen = "127.0.0.1:0".parse().expect("an address");
        let relay =
            Node::start(&folder.path().join("relay"), pace.clone(), Some(listen)).expect("a relay");
        let mut pond = Self {
            folder,
            relay,
            nodes: BTreeMap::new(),
            pace,
        };
        for name in names {
            pond.wake(name);
        }
        pond
    }

    fn wake(&mut self, name: &'static str) {
        let node =
            Node::start(&self.folder.path().join(name), self.pace.clone(), None).expect("a node");
        let address = format!(
            "http://{}",
            self.relay.address().expect("the relay listens")
        );
        node.engine
            .store
            .add_peer(&address, "hand", node.engine.now())
            .expect("an address");
        node.engine
            .crew
            .change(&node.engine.store, |rules| {
                (rules.on, rules.unwatched, rules.quiet) = (true, true, None)
            })
            .expect("settings");
        node.engine.crew.page(true);
        self.nodes.insert(name, node);
    }

    fn sleep(&mut self, name: &str) {
        self.nodes.remove(name).expect("a node that runs").stop();
    }

    fn engine(&self, name: &str) -> &Arc<Engine> {
        &self.nodes[name].engine
    }

    fn key(&self, name: &str) -> Key {
        self.engine(name).me()
    }

    /// Wait until something holds for a computer.
    fn until(&self, name: &str, what: &str, holds: impl Fn(&Engine) -> bool) {
        let began = Instant::now();
        while !holds(self.engine(name)) {
            assert!(
                began.elapsed() < PATIENCE,
                "{name} waited in vain for: {what}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Open a game. Everybody who is named as a witness agrees to be one.
    fn host(&self, name: &str, body: Json) -> Ref {
        let game = self.engine(name).host(body).expect("a valid game").id;
        for (name, node) in &self.nodes {
            if name.starts_with("wit") {
                node.engine.watch(&game, true).expect("a store");
            }
        }
        game
    }

    fn everybody_joins(&self, game: &Ref, names: &[&str], shards: u64) {
        for name in names {
            self.until(name, "the announcement", |engine| {
                engine.game(game).is_some()
            });
            self.engine(name).join(game, shards).expect("joined");
        }
    }

    fn view(&self, name: &str, game: &Ref) -> Arc<View> {
        self.engine(name)
            .game(game)
            .and_then(|known| known.view.clone())
            .expect("a game that was read")
    }
}

fn settled(engine: &Engine, game: &Ref) -> usize {
    let view = engine.game(game).and_then(|known| known.view.clone());
    view.map_or(0, |view| {
        view.game
            .rounds
            .iter()
            .filter(|round| round.settle.is_some())
            .count()
    })
}

fn body(
    play: &str,
    family: &str,
    params: Json,
    sizes: (u64, u64),
    reward: Json,
    now: u64,
    witnesses: &mut [Key],
) -> Json {
    witnesses.sort_unstable();
    let clock = object! {"opens" => now + 60, "ask" => 60_u64, "work" => 120_u64, "open" => 60_u64, "rounds" => ROUNDS as u64};
    object! {
        "title" => "A game among friends", "about" => "", "play" => play,
        "task" => object! {"family" => family, "params" => params, "size" => sizes.0, "count" => sizes.1},
        "reward" => reward, "clock" => clock, "witnesses" => witnesses.to_vec(),
        "seats" => object! {"lobby" => 4_u64, "bar" => sizes.0, "honors" => Vec::<Key>::new()},
    }
}

/// A frontier: three helpers do real work, one computer is switched off and on, and everybody agrees in the end.
fn a_frontier_is_shared_and_everybody_agrees() {
    let mut pond = Pond::open(&["host", "wit1", "wit2", "wit3", "ana", "ben", "cleo"]);
    let family = popperpad_kernels::get("erdos-straus").expect("a family for sweeps");
    let (params, cut) = (
        family.example(),
        family.cut(&family.example()).expect("it can be dealt"),
    );
    let mut witnesses = ["wit1", "wit2", "wit3"].map(|name| pond.key(name));
    let reward = object! {"unit" => "credits", "rate" => 1_u64, "budget" => 9_u64};
    let now = pond.engine("host").now();
    let game = pond.host(
        "host",
        body(
            "sweep",
            family.name(),
            params,
            (cut.size, cut.count.min(27)),
            reward,
            now,
            &mut witnesses,
        ),
    );
    pond.everybody_joins(&game, &["ana", "ben", "cleo"], 3);

    // A computer that is switched off in the middle goes on where it was.
    pond.until("ben", "a first dealt round", |engine| {
        engine
            .game(&game)
            .and_then(|known| known.view.clone())
            .is_some_and(|view| !view.game.rounds.is_empty())
    });
    pond.sleep("ben");
    pond.sleep("wit2");
    pond.wake("ben");
    pond.wake("wit2");

    for name in ["host", "ana", "ben", "cleo"] {
        pond.until(name, "the last round", |engine| {
            settled(engine, &game) == ROUNDS
        });
    }
    let reference = pond.view("host", &game);
    assert!(
        reference
            .game
            .faults
            .iter()
            .all(|fault| !fault.what.stops()),
        "{:?}",
        reference.game.faults
    );
    for name in ["ana", "ben", "cleo"] {
        let view = pond.view(name, &game);
        assert_eq!(
            view.game.owed, reference.game.owed,
            "{name} reads the same record"
        );
        assert_eq!(view.game.history, reference.game.history);
    }
    let paid: u64 = reference.game.owed.values().sum();
    let done = reference.game.history.done.len() as u64 + reference.game.history.low;
    assert_eq!(paid, done * cut.size, "one unit for every checked case");
    assert!(done >= 15, "most of the patches were checked, not {done}");

    // The same work shows up as promises by the host.
    let ledger = pond.engine("ana").book();
    let ana = pond.key("ana");
    assert_eq!(
        ledger.owes(pond.key("host"), ana),
        reference.game.owed.get(&ana).copied().unwrap_or(0)
    );
}

/// A record run: sealed answers that nobody can read before the close, and the best one is paid for the distance.
fn a_record_run_pays_the_best_answer() {
    let pond = Pond::open(&["host", "wit1", "wit2", "wit3", "ana", "ben"]);
    let family = popperpad_kernels::get("golomb").expect("a family for records");
    let mut witnesses = ["wit1", "wit2", "wit3"].map(|name| pond.key(name));
    let reward =
        object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64};
    let now = pond.engine("host").now();
    let game = pond.host(
        "host",
        body(
            "relay",
            family.name(),
            family.example(),
            (1, 1),
            reward,
            now,
            &mut witnesses,
        ),
    );
    pond.everybody_joins(&game, &["ana", "ben"], 1);
    pond.until("ana", "a sealed answer of ben", |engine| {
        engine
            .game(&game)
            .and_then(|known| known.view.clone())
            .is_some_and(|view| {
                view.facts
                    .sealed
                    .values()
                    .any(|said| said.mark.by == pond.key("ben"))
            })
    });
    let sealed = pond.view("ana", &game);
    assert!(
        sealed.facts.opened.is_empty(),
        "nothing is open while answers still go in"
    );

    // On a busy machine a search can miss a round of a few real seconds. The next one takes its answer.
    let moved = |view: &View| {
        view.game
            .rounds
            .iter()
            .find_map(|round| match &round.settle {
                Some(Settle::Scored(page)) if page.record > 0 => Some(page.clone()),
                _ => None,
            })
    };
    for name in ["host", "ana", "ben"] {
        pond.until(name, "a better answer", |engine| {
            engine
                .game(&game)
                .and_then(|known| known.view.clone())
                .is_some_and(|view| moved(&view).is_some())
        });
    }
    let view = pond.view("ben", &game);
    assert!(
        view.game.faults.iter().all(|fault| !fault.what.stops()),
        "{:?}",
        view.game.faults
    );
    let first = moved(&view).expect("just seen");
    let paid: u64 = first.paid.iter().map(|(_, amount)| amount).sum();
    assert_eq!(paid, 900 * first.record.min(9) / 9);
}

/// Two hundred made-up keys that ask for everything and answer with rubbish, sent by a relay to everybody. Somebody who
/// has a seat keeps getting work, and the keys earn nothing.
fn a_flood_gains_nothing() {
    let pond = Pond::open(&["host", "wit1", "wit2", "wit3", "ana"]);
    let family = popperpad_kernels::get("erdos-straus").expect("a family for sweeps");
    let (params, cut) = (
        family.example(),
        family.cut(&family.example()).expect("it can be dealt"),
    );
    let mut witnesses = ["wit1", "wit2", "wit3"].map(|name| pond.key(name));
    let reward = object! {"unit" => "credits", "rate" => 1_u64, "budget" => 8_u64};
    let now = pond.engine("host").now();
    let game = pond.host(
        "host",
        body(
            "sweep",
            family.name(),
            params,
            (cut.size, cut.count.min(60)),
            reward,
            now,
            &mut witnesses,
        ),
    );
    pond.everybody_joins(&game, &["ana"], 4);
    let seated = |engine: &Engine| {
        let view = engine.game(&game).and_then(|known| known.view.clone());
        view.is_some_and(|view| view.game.owed.contains_key(&pond.key("ana")))
    };
    pond.until("host", "a seat for ana", seated);

    // The flood asks as soon as the next round takes requests, as an attacker would.
    let terms = pond
        .engine("host")
        .game(&game)
        .expect("a game")
        .terms
        .clone();
    let next = round_at(&terms, pond.engine("host").now()).expect("an open round") + 1;
    let mut flood = Flood::of(200);
    for round in next..ROUNDS as u64 {
        pond.until("host", "the next round", |engine| {
            engine.now() >= window(&terms, round).asks_from
        });
        flood.ask(&pond, &game, round);
    }
    pond.until("ana", "the last round", |engine| {
        settled(engine, &game) == ROUNDS
    });
    let view = pond.view("ana", &game);
    assert!(
        view.game.faults.iter().all(|fault| !fault.what.stops()),
        "{:?}",
        view.game.faults
    );
    for key in flood.0.iter().map(|(me, _)| me.id) {
        assert_eq!(
            view.game.owed.get(&key),
            None,
            "a wrong answer earns nothing"
        );
    }
    let deals = view
        .game
        .rounds
        .iter()
        .filter_map(|round| match &round.first {
            First::Deal(deal) => Some(deal),
            First::Lock(_) => None,
        });
    let crowded: Vec<_> = deals.filter(|deal| deal.asks.len() > 100).collect();
    let host = pond.view("host", &game);
    let seen: Vec<_> = host
        .game
        .rounds
        .iter()
        .map(|round| {
            let First::Deal(deal) = &round.first else {
                return (0, 0, 0);
            };
            let asks = host.facts.asks.get(&round.n);
            let stamped = asks.map_or(0, |rows| {
                rows.values()
                    .flatten()
                    .filter(|said| host.facts.stamps.contains_key(&said.mark.id))
                    .count()
            });
            (deal.asks.len(), asks.map_or(0, BTreeMap::len), stamped)
        })
        .collect();
    assert!(
        !crowded.is_empty(),
        "the flood did not reach the host: (named, asked, stamped) = {seen:?}, from round {next}"
    );
    for deal in crowded {
        let hers = deal.dealt.iter().find(|(key, _)| *key == pond.key("ana"));
        assert!(
            hers.is_some_and(|(_, shards)| !shards.is_empty()),
            "ana keeps her turn"
        );
    }
}

/// Made-up keys, each with the number and the name of its last line.
struct Flood(Vec<(popperpad_net::Me, Option<(u64, Ref)>)>);

impl Flood {
    fn of(count: u64) -> Self {
        let key = |n: u64| {
            let mut secret = [7; 16];
            secret[..8].copy_from_slice(&n.to_be_bytes());
            popperpad_net::Me::for_tests(secret)
        };
        Self((0..count).map(|n| (key(n), None)).collect())
    }

    /// Everybody asks for everything and hands in rubbish.
    fn ask(&mut self, pond: &Pond, game: &Ref, round: u64) {
        use popperpad_commons::entry::{write, Draft};
        let (rubbish, now) = (Ref::of(b"[1,2,3]\n"), pond.engine("host").now());
        let mut raws = Vec::new();
        for (n, (me, last)) in self.0.iter_mut().enumerate() {
            let ask = object! {"game" => *game, "round" => round, "units" => 1_000_u64};
            let result = object! {"game" => *game, "round" => round, "shard" => n as u64 % 60, "answer" => rubbish};
            for (kind, body) in [("ask", ask), ("result", result)] {
                let (seq, prev) = last.map_or((0, None), |(seq, id)| (seq + 1, Some(id)));
                let draft = Draft {
                    keys: me.keys,
                    seq,
                    prev,
                    at: now,
                    kind,
                    body,
                };
                let line = write(draft, |message| me.sign(message)).expect("a line");
                *last = Some((seq, line.id));
                raws.push(line.raw);
            }
        }
        let taken = pond
            .relay
            .engine
            .store
            .take(raws.iter().map(Vec::as_slice), now)
            .expect("a store");
        assert_eq!(
            taken.added.len(),
            raws.len(),
            "made-up keys are allowed to speak"
        );
    }
}

/// Two friends: one asks, the other's computer does the work, a promise changes hands and is worked off.
fn two_friends_swap_work() {
    let pond = Pond::open(&["ana", "ben"]);
    let family = popperpad_kernels::get("golomb").expect("a family for requests");
    let (ana, ben) = (pond.engine("ana"), pond.engine("ben"));
    let ask = |from: &Engine, to: Key, issuer: Key| {
        let body = object! {
            "to" => to, "task" => object! {"family" => family.name(), "params" => family.example(), "shard" => Json::Null},
            "price" => 5_u64, "issuer" => issuer, "due" => from.now() + 3_600, "text" => "",
        };
        from.ask(body, &[]).expect("a request")
    };
    let first = ask(ana, ben.me(), ana.me());
    pond.until("ben", "the request", |engine| {
        engine.book().deals.contains_key(&first)
    });
    // Ana never did anything for ben, so his computer does not go first unless he says so.
    ben.take_order(&first).expect_err("more than her line");
    assert!(!ben.took(&first));
    ben.go_first(&first).expect("his own yes");
    pond.until("ana", "the answer", |engine| {
        engine.book().owes(ana.me(), ben.me()) == 5
    });

    // Ben spends ana's promise on work by ana, and it is gone.
    let second = ask(ben, ana.me(), ana.me());
    pond.until("ana", "the second request", |engine| {
        engine.book().deals.contains_key(&second)
    });
    ana.take_order(&second).expect("yes");
    pond.until("ben", "the second answer", |engine| {
        engine.book().redeemed(ana.me()) == 5
    });
    assert_eq!(ben.book().owes(ana.me(), ben.me()), 0);
}

/// Two people who know nothing but the page: one opens a meeting place and sends a link, the other pastes it.
fn two_people_meet_from_the_page() {
    let folder = tempfile::tempdir().expect("a folder");
    let start = |name: &str| {
        Node::start(&folder.path().join(name), Pace::fast(speed(), 0), None).expect("a node")
    };
    let (ana, ben) = (start("ana"), start("ben"));
    let (hers, his) = (
        LocalDesk::new(ana.engine.clone(), false),
        LocalDesk::new(ben.engine.clone(), false),
    );
    let post = |desk: &LocalDesk, path: &str, body: Json| {
        desk.post(path, &body).map_err(|refuse| refuse.say)
    };

    let refused =
        post(&hers, "/api/people/invite", Json::Null).expect_err("there is no place to meet yet");
    assert!(refused.ends_with('.'), "a sentence: {refused}");
    let opened = post(&hers, "/api/people/meet", object! {"on" => true});
    if opened
        .as_ref()
        .is_err_and(|say| say.contains("isn't on a network"))
    {
        println!("this computer has no network, so meeting on one was not tried");
        return;
    }
    let opened = opened.expect("a meeting place");
    let here = opened
        .get("meeting")
        .and_then(|meeting| meeting.get("here"))
        .and_then(Json::as_str)
        .expect("an address");
    assert!(here.starts_with("http://"), "{here}");
    let link = post(&hers, "/api/people/invite", Json::Null).expect("a link");
    let link = link
        .get("link")
        .and_then(Json::as_str)
        .expect("a link")
        .to_owned();

    let look = post(
        &his,
        "/api/people/accept",
        object! {"link" => link.as_str(), "look" => true},
    )
    .expect("a look");
    assert_eq!(look.get("joined"), Some(&Json::Bool(false)));
    assert_eq!(
        look.get("who").and_then(|who| who.get("id")),
        Some(&ana.engine.me().into())
    );
    assert!(
        ben.engine
            .store
            .vouches(&ben.engine.me())
            .expect("a store")
            .is_empty(),
        "looking joins nobody"
    );
    post(
        &his,
        "/api/people/accept",
        object! {"link" => link.as_str()},
    )
    .expect("accepted");

    let began = Instant::now();
    let knows = |desk: &LocalDesk| {
        let people = desk
            .get("/api/people", &[])
            .map_err(|refuse| refuse.say)
            .expect("an answer");
        people
            .get("people")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .any(|row| row.get("friend") == Some(&Json::Bool(true)))
    };
    while !(knows(&hers) && knows(&his)) {
        assert!(
            began.elapsed() < PATIENCE,
            "they never got to know each other"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let closed = post(&hers, "/api/people/meet", object! {"on" => false}).expect("closed");
    assert_eq!(
        closed
            .get("meeting")
            .and_then(|meeting| meeting.get("here")),
        Some(&Json::Null)
    );
    post(&hers, "/api/people/invite", Json::Null).expect_err("a link would lead nowhere now");
}

fn main() {
    if popperpad_helper::child::is_child() {
        popperpad_helper::child::child_main();
    }
    let tests: [(&str, fn()); 5] = [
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
            "two_people_meet_from_the_page",
            two_people_meet_from_the_page,
        ),
    ];
    let wanted: Vec<String> = std::env::args()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .collect();
    let chosen = tests.into_iter().filter(|(name, _)| {
        wanted.is_empty() || wanted.iter().any(|word| name.contains(word.as_str()))
    });
    // The ponds do not share anything, so they run side by side.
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
