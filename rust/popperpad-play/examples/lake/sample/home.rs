//! Home, and the person's own record.

use super::{
    done, millis, nothing_here, now, refuse, text, with, Refuse, Scene, CURLEW, DAY, FLOCK, HERON,
    HOUR, ME,
};
use popperpad_core::{object, Json};

const WORDS: &str =
    "harbour lantern velvet orbit meadow pencil copper island thunder basket ribbon falcon";
/// The weeks of the last half year in which this computer helped, and how much.
const HELPED: [(u64, u64); 6] = [
    (13, 4_300),
    (15, 8_100),
    (16, 2_700),
    (20, 6_400),
    (23, 900),
    (25, 5_200),
];

fn card(kind: &str, id: &str, title: &str, text: &str, action: &str, minutes: u32) -> Json {
    object! {
        "kind" => kind, "id" => id, "title" => title, "text" => text, "action" => action, "minutes" => minutes,
    }
}

fn event(at: u64, kind: &str, text: &str, name: Option<&str>, big: bool) -> Json {
    object! {"at" => at, "kind" => kind, "text" => text, "ref" => name, "big" => big}
}

impl Scene {
    fn helper(&self) -> Json {
        const BLIND: &str = "We can't read this computer's temperature, so we won't run jobs on it unless you say so.";
        let sensors = |celsius: Option<u32>, battery: Option<bool>| object! {"celsius" => celsius, "on_battery" => battery};
        let unwatched = self.limits.get("unwatched").is_some_and(Json::is_truthy);
        let blind = matches!(self.state, "unable" | "first-unable");
        let usual = if blind {
            sensors(None, None)
        } else {
            sensors(Some(48), Some(false))
        };
        let warm = sensors(Some(58), Some(false));
        let (state, why, until, sensors) = match self.state {
            "unable" | "first-unable" if !unwatched => (
                "unable",
                Some(BLIND),
                None,
                sensors(None, None),
            ),
            _ if self.paused.is_some() => (
                "paused",
                Some("Your job goes back in 35 minutes if you're not back. Nothing is taken from you."),
                self.paused.flatten(),
                usual,
            ),
            _ if !self.helping => ("off", None, None, usual),
            "resting" => ("resting", Some("cpu_temperature"), Some(now() + 240), warm),
            "battery" => ("resting", Some("power"), None, sensors(Some(41), Some(true))),
            "offline" => ("offline", None, None, usual),
            "waiting" | "alone" | "trouble" => (
                "waiting",
                Some("Jobs for this computer turned up 3 times this week."),
                None,
                usual,
            ),
            state if state.starts_with("first") && self.first_job_done() => {
                ("waiting", None, None, usual)
            }
            _ => ("working", None, None, usual),
        };
        object! {
            "state" => state, "why" => why, "until" => until, "can_run" => state != "unable",
            "cannot" => (state == "unable").then(|| object! {"say" => BLIND, "gently" => true}),
            "blind" => blind.then_some("heat"), "limits" => self.limits.clone(), "sensors" => sensors,
            "protections" => vec![
                "It has no internet.", "It can't read or change your files.",
                "It gets 512 MB of memory at most, and your own programs go first.",
            ],
        }
    }

    pub fn help(&mut self, body: &Json) -> Json {
        if let Some(on) = body.get("on").and_then(Json::as_bool) {
            (self.helping, self.paused) = (on, None);
            self.turned_on = Some(millis());
        }
        if let Some(pause) = body.get("pause") {
            self.paused = Some(pause.as_u64().map(|seconds| now() + seconds));
        }
        if let Some(limits) = body.get("limits") {
            self.limits = with(self.limits.clone(), limits.clone());
        }
        object! {"helper" => self.helper()}
    }

    fn me(&self) -> Json {
        let own = if self.fresh() {
            object! {
                "level" => 0, "level_name" => "New here", "xp" => 0, "xp_next" => 1, "weeks" => 0, "glow" => false,
                "seated" => false,
            }
        } else {
            object! {
                "level" => 3, "level_name" => "Knows the shore", "xp" => 11, "xp_next" => 16, "weeks" => 6,
                "glow" => true,
            }
        };
        let shown = object! {"name" => &self.name, "backed_up" => self.backed_up};
        with(with(ME.into(), own), shown)
    }

    pub fn home(&self) -> Json {
        let (now, helper) = (now(), self.helper());
        let job = |done: u64, what: &str, pay: Option<&str>| {
            object! {
                "game" => "fractions", "title" => "Fractions all the way to ten million", "asked_by" => HERON,
                "done" => done * 1_000, "total" => 100_000, "what" => what, "pay_text" => pay,
            }
        };
        let job = match text(&helper, "state") {
            // Nobody can say how long this takes.
            "working" if self.state == "find" => with(
                job(
                    412,
                    "Looking for a shorter list of tests than the best one so far",
                    None,
                ),
                object! {"game" => "tests", "title" => "Fewer tests, same safety", "asked_by" => CURLEW, "total" => 0},
            ),
            "working" => {
                let done = match self.state {
                    "working" => 40 + (now - self.since) % 60,
                    _ => 62,
                };
                let what = "Looking for three fractions that make 4/n, for every n from 4,217,000 to 4,217,999";
                let pay = "a promise of 1,000 units of computer time from Quiet Heron";
                job(done, what, Some(pay))
            }
            "resting" => {
                let what = "Part done: three fractions that make 4/n, for every n from 4,217,000 to 4,217,999";
                job(41, what, None)
            }
            _ => Json::Null,
        };
        let alone = self.state == "alone" || self.state.starts_with("first");
        let online = if alone || self.state == "offline" {
            0
        } else {
            31
        };
        let quiet = if self.state == "offline" { 5_400 } else { 20 };
        let (unsure, waits) = match self.state {
            "unsure" => (Some("This record was brought back here. PopperPad writes nothing in your name until it knows \
                 what you wrote before."), true),
            "copied" => (Some("Another computer writes with a copy of these files. Only one of the two can go on."), false),
            _ => (None, false),
        };
        let faces = if online == 0 {
            Vec::new()
        } else {
            FLOCK.to_vec()
        };
        let (seconds, energy) = if self.fresh() { (0, 0) } else { (7_800, 32) };
        object! {
            "now" => now, "me" => self.me(), "helper" => helper, "job" => job, "next" => self.next(),
            "since" => self.since(now), "effort" => object! {"seconds" => seconds, "wh" => energy},
            "practice" => self.state == "pond", "unsure" => unsure, "unsure_waits" => waits,
            "clock_say" => (self.state == "clock").then_some("The clock of this computer and those of others are 60 minutes \
                apart. Please check the time and the time zone."), "net" => object! {
                "people" => if alone { 0 } else { 214 }, "online" => online, "last_sync" => now - quiet,
                "faces" => faces,
            },
        }
    }

    fn next(&self) -> Json {
        match self.state {
            "backup" => card(
                "backup",
                "words",
                "If this computer breaks, your record goes with it.",
                "Nobody can reset it for you, us included. Twelve words on paper bring it back.",
                "Write them down",
                2,
            ),
            "waiting" => card(
                "game",
                "ruler",
                "Is there a shorter ruler?",
                "11 marks, every gap different, nothing under 72 long. 41 people have looked. One case would settle it.",
                "Try to break it",
                10,
            ),
            "find" => card(
                "look",
                "look",
                "Five results on the desk",
                "Some are wrong. Say how sure you are before you look.",
                "Take a second look",
                5,
            ),
            _ => card(
                "puzzle",
                "squares",
                "Three squares are enough. Or are they?",
                "Somebody says every number up to 60 is three square numbers added together. We think a person could \
                 spot one that isn't.",
                "Try it",
                2,
            ),
        }
    }

    fn since(&self, now: u64) -> Vec<Json> {
        if self.state.starts_with("first") {
            let text = "Quiet Heron said 13 is the smallest number that fits. Your computer worked it out again and agrees.";
            let kind = if self.state == "first" {
                "checked"
            } else {
                "practice"
            };
            let done = self
                .turned_on
                .filter(|_| self.helping && self.first_job_done());
            let tell =
                |start: u64| event(start / 1_000 + 1, kind, text, Some("claim:sum65"), false);
            return done.map(tell).into_iter().collect();
        }
        if self.fresh() {
            return Vec::new();
        }
        let mut rows = vec![
            event(
                now - 1_500,
                "checked",
                "Your computer checked 1,000 numbers for Quiet Heron. All of them hold.",
                Some("fractions"),
                false,
            ),
            event(
                now - 5 * HOUR,
                "record",
                "Patient Curlew moved the record in \"Fewer tests, same safety\" to 17 tests.",
                Some("tests"),
                false,
            ),
            event(
                now - 26 * HOUR,
                "checked",
                "3 answers you checked were used in \"Sums of two squares\".",
                Some("claim:squares"),
                false,
            ),
            event(
                now - 27 * HOUR,
                "broke",
                "One answer you checked was wrong, and you caught it.",
                Some("claim:ladder"),
                false,
            ),
            event(
                now - 2 * DAY,
                "owed",
                "Ana owes you 40 units more for keeping her files.",
                None,
                false,
            ),
            event(
                now - 3 * DAY,
                "joined",
                "Sam said yes to your invitation.",
                None,
                false,
            ),
        ];
        if self.state == "trouble" {
            let text = "The answer our tool gave didn't pass our own check, so we threw it away. The job went back to the others.";
            rows.insert(
                0,
                event(now - 300, "trouble", text, Some("fractions"), false),
            );
        }
        if self.state == "find" {
            let text = "5,777 is not a prime plus twice a square. A guess from 1752 ends at a number your computer checked.";
            rows.insert(
                0,
                event(self.since - 40, "broke", text, Some("goldbach"), true),
            );
        }
        rows
    }

    pub fn you(&self) -> Json {
        let now = now();
        let start = |week: u64| now - (25 - week) * 7 * DAY;
        let week = |week: u64| {
            let found = HELPED.iter().find(|(helped, _)| *helped == week);
            let units = found
                .filter(|_| !self.fresh())
                .map_or(0, |(_, units)| *units);
            object! {"start" => start(week), "helped" => units > 0, "units" => units}
        };
        let computer = |id: &str, name: &str, this: bool, seen: u64| object! {"id" => id, "name" => name, "this" => this, "last_seen" => seen};
        let mut computers = vec![computer("c1", "This computer", true, now)];
        let (mut experience, mut record, mut finds) = (Vec::new(), Vec::new(), Vec::new());
        if !self.fresh() {
            computers.push(computer(
                "c2",
                "Old laptop in the kitchen",
                false,
                now - 3 * DAY,
            ));
            let one = |id: &str, title: &str, text: &str, have: u32, next: u32, at: Option<u64>| {
                object! {"id" => id, "title" => title, "text" => text, "have" => have, "next" => next, "at" => at}
            };
            experience = vec![
                one(
                    "caught",
                    "Caught a mistake",
                    "You found an answer that was wrong.",
                    1,
                    2,
                    Some(now - 27 * HOUR),
                ),
                one(
                    "checked",
                    "Checked for others",
                    "Pieces of work your computer checked.",
                    36,
                    64,
                    Some(now - 1_500),
                ),
                one(
                    "hand",
                    "Solved by hand",
                    "Puzzles without a computer's help.",
                    5,
                    8,
                    Some(now - 3 * DAY),
                ),
                one(
                    "look",
                    "Took a second look",
                    "You said how sure you were, then looked.",
                    2,
                    4,
                    Some(now - 6 * DAY),
                ),
                one(
                    "asked",
                    "Asked for help",
                    "Somebody answered your question.",
                    1,
                    2,
                    Some(now - 8 * DAY),
                ),
                one(
                    "host",
                    "Posted a problem",
                    "Not yet. It is less work than it sounds.",
                    0,
                    1,
                    None,
                ),
            ];
            let skill = |skill: &str, kept: u32, missed: u32, known: u32, unknown: u32| {
                object! {
                    "skill" => skill, "kept" => kept, "missed" => missed, "faults" => 0, "known" => known,
                    "unknown" => unknown,
                }
            };
            record = vec![
                skill("Checking numbers", 36, 1, 9, 2),
                skill("Keeping files", 8, 1, 1, 0),
                skill("Paying back", 6, 0, 4, 0),
            ];
            finds = vec![object! {
                "ref" => "goldbach", "title" => "5,777", "at" => now - 2 * DAY, "claim" => "stern",
                "text" => "Broke Goldbach's other guess: it is not a prime plus twice a square.",
            }];
        }
        let about = object! {
            "version" => "0.2.0", "folder" => "~/.popperpad/commons", "address" => "127.0.0.1:47474",
            "key" => ME.id(),
        };
        object! {
            "me" => self.me(), "experience" => experience, "record" => record, "finds" => finds,
            "weeks" => (0..26).map(week).collect::<Vec<_>>(), "computers" => computers,
            "limits" => self.limits.clone(), "about" => about, "strict" => self.strict,
        }
    }

    pub fn change_me(&mut self, what: &[&str], body: &Json) -> Result<Json, Refuse> {
        match what {
            [] => {
                self.name = text(body, "name").chars().take(40).collect();
                Ok(object! {"ok" => true})
            }
            ["words"] if body.get("done").is_some_and(Json::is_truthy) => {
                self.backed_up = true;
                Ok(object! {"ok" => true})
            }
            ["words"] => Ok(object! {"words" => WORDS.split(' ').collect::<Vec<_>>()}),
            ["restore"] if text(body, "words") == WORDS => Ok(done(
                "Welcome back. We found 14 promises. If you remember more, wait for that friend to come online.",
            )),
            ["restore"] => Err(refuse(
                "These twelve words don't fit together. One of them may be misspelt or out of order.",
                Some("Check them against your paper"),
                "words",
                400,
            )),
            ["strict"] => {
                self.strict = body.get("on").is_some_and(Json::is_truthy);
                Ok(object! {"ok" => true, "strict" => self.strict})
            }
            ["sure"] => {
                self.state = "working";
                Ok(done("All right. PopperPad goes on from here."))
            }
            ["remove"] => Ok(done(
                "PopperPad and its files are gone from this computer. You can close this page.",
            )),
            _ => Err(nothing_here()),
        }
    }
}
