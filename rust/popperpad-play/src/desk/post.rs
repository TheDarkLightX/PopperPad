//! Posting a problem of one's own.

use super::games::with_cause;
use super::{number_of, text_of, Answer, LocalDesk, Refuse};
use popperpad_commons::name::Key;
use popperpad_commons::terms::Play;
use popperpad_commons::{object, Json};
use popperpad_kernels::Use;

/// The parts of a round that are not work: an hour is enough for computers that are on, and shorter rounds use as
/// much as their work takes.
const LONGEST_PAUSE: u64 = 3_600;
/// Three witnesses keep a game going when one computer is off, and two of them outvote a dishonest one.
const WITNESSES: usize = 3;
/// Checked units that earn a seat: the work of two patches, so that a seat costs more than it gives at once.
const SEAT_PATCHES: u64 = 2;
/// Newcomers share this many seats, so a crowd of new keys gets no more than four people do.
const LOBBY: u64 = 4;

#[must_use]
pub fn families() -> Json {
    let rows: Vec<Json> = popperpad_kernels::all()
        .iter()
        .map(|family| {
            let plays: Vec<&str> = family
                .uses()
                .iter()
                .map(|usage| match usage {
                    Use::Game(play) => play.name(),
                    Use::Order => "order",
                })
                .collect();
            object! {
                "name" => family.name(), "title" => family.title(), "about" => family.about(), "plays" => plays,
                "example" => family.example(), "fields" => family.fields(), "piece" => family.piece(),
                "cause" => family.cause(), "measure" => family.measure(),
                "cut" => family.cut(&family.example()).ok().map(|cut| object! {"size" => cut.size, "count" => cut.count}),
            }
        })
        .collect();
    object! {"families" => rows}
}

impl LocalDesk {
    pub(super) fn post_problem(&self, draft: &Json) -> Answer {
        let play = draft.get("play").and_then(Json::as_str).and_then(Play::of);
        let play = play.ok_or_else(|| Refuse::new("play", "Choose how people should work on it."))?;
        let family = text_of(draft, "family")?;
        let kernel = popperpad_kernels::get(&family)
            .filter(|kernel| kernel.uses().contains(&Use::Game(play)))
            .ok_or_else(|| Refuse::new("family", "This kind of problem can't be played this way."))?;
        let params = super::field(draft, "params")?;
        kernel.admit(params)?;
        let (title, about) = (text_of(draft, "title")?, text_of(draft, "about")?);
        let cause = draft.get("cause").and_then(Json::as_str).unwrap_or_default().trim();
        let (work, rounds) = (number_of(draft, "work")?, number_of(draft, "rounds")?);
        let pause = work.min(LONGEST_PAUSE);
        let sweep = play == Play::Sweep;
        let witnesses = self.witnesses()?;
        if !sweep && witnesses.is_empty() {
            return Err(Refuse::new("witness", "Sealed answers need somebody besides you who sees them arrive.")
                .act("Invite a friend first"));
        }
        let unit = draft.get("unit").and_then(Json::as_str).unwrap_or("credits");
        let (size, count, reward) = if sweep {
            let reward = object! {
                "unit" => unit, "rate" => number_of(draft, "rate")?, "budget" => number_of(draft, "budget")?,
            };
            // How a problem is cut follows from its settings, so the form only asks how many pieces to offer.
            let cut = kernel.cut(params)?;
            (cut.size, number_of(draft, "count")?.min(cut.count), reward)
        } else {
            let reward = object! {
                "unit" => unit, "pot" => number_of(draft, "pot")?, "start" => number_of(draft, "start")?,
                "target" => number_of(draft, "target")?,
            };
            (1, 1, reward)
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
                "lobby" => LOBBY, "bar" => if sweep { size.saturating_mul(SEAT_PATCHES) } else { 1 },
                "honors" => Vec::<Key>::new(),
            },
        };
        // The same reading that every other computer will do, before anything is signed.
        popperpad_kernels::admit(&self.engine.rehearse(&body)?)?;
        let entry = self.engine.host(body)?;
        Ok(object! {"ref" => entry.id})
    }

    /// People who know me both ways and were here last, at most three and an odd number.
    fn witnesses(&self) -> popperpad_commons::Result<Vec<Key>> {
        let mut friends = self.friends()?;
        let seen = |key: &Key| self.engine.store.head(key).ok().flatten().map_or(0, |head| head.at);
        friends.sort_by_key(|key| std::cmp::Reverse(seen(key)));
        friends.truncate(WITNESSES);
        if friends.len().is_multiple_of(2) {
            friends.pop();
        }
        friends.sort_unstable();
        Ok(friends)
    }
}
