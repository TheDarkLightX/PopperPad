//! What one stranger, a wrong clock or a forged signature must not be able to do to somebody's computer. No helper runs
//! here, and lines go from store to store without sockets.

use popperpad_commons::credit::State;
use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::{object, Entry, Json};
use popperpad_net::store::{open_home_with, Limits};
use popperpad_net::{open_home, Me};
use popperpad_play::clock::Clock;
use popperpad_play::crew::Crew;
use popperpad_play::desk::LocalDesk;
use popperpad_play::engine::Engine;
use popperpad_play::node::{Node, Pace};
use popperpad_play::say::Desk;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NOW: u64 = 1_790_000_000;

struct Computer {
    engine: Arc<Engine>,
    clock: Arc<AtomicU64>,
    _folder: tempfile::TempDir,
}

fn computer() -> Computer {
    let folder = tempfile::tempdir().expect("a folder");
    let store = Arc::new(open_home(&folder.path().join("home")).expect("a home"));
    let clock = Arc::new(AtomicU64::new(NOW));
    let tell = clock.clone();
    let crew = Crew::new(&store).expect("a crew");
    let clock_of = Clock::of(move || tell.load(Ordering::SeqCst));
    let engine = Engine::new(store, clock_of, crew).expect("an engine");
    Computer {
        engine: Arc::new(engine),
        clock,
        _folder: folder,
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

    fn take(&self, lines: &[Entry]) -> usize {
        let raws = lines.iter().map(|line| &line.raw[..]);
        let taken = self.engine.store.take(raws, self.engine.now());
        taken.expect("a store").added.len()
    }

    /// Everything that this computer has of itself.
    fn own(&self) -> Vec<Entry> {
        let me = self.engine.me();
        let lines = self.engine.store.feed(&me, 0, 10_000).expect("a store");
        lines.iter().map(|line| (**line).clone()).collect()
    }
}

/// A line with a valid first signature, whoever `me` is.
fn craft(me: &Me, seq: u64, prev: Option<Ref>, at: u64, kind: &str, body: Json) -> Entry {
    let draft = Draft {
        keys: me.keys,
        seq,
        prev,
        at,
        kind,
        body,
    };
    write(draft, |message| me.sign(message)).expect("a line")
}

/// Lines of one key, one after the other.
fn chain(me: &Me, lines: impl IntoIterator<Item = (&'static str, Json)>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for (kind, body) in lines {
        let last = out.last().map(|line| (line.seq + 1, line.id));
        let (seq, prev) = last.map_or((0, None), |(seq, id)| (seq, Some(id)));
        out.push(craft(me, seq, prev, NOW - 1_000 + seq, kind, body));
    }
    out
}

fn stranger(n: u8) -> Me {
    Me::for_tests([n; 16])
}

fn game(now: u64, witnesses: Vec<Key>, title: &str) -> Json {
    let family = popperpad_kernels::get("erdos-straus").expect("a family");
    let cut = family.cut(&family.example()).expect("it can be dealt");
    object! {
        "title" => title, "about" => "", "play" => "sweep",
        "task" => object! {
            "family" => family.name(), "params" => family.example(), "size" => cut.size, "count" => cut.count.min(100),
        },
        "reward" => object! {"unit" => "credits", "rate" => 1_u64, "budget" => 9_u64},
        "clock" => object! {
            "opens" => now + 600, "ask" => 300_u64, "work" => 600_u64, "open" => 60_u64, "rounds" => 9_u64,
        },
        "witnesses" => witnesses,
        "seats" => object! {"lobby" => 4_u64, "bar" => cut.size, "honors" => Vec::<Key>::new()},
    }
}

/// The same object with other values in some places.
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

/// The computer of a host wakes up with a clock that is an hour ahead and is put right a little later. It must not deal
/// the rounds of that hour, and nothing may carry a date from the future.
#[test]
fn a_wrong_clock_writes_nothing() {
    let host = computer();
    host.turn();
    let body = game(NOW, Vec::new(), "A frontier");
    let id = host.engine.host(body).expect("a game").id;
    host.turn();
    let before = host.own().len();
    for ahead in [3_600, 3_601, 3_630] {
        host.at(NOW + 20 + ahead);
        host.engine.tick().expect("a turn");
    }
    assert_eq!(host.own().len(), before, "nothing was written in that hour");
    // Others say something else, so it waits longer, and the page says why.
    host.at(NOW + 20 + 3_720);
    host.engine.heard(Some(3_600));
    host.engine.tick().expect("a turn");
    assert_eq!(host.own().len(), before);
    let home = host.home();
    let clock = home.get("clock_say").and_then(Json::as_str);
    assert!(
        clock.is_some_and(|say| say.contains("60 minutes apart")),
        "{clock:?}"
    );
    // Now it is right again, and somebody confirms it.
    host.at(NOW + 700);
    host.engine.tick().expect("a turn");
    assert_eq!(host.own().len(), before);
    host.at(NOW + 701);
    host.turn();
    assert!(host.home().get("clock_say").is_some_and(Json::is_null));
    let known = host.engine.game(&id).and_then(|known| known.view.clone());
    assert_eq!(known.expect("its own game").game.rounds.len(), 1);
    assert!(host.own().iter().all(|line| line.at <= NOW + 701));
}

/// The computer of a host wakes up and cannot reach the others it knows. It may lack requests that came in time, so it
/// deals nothing for five minutes. After that it goes on, because they may be gone.
#[test]
fn a_host_first_tries_to_hear_the_others() {
    let host = computer();
    let peer = "http://127.0.0.1:9";
    host.engine
        .store
        .add_peer(peer, "hand", NOW)
        .expect("an address");
    host.turn();
    let id = host
        .engine
        .host(game(NOW, Vec::new(), "A frontier"))
        .expect("a game")
        .id;
    host.turn();
    let rounds = || {
        let known = host.engine.game(&id).and_then(|known| known.view.clone());
        known.expect("its own game").game.rounds.len()
    };
    for (after, dealt) in [(0, 0), (70, 0), (150, 0), (230, 0), (299, 0), (301, 1)] {
        host.at(NOW + 800 + after);
        host.engine.tick().expect("a turn");
        assert_eq!(rounds(), dealt, "{after} seconds later");
    }
}

/// A line that was signed with a date from the future is said to be the trouble, not the disk or the network.
#[test]
fn the_page_says_when_the_clock_is_behind() {
    let ana = computer();
    let note = object! {"name" => "Ana", "same" => Vec::<Key>::new()};
    ana.at(NOW + 7_200);
    ana.engine.say("profile", note, &[], &[]).expect("a line");
    ana.at(NOW);
    let home = ana.home();
    let clock = home.get("clock_say").and_then(Json::as_str);
    assert!(clock.is_some_and(|say| say.contains("120 minutes behind") || say.contains("2 hours behind")), "{clock:?}");
}

impl Computer {
    fn page(&self, path: &str) -> Json {
        let desk = LocalDesk::new(self.engine.clone(), false);
        desk.get(path, &[])
            .unwrap_or_else(|refuse| panic!("{path}: {}", refuse.say))
    }

    fn home(&self) -> Json {
        self.page("/api/home")
    }
}

fn rows<'a>(page: &'a Json, name: &str) -> &'a [Json] {
    page.get(name).and_then(Json::as_array).expect("a list")
}

/// One stranger announces hundreds of games, and asks for help hundreds of times. A friend does each once. The friend
/// stays in sight, the stranger gets a few places, and the page says that there is more.
#[test]
fn one_stranger_cannot_fill_the_lists() {
    let ana = computer();
    let (eve, ben) = (stranger(1), stranger(2));
    let me = ana.engine.me();
    let games = (0..300).map(|n| ("game", game(NOW, Vec::new(), &format!("spam {n}"))));
    let requests = (0..300).map(|n| ("order", request(me, eve.id, &format!("spam {n}"))));
    ana.take(&chain(&eve, games.chain(requests)));
    let ours = [
        ("game", game(NOW, Vec::new(), "A real one")),
        ("order", request(me, ben.id, "Please")),
    ];
    ana.take(&chain(&ben, ours));
    ana.engine
        .store
        .know(&[ben.id], "contact", NOW)
        .expect("a store");
    ana.turn();
    let page = ana.page("/api/games");
    let titles: Vec<_> = rows(&page, "games")
        .iter()
        .map(|game| game.get("title").and_then(Json::as_str))
        .collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    assert!(titles.contains(&Some("A real one")));
    assert_eq!(page.get("hidden").and_then(Json::as_u64), Some(297));
    let page = ana.page("/api/swaps");
    assert_eq!(rows(&page, "orders").len(), 4);
    assert_eq!(page.get("hidden").and_then(Json::as_u64), Some(297));
    // The card on Home goes to the friend, although the stranger asked later.
    let home = ana.home();
    let next = home.get("next").expect("a card");
    let order = ana
        .engine
        .book()
        .deals
        .values()
        .find(|deal| deal.order.author == ben.id)
        .map(|deal| deal.order.id.to_string());
    assert_eq!(next.get("id").and_then(Json::as_str), order.as_deref());
}

/// Seventy strangers with one game and one request each. The lists end somewhere all the same.
#[test]
fn a_crowd_cannot_fill_the_lists_either() {
    let ana = computer();
    let me = ana.engine.me();
    for n in 1..=70 {
        let who = stranger(n);
        let lines = [
            ("game", game(NOW, Vec::new(), "Mine")),
            ("order", request(me, who.id, "Please")),
        ];
        assert_eq!(ana.take(&chain(&who, lines)), 2);
    }
    ana.turn();
    for (path, name, shown) in [("/api/games", "games", 60), ("/api/swaps", "orders", 50)] {
        let page = ana.page(path);
        assert_eq!(rows(&page, name).len(), shown, "{name}");
        let hidden = page.get("hidden").and_then(Json::as_u64);
        assert_eq!(hidden, Some(70 - shown as u64), "{name}");
    }
}

/// Whoever is named in a game that the owner only looked at keeps a place no longer than the game is followed.
#[test]
fn a_look_gives_nobody_a_lasting_place() {
    let ana = computer();
    let eve = stranger(1);
    let friends = vec![stranger(3).id, stranger(4).id, stranger(5).id];
    let mut witnesses = friends;
    witnesses.sort_unstable();
    let lines = chain(&eve, [("game", game(NOW, witnesses, "Look at me"))]);
    ana.take(&lines);
    ana.turn();
    let guests = || {
        ana.engine
            .store
            .known(Some("guest"))
            .expect("a store")
            .len()
    };
    assert_eq!(guests(), 0);
    ana.page(&format!("/api/games/{}", lines[0].id));
    ana.turn();
    assert_eq!(guests(), 4, "the host and the witnesses");
    assert!(ana
        .engine
        .store
        .known(Some("host"))
        .expect("a store")
        .is_empty());
    ana.at(NOW + 8 * 86_400);
    ana.turn();
    ana.turn();
    assert_eq!(guests(), 0);
}

/// Ana asks anybody. A stranger's answer that holds is thanked for by itself. From then on it stays, whoever leaves.
#[test]
fn an_answer_that_helped_is_thanked_for_and_kept() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let mut body = request(me, me, "Anybody?");
    if let Json::Object(map) = &mut body {
        map.insert("to".to_owned(), Json::Null);
        map.insert("issuer".to_owned(), Json::Null);
        map.insert("price".to_owned(), 0_u64.into());
    }
    let order = ana.engine.ask(body, &[]).expect("a request");
    let deal = |ana: &Computer| ana.engine.book().deals[&order].clone();
    // The shortest ruler with seven marks.
    let ruler: Vec<u64> = vec![0, 1, 4, 10, 18, 23, 25];
    let raw = popperpad_kernels::write_answer(&ruler.into()).expect("an answer");
    let ben = stranger(2);
    let help = object! {"order" => order, "answer" => Ref::of(&raw), "window" => Json::Null};
    let lines = chain(&ben, [("deliver", help)]);
    ana.take(&lines);
    ana.turn();
    ana.engine
        .store
        .put_blob(&Ref::of(&raw), &raw, NOW)
        .expect("a store");
    ana.turn();
    ana.turn();
    assert_eq!(
        (deal(&ana).state, deal(&ana).thanked),
        (State::Done, Some(lines[0].id))
    );
    let thanks = ana
        .own()
        .into_iter()
        .filter(|line| line.kind == "thanks")
        .count();
    assert_eq!(thanks, 1, "once is enough");
    ana.engine.store.release(&[Ref::of(&raw)]).expect("a store");
    assert!(
        ana.engine.store.has_blob(&Ref::of(&raw)).expect("a store"),
        "her own line names it now"
    );
}

/// Somebody can forge the first signature. They reach Ben before Ana does and fill all the room for contradictions in
/// her name. Ben only believes what the second signature covers, and reads her real diary all the same.
#[test]
fn a_forger_cannot_freeze_a_diary() {
    let (ana, ben) = (computer(), computer());
    ana.turn();
    let forger = ana.engine.store.me();
    let mut forged = Vec::new();
    for n in 0..60_u64 {
        let text = format!("{n}{}", "x".repeat(6_000));
        forged.push(craft(
            forger,
            0,
            None,
            NOW - 5_000 + n,
            "note",
            object! {"text" => text},
        ));
    }
    // One of them would be a debt.
    let debt = request(ben.engine.me(), ana.engine.me(), "Forged");
    forged.push(craft(forger, 0, None, NOW - 100, "order", debt));
    ben.turn();
    ben.engine.be_strict(true).expect("a store");
    ben.take(&forged[60..]);
    ben.take(&forged[..60]);
    let real = ana
        .engine
        .ask(request(ben.engine.me(), ana.engine.me(), "Real"), &[]);
    let real = real.expect("a request");
    ana.engine.be_strict(true).expect("a store");
    ana.turn();
    ana.engine.cover().expect("a second signature");
    let own = ana.own();
    assert!(own.len() >= 2 && own.last().is_some_and(|line| line.kind == "bind"));
    assert_eq!(ben.take(&own), own.len(), "all of it finds room");
    ben.turn();
    let book = ben.engine.book();
    let known: Vec<Ref> = book.deals.keys().copied().collect();
    assert_eq!(known, [real], "the real request and not the forged one");
}

/// Two made-up keys owe each other one promise and open fifty circles about it, and each names Ana as the one who closes
/// it. She has nothing to do with them, so her computer signs nothing and gives them no lasting place.
#[test]
fn strangers_cannot_make_somebody_sign() {
    let ana = computer();
    ana.turn();
    let (one, two, me) = (stranger(1), stranger(2), ana.engine.me());
    let give = |from: &Me, to: &Me| {
        (
            "give",
            object! {"to" => to.id, "issuer" => from.id, "amount" => 1_u64, "text" => ""},
        )
    };
    let edge = |from: &Me, to: &Me| {
        Json::Array(vec![
            from.id.into(),
            to.id.into(),
            from.id.into(),
            1_u64.into(),
        ])
    };
    let circle = |n: u64| {
        let edges = vec![edge(&one, &two), edge(&two, &one)];
        (
            "circle",
            object! {"edges" => edges, "closer" => me, "until" => NOW + 1_000 + n},
        )
    };
    let first = chain(
        &one,
        (0..50).map(|_| give(&one, &two)).chain((0..50).map(circle)),
    );
    let agreed = first[50..]
        .iter()
        .map(|line| ("circle", object! {"agree" => line.id}));
    let second = chain(&two, (0..50).map(|_| give(&two, &one)).chain(agreed));
    let before = ana.own().len();
    assert_eq!(ana.take(&first) + ana.take(&second), 200);
    ana.turn();
    assert_eq!(ana.engine.book().circles.len(), 50, "she can read them");
    assert_eq!(ana.own().len(), before);
    assert!(!ana
        .engine
        .store
        .known(None)
        .expect("a store")
        .contains(&one.id));
}

/// Sixty offers of one stranger do not hide the five of the owner.
#[test]
fn an_offer_stays_in_sight() {
    let ana = computer();
    let offer = |n: u64| {
        let body = object! {
            "what" => "time", "text" => format!("spam {n}"), "units" => 1_u64, "until" => NOW + 86_400 * 365,
        };
        ("offer", body)
    };
    ana.take(&chain(&stranger(1), (0..60).map(offer)));
    ana.turn();
    let desk = LocalDesk::new(ana.engine.clone(), false);
    for n in 0..5 {
        let mine = object! {
            "what" => "time", "text" => format!("mine {n}"), "units" => 5_u64, "until" => NOW + 86_400,
        };
        desk.post("/api/swaps/offer", &mine)
            .unwrap_or_else(|refuse| panic!("{}", refuse.say));
    }
    ana.turn();
    let page = ana.page("/api/swaps");
    let shown = rows(&page, "offers")
        .iter()
        .filter_map(|row| row.get("text").and_then(Json::as_str));
    let (mine, others): (Vec<_>, Vec<_>) = shown.partition(|text| text.starts_with("mine"));
    assert_eq!(mine.len(), 5);
    assert_eq!(others.len(), 3, "one stranger fills no list");
}

/// The owner opens the page of a problem once. Forty people whom it names then write as much as they like. That takes no
/// room from a friend.
#[test]
fn people_named_in_a_game_crowd_out_no_friend() {
    let folder = tempfile::tempdir().expect("a folder");
    let limits = Limits {
        disk: 8 << 20,
        ..Limits::default()
    };
    let store = open_home_with(&folder.path().join("home"), limits).expect("a home");
    let store = Arc::new(store);
    let crew = Crew::new(&store).expect("a crew");
    let engine = Engine::new(store, Clock::of(|| NOW), crew).expect("an engine");
    let ana = Computer {
        engine: Arc::new(engine),
        clock: Arc::default(),
        _folder: folder,
    };
    let friend = stranger(200);
    ana.engine
        .store
        .know(&[friend.id], "contact", NOW)
        .expect("a store");
    let crowd: Vec<Me> = (1..=41).map(stranger).collect();
    let mut keys: Vec<Key> = crowd[1..].iter().map(|me| me.id).collect();
    keys.sort_unstable();
    let mut body = game(NOW, keys[..8].to_vec(), "Look at me");
    if let Json::Object(map) = &mut body {
        let seats = object! {"lobby" => 4_u64, "bar" => 100_u64, "honors" => keys[8..].to_vec()};
        map.insert("seats".to_owned(), seats);
    }
    let first = chain(&crowd[0], [("game", body)]);
    ana.take(&first);
    ana.turn();
    ana.page(&format!("/api/games/{}", first[0].id));
    let long = |text: usize| {
        let body = object! {"what" => "x", "text" => "y".repeat(text), "units" => 1_u64, "until" => NOW + 9};
        ("offer", body)
    };
    let mut taken = 0;
    for me in &crowd[1..] {
        taken += ana.take(&chain(me, (0..70).map(|_| long(2_000))));
    }
    assert!(taken < 40 * 70, "there is no room for all of it");
    assert_eq!(ana.take(&chain(&friend, (0..3).map(|_| long(1_900)))), 3);
}

fn friends(one: &Computer, who: &[Key]) {
    let store = &one.engine.store;
    store.know(who, "contact", NOW).expect("a store");
}

/// The clock of a running computer is wrong for a few seconds, or it starts with a wrong one. The second signature and
/// everything else that is written without a click waits until the time is sure.
#[test]
fn nothing_is_signed_by_itself_with_a_wrong_clock() {
    let folder = tempfile::tempdir().expect("a folder");
    let clock = Arc::new(AtomicU64::new(NOW));
    let tell = clock.clone();
    let pace = Pace {
        clock: Clock::of(move || tell.load(Ordering::SeqCst)),
        quiet: Duration::from_millis(100),
        turn: Duration::from_millis(20),
    };
    let node = Node::start(&folder.path().join("home"), pace, None).expect("a node");
    let profile = object! {"name" => "Ana", "same" => Vec::<Key>::new()};
    let engine = &node.engine;
    engine.say("profile", profile, &[], &[]).expect("a line");
    std::thread::sleep(Duration::from_millis(300));
    clock.store(NOW + 400 * 86_400, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(800));
    clock.store(NOW + 60, Ordering::SeqCst);
    let lines = engine.store.feed(&engine.me(), 0, 100).expect("a store");
    assert!(lines.iter().all(|line| line.at <= NOW + 60));

    let ana = computer();
    let profile = object! {"name" => "Ana", "same" => Vec::<Key>::new()};
    ana.engine
        .say("profile", profile, &[], &[])
        .expect("a line");
    ana.at(NOW + 400 * 86_400);
    ana.engine.tick().expect("a turn");
    ana.engine.cover().expect("nothing to do yet");
    assert_eq!(ana.own().len(), 1);
    ana.engine.heard(Some(0));
    ana.engine.cover().expect("a second signature");
    assert_eq!(ana.own().len(), 2, "a year later it is time");
}

/// An answer to an open request arrives while the clock is wrong. Thanks are signed when it is right again.
#[test]
fn thanks_wait_for_the_right_time() {
    let ana = computer();
    ana.turn();
    let me = ana.engine.me();
    let body = with(
        request(me, me, "Anybody?"),
        object! {"to" => Json::Null, "issuer" => Json::Null, "price" => 0_u64},
    );
    let order = ana.engine.ask(body, &[]).expect("a request");
    let ruler: Vec<u64> = vec![0, 1, 4, 10, 18, 23, 25];
    let raw = popperpad_kernels::write_answer(&ruler.into()).expect("an answer");
    let name = Ref::of(&raw);
    let help = object! {"order" => order, "answer" => name, "window" => Json::Null};
    ana.take(&chain(&stranger(2), [("deliver", help)]));
    ana.turn();
    ana.at(NOW + 30 * 86_400);
    ana.engine.heard(Some(30 * 86_400));
    let put = ana.engine.store.put_blob(&name, &raw, NOW);
    assert!(put.expect("a store"));
    ana.engine.tick().expect("a turn");
    ana.engine.tick().expect("a turn");
    let thanks = || {
        let own = ana.own();
        let thanks = own.iter().filter(|line| line.kind == "thanks");
        thanks.map(|line| line.at).collect::<Vec<_>>()
    };
    assert_eq!(thanks(), []);
    ana.at(NOW + 60);
    ana.engine.tick().expect("a turn");
    ana.turn();
    assert_eq!(thanks(), [NOW + 60]);
}

/// The clock was wrong and somebody else said so. It is put right, and then nobody can be reached for days. The page
/// does not go on about it.
#[test]
fn the_note_about_the_clock_goes_away() {
    let ana = computer();
    ana.turn();
    ana.at(NOW + 7_200);
    ana.engine.tick().expect("a turn");
    ana.engine.heard(Some(7_200));
    assert!(ana.engine.clock_trouble().is_some());
    ana.at(NOW + 60);
    ana.engine.tick().expect("a turn");
    assert_eq!(ana.engine.clock_trouble(), None);
}

/// An exchange begins, the clock jumps, and the exchange ends. What the other clock said was about the time before.
#[test]
fn an_old_exchange_does_not_confirm_a_new_clock() {
    let host = computer();
    host.turn();
    let body = game(NOW, Vec::new(), "A frontier");
    host.engine.host(body).expect("a game");
    host.turn();
    let before = host.own().len();
    host.at(NOW + 3_600);
    host.engine.tick().expect("a turn");
    host.engine.met(Some(0), Some(NOW)); // it began when both clocks said the same
    host.at(NOW + 3_601);
    host.engine.tick().expect("a turn");
    assert_eq!(host.own().len(), before);
    host.engine.met(Some(1), Some(NOW + 3_600)); // and this one is new
    host.at(NOW + 3_602);
    host.engine.tick().expect("a turn");
    assert!(host.own().len() > before);
}

fn texts(page: &Json, list: &str) -> Vec<String> {
    let texts = rows(page, list).iter();
    let texts = texts.filter_map(|row| row.get("text").and_then(Json::as_str));
    texts.map(str::to_owned).collect()
}

/// Seventeen keys put up three offers each, and one stranger asks anybody a thousand times. What a friend offers and asks
/// stays in sight, and the page says how much it leaves out.
#[test]
fn strangers_push_no_friend_out_of_sight() {
    let ana = computer();
    let (eve, ben) = (stranger(1), stranger(200));
    friends(&ana, &[ben.id]);
    let offer = |text: String| {
        let until = NOW + 86_400 * 365;
        let body = object! {"what" => "time", "text" => text, "units" => 1_u64, "until" => until};
        ("offer", body)
    };
    let open = |text: String| {
        let none = object! {"to" => Json::Null, "issuer" => Json::Null, "price" => 0_u64};
        ("order", with(request(ben.id, ben.id, &text), none))
    };
    ana.take(&chain(
        &ben,
        [offer("Ben helps".into()), open("Ben asks".into())],
    ));
    for n in 1..=17 {
        let mine = (0..3).map(|i| offer(format!("spam {n} {i}")));
        ana.take(&chain(&stranger(100 + n), mine));
    }
    ana.take(&chain(&eve, (0..1_000).map(|n| open(format!("spam {n}")))));
    ana.turn();
    let page = ana.page("/api/swaps");
    let number = |name: &str| page.get(name).and_then(Json::as_u64);
    assert!(texts(&page, "offers").contains(&"Ben helps".to_owned()));
    assert_eq!(number("hidden_offers"), Some(1));
    assert!(texts(&page, "orders").contains(&"Ben asks".to_owned()));
    assert_eq!(number("hidden"), Some(997));
}

/// The card on Home suggests the problem of a friend, not one of the two hundred that a stranger posted.
#[test]
fn the_card_suggests_a_problem_of_a_friend() {
    for turn in 0..4 {
        let ana = computer();
        let (eve, ben) = (stranger(1 + turn), stranger(100));
        friends(&ana, &[ben.id]);
        ana.take(&chain(&ben, [("game", game(NOW, Vec::new(), "Ben's"))]));
        let spam = (0..200).map(|n| ("game", game(NOW, Vec::new(), &format!("spam {n}"))));
        ana.take(&chain(&eve, spam));
        let solved = ana.engine.store.set_setting("by-hand", Some("{\"x\":1}"));
        solved.expect("a store");
        ana.turn();
        let home = ana.home();
        let title = home
            .get("next")
            .and_then(|card| card.get("title")?.as_str());
        assert_eq!(title, Some("Ben's"));
    }
}

/// How long one patch takes is said for all of them, not for the first one.
#[test]
fn the_page_says_how_long_a_patch_usually_takes() {
    let family = popperpad_kernels::get("covering-library").expect("a family");
    let cells = vec![
        vec![2_u64, 5, 3, 13],
        vec![5, 20, 3, 640],
        vec![4, 40, 3, 109],
    ];
    let params = object! {"cells" => cells};
    let ana = computer();
    let task = object! {"family" => "covering-library", "params" => params.clone(), "size" => 1_u64, "count" => 3_u64};
    let seats = object! {"lobby" => 4_u64, "bar" => 3_u64, "honors" => Vec::<Key>::new()};
    let body = with(
        game(NOW, Vec::new(), "Lists"),
        object! {"task" => task, "seats" => seats},
    );
    let lines = chain(&stranger(3), [("game", body)]);
    ana.take(&lines);
    ana.turn();
    let page = ana.page(&format!("/api/games/{}", lines[0].id));
    let said = page.get("pay").and_then(|pay| pay.get("seconds")?.as_u64());
    let sum: u64 = (0..3).map(|n| family.estimate(&params, Some(n))).sum();
    assert_eq!(said, Some(sum.div_ceil(3)));
}

/// The page of a deal that names lines nobody has seen.
fn deal(game: Ref, who: Key, lines: &[Ref]) -> Vec<u8> {
    let ask = |line: &Ref| Json::Array(vec![who.into(), 1_u64.into(), (*line).into()]);
    let nothing = || Json::Array(Vec::new());
    let page = object! {
        "game" => game, "round" => 0_u64, "asks" => Json::Array(lines.iter().map(ask).collect()),
        "seats" => nothing(), "dealt" => nothing(), "upto" => nothing(), "invites" => nothing(),
        "elsewhere" => nothing(),
    };
    popperpad_commons::value::encode(&page).expect("a page")
}

/// A host names one large file of copies again and again, and its page rests on a line that does not exist. Each file is
/// read once, so later turns cost nothing.
#[test]
fn copies_are_read_once() {
    let ana = computer();
    let (host, other) = (stranger(1), stranger(3));
    let start = game(NOW - 5_000, Vec::new(), "Look at me");
    let first = craft(&host, 0, None, NOW - 5_000, "game", start);
    let page = deal(first.id, stranger(2).id, &[Ref([9; 32])]);
    let mut raw = Vec::new();
    for n in 1..5_000 {
        let line = craft(
            &other,
            n,
            Some(Ref([1; 32])),
            NOW - 4_000,
            "note",
            object! {},
        );
        if raw.len() + line.raw.len() > 1 << 20 {
            break;
        }
        raw.extend_from_slice(&line.raw);
    }
    let name = Ref::of(&raw);
    let said = object! {"game" => first.id, "round" => 0_u64, "page" => Ref::of(&page)};
    let copies = object! {"game" => first.id, "copies" => name};
    let mut lines = vec![first.clone()];
    for n in 0..81 {
        let (kind, body) = match n {
            0 => ("deal", said.clone()),
            _ => ("copies", copies.clone()),
        };
        let last = lines.last().expect("a line").clone();
        lines.push(craft(
            &host,
            last.seq + 1,
            Some(last.id),
            NOW - 3_000,
            kind,
            body,
        ));
    }
    ana.take(&lines);
    ana.turn();
    ana.page(&format!("/api/games/{}", first.id));
    for data in [&page, &raw] {
        let put = ana.engine.store.put_blob(&Ref::of(data), data, NOW);
        assert!(put.expect("a store"));
    }
    let timed = || {
        let began = Instant::now();
        ana.turn();
        began.elapsed()
    };
    let once = timed();
    let ask = object! {"game" => first.id, "round" => 0_u64, "units" => 1_u64};
    ana.take(&chain(&stranger(9), [("ask", ask)]));
    let again = timed();
    assert!(4 * again < once, "{once:?} and then {again:?}");
}

/// One stranger has hundreds of worthless second signatures. Whoever asks for the second signature looks at each once.
#[test]
fn worthless_signatures_cost_a_strict_reader_little() {
    let ana = computer();
    ana.engine.be_strict(true).expect("a store");
    ana.turn();
    let eve = stranger(4);
    let give =
        object! {"to" => stranger(6).id, "issuer" => eve.id, "amount" => 1_u64, "text" => ""};
    let gives = (0..800).map(|_| ("give", give.clone()));
    let binds = (0..800).map(|_| ("bind", object! {"sig" => "x"}));
    let lines = chain(&eve, gives.chain(binds));
    assert_eq!(ana.take(&lines), 1_600);
    let began = Instant::now();
    for n in 0..20 {
        let last = lines.last().expect("a line");
        let more = craft(
            &eve,
            last.seq + 1,
            Some(last.id),
            NOW - n,
            "bind",
            object! {"sig" => "x"},
        );
        if n == 0 {
            ana.take(&[more]);
        }
        ana.turn();
        let _ = ana.engine.book();
    }
    // It was more than a minute for each turn.
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// The owner looked at a stranger's problem. A line of somebody who plays there is on the disk because of that, and it
/// still is after a restart, when the space for strangers is full.
#[test]
fn a_restart_forgets_nobody_who_plays() {
    let (host, player) = (stranger(1), stranger(3));
    let wit = stranger(2);
    let folder = tempfile::tempdir().expect("a folder");
    let limits = Limits {
        disk: 8 << 20,
        ..Limits::default()
    };
    let open = || {
        let store = open_home_with(&folder.path().join("home"), limits).expect("a home");
        let store = Arc::new(store);
        let crew = Crew::new(&store).expect("a crew");
        let engine = Engine::new(store, Clock::of(|| NOW), crew).expect("an engine");
        let turn = |engine: &Engine| {
            engine.heard(Some(0));
            engine.tick().expect("a turn");
        };
        turn(&engine);
        engine
    };
    let ana = open();
    let first = craft(
        &host,
        0,
        None,
        NOW - 1_000,
        "game",
        game(NOW - 1_000, vec![wit.id], "Look"),
    );
    let ask = object! {"game" => first.id, "round" => 0_u64, "units" => 1_u64};
    let ask = craft(&player, 0, None, NOW - 450, "ask", ask);
    let stamp = object! {"game" => first.id, "seen" => vec![ask.id]};
    let stamp = craft(&wit, 0, None, NOW - 440, "stamp", stamp);
    let take = |engine: &Engine, lines: &[Entry]| {
        let taken = engine
            .store
            .take(lines.iter().map(|line| &line.raw[..]), NOW);
        taken.expect("a store").added.len()
    };
    assert_eq!(take(&ana, &[first.clone(), ask.clone(), stamp]), 3);
    ana.tick().expect("a turn");
    let desk = LocalDesk::new(Arc::new(ana), false);
    let path = format!("/api/games/{}", first.id);
    assert!(desk.get(&path, &[]).is_ok());
    let guests = |engine: &Engine| engine.store.known(Some("guest")).expect("a store").len();
    drop(desk);
    let ana = open();
    ana.tick().expect("a turn");
    assert_eq!(guests(&ana), 3);
    let crowd = |n: u32| {
        let mut seed = [9; 16];
        seed[..4].copy_from_slice(&n.to_be_bytes());
        Me::for_tests(seed)
    };
    for n in 0..150 {
        let text = |_| ("note", object! {"text" => "x".repeat(14_000)});
        take(&ana, &chain(&crowd(n), (0..3).map(text)));
    }
    assert!(ana.store.entry(&ask.id).expect("a store").is_some());
}
