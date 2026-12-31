//! What somebody who tells two stories can do to a game of honest people. Real engines and real stores, and lines go from
//! one to the other without sockets. A reviewer acted these out, and each of them worked at that time.

use popperpad_commons::entry::{write, Draft, Entry};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::First;
use popperpad_commons::replay::Need;
use popperpad_commons::rounds::window;
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Json};
use popperpad_net::{open_home, Me};
use popperpad_play::clock::Clock;
use popperpad_play::crew::Crew;
use popperpad_play::engine::{Engine, View};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const START: u64 = 1_790_000_000;
const NAMES: [&str; 4] = ["host", "wit1", "wit2", "ana"];
const MORE: [&str; 5] = ["host", "wit1", "wit2", "wit3", "ana"];

struct Pond {
    _folder: tempfile::TempDir,
    clock: Arc<AtomicU64>,
    all: BTreeMap<&'static str, Arc<Engine>>,
    /// Lines of keys without a computer. Everybody is offered them again and again, as in every exchange.
    loose: Vec<Entry>,
    /// Whether a computer asks for lines by their names.
    by_name: bool,
}

impl Pond {
    fn new(names: &[&'static str]) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let clock = Arc::new(AtomicU64::new(START));
        let open = |name: &&'static str| {
            let store = Arc::new(open_home(&folder.path().join(name)).expect("a home"));
            let tell = clock.clone();
            let crew = Crew::new(&store).expect("a crew");
            let clock = Clock::of(move || tell.load(Ordering::SeqCst));
            let engine = Engine::new(store, clock, crew).expect("an engine");
            (*name, Arc::new(engine))
        };
        let all = names.iter().map(open).collect();
        Self {
            _folder: folder,
            clock,
            all,
            loose: Vec::new(),
            by_name: true,
        }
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

/// One witness of three lies and tells the readers another story, so many times that they have no room for the one that
/// the host heard. The honest host had to enter Eve on that witness's word. Nobody may blame it for that.
///
/// The second time the readers cannot ask for lines by their names, and the diary that the host has is too long for them.
/// Then they get what matters for the game from the host's copies.
#[test]
fn a_witness_with_two_stories_blames_nobody() {
    for long in [false, true] {
        let mut pond = Pond::new(&NAMES);
        let (liar, eve) = (Me::for_tests([5; 16]), Me::for_tests([6; 16]));
        let keys = vec![pond.all["wit1"].me(), pond.all["wit2"].me(), liar.id];
        let terms = pond.open(keys);
        let (game, close) = (terms.id, window(&terms, 0).close);
        pond.by_name = !long;
        pond.go(close - 10);
        let hers = craft(&eve, None, close - 5, "seal", seal(game, 3));
        let seen = object! {"game" => game, "seen" => vec![hers.id]};
        let mut story = vec![craft(&liar, None, close - 4, "stamp", seen)];
        for n in 0..if long { 400 } else { 0 } {
            let text = object! {"text" => format!("{n}{}", "x".repeat(15_000))};
            story.push(craft(&liar, story.last(), close - 4, "note", text));
        }
        let nothing = object! {"game" => game, "seen" => Vec::<Ref>::new()};
        story.push(craft(&liar, story.last(), close, "stamp", nothing));
        pond.settle_down();
        pond.clock.store(close, Ordering::SeqCst);
        for name in ["wit1", "wit2", "ana"] {
            pond.hand(name, &junk(&liar, close - 4));
        }
        assert_eq!(pond.hand("host", std::slice::from_ref(&hers)), 1);
        assert_eq!(pond.hand("host", &story), story.len());
        // Another witness writes after the close. Now the host has heard two of three, and enters Eve.
        let wit = &pond.all["wit1"];
        wit.tick().expect("a turn");
        let theirs = wit.store.feed(&wit.me(), 0, 1_000).expect("a store");
        let theirs: Vec<Entry> = theirs.iter().map(|line| (**line).clone()).collect();
        assert!(pond.hand("host", &theirs) > 0);
        pond.all["host"].tick().expect("a turn");
        // The host hears of the other story a little later, as it would from any meeting place.
        assert_eq!(pond.hand("host", &junk(&liar, close - 4)[..1]), 1);
        pond.loose.push(hers);
        pond.go(window(&terms, 1).due + 200);
        let first = pond.view("host", &game);
        assert!(first.facts.split.contains(&liar.id));
        assert!(first.facts.seals[&0].contains_key(&eve.id));
        let First::Lock(page) = &first.game.rounds[0].first else {
            unreachable!("a sealed game")
        };
        let entered = page.seals.iter().any(|(who, _)| *who == eve.id);
        assert!(entered, "or this shows nothing");
        pond.agrees(&game, 2);
    }
}

/// No witness lies. Eve knows one of them, and nobody but the host and that witness has room for the line in which she
/// says so. The host seats her as their guest, so it names both lines, and whoever lacks one can ask for it.
#[test]
fn a_hidden_invitation_freezes_no_game() {
    let mut pond = Pond::new(&MORE);
    let eve = Me::for_tests([6; 16]);
    let keys = ["wit1", "wit2", "wit3"].map(|name| pond.all[name].me());
    let terms = pond.open(keys.to_vec());
    let game = terms.id;
    let vouch = object! {"key" => eve.id};
    let said = pond.all["wit1"].say("vouch", vouch, &[], &[]);
    said.expect("a line");
    let knows = craft(&eve, None, pond.now(), "vouch", object! {"key" => keys[0]});
    let start = window(&terms, 0).start;
    let hers = craft(&eve, Some(&knows), start + 5, "seal", seal(game, 3));
    pond.go(start + 10);
    for name in ["wit2", "wit3", "ana"] {
        pond.hand(name, &junk(&eve, pond.now()));
    }
    for name in ["host", "wit1"] {
        assert_eq!(pond.hand(name, &[knows.clone(), hers.clone()]), 2);
    }
    pond.loose.extend([knows, hers]);
    pond.go(window(&terms, 1).due + 600);
    let invites = &pond.view("host", &game).game.rounds[0]
        .first
        .basis()
        .invites
        .clone();
    assert!(invites
        .iter()
        .any(|(guest, bond)| (*guest, bond.by) == (eve.id, keys[0])));
    pond.agrees(&game, 2);
}

/// Nobody contradicts themselves and nobody floods anything. Vic came with Ivo, Ivo with Jan, and Jan with a witness.
/// Eve has 16 friends, each of them has more, and Ivo and Jan are the last of those. The host hears of Vic first, and
/// the others of Eve. They all read the same game.
#[test]
fn the_order_in_which_lines_arrive_changes_nothing() {
    let pond = Pond::new(&MORE);
    let keys = ["wit1", "wit2", "wit3"].map(|name| pond.all[name].me());
    let terms = pond.open(keys.to_vec());
    let (game, at) = (terms.id, pond.now());
    let me = |n: u16| {
        let mut seed = [77; 16];
        seed[..2].copy_from_slice(&n.to_be_bytes());
        Me::for_tests(seed)
    };
    let (vic, ivo, eve, jan) = (me(1), me(2), me(3), me(4));
    let said = pond.all["wit1"].say("vouch", object! {"key" => jan.id}, &[], &[]);
    said.expect("a line");
    let mut feeds: BTreeMap<Key, Vec<Entry>> = BTreeMap::new();
    let mut vouch = |a: &Me, b: Key| {
        let feed = feeds.entry(a.id).or_default();
        let line = craft(a, feed.last(), at, "vouch", object! {"key" => b});
        feed.push(line);
    };
    let mut both = |a: &Me, b: &Me| {
        vouch(a, b.id);
        vouch(b, a.id);
    };
    both(&vic, &ivo);
    both(&ivo, &jan);
    for f in 0..16_u16 {
        let friend = me(100 + f);
        both(&eve, &friend);
        for g in 0..6_u16 {
            if (f, g) == (15, 5) {
                both(&friend, &ivo);
                both(&friend, &jan);
            } else {
                both(&friend, &me(1_000 + 16 * f + g));
            }
        }
    }
    vouch(&jan, keys[0]);
    let vouches: Vec<Entry> = feeds.values().flatten().cloned().collect();
    for name in MORE {
        assert_eq!(pond.hand(name, &vouches), vouches.len());
    }
    pond.go(window(&terms, 0).start + 10);
    let sent = |who: &Me, n: u8| {
        craft(
            who,
            feeds[&who.id].last(),
            pond.now(),
            "seal",
            seal(game, n),
        )
    };
    let (hers, his) = (sent(&eve, 1), sent(&vic, 2));
    for name in MORE {
        let mut lines = [his.clone(), hers.clone()];
        if name != "host" {
            lines.reverse();
        }
        for line in lines {
            pond.hand(name, &[line]);
        }
    }
    pond.go(window(&terms, 1).due + 600);
    let seats = pond.view("host", &game).game.rounds[0]
        .first
        .basis()
        .invites
        .clone();
    assert!(seats.iter().any(|(guest, _)| *guest == vic.id), "{seats:?}");
    pond.agrees(&game, 2);
}
