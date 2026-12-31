//! A desk with made-up people and small but true mathematics. It can be put into every state that a person can meet.

mod home;
mod problems;
mod puzzles;
mod swaps;

use popperpad_core::{object, Error, Json, Result};
use popperpad_play::say::{Desk, Refuse};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const STATES: [&str; 21] = [
    "off",
    "working",
    "waiting",
    "paused",
    "resting",
    "battery",
    "unable",
    "offline",
    "trouble",
    "find",
    "first",
    "first-unable",
    "first-practice",
    "alone",
    "backup",
    "hostile",
    "bare",
    "pond",
    "unsure",
    "copied",
    "clock",
];
/// Fields that only this desk adds. In the state "bare" the page has to work without them.
const EXTRA: [&str; 30] = [
    "pay",
    "steps",
    "clock",
    "faces",
    "finds",
    "fields",
    "piece",
    "points",
    "best",
    "friend",
    "tries",
    "starter",
    "budget",
    "about",
    "source",
    "cut",
    "measure",
    "next_round",
    "sharing",
    "outcome",
    "line",
    "room",
    "blind",
    "place",
    "no_room",
    "hidden",
    "clock_say",
    "late",
    "gone",
    "unseen",
];
/// What a stranger might send to break the page: marks that turn text around, tags, a bell, a tower of accents.
const HOSTILE: &str =
    "\u{202e}gnp.exe\u{2066} <img src=x onerror=alert(1)><script>window.pwned=1</script>\u{7} \
     Z\u{351}\u{352}\u{353}\u{354}\u{355}\u{356}a";
const HOUR: u64 = 3_600;
const DAY: u64 = 24 * HOUR;

fn hostile() -> String {
    format!("{HOSTILE}{}", "l".repeat(90))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Bird {
    name: &'static str,
    shape: u16,
    hue: u16,
}

const fn bird(name: &'static str, shape: u16, hue: u16) -> Bird {
    Bird { name, shape, hue }
}

const ME: Bird = bird("Careful Grebe", 2, 28);
const HERON: Bird = bird("Quiet Heron", 0, 215);
const CURLEW: Bird = bird("Patient Curlew", 5, 60);
const TERN: Bird = bird("Brisk Tern", 6, 262);
const OWL: Bird = bird("Amber Owl", 4, 85);
const WREN: Bird = bird("Early Wren", 7, 345);
const TEAL: Bird = bird("Hasty Teal", 1, 185);
const FISHER: Bird = bird("Late Kingfisher", 3, 235);
const ANA: Bird = bird("Ana", 3, 300);
const SAM: Bird = bird("Sam", 1, 130);
const FLOCK: [Bird; 8] = [HERON, CURLEW, TERN, OWL, WREN, FISHER, ANA, SAM];

impl Bird {
    fn id(self) -> String {
        format!("{:x}{:03x}{}", self.shape, self.hue, "5b".repeat(30))
    }
}

impl From<Bird> for Json {
    fn from(bird: Bird) -> Self {
        let mark = object! {"hue" => u32::from(bird.hue), "shape" => u32::from(bird.shape)};
        object! {
            "id" => bird.id(), "name" => bird.name, "mark" => mark, "me" => bird == ME, "seated" => bird != TEAL,
        }
    }
}

/// Somebody whose very name is an attack.
fn hostile_bird(shape: u16, hue: u16) -> Json {
    with(bird("", shape, hue).into(), object! {"name" => hostile()})
}

/// The fields of both, the second one's where both have them.
fn with(first: Json, second: Json) -> Json {
    match (first, second) {
        (Json::Object(mut first), Json::Object(second)) => {
            first.extend(second);
            Json::Object(first)
        }
        (_, second) => second,
    }
}

fn bare(value: Json) -> Json {
    match value {
        Json::Object(map) => {
            let kept = map
                .into_iter()
                .filter(|(name, _)| !EXTRA.contains(&&**name));
            Json::Object(kept.map(|(name, value)| (name, bare(value))).collect())
        }
        Json::Array(items) => Json::Array(items.into_iter().map(bare).collect()),
        other => other,
    }
}

fn number(value: &Json, name: &str) -> u64 {
    value.get(name).and_then(Json::as_u64).unwrap_or_default()
}

fn text<'a>(value: &'a Json, name: &str) -> &'a str {
    value.get(name).and_then(Json::as_str).unwrap_or_default()
}

/// 1234567 as 1,234,567.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn now() -> u64 {
    millis() / 1_000
}

fn millis() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.expect("a clock after 1970").as_millis();
    u64::try_from(now).expect("a time near ours")
}

fn refuse(say: &str, act: Option<&str>, code: &'static str, status: u16) -> Refuse {
    Refuse {
        say: say.to_owned(),
        act: act.map(str::to_owned),
        code,
        status,
    }
}

fn nothing_here() -> Refuse {
    refuse("There is nothing here.", None, "unknown", 404)
}

fn done(say: &str) -> Json {
    object! {"ok" => true, "say" => say}
}

/// Everything that can change while the page is open.
struct Scene {
    version: u64,
    state: &'static str,
    since: u64,
    helping: bool,
    /// Paused until a time, or without an end.
    paused: Option<Option<u64>>,
    limits: Json,
    /// When helping was switched on, in milliseconds.
    turned_on: Option<u64>,
    name: String,
    backed_up: bool,
    /// Whether the second signature is asked for.
    strict: bool,
    joined: Vec<String>,
    /// The games of strangers that this computer keeps time for.
    timed: Vec<String>,
    puzzle: usize,
    /// The results that a second look spent a look on.
    looked: Vec<String>,
    posted: Vec<Json>,
    offers: Vec<Json>,
    friends: Vec<Json>,
    /// Whether others can meet at this computer, and the addresses of other meeting places.
    meets_here: bool,
    relays: Vec<String>,
}

impl Scene {
    fn new(state: &'static str, version: u64) -> Self {
        let now = now();
        Self {
            version,
            state,
            since: now,
            helping: !state.starts_with("first") && state != "off",
            paused: (state == "paused").then_some(Some(now + 47 * 60)),
            limits: object! {
                "cores" => 1, "max_cores" => 8, "celsius" => 53, "quiet" => vec![22, 8], "battery" => false,
                "share" => 80, "keep_going" => false, "unwatched" => false,
            },
            turned_on: None,
            name: ME.name.to_owned(),
            backed_up: !state.starts_with("first") && state != "backup",
            strict: false,
            joined: if state.starts_with("first") {
                Vec::new()
            } else {
                vec!["fractions".to_owned(), "tests".to_owned()]
            },
            timed: vec!["tests".to_owned()],
            puzzle: 0,
            looked: Vec::new(),
            posted: Vec::new(),
            offers: Vec::new(),
            friends: Vec::new(),
            meets_here: false,
            relays: if state == "alone" {
                Vec::new()
            } else {
                vec!["http://lake.example:4747".to_owned()]
            },
        }
    }

    /// Somebody who has done nothing yet.
    fn fresh(&self) -> bool {
        self.state.starts_with("first") || self.state == "off"
    }

    /// Grows with every change that open pages should hear of.
    fn stamp(&self) -> u64 {
        2 * self.version + u64::from(self.first_job_done())
    }

    /// Whether the first job has been over for a moment.
    fn first_job_done(&self) -> bool {
        self.turned_on.is_some_and(|start| millis() - start > 1_200)
    }
}

pub struct Lake {
    scene: Mutex<Scene>,
    changed: Condvar,
}

impl Lake {
    pub fn new(state: &str) -> Result<Self> {
        Ok(Self {
            scene: Mutex::new(Scene::new(known(state)?, 1)),
            changed: Condvar::new(),
        })
    }

    /// Start again in another state. Open pages hear of it.
    pub fn set(&self, state: &str) -> Result<()> {
        let state = known(state)?;
        let mut scene = self.scene();
        *scene = Scene::new(state, scene.version + 1);
        self.changed.notify_all();
        Ok(())
    }

    fn scene(&self) -> MutexGuard<'_, Scene> {
        self.scene.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn known(state: &str) -> Result<&'static str> {
    let found = STATES.into_iter().find(|known| *known == state);
    found.ok_or_else(|| Error::value(format!("no such state, choose from {}", STATES.join(", "))))
}

fn names(path: &str) -> Vec<&str> {
    path.trim_start_matches("/api/").split('/').collect()
}

impl Desk for Lake {
    fn get(&self, path: &str, query: &[(String, String)]) -> Result<Json, Refuse> {
        let scene = self.scene();
        let asked = |name: &str| {
            let found = query.iter().find(|(known, _)| known == name);
            found.map_or("", |(_, value)| value)
        };
        let value = match names(path)[..] {
            ["home"] => scene.home(),
            ["games"] => object! {"games" => scene.games(), "hidden" => 12},
            ["games", name] => scene.game(name, asked("all") == "1").ok_or_else(|| {
                let say = "We don't know this problem yet. It may still be on its way.";
                refuse(say, Some("Try again in a minute"), "unknown", 404)
            })?,
            ["families"] => object! {"families" => problems::families()},
            ["swaps"] => scene.swaps(),
            ["people"] => object! {"people" => scene.people(), "meeting" => scene.meeting()},
            ["library"] => object! {"items" => scene.library(asked("query"))},
            ["puzzle"] => scene.puzzle(asked("kind") == "look"),
            ["you"] => scene.you(),
            _ => return Err(nothing_here()),
        };
        Ok(if scene.state == "bare" {
            bare(value)
        } else {
            value
        })
    }

    fn post(&self, path: &str, body: &Json) -> Result<Json, Refuse> {
        let names = names(path);
        if let ["library", name, "check"] = names[..] {
            return Ok(puzzles::check_again(name));
        }
        let mut scene = self.scene();
        Ok(match &names[..] {
            ["helper"] => scene.help(body),
            ["games"] => scene.post_problem(body)?,
            ["games", name, "join"] => {
                scene.joined.push((*name).to_owned());
                done("You're in. Patches are handed out when the next round opens.")
            }
            ["games", name, "leave"] => {
                scene.joined.retain(|joined| joined != *name);
                done("You've left. Patches you already have still count.")
            }
            ["games", name, "watch"] => scene.keep_time(name, body)?,
            ["games", _, "enter"] => {
                done("Saved. It is sealed shortly before the round closes. Until then you can still send a better one.")
            }
            ["games", name, "try"] => problems::practice(name, body),
            ["puzzle", name] => scene.solve(name, body)?,
            ["you", rest @ ..] => scene.change_me(rest, body)?,
            ["people", rest @ ..] => scene.meet(rest, body)?,
            ["swaps", what] => scene.swap(what, body)?,
            _ => return Err(nothing_here()),
        })
    }

    fn changes(&self, after: u64, patience: Duration) -> (u64, Vec<Json>) {
        let same = |scene: &mut Scene| scene.stamp() <= after;
        let waited = self
            .changed
            .wait_timeout_while(self.scene(), patience, same);
        let (scene, late) = waited.unwrap_or_else(PoisonError::into_inner);
        if late.timed_out() {
            return (after, Vec::new());
        }
        (scene.stamp(), vec![object! {"type" => "home"}])
    }

    fn watched(&self, _open: bool) {}
}
