//! Games and rounds that several tests play.

use super::world::{Setup, World};
use popperpad_commons::pages::First;
use popperpad_commons::rounds::{commitment, window};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{Clock, Play, Terms};
use popperpad_commons::{object, Entry, Json, Ref};
use std::collections::BTreeMap;

pub fn sweep() -> Setup {
    Setup {
        play: Play::Sweep,
        reward: object! {"unit" => "credits", "rate" => 2, "budget" => 6},
        clock: Clock {
            opens: 2_000,
            ask: 20,
            work: 100,
            open: 10,
            rounds: 5,
        },
        size: 3,
        count: 1_000,
        lobby: 1,
        bar: 1,
        honors: Vec::new(),
        witnesses: vec!["wit"],
    }
}

pub fn relay() -> Setup {
    Setup {
        play: Play::Relay,
        reward: object! {"unit" => "credits", "pot" => 1_000, "start" => 0, "target" => 10},
        clock: Clock {
            opens: 2_000,
            ask: 20,
            work: 100,
            open: 30,
            rounds: 4,
        },
        size: 1,
        ..sweep()
    }
}

pub fn field() -> Setup {
    Setup {
        play: Play::Field,
        ..relay()
    }
}

pub fn duel() -> Setup {
    Setup {
        play: Play::Duel,
        reward: object! {"unit" => "credits", "pot" => 1_000, "start" => 0, "target" => 1},
        ..relay()
    }
}

/// Who does what in a round besides playing it well.
#[derive(Debug, Clone, Copy)]
pub struct Cast<'a> {
    pub witnesses: &'a [&'a str],
    /// Players who hand nothing in.
    pub lazy: &'a [&'a str],
    /// Witnesses who do not drop.
    pub silent: &'a [&'a str],
    /// Nobody gets to see the lock in time.
    pub hide_lock: bool,
}

pub const PLAIN: Cast<'static> = Cast {
    witnesses: &["wit"],
    lazy: &[],
    silent: &[],
    hide_lock: false,
};

pub type Wanted<'a> = &'a [(&'a str, u64)];
/// What a player keeps to open a seal: the seal, the answer and the salt.
pub type Sealed = BTreeMap<String, (Ref, Ref, Bytes)>;
pub type Dealt = BTreeMap<String, Vec<u64>>;

// --- dealt games ---------------------------------------------------------------------------------------------------

pub fn ask(world: &mut World, game: &Terms, n: u64, wanted: Wanted<'_>) {
    for (name, units) in wanted {
        world.say(
            name,
            "ask",
            object! {"game" => game.id, "round" => n, "units" => *units},
        );
    }
}

pub fn answer(world: &mut World, game: &Terms, n: u64, name: &str, shard: u64, what: &Json) -> Ref {
    let answer = world.put(what);
    world.say(
        name,
        "result",
        object! {"game" => game.id, "round" => n, "shard" => shard, "answer" => answer},
    )
}

pub fn dealt(world: &World, game: &Terms, n: u64) -> Dealt {
    let First::Deal(page) = world.first(game, n) else {
        panic!("not a deal");
    };
    page.dealt
        .into_iter()
        .map(|(who, shards)| (world.name_of(&who), shards))
        .collect()
}

pub fn deliver(world: &mut World, game: &Terms, n: u64, lazy: &[&str]) -> Dealt {
    let all = dealt(world, game, n);
    for (name, shards) in all
        .iter()
        .filter(|(name, _)| !lazy.contains(&name.as_str()))
    {
        for shard in shards {
            answer(
                world,
                game,
                n,
                name,
                *shard,
                &object! {"shard" => *shard, "score" => game.size},
            );
        }
    }
    all
}

pub fn sweep_round(
    world: &mut World,
    game: &Terms,
    n: u64,
    cast: Cast<'_>,
    wanted: Wanted<'_>,
) -> Dealt {
    let start = window(game, n).start;
    world.now = start - 10;
    ask(world, game, n, wanted);
    world.stamp(game, &["host"]);
    world.stamp(game, cast.witnesses);
    world.now = start;
    world.check_in(game, cast.witnesses);
    assert!(world.host(game, "host").contains(&format!("deal {n}")));
    world.stamp(game, cast.witnesses); // they confirm that the work was shown at once
    world.now += 40;
    let dealt = deliver(world, game, n, cast.lazy);
    world.stamp(game, cast.witnesses);
    dealt
}

pub fn finish(world: &mut World, game: &Terms, n: u64) {
    world.now = world.now.max(window(game, n).due);
    world.check_in(game, &["wit"]);
    world.host(game, "host");
}

// --- sealed games --------------------------------------------------------------------------------------------------

pub fn seal(world: &mut World, game: &Terms, n: u64, scores: Wanted<'_>) -> Sealed {
    let mut out = Sealed::new();
    for (name, score) in scores {
        let (who, answer) = (world.id(name), world.put(&object! {"score" => *score}));
        let salt = [name.len() as u8; 32];
        let commit = commitment(&game.id, n, &who, &answer, &salt);
        let line = world.say(
            name,
            "seal",
            object! {"game" => game.id, "round" => n, "commit" => commit},
        );
        out.insert((*name).to_owned(), (line, answer, salt));
    }
    out
}

pub fn open_all(world: &mut World, game: &Terms, n: u64, sealed: &Sealed) {
    for (name, (line, answer, salt)) in sealed {
        let body = object! {
            "game" => game.id, "round" => n, "seal" => *line, "answer" => *answer, "salt" => hex::encode(salt),
        };
        world.say(name, "open", body);
    }
}

pub fn relay_round(
    world: &mut World,
    game: &Terms,
    n: u64,
    cast: Cast<'_>,
    scores: Wanted<'_>,
) -> Sealed {
    relay_round_with(world, game, n, cast, Sealed::new(), scores)
}

/// `before` holds seals that were already published for this round.
pub fn relay_round_with(
    world: &mut World,
    game: &Terms,
    n: u64,
    cast: Cast<'_>,
    before: Sealed,
    scores: Wanted<'_>,
) -> Sealed {
    let span = window(game, n);
    world.now = span.start + 5;
    let mut sealed = before;
    sealed.extend(seal(world, game, n, scores));
    world.stamp(game, &["host"]);
    world.stamp(game, cast.witnesses);
    world.now = span.close;
    world.check_in(game, cast.witnesses);
    assert!(world.host(game, "host").contains(&format!("lock {n}")));
    world.now += 5;
    if !cast.hide_lock {
        world.stamp(game, cast.witnesses);
    }
    for name in cast
        .witnesses
        .iter()
        .filter(|name| !cast.silent.contains(name))
    {
        world.drop(game, &[name]);
    }
    world.now = span.drop - 1;
    if !cast.hide_lock {
        world.stamp(game, cast.witnesses);
    }
    world.now = span.drop;
    let mut opened = sealed.clone();
    opened.retain(|name, _| !cast.lazy.contains(&name.as_str()));
    open_all(world, game, n, &opened);
    world.stamp(game, cast.witnesses);
    world.now = span.due;
    world.check_in(game, cast.witnesses);
    world.host(game, "host");
    sealed
}

// --- lies ----------------------------------------------------------------------------------------------------------

/// Replace the host's last page of a kind with a changed one, signed by the host like the real thing. What the host
/// said after it is gone.
pub fn lie(world: &mut World, kind: &str, change: impl FnOnce(&mut Json)) -> Ref {
    let line = loop {
        let last = world
            .person("host")
            .feed
            .pop()
            .expect("a page of that kind");
        if last.kind == kind {
            break last;
        }
    };
    let mut page = world.page_of(&line);
    change(&mut page);
    let name = world.put(&page);
    let mut body = line.body.clone();
    set(&mut body, "page", name);
    let now = std::mem::replace(&mut world.now, line.at);
    let told = world.say("host", kind, body);
    world.now = now;
    told
}

pub fn set(value: &mut Json, name: &str, new: impl Into<Json>) {
    let Json::Object(map) = value else {
        panic!("not an object");
    };
    map.insert(name.to_owned(), new.into());
}

/// Pretend that a page rests on an older copy of somebody's feed, which ends with this line.
pub fn rewrite_upto(page: &mut Json, last: &Entry) {
    let rows = page
        .get("upto")
        .and_then(Json::as_array)
        .expect("a page of a host");
    let changed: Vec<Json> = rows
        .iter()
        .map(|row| match row.as_array().expect("a row") {
            [who, ..] if *who == Json::from(last.feed) => {
                Json::Array(vec![who.clone(), last.seq.into(), last.id.into()])
            }
            _ => row.clone(),
        })
        .collect();
    set(page, "upto", changed);
}
