//! What a command can ask for, with or without the page.
//!
//! Only one program at a time may write for a person. When PopperPad is open already, a command hands its wish over the
//! counter: it puts it into the private part of the store, which only the owner of the folder can write to, and the open
//! program does it and leaves an answer. So an agent in a terminal can work next to the page of its owner.

use crate::crew::published;
use crate::desk::{with, LocalDesk};
use crate::engine::{Engine, View};
use crate::events::broke;
use crate::people;
use crate::say::{Desk, Refuse};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::terms::Play;
use popperpad_commons::value::encode;
use popperpad_commons::{object, Error, Json, Result};
use popperpad_core::json::{dumps, loads_utf8, Layout};
use popperpad_kernels::{proof, templates};
use popperpad_net::{file, invite, Store};
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const ASKED: &str = "asked";
const TOLD: &str = "told";
/// How often the open program looks at the counter.
const LOOK: Duration = Duration::from_millis(250);
/// An exchange with a slow relay takes this long, and nothing else comes near.
const PATIENCE: Duration = Duration::from_secs(60);
fn plain(refuse: Refuse) -> Error {
    Error::value(refuse.say)
}

/// Do what a command asks for. `what` is one of the words below, or a path of the page.
pub fn perform(desk: &LocalDesk, what: &str, body: &Json) -> Result<Json> {
    let engine = &desk.engine;
    let text = |name: &str| {
        let value = body.get(name).and_then(Json::as_str);
        value.ok_or_else(|| Error::value(format!("{name} is missing")))
    };
    let game = || Ref::parse(text("game")?);
    match what {
        "get" => desk.get(text("path")?, &[]).map_err(plain),
        "post" => {
            let sent = body.get("body").cloned().unwrap_or(Json::Null);
            desk.post(text("path")?, &sent).map_err(plain)
        }
        "show" => {
            let view = read(engine, &game()?)?;
            let path = format!("/api/games/{}", game()?);
            let page = desk.get(&path, &[]).map_err(plain)?;
            let terms = task(engine, &game()?)?;
            let family = terms.get("task").and_then(|task| task.get("family"));
            let form = form_of(family.and_then(Json::as_str).unwrap_or_default());
            let best = published(engine, &view);
            let settings = terms.get("task").and_then(|task| task.get("params"));
            // The goals of a proof as text in which only the proofs are missing.
            let goals = settings.and_then(|settings| proof::to_mm(settings, None).ok());
            Ok(object! {
                "page" => page, "terms" => terms.clone(), "answer_form" => form, "best_answer" => best,
                "start_from" => goals,
            })
        }
        "check" => Ok(verdict(engine, &*read(engine, &game()?)?)),
        "payouts" => payouts(engine, &*read(engine, &game()?)?),
        "join" => {
            let patches = body.get("patches").and_then(Json::as_u64).unwrap_or(1);
            engine.join(&game()?, patches)?;
            Ok(object! {"joined" => game()?, "patches" => patches})
        }
        "leave" => {
            engine.leave(&game()?)?;
            Ok(object! {"left" => game()?})
        }
        "try" | "enter" => {
            read(engine, &game()?)?;
            let path = format!("/api/games/{}/{what}", game()?);
            let answer = body.get("answer").cloned().unwrap_or(Json::Null);
            desk.post(&path, &answer).map_err(plain)
        }
        "watch" => {
            let yes = body.get("yes").and_then(Json::as_bool).unwrap_or(true);
            engine.watch(&game()?, yes)?;
            Ok(object! {"game" => game()?, "keeps_time" => yes})
        }
        "host" => host(desk, body),
        "invite" => Ok(object! {"link" => invite::make(&engine.store, engine.now())?}),
        "accept" => {
            let link = object! {"link" => text("link")?};
            desk.post("/api/people/accept", &link).map_err(plain)
        }
        "connect" => {
            engine
                .store
                .add_peer(text("address")?, "hand", engine.now())?;
            Ok(object! {"relay" => text("address")?})
        }
        "sync" => {
            let line = popperpad_net::sync::Sync::new(engine.store.clone());
            let report = line.once(engine.now())?;
            Ok(
                object! {"answered" => report.answered, "lines" => report.added, "files" => report.blobs},
            )
        }
        "import" => {
            let taken = file::import_file(&engine.store, Path::new(text("file")?), engine.now())?;
            Ok(object! {"lines" => taken.lines, "files" => taken.blobs, "refused" => taken.refused})
        }
        _ => Err(Error::value(format!("nobody here knows how to {what}"))),
    }
}

/// Post a ready-made problem by its name, or a whole body.
fn host(desk: &LocalDesk, body: &Json) -> Result<Json> {
    let engine = &desk.engine;
    let game = match body.get("name").and_then(Json::as_str) {
        Some(name) => {
            let found = templates::all()
                .into_iter()
                .find(|template| template.name == name);
            let template = found.ok_or_else(|| {
                Error::value("there is no ready-made problem and no file with this name")
            })?;
            let named = body.get("witnesses").and_then(Json::as_array);
            let named = match named.filter(|keys| !keys.is_empty()) {
                Some(keys) => keys
                    .iter()
                    .map(|key| Key::parse(key.as_str().unwrap_or_default()))
                    .collect::<Result<_>>()?,
                None => desk.witnesses()?,
            };
            let made = template.body_for(engine.now(), &named, &engine.me());
            let made = made.map(|mut body| {
                // The same places as in a game that is posted from the page.
                if template.play != Play::Sweep {
                    let (honors, bar) = desk.proven();
                    let seats = body.get("seats").cloned().unwrap_or(Json::Null);
                    let seats = with(seats, object! {"honors" => honors, "bar" => bar});
                    body = with(body, object! {"seats" => seats});
                }
                body
            });
            made.map_err(|error| match named.is_empty() {
                true => Error::value(format!(
                    "{}. Invite a friend, or name somebody with --witness",
                    error.message
                )),
                false => error,
            })?
        }
        None => body.get("body").cloned().unwrap_or(Json::Null),
    };
    engine.rehearse(&game)?;
    Ok(object! {"game" => engine.host(game)?.id})
}

/// The longest that a command waits until every answer of a game is checked.
const READING: Duration = Duration::from_secs(300);

/// A game read in full from what is on this computer, with every answer checked.
fn read(engine: &Engine, id: &Ref) -> Result<Arc<View>> {
    if engine.game(id).is_none() {
        engine.tick()?; // its line may have come a moment ago
    }
    engine.follow(id)?;
    let began = Instant::now();
    loop {
        engine.tick()?;
        let view = engine.game(id).and_then(|known| known.view.clone());
        match view {
            Some(view) if !view.partly || began.elapsed() > READING => return Ok(view),
            Some(_) => {}
            None => return Err(Error::value("this game can't be read yet")),
        }
    }
}

/// How an answer to each kind of problem is written down, for whoever has no page that explains it.
fn form_of(family: &str) -> &'static str {
    match family {
        "golomb" => "[0,1,4,6]: the marks from left to right, beginning with 0",
        "covering-array" | "covering-library" => {
            "[[0,1,2],[1,0,2]]: one list for each test, with the position of every setting counted from 0"
        }
        "labs" | "labs-starts" => "[1,1,1,-1,1]: the whole row, 1 for plus and -1 for minus",
        "constant-weight-code" => {
            "[[0,3,5],[1,2,4]]: one list for each word, with the places of its ones counted from 0"
        }
        "magma" => {
            "[[0,0],[1,1]]: a table on which the first law holds and the second fails, row a and column b hold a times b"
        }
        "matmul" => "[[U,V,W]]: one entry for each product, where U, V and W are lists of numbers",
        "colouring" => "[0,1,0]: the colour of every point in order, counted from 0",
        "sorting-network" => "[[0,1],[2,3]]: the pairs that are compared, in order",
        "sat" => {
            "{\"assignment\":[1,-2,3]} if all rules can hold, {\"proof\":\"LRAT text\"} if they cannot"
        }
        "proof" => {
            "start_from with every `$= ? $.` filled in by a Metamath proof, and with lemmas of your own if you like"
        }
        "pocket" => {
            "whatever the host's program accepts: see the settings. For a level field, a program in Pocket (docs/pocket.md)"
        }
        _ => "JSON with whole numbers: hand in a draft with --check, and the check says what is wrong",
    }
}

/// What an answer has to satisfy, in the exact words of the rules.
fn task(engine: &Engine, id: &Ref) -> Result<Json> {
    let entry = engine.store.entry(id)?;
    let body = entry.ok_or_else(|| Error::value("we do not know this problem yet"))?;
    Ok(body.body.clone())
}

fn verdict(engine: &Engine, view: &View) -> Json {
    let name = |who| people::name(&engine.store, who);
    let owed = view
        .game
        .owed
        .iter()
        .map(|(who, amount)| object! {"who" => *who, "name" => name(who), "amount" => *amount});
    let faults = view.game.faults.iter().map(|fault| {
        object! {
            "who" => fault.who, "name" => name(&fault.who), "what" => broke(fault.what), "round" => fault.round,
            "lines" => fault.lines.clone(), "ends_the_game" => fault.what.stops(),
        }
    });
    object! {
        "game" => view.facts.terms.id, "title" => view.facts.terms.title.as_str(), "unit" => view.facts.terms.unit.as_str(),
        "rounds_settled" => view.game.rounds.iter().filter(|round| round.settle.is_some()).count(),
        "owed" => owed.collect::<Vec<_>>(), "faults" => faults.collect::<Vec<_>>(), "stopped" => view.game.halted,
        "complete" => view.whole(),
    }
}

/// What a host pays outside PopperPad, with the lines that prove each amount.
fn payouts(engine: &Engine, view: &View) -> Result<Json> {
    if !view.whole() {
        return Err(Error::value(
            "some answers of this game are not here yet, so nobody can say what is owed. Exchange lines first",
        ));
    }
    let settles: Vec<Ref> = view.facts.host.values().map(|said| said.mark.id).collect();
    let paid = view
        .game
        .owed
        .iter()
        .map(|(who, amount)| object! {"to" => *who, "amount" => *amount});
    let body = object! {
        "schema" => "popperpad/commons/payouts/1", "game" => view.facts.terms.id, "host" => view.facts.terms.host,
        "unit" => view.facts.terms.unit.as_str(), "paid" => paid.collect::<Vec<_>>(), "pages" => settles,
        "stopped" => view.game.halted, "complete" => view.whole(), "read_by" => engine.me(),
    };
    let raw = encode(&body).expect("whole numbers and texts");
    let me = engine.store.me();
    Ok(object! {"sheet" => body, "keys" => me.keys, "signature" => hex::encode(me.sign(&raw))})
}

// --- handing it over ------------------------------------------------------------------------------------------------

/// Serve the counter for as long as the desk is there.
pub fn open(desk: &Arc<LocalDesk>) -> Result<()> {
    let store = &desk.engine.store;
    for kind in [ASKED, TOLD] {
        for (name, _) in store.privates(kind)? {
            store.drop_private(kind, &name)?; // from a command that nobody waits for any more
        }
    }
    let desk = Arc::downgrade(desk);
    std::thread::spawn(move || serve(&desk));
    Ok(())
}

fn serve(desk: &Weak<LocalDesk>) {
    while let Some(desk) = desk.upgrade() {
        if let Err(error) = answer_all(&desk) {
            desk.engine.trouble(&error);
        }
        drop(desk);
        std::thread::sleep(LOOK);
    }
}

fn answer_all(desk: &LocalDesk) -> Result<()> {
    let store = &desk.engine.store;
    for (name, raw) in store.privates(ASKED)? {
        // Taken off first: whatever happens now, nothing is ever done twice.
        if !store.drop_private(ASKED, &name)? {
            continue;
        }
        let done = loads_utf8(&raw).and_then(|wish| {
            let what = wish.get("what").and_then(Json::as_str).unwrap_or_default();
            perform(desk, what, wish.get("body").unwrap_or(&Json::Null))
        });
        let told = match done {
            Ok(said) => object! {"said" => said},
            Err(error) => object! {"error" => error.message},
        };
        store.keep_private(TOLD, &name, &pack(&told)?)?;
        desk.engine.ring();
    }
    Ok(())
}

/// Both sides are the same person, so this needs no strict form.
fn pack(value: &Json) -> Result<Vec<u8>> {
    dumps(value, Layout::Canonical).map(String::into_bytes)
}

/// Ask the program that is open with this folder, and wait for what it says.
pub fn ask(store: &Store, what: &str, body: &Json) -> Result<Json> {
    let mut name = [0; 16];
    getrandom::fill(&mut name).map_err(|error| Error::new("OSError", error.to_string()))?;
    let name = hex::encode(name);
    let wish = object! {"what" => what, "body" => body.clone()};
    store.keep_private(ASKED, &name, &pack(&wish)?)?;
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        if let Some(raw) = store.private(TOLD, &name)? {
            store.drop_private(TOLD, &name)?;
            let told = loads_utf8(&raw)?;
            if let Some(error) = told.get("error").and_then(Json::as_str) {
                return Err(Error::value(error));
            }
            return Ok(told.get("said").cloned().unwrap_or(Json::Null));
        }
        std::thread::sleep(LOOK / 5);
    }
    store.drop_private(ASKED, &name)?;
    Err(Error::value(
        "PopperPad is open with this folder, but it did not answer. Close it, or try again",
    ))
}
