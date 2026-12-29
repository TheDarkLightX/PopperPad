//! Whole games between a few computers in which somebody writes their diary twice, hides a line, or leaves a gap. A third
//! round of reviewers acted these out, and each of them worked at that time.

use popperpad_commons::bind;
use popperpad_commons::entry::{write, Draft, Entry};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::page;
use popperpad_commons::pages::{First, Scored, Settle};
use popperpad_commons::replay::{Broke, Need};
use popperpad_commons::rounds::{gather, window, Step};
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Json};
use popperpad_net::{open_home, Me};
use popperpad_play::clock::Clock;
use popperpad_play::crew::Crew;
use popperpad_play::engine::{Best, Engine, View};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const START: u64 = 1_790_000_000;

struct Pond {
    folder: tempfile::TempDir,
    clock: Arc<AtomicU64>,
    all: BTreeMap<&'static str, Arc<Engine>>,
    /// Lines of keys without a computer. Everybody is offered them again and again, as in every exchange.
    loose: Vec<Entry>,
    /// Whether they give each other the lines that a page rests on when they are asked for by name.
    by_name: bool,
}

fn start(folder: &tempfile::TempDir, clock: &Arc<AtomicU64>, name: &str) -> Arc<Engine> {
    let store = Arc::new(open_home(&folder.path().join(name)).expect("a home"));
    let tell = clock.clone();
    let crew = Crew::new(&store).expect("a crew");
    let clock = Clock::of(move || tell.load(Ordering::SeqCst));
    Arc::new(Engine::new(store, clock, crew).expect("an engine"))
}

impl Pond {
    fn new(names: &[&'static str]) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let clock = Arc::new(AtomicU64::new(START));
        let open = |name: &&'static str| (*name, start(&folder, &clock, name));
        let all = names.iter().map(open).collect();
        Self {
            folder,
            clock,
            all,
            loose: Vec::new(),
            by_name: true,
        }
    }

    /// Stop a computer and start it again.
    fn wake_again(&mut self, name: &'static str) {
        drop(self.all.remove(name));
        let engine = start(&self.folder, &self.clock, name);
        self.all.insert(name, engine);
    }

    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn hand(&self, name: &str, lines: &[Entry]) -> usize {
        let raws = lines.iter().map(|line| &line.raw[..]);
        let taken = self.all[name].store.take(raws, self.now());
        taken.expect("a store").added.len()
    }

    /// Everybody gets the first chain and the files of everybody else, and the lines they ask for by name.
    fn mix(&self) -> usize {
        let mut news = 0;
        for (to, engine) in &self.all {
            engine.heard(Some(0));
            news += self.hand(to, &self.loose);
            for (_, other) in self.all.iter().filter(|(from, _)| *from != to) {
                for head in other.store.heads().expect("a store") {
                    let mine = engine.store.head(&head.feed).expect("a store");
                    let next = mine.map_or(0, |mine| mine.seq + 1);
                    if next <= head.seq {
                        let raws = other.store.raws(&head.feed, next, 4 << 20);
                        let raws = raws.expect("a store");
                        let taken = engine
                            .store
                            .take(raws.iter().map(Vec::as_slice), self.now());
                        news += taken.expect("a store").added.len();
                    }
                }
                for name in self.sought(engine) {
                    if let Some(line) = other.store.line(&name).expect("a store") {
                        news += usize::from(engine.store.spare((*line).clone()));
                    }
                }
                for name in engine.store.missing(1_000).expect("a store") {
                    if let Some(data) = other.store.blob(&name).expect("a store") {
                        let put = engine.store.put_blob(&name, &data, self.now());
                        news += usize::from(put.expect("a store"));
                    }
                }
            }
        }
        news
    }

    fn sought(&self, engine: &Engine) -> Vec<Ref> {
        let followed = engine.followed();
        let views = followed.iter().filter_map(|known| known.view.as_ref());
        let needs = views.flat_map(|view| &view.game.needs);
        let line = |need: &Need| match need {
            Need::Line(line) => Some(*line),
            Need::Bytes(_) => None,
        };
        needs.filter_map(line).filter(|_| self.by_name).collect()
    }

    fn settle_down(&self) {
        let said = || self.all.values().map(|engine| engine.said()).sum::<u64>();
        loop {
            let before = said();
            for engine in self.all.values() {
                engine.tick().expect("a turn");
            }
            if said() == before && self.mix() == 0 {
                break;
            }
        }
    }

    fn go(&self, to: u64) {
        while self.now() < to {
            self.settle_down();
            let next = (self.now() + 10).min(to);
            self.clock.store(next, Ordering::SeqCst);
        }
    }

    fn view(&self, name: &str, game: &Ref) -> Arc<View> {
        let known = self.all[name].game(game).expect("a game");
        known.view.clone().expect("a game that was read")
    }

    /// Everybody has read all rounds and blames nobody.
    fn agrees(&self, game: &Ref, rounds: usize) {
        for name in self.all.keys() {
            let seen = &self.view(name, game).game;
            assert_eq!((&seen.faults, &seen.needs), (&vec![], &vec![]), "{name}");
            let settled = seen.rounds.iter().filter(|round| round.settle.is_some());
            assert_eq!((settled.count(), seen.halted), (rounds, false), "{name}");
        }
    }

    /// A game of two rounds, for which everybody keeps time or takes part.
    fn open(&self, witnesses: Vec<Key>) -> Terms {
        let line = self.all["host"].host(body(self.now(), witnesses));
        let terms = popperpad_commons::terms::read(&line.expect("a game")).expect("its terms");
        self.settle_down();
        for (_, engine) in self.all.iter().filter(|(name, _)| **name != "host") {
            engine.watch(&terms.id, true).expect("a store");
        }
        terms
    }
}

fn craft(me: &Me, last: Option<&Entry>, at: u64, kind: &str, body: Json) -> Entry {
    let draft = Draft {
        keys: me.keys,
        seq: last.map_or(0, |line| line.seq + 1),
        prev: last.map(|line| line.id),
        at,
        kind,
        body,
    };
    write(draft, |message| me.sign(message)).expect("a line")
}

/// Contradictions until there is no room for more.
fn junk(me: &Me, at: u64) -> Vec<Entry> {
    let sizes = [15_000, 1_500, 100, 0].iter().flat_map(|size| [*size; 30]);
    let line = |(n, size)| {
        let text = format!("{n:05}{}", "x".repeat(size));
        craft(me, None, at, "note", object! {"text" => text})
    };
    sizes.enumerate().map(line).collect()
}

fn body(now: u64, mut witnesses: Vec<Key>) -> Json {
    witnesses.sort_unstable();
    let family = popperpad_kernels::get("golomb").expect("a family");
    object! {
        "title" => "A game", "about" => "", "play" => "relay",
        "task" => object! {"family" => "golomb", "params" => family.example(), "size" => 1_u64, "count" => 1_u64},
        "reward" => object! {"unit" => "credits", "pot" => 900_u64, "start" => 0_u64, "target" => 9_u64},
        "clock" => object! {"opens" => now + 60, "ask" => 60_u64, "work" => 120_u64, "open" => 60_u64, "rounds" => 2_u64},
        "witnesses" => witnesses,
        "seats" => object! {"lobby" => 4_u64, "bar" => 1_u64, "honors" => Vec::<Key>::new()},
    }
}

fn seal(game: Ref, commit: u8) -> Json {
    object! {"game" => game, "round" => 0_u64, "commit" => Ref([commit; 32])}
}

fn covering(me: &Me, last: &Entry) -> Entry {
    let body = bind::body(last.feed, last.seq, last.id, |message| me.bind(message));
    craft(me, Some(last), last.at, "bind", body)
}

fn best() -> Best {
    let ruler: Vec<u64> = vec![0, 1, 4, 10, 18, 23, 25];
    Best {
        score: 1,
        by_hand: true,
        answer: ruler.into(),
    }
}

/// Everybody asks for the second signature. Eve, a key that somebody made up, seals and covers that. Once the host has
/// her on its list she shows another covered diary that is longer. The one that the list rests on stays where it is.
#[test]
fn a_second_covered_diary_stops_no_game() {
    for rewrites in [false, true] {
        let mut pond = Pond::new(&["host", "wit1", "wit2", "wit3", "ana"]);
        let eve = Me::for_tests([6; 16]);
        let keys = ["wit1", "wit2", "wit3"].map(|name| pond.all[name].me());
        let mut long = body(pond.now(), keys.to_vec());
        let Json::Object(map) = &mut long else {
            unreachable!()
        };
        let clock = object! {
            "opens" => pond.now() + 600, "ask" => 1_200_u64, "work" => 2_400_u64, "open" => 1_200_u64,
            "rounds" => 2_u64,
        };
        map.insert("clock".into(), clock);
        let line = pond.all["host"].host(long).expect("a game");
        let terms = popperpad_commons::terms::read(&line).expect("its terms");
        let game = terms.id;
        pond.settle_down();
        for (name, engine) in &pond.all {
            if *name != "host" {
                engine.watch(&game, true).expect("a store");
            }
            engine.be_strict(true).expect("a store");
        }
        pond.all["ana"].join(&game, 1).expect("joined");
        assert!(pond.all["ana"].offer(&game, &best()).expect("kept"));
        let go = |pond: &Pond, to: u64| {
            while pond.now() < to {
                pond.settle_down();
                for engine in pond.all.values() {
                    engine.cover().expect("covered");
                }
                pond.settle_down();
                let next = (pond.now() + 100).min(to);
                pond.clock.store(next, Ordering::SeqCst);
            }
        };
        let span = window(&terms, 0);
        go(&pond, span.start + 100);
        let hers = craft(&eve, None, pond.now(), "seal", seal(game, 3));
        pond.loose = vec![hers.clone(), covering(&eve, &hers)];
        go(&pond, span.close + 700);
        let view = pond.view("ana", &game);
        let First::Lock(lock) = &view.game.rounds[0].first else {
            unreachable!()
        };
        assert!(lock.seals.iter().any(|(who, _)| *who == eve.id));
        if rewrites {
            let one = craft(&eve, None, pond.now(), "note", object! {"text" => "never"});
            let two = craft(
                &eve,
                Some(&one),
                pond.now(),
                "note",
                object! {"text" => "no"},
            );
            let sure = covering(&eve, &two);
            pond.loose = vec![one, two, sure];
        }
        go(&pond, window(&terms, 1).due + 2_000);
        pond.agrees(&game, 2);
        let store = &pond.all["ana"].store;
        assert!(store.entry(&hers.id).expect("a store").is_some());
        let split = store.head(&eve.id).expect("a store").expect("a feed").split;
        assert_eq!(split.is_some(), rewrites, "it shows who told two stories");
        assert!(!pond.view("ana", &game).game.owed.is_empty());
    }
}

/// The host and one witness of three work together. Ana seals and opens in time, and both honest witnesses confirm it.
/// The host settles as if she had not. The last line of its accomplice names one before it that nobody ever gets to see,
/// so nobody can tell what the accomplice had heard. That excuses nothing that the honest witnesses show.
#[test]
fn a_hidden_line_excuses_no_lying_host() {
    for hidden in [false, true] {
        let mut pond = Pond::new(&["host", "wit1", "wit2", "ana"]);
        let liar = Me::for_tests([5; 16]);
        let keys = vec![pond.all["wit1"].me(), pond.all["wit2"].me(), liar.id];
        let terms = pond.open(keys);
        let (game, span) = (terms.id, window(&terms, 0));
        pond.all["ana"].join(&game, 1).expect("joined");
        assert!(pond.all["ana"].offer(&game, &best()).expect("kept"));
        pond.go(span.drop + 30);
        let host = pond.all.remove("host").expect("the host");
        assert_eq!(pond.view("wit1", &game).facts.opened.len(), 1);
        pond.clock.store(span.due + 5, Ordering::SeqCst);
        pond.settle_down(); // the honest witnesses check in
        let wit1 = pond.all["wit1"].me();
        let facts = pond.view("ana", &game).facts.clone();
        let head = facts.heads[&wit1];
        assert!(head.at >= span.due);
        // The diary of the accomplice.
        let stamp = |seen: Vec<Ref>| object! {"game" => game, "seen" => seen};
        let lock = facts.host[&(Step::Lock, 0)].mark.id;
        let first = craft(&liar, None, span.shown - 1, "stamp", stamp(vec![lock]));
        let secret = object! {"text" => "nobody will see this"};
        let secret = craft(&liar, Some(&first), span.due + 2, "note", secret);
        let before = if hidden { &secret } else { &first };
        let last = craft(&liar, Some(before), span.due + 3, "stamp", stamp(vec![]));
        // "Nobody opened anything."
        let me = host.store.me();
        let past = host.store.head(&me.id).expect("a store").expect("a feed");
        let page = Settle::Scored(Scored {
            game,
            round: 0,
            void: None,
            drops: vec![],
            struck: vec![],
            seed: None,
            scores: vec![],
            missed: vec![],
            missing: vec![],
            paid: vec![],
            record: 0,
            upto: [(wit1, (head.seq, head.id)), (liar.id, (last.seq, last.id))].into(),
        });
        let (name, raw) = page::write(&page.json()).expect("a page");
        let past = host
            .store
            .entry(&past.id)
            .expect("a store")
            .expect("a line");
        let body = object! {"game" => game, "round" => 0_u64, "page" => name};
        let settle = craft(me, Some(&past), span.due + 6, "settle", body);
        pond.clock.store(span.due + 10, Ordering::SeqCst);
        for engine in pond.all.values() {
            let raws = [&first, &last, &settle].map(|line| &line.raw[..]);
            let taken = engine.store.take(raws, pond.now()).expect("a store");
            assert_eq!(taken.waiting, usize::from(hidden));
            let put = engine.store.put_blob(&name, &raw, pond.now());
            assert!(put.expect("a store"));
        }
        // An exchange a day, for a week.
        for day in 0..7 {
            let now = span.due + 100 + day * 86_400;
            pond.clock.store(now, Ordering::SeqCst);
            pond.settle_down();
        }
        for name in ["wit1", "wit2", "ana"] {
            let seen = &pond.view(name, &game).game;
            let faults: Vec<Broke> = seen.faults.iter().map(|fault| fault.what).collect();
            assert_eq!(
                (seen.halted, &faults[..]),
                (true, &[Broke::LeftOut][..]),
                "{name}"
            );
        }
    }
}

/// A witness contradicts themselves so much that nobody else has room for the lines that the host's page rests on. The
/// host passes them on, also in a later round, after it had passed on others before.
#[test]
fn a_host_passes_lines_on_in_every_round() {
    for (before, long) in [(false, true), (true, false), (true, true)] {
        let mut pond = Pond::new(&["host", "wit1", "wit2", "ana"]);
        let (liar, eve, pat) = (
            Me::for_tests([5; 16]),
            Me::for_tests([6; 16]),
            Me::for_tests([7; 16]),
        );
        // What the host passes on has to be enough.
        pond.by_name = false;
        let quin = Me::for_tests([8; 16]);
        let terms = pond.open(vec![pond.all["wit1"].me(), pond.all["wit2"].me(), liar.id]);
        let game = terms.id;
        let sealed = |n: u64, commit: u8| {
            object! {"game" => game, "round" => n, "commit" => Ref([commit; 32])}
        };
        pond.go(window(&terms, 0).close - 10);
        if before {
            // The host has something to pass on in the first round already.
            for (kind, body) in [
                ("seal", sealed(0, 9)),
                ("note", object! {"text" => "another story"}),
            ] {
                let line = craft(&pat, None, pond.now(), kind, body);
                for name in pond.all.keys() {
                    assert_eq!(pond.hand(name, std::slice::from_ref(&line)), 1);
                }
            }
        }
        let close = window(&terms, 1).close;
        pond.go(close - 10);
        let copies = |pond: &Pond| {
            let lines = pond.all["host"].store.of_kind("copies");
            lines.expect("a store").len()
        };
        assert_eq!(copies(&pond), usize::from(before));
        // Somebody seals and contradicts that so often that nobody but the host has room for the seal.
        let last = craft(&quin, None, close - 6, "seal", sealed(1, 8));
        for name in ["wit1", "wit2", "ana"] {
            pond.hand(name, &junk(&quin, close - 6));
        }
        assert_eq!(pond.hand("host", std::slice::from_ref(&last)), 1);
        assert_eq!(pond.hand("host", &junk(&quin, close - 6)[..1]), 1);
        let hers = craft(&eve, None, close - 5, "seal", sealed(1, 3));
        let stamp = |seen: Vec<Ref>| object! {"game" => game, "seen" => seen};
        let mut story = vec![craft(&liar, None, close - 4, "stamp", stamp(vec![hers.id]))];
        for n in 0..if long { 400 } else { 0 } {
            let text = object! {"text" => format!("{n}{}", "x".repeat(15_000))};
            story.push(craft(&liar, story.last(), close - 4, "note", text));
        }
        story.push(craft(&liar, story.last(), close, "stamp", stamp(vec![])));
        pond.settle_down();
        pond.clock.store(close, Ordering::SeqCst);
        for name in ["wit1", "wit2", "ana"] {
            pond.hand(name, &junk(&liar, close - 4));
        }
        assert_eq!(pond.hand("host", std::slice::from_ref(&hers)), 1);
        let taken = story.chunks(50).map(|part| pond.hand("host", part));
        assert_eq!(taken.sum::<usize>(), story.len());
        let wit = &pond.all["wit1"];
        wit.tick().expect("a turn");
        let theirs = wit.store.feed(&wit.me(), 0, 1_000).expect("a store");
        let theirs: Vec<Entry> = theirs.iter().map(|line| (**line).clone()).collect();
        assert!(pond.hand("host", &theirs) > 0);
        pond.all["host"].tick().expect("a turn");
        assert_eq!(pond.hand("host", &junk(&liar, close - 4)[..1]), 1);
        pond.loose.push(hers);
        pond.go(window(&terms, 1).due + 600);
        let view = pond.view("host", &game);
        let First::Lock(page) = &view.game.rounds[1].first else {
            unreachable!()
        };
        let sealed: BTreeSet<Key> = page.seals.iter().map(|(who, _)| *who).collect();
        assert_eq!(
            sealed,
            [eve.id, quin.id].into(),
            "this is about their lines"
        );
        assert!(copies(&pond) > usize::from(before));
        pond.agrees(&game, 2);
        // It says nothing twice, also after it was started again.
        let said = copies(&pond);
        pond.wake_again("host");
        for hour in 1..4 {
            pond.go(window(&terms, 1).due + 600 + hour * 60);
        }
        assert_eq!(copies(&pond), said);
    }
}

/// A line that is missing for a while is on its way. After an hour the page says that somebody keeps it back.
#[test]
fn the_page_says_when_a_line_is_kept_back() {
    let pond = Pond::new(&["host", "wit1", "ana"]);
    let terms = pond.open(vec![pond.all["wit1"].me()]);
    pond.go(window(&terms, 0).due + 30);
    let view = pond.view("ana", &terms.id);
    let last = view.facts.host.values().map(|said| said.mark.at).max();
    let last = last.expect("a page of the host");
    let lacks = |need: Option<Need>| {
        let mut game = view.game.clone();
        game.needs = need.into_iter().collect();
        let lines = pond.all["ana"].store.of_game(&terms).expect("a store");
        let lines = lines.iter().map(AsRef::as_ref);
        View {
            facts: gather(terms.clone(), lines, &BTreeSet::new()),
            game,
            partly: false,
        }
    };
    let line = lacks(Some(Need::Line(Ref([1; 32]))));
    assert_eq!(
        (line.held_back(last + 600), line.held_back(last + 4_000)),
        (false, true)
    );
    for other in [None, Some(Need::Bytes(Ref([1; 32])))] {
        assert!(!lacks(other).held_back(last + 4_000));
    }
}
