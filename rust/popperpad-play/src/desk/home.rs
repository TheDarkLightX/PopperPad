//! Home: one sentence about the helper, one switch, what it is doing now, and one next thing.

use super::{Answer, LocalDesk, Refuse};
use crate::crew::Purpose;
use crate::engine::Known;
use popperpad_commons::name::Ref;
use popperpad_commons::{object, Json};
use popperpad_helper::policy::{unable, Rules, Unable, UNTIL_I_SAY};
use popperpad_net::store::Unsure;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Lines under "Since you were last here".
const EVENTS: usize = 12;
/// Somebody counts as here while their last line is younger than this.
const HERE: u64 = 15 * 60;
/// Letters of a description on the card for one suggestion: about three lines on a phone.
const CARD: usize = 160;
/// Faces shown along the shore.
const FACES: usize = 8;
/// A computer runs out of tries at a problem by hand before it runs out of machine time, so a suggestion that needs a
/// person comes from the owner's own problems first.
const BACKUP_AFTER: u64 = 3;

impl LocalDesk {
    pub(super) fn home(&self) -> Answer {
        let engine = &self.engine;
        let now = engine.now();
        let since: Vec<Json> = engine
            .events
            .latest(EVENTS)
            .iter()
            .map(|event| event.json())
            .collect();
        let (seconds, watt_hours) = engine.crew.effort();
        Ok(object! {
            "now" => now, "me" => self.me()?, "helper" => self.helper(), "job" => self.job(), "next" => self.next_card()?,
            "since" => since, "effort" => object! {"seconds" => seconds, "wh" => watt_hours},
            "net" => self.net(now)?, "practice" => self.practice,
            // After a restore nobody can be sure that this computer knows its own last line. Until then it writes nothing.
            "unsure" => engine.store.unsure()?.map(|unsure| unsure.text()),
            // It ends by itself, unless another copy of these files writes too. Then only the owner can say which one goes on.
            "unsure_waits" => matches!(engine.store.unsure()?, Some(Unsure::Restored | Unsure::Copied)),
            "clock_say" => engine.clock_trouble(),
        })
    }

    pub(super) fn helper(&self) -> Json {
        let crew = self.engine.crew.look();
        let rules = &crew.rules;
        object! {
            "state" => crew.state.name(), "why" => crew.state.why.clone(), "until" => crew.state.until,
            "can_run" => crew.cannot.is_none(),
            "cannot" => crew.cannot.map(|why| object! {"say" => why.say(), "gently" => why.unwatched_helps()}),
            // Also when the owner said to go on without it, because the page must not promise what nobody can see.
            "blind" => unable(&Rules { unwatched: false, ..rules.clone() }, &crew.sensors).map(|missing| match missing {
                Unable::Heat => "heat",
                Unable::Power => "power",
                Unable::Memory => "memory",
            }),
            "limits" => limits(rules), "protections" => crew.protections,
            "sensors" => object! {"celsius" => crew.sensors.celsius, "on_battery" => crew.sensors.on_battery},
        }
    }

    fn job(&self) -> Json {
        let Some(job) = self.engine.crew.look().jobs.into_iter().next() else {
            return Json::Null;
        };
        let id = match &job.purpose {
            Purpose::Shard(task) => task.game,
            Purpose::Record { game, .. } => *game,
            Purpose::Order(order) => *order,
        };
        let known = self.engine.game(&id);
        let pay = known
            .as_ref()
            .map(|known| super::games::pay_text(&known.terms));
        object! {
            "game" => id, "title" => known.as_ref().map(|known| known.terms.title.clone()),
            "asked_by" => known.as_ref().map(|known| self.person(&known.terms.host)), "what" => job.title,
            "done" => job.done, "total" => job.total, "pay_text" => pay,
        }
    }

    fn net(&self, now: u64) -> Answer {
        let store = &self.engine.store;
        let me = self.engine.me();
        let mut heads: Vec<_> = store
            .heads()?
            .into_iter()
            .filter(|head| head.feed != me)
            .collect();
        heads.sort_by_key(|head| std::cmp::Reverse(head.at));
        let here = heads
            .iter()
            .take_while(|head| head.at + HERE >= now)
            .count();
        let last_sync: Option<u64> = store
            .setting("last-sync")?
            .and_then(|text| text.parse().ok());
        let faces: Vec<Json> = heads
            .iter()
            .take(here.min(FACES))
            .map(|head| self.person(&head.feed))
            .collect();
        Ok(
            object! {"people" => heads.len(), "online" => here, "last_sync" => last_sync, "faces" => faces},
        )
    }

    /// One suggestion. What cannot wait comes first, then what helps somebody, then what is fun.
    fn next_card(&self) -> Answer {
        let engine = &self.engine;
        let card = |kind: &str,
                    id: String,
                    title: String,
                    text: String,
                    action: &str,
                    minutes: u64| {
            object! {
                "kind" => kind, "id" => id, "title" => title, "text" => text, "action" => action, "minutes" => minutes,
            }
        };
        // Somebody waits for this one.
        if let Some((order, who, text)) = self.asked_of_me()? {
            let title = format!("{who} asks for a hand");
            return Ok(card(
                "swap",
                order.to_string(),
                title,
                text,
                "Look at it",
                2,
            ));
        }
        let solved = self.solved()?;
        if solved == 0 {
            return Ok(card(
                "puzzle",
                "first".into(),
                "Can you catch a mistake?".into(),
                "Somebody made a claim. One case is enough to end it.".into(),
                "Try it",
                2,
            ));
        }
        let kept = engine.store.setting("words-seen")?.is_some();
        if !kept && solved >= BACKUP_AFTER {
            return Ok(card(
                "backup",
                "words".into(),
                "If this computer breaks, your record goes with it.".into(),
                "Nobody can reset it for you, us included. Twelve words on paper bring it back."
                    .into(),
                "Write them down",
                2,
            ));
        }
        // A problem of somebody the owner knows goes first. Of strangers, those with few problems, and of those the newest.
        let (games, contacts) = (engine.games(), engine.contacts());
        let mut posted = BTreeMap::new();
        for known in &games {
            *posted.entry(known.terms.host).or_insert(0_usize) += 1;
        }
        let first = |known: &&Arc<Known>| {
            let host = known.terms.host;
            let many = if contacts.contains(&host) {
                0
            } else {
                posted[&host]
            };
            (many, Reverse(known.announced), known.terms.id)
        };
        let worth = |known: &&Arc<Known>| self.worth_joining(&known.terms.id);
        if let Some(known) = games.iter().filter(worth).min_by_key(first) {
            let text = opening(known.terms.about.lines().next().unwrap_or_default());
            return Ok(card(
                "game",
                known.terms.id.to_string(),
                known.terms.title.clone(),
                text,
                "Have a look",
                5,
            ));
        }
        if engine.store.heads()?.len() < 2 {
            return Ok(card(
                "invite",
                "invite".into(),
                "It is quiet here.".into(),
                "Send a link to somebody you know. Two computers are enough to start.".into(),
                "Invite a friend",
                2,
            ));
        }
        if solved % 4 == 3 {
            return Ok(card(
                "look",
                "look".into(),
                "Five results on the desk".into(),
                "Some are wrong. Say how sure you are before you look.".into(),
                "Take a second look",
                5,
            ));
        }
        Ok(card(
            "puzzle",
            "next".into(),
            "Another one by hand".into(),
            "A small problem from a real family. No computer needed.".into(),
            "Try it",
            2,
        ))
    }

    fn worth_joining(&self, id: &Ref) -> bool {
        let Some(known) = self.engine.game(id) else {
            return false;
        };
        let state = self.brief(&known, self.engine.now());
        let open = matches!(
            state.get("state").and_then(Json::as_str),
            Some("open" | "soon")
        );
        open && !self.engine.joined(id) && known.terms.host != self.engine.me()
    }

    pub(super) fn set_helper(&self, body: &Json) -> Answer {
        let crew = &self.engine.crew;
        let now = self.engine.now();
        if let Some(on) = body.get("on").and_then(Json::as_bool) {
            crew.change(&self.engine.store, |rules| {
                (rules.on, rules.paused_until) = (on, None)
            })?;
        }
        if let Some(pause) = body.get("pause") {
            let until = pause
                .as_u64()
                .map_or(UNTIL_I_SAY, |seconds| now.saturating_add(seconds));
            crew.change(&self.engine.store, |rules| rules.paused_until = Some(until))?;
        }
        if let Some(changes) = body.get("limits") {
            let old = limits(&crew.look().rules);
            let wanted = super::with(old, changes.clone());
            let rules =
                Rules::read(&wanted).map_err(|error| Refuse::new("limits", error.message))?;
            crew.change(&self.engine.store, |old| {
                *old = Rules {
                    on: old.on,
                    paused_until: old.paused_until,
                    ..rules
                };
            })?;
        }
        self.engine.ring();
        Ok(object! {"helper" => self.helper()})
    }
}

/// The first sentences of a description, as many as fit on a card. One that is longer alone is cut.
fn opening(text: &str) -> String {
    let fits = text
        .match_indices(". ")
        .map(|(at, _)| at + 1)
        .take_while(|end| *end <= CARD)
        .last();
    match fits {
        _ if text.len() <= CARD => text.to_owned(),
        Some(end) => text[..end].to_owned(),
        None => text.chars().take(CARD).chain(['…']).collect(),
    }
}

fn limits(rules: &Rules) -> Json {
    rules.json()
}
