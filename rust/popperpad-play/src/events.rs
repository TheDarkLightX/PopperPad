//! What happened while nobody looked, in sentences. Each is told once.

use crate::engine::{lock, Engine, View};
use crate::people;
use popperpad_commons::name::Ref;
use popperpad_commons::pages::Settle;
use popperpad_commons::replay::Broke;
use popperpad_commons::terms::Play;
use popperpad_commons::value::encode;
use popperpad_commons::{object, Json, Result};
use popperpad_core::json::loads;
use popperpad_net::Store;
use std::sync::Mutex;

/// The page shows the last few. More would only fill the disk.
const MOST: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub at: u64,
    pub kind: String,
    pub text: String,
    pub about: Option<Ref>,
    pub big: bool,
}

pub struct Events(Mutex<Vec<Event>>);

impl Event {
    #[must_use]
    pub fn json(&self) -> Json {
        object! {
            "at" => self.at, "kind" => self.kind.as_str(), "text" => self.text.as_str(), "ref" => self.about,
            "big" => self.big,
        }
    }

    fn read(value: &Json) -> Option<Self> {
        Some(Self {
            at: value.get("at")?.as_u64()?,
            kind: value.get("kind")?.as_str()?.to_owned(),
            text: value.get("text")?.as_str()?.to_owned(),
            about: value
                .get("ref")?
                .as_str()
                .and_then(|text| Ref::parse(text).ok()),
            big: value.get("big")?.as_bool()?,
        })
    }
}

impl Events {
    pub fn load(store: &Store) -> Result<Self> {
        let saved = store.setting("events")?.and_then(|text| loads(&text).ok());
        let events = saved
            .as_ref()
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(Event::read);
        Ok(Self(Mutex::new(events.collect())))
    }

    /// Newest first.
    #[must_use]
    pub fn latest(&self, count: usize) -> Vec<Event> {
        lock(&self.0).iter().rev().take(count).cloned().collect()
    }

    pub fn tell(&self, store: &Store, event: Event) -> Result<()> {
        let mut events = lock(&self.0);
        events.push(event);
        let extra = events.len().saturating_sub(MOST);
        events.drain(..extra);
        let text = encode(&Json::Array(events.iter().map(Event::json).collect()))?;
        store.set_setting(
            "events",
            Some(&String::from_utf8(text).expect("JSON is text")),
        )
    }

    /// Tell what is new in a game since the last time, also across restarts.
    pub fn compare(&self, engine: &Engine, view: &View) -> Result<()> {
        let (store, terms) = (&engine.store, &view.facts.terms);
        let slot = format!("told:{}", terms.id);
        let told = store.setting(&slot)?.unwrap_or_default();
        let mut told = told
            .split(' ')
            .map(|part| part.parse::<usize>().unwrap_or(0));
        let (rounds, faults) = (told.next().unwrap_or(0), told.next().unwrap_or(0));
        let settled = view
            .game
            .rounds
            .iter()
            .filter(|round| round.settle.is_some())
            .count();
        for round in view.game.rounds.iter().take(settled).skip(rounds) {
            if let Some(event) = round
                .settle
                .as_ref()
                .and_then(|settle| sentence(engine, view, round.n, settle))
            {
                self.tell(store, event)?;
            }
        }
        for fault in view
            .game
            .faults
            .iter()
            .skip(faults)
            .filter(|fault| fault.what.stops())
        {
            let text = format!(
                "{} broke a rule in \"{}\": {}. The rounds before it still count.",
                people::name(store, &fault.who),
                terms.title,
                broke(fault.what)
            );
            self.tell(
                store,
                Event {
                    at: engine.now(),
                    kind: "trouble".into(),
                    text,
                    about: Some(terms.id),
                    big: false,
                },
            )?;
        }
        if (settled, view.game.faults.len()) != (rounds, faults) {
            store.set_setting(
                &slot,
                Some(&format!("{settled} {}", view.game.faults.len())),
            )?;
        }
        Ok(())
    }
}

#[must_use]
pub const fn broke(what: Broke) -> &'static str {
    match what {
        Broke::OutOfOrder => "a page came at the wrong time",
        Broke::WrongStart => "a round was not opened the way the rules say",
        Broke::WrongSettlement => "a round was not paid the way the rules say",
        Broke::LeftOut => "a request that had arrived was left out",
        Broke::TooSoon => "a round was closed before most witnesses had been heard",
        Broke::Unheard => "something that few had seen was missed",
        Broke::LateLock => "the list of sealed answers was shown too late",
        Broke::LateDeal => "the patches were handed out too late",
        Broke::NoDraw => "a promised value for the draw never came",
    }
}

fn sentence(engine: &Engine, view: &View, n: u64, settle: &Settle) -> Option<Event> {
    let (me, terms) = (engine.me(), &view.facts.terms);
    let at = popperpad_commons::rounds::window(terms, n).due;
    let event = |kind: &str, text: String, big| {
        Some(Event {
            at,
            kind: kind.into(),
            text,
            about: Some(terms.id),
            big,
        })
    };
    let host = people::name(&engine.store, &terms.host);
    match settle {
        Settle::Paid(page) => {
            let units: u64 = page
                .results
                .iter()
                .filter(|row| row.0 == me)
                .map(|row| row.3)
                .sum();
            let wrong = page.missed.iter().filter(|(who, _)| *who == me).count();
            if wrong > 0 {
                return event(
                    "trouble",
                    format!("{wrong} of your answers for {host} did not pass the check."),
                    false,
                );
            }
            if units == 0 {
                return None;
            }
            let piece = popperpad_kernels::get(&terms.family)
                .map_or("case", popperpad_kernels::Family::piece);
            let text = if units == 1 {
                format!("Your computer checked 1 {piece} for {host}. It holds.")
            } else {
                format!(
                    "Your computer checked {} {piece}s for {host}. All of them hold.",
                    grouped(units)
                )
            };
            event("checked", text, false)
        }
        Settle::Scored(page) => {
            let (winner, _) = page.paid.first()?;
            let mine = page.paid.iter().any(|(who, _)| *who == me);
            let title = &terms.title;
            let who = if mine {
                "You".to_owned()
            } else {
                people::name(&engine.store, winner)
            };
            if terms.play == Play::Duel {
                return event("find", format!("{who} settled \"{title}\"."), mine);
            }
            if terms.play == Play::Field {
                return event(
                    "program",
                    format!("{who} wrote the best program in \"{title}\"."),
                    mine,
                );
            }
            event(
                "record",
                format!("{who} moved the record in \"{title}\"."),
                mine,
            )
        }
    }
}

/// 12345 as 12,345.
#[must_use]
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
