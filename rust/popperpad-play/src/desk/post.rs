//! Posting a problem of one's own.

use super::games::with_cause;
use super::{field, number_of, own, text_of, Answer, LocalDesk, Refuse};
use crate::engine::Known;
use popperpad_commons::name::Key;
use popperpad_commons::rounds::window;
use popperpad_commons::terms::Play;
use popperpad_commons::{object, Json};
use popperpad_kernels::templates::{self, Pay};
use popperpad_kernels::Use;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The parts of a round that are not work: an hour is enough for computers that are on, and shorter rounds use as
/// much as their work takes.
const LONGEST_PAUSE: u64 = 3_600;
/// Three witnesses keep a game going when one computer is off, and two of them outvote a dishonest one.
const WITNESSES: usize = 3;
/// Newcomers share this many seats, so a crowd of new keys gets no more than four people do.
const LOBBY: u64 = 4;
/// Hosts whose frontiers count toward a seat. Every reader of the game keeps their settled pages, so not too many.
const MOST_HONORED: usize = 8;

/// Checked patches that earn a seat: all that one place in the lobby can be dealt in a round. So one round's work earns
/// at most as many seats as the lobby has, however many keys share it. At least two, or a seat would cost no more than
/// it gives at once.
fn seat_patches(budget: u64) -> u64 {
    (budget / LOBBY).max(2)
}

#[must_use]
pub fn families(now: u64, me: &Key) -> Json {
    let rows: Vec<Json> = popperpad_kernels::all()
        .iter()
        .flat_map(|family| {
            if family.name() == own::NAME {
                return own::forms(*family);
            }
            let plays: Vec<&str> = family
                .uses()
                .iter()
                .map(|usage| match usage {
                    Use::Game(play) => play.name(),
                    Use::Order => "order",
                })
                .collect();
            vec![object! {
                "name" => family.name(), "title" => family.title(), "about" => family.about(), "plays" => plays,
                "example" => family.example(), "fields" => family.fields(), "piece" => family.piece(),
                "cause" => family.cause(), "measure" => family.measure(),
                "cut" => family.cut(&family.example()).ok().map(|cut| object! {"size" => cut.size, "count" => cut.count}),
            }]
        })
        .collect();
    object! {"families" => rows, "ready" => ready(now, me)}
}

/// Problems worth posting, to start from. The form cannot show the programs of a contest, so those are left out.
fn ready(now: u64, me: &Key) -> Vec<Json> {
    let shown = templates::all()
        .into_iter()
        .filter(|template| template.family != own::NAME);
    shown
        .filter_map(|template| {
            // Any witness will do: only the clock and the settings are read from this.
            let body = template.body_for(now, &[Key([0; 32])], me).ok()?;
            let clock = body.get("clock")?;
            let pay = match template.pay {
                Pay::Dealt { count, rate, budget } => object! {"count" => count, "rate" => rate, "budget" => budget},
                Pay::Sealed { pot, target } => object! {"pot" => pot, "start" => 0_u64, "target" => target},
            };
            let row = object! {
                "title" => template.title, "about" => template.about, "play" => template.play.name(),
                "family" => template.family, "params" => body.get("task")?.get("params")?.clone(),
                "work" => clock.get("work")?.clone(), "rounds" => clock.get("rounds")?.clone(),
            };
            Some(super::with(row, pay))
        })
        .collect()
}

impl LocalDesk {
    /// Posts what the form says. With `look`, only tells what it would come to, and nothing is signed.
    pub(super) fn post_problem(&self, body: &Json) -> Answer {
        let draft = field(body, "draft")?;
        let look = body.get("look").and_then(Json::as_bool) == Some(true);
        let play = draft.get("play").and_then(Json::as_str).and_then(Play::of);
        let play =
            play.ok_or_else(|| Refuse::new("play", "Choose how people should work on it."))?;
        let family = text_of(draft, "family")?;
        let kernel = popperpad_kernels::get(&family)
            .filter(|kernel| kernel.uses().contains(&Use::Game(play)))
            .ok_or_else(|| {
                Refuse::new("family", "This kind of problem can't be played this way.")
            })?;
        let params = own::settings(&family, field(draft, "params")?)?;
        kernel.admit(&params)?;
        let (mut title, about) = (text_of(draft, "title")?, text_of(draft, "about")?);
        if look && title.is_empty() {
            title = "A problem".into();
        }
        let cause = draft
            .get("cause")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .trim();
        let (work, rounds) = (number_of(draft, "work")?, number_of(draft, "rounds")?);
        let proven = self.proven();
        let pause = work.min(LONGEST_PAUSE);
        let sweep = play == Play::Sweep;
        let witnesses = self.witnesses()?;
        if !sweep && witnesses.is_empty() {
            return Err(Refuse::new(
                "witness",
                "Sealed answers need somebody besides you who sees them arrive.",
            )
            .act("Invite a friend first"));
        }
        let unit = draft
            .get("unit")
            .and_then(Json::as_str)
            .unwrap_or("credits");
        let (size, count, bar, reward) = if sweep {
            let budget = number_of(draft, "budget")?;
            let reward =
                object! {"unit" => unit, "rate" => number_of(draft, "rate")?, "budget" => budget};
            // How a problem is cut follows from its settings, so the form only asks how many pieces to offer.
            let cut = kernel.cut(&params)?;
            let bar = cut.size.saturating_mul(seat_patches(budget));
            (
                cut.size,
                number_of(draft, "count")?.min(cut.count),
                bar,
                reward,
            )
        } else {
            let reward = object! {
                "unit" => unit, "pot" => number_of(draft, "pot")?, "start" => number_of(draft, "start")?,
                "target" => number_of(draft, "target")?,
            };
            (1, 1, proven.1, reward)
        };
        let body = object! {
            "title" => title, "about" => with_cause(&about, cause), "play" => play.name(),
            "task" => object! {"family" => family, "params" => params.clone(), "size" => size, "count" => count},
            "reward" => reward,
            "clock" => object! {
                "opens" => self.engine.now() + pause, "ask" => if sweep { work } else { pause }, "work" => work,
                "open" => pause, "rounds" => rounds,
            },
            "witnesses" => witnesses,
            "seats" => object! {
                "lobby" => LOBBY, "bar" => bar,
                "honors" => if sweep { Vec::new() } else { proven.0 },
            },
        };
        // The same reading that every other computer will do, before anything is signed.
        let terms = self.engine.rehearse(&body)?;
        popperpad_kernels::admit(&terms)?;
        if look {
            let most =
                u64::try_from(terms.most_paid()).unwrap_or(popperpad_commons::value::MAX_INT);
            return Ok(object! {
                "most" => most, "size" => terms.size, "count" => terms.count, "opens" => terms.clock.opens,
                "ends" => window(&terms, terms.clock.rounds - 1).due,
                "witnesses" => terms.witnesses.iter().map(|key| self.person(key)).collect::<Vec<_>>(),
            });
        }
        let entry = self.engine.host(body)?;
        Ok(object! {"ref" => entry.id})
    }

    /// Whose frontiers count toward a seat in a sealed game, and how much checked work there earns one. In the game itself
    /// only a prize does. So without this, nearly everybody would share the places for newcomers until the end.
    ///
    /// These are the frontiers of the owner and of people they know. A stranger could settle anything for made-up keys.
    pub(crate) fn proven(&self) -> (Vec<Key>, u64) {
        let games = self.engine.games();
        let counts = |known: &&Arc<Known>| {
            let (terms, view) = (&known.terms, known.view.as_ref());
            let ours = terms.host == self.engine.me() || self.knows(&terms.host);
            let settled =
                view.is_some_and(|view| !view.game.halted && !view.game.history.earned.is_empty());
            terms.dealt() && ours && settled
        };
        let mut rows: Vec<_> = games.iter().filter(counts).collect();
        rows.sort_by_key(|known| std::cmp::Reverse(known.announced));
        let mut hosts = BTreeSet::new();
        // Each frontier counts in units of its own. The highest of their bars is as hard to reach as in any of them.
        let mut bar = 1;
        for known in rows {
            if hosts.len() < MOST_HONORED || hosts.contains(&known.terms.host) {
                hosts.insert(known.terms.host);
                bar = bar.max(known.terms.bar);
            }
        }
        (hosts.into_iter().collect(), bar)
    }

    /// People who know me both ways and were here last, at most three and an odd number.
    pub(crate) fn witnesses(&self) -> popperpad_commons::Result<Vec<Key>> {
        let mut friends = self.friends()?;
        let seen = |key: &Key| {
            self.engine
                .store
                .head(key)
                .ok()
                .flatten()
                .map_or(0, |head| head.at)
        };
        friends.sort_by_key(|key| std::cmp::Reverse(seen(key)));
        friends.truncate(WITNESSES);
        if friends.len().is_multiple_of(2) {
            friends.pop();
        }
        friends.sort_unstable();
        Ok(friends)
    }
}
