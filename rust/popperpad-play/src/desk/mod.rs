//! What the page sees and what its buttons do. Views are computed from the store on every request and never kept.

mod games;
mod home;
mod library;
pub(crate) mod meet;
mod own;
mod people;
mod post;
mod puzzles;
mod swaps;
mod you;

use crate::engine::{lock, Engine};
use crate::people as faces;
use crate::say::{Desk, Refuse};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::MAX_INT;
use popperpad_commons::{object, Error, Json};
use popperpad_net::relay::Relay;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Answer = Result<Json, Refuse>;

pub struct LocalDesk {
    pub engine: Arc<Engine>,
    puzzles: Mutex<puzzles::Table>,
    /// Everybody with a seat in some game, and the state of the games it was worked out from.
    seated: Mutex<(u64, Arc<BTreeSet<Key>>)>,
    /// This computer as a meeting place, while it is one.
    relay: Mutex<Option<Relay>>,
    /// Said on every page of a practice pond, so that nobody takes its birds for people.
    pub practice: bool,
}

impl From<Error> for Refuse {
    fn from(error: Error) -> Self {
        Self::new("refused", capital(&error.message))
    }
}

impl Refuse {
    #[must_use]
    pub fn new(code: &'static str, say: impl Into<String>) -> Self {
        Self {
            say: say.into(),
            act: None,
            code,
            status: 400,
        }
    }

    #[must_use]
    pub fn act(mut self, act: impl Into<String>) -> Self {
        self.act = Some(act.into());
        self
    }

    #[must_use]
    pub const fn status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }
}

/// An error of the rules as a sentence.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters
        .next()
        .map(|letter| letter.to_uppercase().collect::<String>())
        .unwrap_or_default();
    let end = if text.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{first}{}{end}", letters.as_str())
}

fn unknown() -> Refuse {
    Refuse::new(
        "unknown",
        "We don't know this one yet. It may still be on its way.",
    )
    .act("Try again in a minute")
    .status(404)
}

impl Desk for LocalDesk {
    fn get(&self, path: &str, query: &[(String, String)]) -> Answer {
        let asked = |name: &str| {
            query
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let parts: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
        match parts[..] {
            ["home"] => self.home(),
            ["games"] => self.game_list(),
            ["games", id] => self.game(&name_of(id)?, asked("all") == Some("1")),
            ["families"] => Ok(post::families(self.engine.now(), &self.engine.me())),
            ["swaps"] => self.swaps(),
            ["people"] => self.people(),
            ["library"] => self.library(asked("query").unwrap_or_default()),
            ["puzzle"] => self.puzzle(asked("kind")),
            ["you"] => self.you(),
            _ => Err(unknown()),
        }
    }

    fn post(&self, path: &str, body: &Json) -> Answer {
        let parts: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
        match parts[..] {
            ["helper"] => self.set_helper(body),
            ["games"] => self.post_problem(body),
            ["games", id, "join"] => self.join(&name_of(id)?, body),
            ["games", id, "leave"] => self.leave(&name_of(id)?),
            ["games", id, "watch"] => self.watch(&name_of(id)?, body),
            ["games", id, "try"] => self.try_answer(&name_of(id)?, body, false),
            ["games", id, "enter"] => self.try_answer(&name_of(id)?, body, true),
            ["swaps", what] => self.swap(what, body),
            ["library", id, "check"] => self.recheck(&name_of(id)?),
            ["puzzle", id] => self.solve(id, body),
            ["you"] => self.rename(body),
            ["you", "words"] => self.words(body),
            ["you", "restore"] => self.restore(body),
            ["you", "sure"] => self.sure(),
            ["you", "strict"] => self.strict(body),
            ["people", "invite"] => self.invite(),
            ["people", "accept"] => self.accept(body),
            ["people", "relay"] => self.relay(body),
            ["people", "meet"] => self.meet_here(body),
            ["people", id, "vouch"] => self.vouch(&person_of(id)?),
            _ => Err(unknown()),
        }
    }

    fn changes(&self, after: u64, patience: Duration) -> (u64, Vec<Json>) {
        let latest = self.engine.wait(after, patience);
        (
            latest,
            if latest > after {
                vec![object! {"type" => "home"}]
            } else {
                Vec::new()
            },
        )
    }

    fn watched(&self, open: bool) {
        self.engine.page(open);
        self.engine.ring();
    }
}

fn name_of(text: &str) -> Result<Ref, Refuse> {
    Ref::parse(text).map_err(|_| unknown())
}

fn person_of(text: &str) -> Result<Key, Refuse> {
    Key::parse(text).map_err(|_| unknown())
}

fn field<'a>(body: &'a Json, name: &str) -> Result<&'a Json, Refuse> {
    body.get(name)
        .ok_or_else(|| Refuse::new("shape", format!("The page left out \"{name}\". Reload it.")))
}

fn text_of(body: &Json, name: &str) -> Result<String, Refuse> {
    match field(body, name)?.as_str() {
        Some(text) => Ok(text.trim().to_owned()),
        None => Err(Refuse::new(
            "shape",
            format!("\"{name}\" should be a text."),
        )),
    }
}

fn number_of(body: &Json, name: &str) -> Result<u64, Refuse> {
    match field(body, name)?.as_u64() {
        Some(number) if number <= MAX_INT => Ok(number),
        _ => Err(Refuse::new(
            "shape",
            format!("\"{name}\" should be a whole number from 0 up."),
        )),
    }
}

impl LocalDesk {
    #[must_use]
    pub fn new(engine: Arc<Engine>, practice: bool) -> Self {
        Self {
            engine,
            puzzles: Mutex::default(),
            seated: Mutex::default(),
            relay: Mutex::default(),
            practice,
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, puzzles::Table> {
        lock(&self.puzzles)
    }

    fn person(&self, key: &Key) -> Json {
        object! {
            "id" => *key, "name" => faces::name(&self.engine.store, key), "mark" => faces::mark(key),
            "me" => *key == self.engine.me(), "seated" => self.seated().contains(key),
        }
    }

    /// Everybody who earned a seat of their own in any game this computer follows. A page asks for each person on it, so
    /// it is worked out once and kept until a game changes.
    fn seated(&self) -> Arc<BTreeSet<Key>> {
        let now = self.engine.changes();
        let mut kept = lock(&self.seated);
        if kept.0 != now {
            let games = self.engine.games();
            let views = games
                .iter()
                .filter_map(|known| Some((&known.terms, known.view.as_ref()?)));
            let own = views.flat_map(|(terms, view)| {
                let earned = view.game.history.earned.iter();
                earned
                    .filter(|(_, units)| **units >= terms.bar)
                    .map(|(who, _)| *who)
            });
            *kept = (now, Arc::new(own.collect()));
        }
        kept.1.clone()
    }
}

/// Of what strangers put up only some is shown: a few by each of them, the first ones in the list. So nobody pushes
/// anything else out of sight. `stranger` names the author of a row that has to share this room. Returns how many rows
/// are left out.
pub(crate) fn thin<T>(
    rows: &mut Vec<T>,
    each: usize,
    most: usize,
    stranger: impl Fn(&T) -> Option<Key>,
) -> usize {
    let (all, mut shown, mut by) = (rows.len(), 0, BTreeMap::new());
    rows.retain(|row| {
        let Some(who) = stranger(row) else {
            return true;
        };
        let count = by.entry(who).or_insert(0);
        *count += 1;
        let fits = *count <= each && shown < most;
        shown += usize::from(fits);
        fits
    });
    all - rows.len()
}

/// Adds fields to an object.
pub(crate) fn with(value: Json, more: Json) -> Json {
    match (value, more) {
        (Json::Object(mut map), Json::Object(more)) => {
            map.extend(more);
            Json::Object(map)
        }
        (value, _) => value,
    }
}
