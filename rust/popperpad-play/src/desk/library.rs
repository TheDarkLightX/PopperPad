//! The library: what finished work says, and checking it again on this computer.

use super::games::{everybody, pay_text};
use super::{unknown, Answer, LocalDesk, Refuse};
use crate::engine::{best_answer, Known, View};
use crate::events::grouped;
use popperpad_commons::name::Ref;
use popperpad_commons::pages::Settle;
use popperpad_commons::rounds::World;
use popperpad_commons::terms::{Play, Terms};
use popperpad_commons::{object, Json};
use std::time::Instant;

/// Results checked again when somebody presses "Check it myself": enough to feel sure, quick enough to wait for.
const SAMPLE: usize = 24;

impl LocalDesk {
    pub(super) fn library(&self, query: &str) -> Answer {
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let mut items: Vec<(u64, Json)> = Vec::new();
        for known in self.engine.games() {
            let Some(view) = &known.view else { continue };
            let Some((at, item)) = self.finding(&known, view) else {
                continue;
            };
            let text = [
                item.get("claim"),
                item.get("state"),
                item.get("by").and_then(|by| by.get("name")),
            ]
            .map(|part| {
                part.and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_lowercase()
            })
            .join(" ");
            if words.iter().all(|word| text.contains(word)) {
                items.push((at, item));
            }
        }
        items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(object! {"items" => items.into_iter().map(|(_, item)| item).collect::<Vec<_>>()})
    }

    /// What a problem established so far, if anything.
    fn finding(&self, known: &Known, view: &View) -> Option<(u64, Json)> {
        let terms = &known.terms;
        let settled = view
            .game
            .rounds
            .iter()
            .filter(|round| round.settle.is_some());
        let at = settled
            .map(|round| popperpad_commons::rounds::window(terms, round.n).due)
            .max()?;
        let checks = view.game.history.earned.len();
        let (state, rests_on) = match terms.play {
            // Whether a finished search proves more than its own cases is for its text to say, so the stamp does not.
            Play::Sweep => {
                let done = view.game.history.low + view.game.history.done.len() as u64;
                let whole = done == terms.count;
                let state = if view.game.halted {
                    "not settled"
                } else if whole {
                    "all checked"
                } else {
                    "stands so far"
                };
                (
                    state,
                    format!(
                        "{} of {} patches checked",
                        grouped(done),
                        grouped(terms.count)
                    ),
                )
            }
            Play::Duel => match best_answer(view).filter(|(_, score, _)| *score > 0) {
                Some(_) => (
                    "settled",
                    "One answer settles it, and every computer can check that answer".to_owned(),
                ),
                None => match everybody(view).len() {
                    0 => return None, // nobody has looked, so there is nothing to tell
                    1 => (
                        "stands so far",
                        "One person looked and found nothing against it".to_owned(),
                    ),
                    tried => (
                        "stands so far",
                        format!("{tried} people looked and found nothing against it"),
                    ),
                },
            },
            Play::Relay | Play::Field => {
                let (_, score, _) = best_answer(view)?;
                let words = popperpad_kernels::get(&terms.family)?.words(&terms.params, score);
                ("best so far", format!("The best answer has {words}"))
            }
        };
        let item = object! {
            "ref" => terms.id, "claim" => terms.title.as_str(), "state" => state, "by" => self.person(&terms.host),
            "checks" => checks, "rests_on" => rests_on, "at" => at, "pay_text" => pay_text(terms),
        };
        Some((at, item))
    }

    /// Run the check here, on the bytes that are here, without looking at any earlier result.
    pub(super) fn recheck(&self, id: &Ref) -> Answer {
        let Some(known) = self.engine.game(id) else {
            return self.recheck_order(id);
        };
        let view = known
            .view
            .as_ref()
            .ok_or_else(|| Refuse::new("reading", "Still reading this one. Try again soon."))?;
        let began = Instant::now();
        let (ok, say) = match known.terms.play {
            Play::Sweep => self.recheck_patches(&known.terms, view),
            _ => self.recheck_best(&known.terms, view),
        };
        let ms = u64::try_from(began.elapsed().as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        Ok(object! {"ok" => ok, "say" => say, "ms" => ms})
    }

    /// The answer to a request, checked again.
    fn recheck_order(&self, id: &Ref) -> Answer {
        let book = self.engine.book();
        let deal = book.deals.get(id).ok_or_else(unknown)?;
        let Some((_, _, raw)) = self.answered(deal) else {
            return Ok(
                object! {"ok" => false, "say" => "No answer that holds has reached this computer yet.", "ms" => 1},
            );
        };
        let began = Instant::now();
        let ok = self.engine.check_order(id, &raw).is_ok();
        let ms = u64::try_from(began.elapsed().as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let say = if ok {
            "Checked again here. It holds."
        } else {
            "It does not hold here. Don't build on this."
        };
        Ok(object! {"ok" => ok, "say" => say, "ms" => ms})
    }

    fn recheck_patches(&self, terms: &Terms, view: &View) -> (bool, String) {
        let rows: Vec<_> = view
            .game
            .rounds
            .iter()
            .filter_map(|round| match &round.settle {
                Some(Settle::Paid(page)) => Some((round.n, &page.results)),
                _ => None,
            })
            .flat_map(|(n, rows)| rows.iter().map(move |row| (n, row)))
            .collect();
        if rows.is_empty() {
            return (false, "Nothing has been checked yet.".into());
        }
        // Spread over everything, so that no corner stays unseen by everybody.
        let step = rows.len().div_ceil(SAMPLE);
        let (mut good, mut cases) = (0, 0);
        for (n, (who, shard, line, units)) in rows.iter().step_by(step) {
            let said = view
                .facts
                .results
                .get(n)
                .and_then(|table| table.get(&(*who, *shard)));
            let said = said.and_then(|versions| versions.iter().find(|said| said.mark.id == *line));
            let Some(raw) = said.and_then(|said| self.engine.blob(&said.what)) else {
                return (
                    false,
                    "We could not check it. An answer it rests on has not reached this computer."
                        .into(),
                );
            };
            if popperpad_kernels::score(terms, Some(*shard), &raw, None).ok() != Some(*units) {
                return (
                    false,
                    format!("Patch {shard} does not hold. Don't build on this."),
                );
            }
            good += 1;
            cases += units;
        }
        let more = if step > 1 {
            ", spread over all of it"
        } else {
            ""
        };
        (
            true,
            format!(
                "Checked again here: {good} patches with {} cases{more}. All of them hold.",
                grouped(cases)
            ),
        )
    }

    fn recheck_best(&self, terms: &Terms, view: &View) -> (bool, String) {
        let Some((_, score, name)) = best_answer(view) else {
            return (false, "Nobody has answered yet.".into());
        };
        let Some(raw) = self.engine.blob(&name) else {
            return (
                false,
                "We could not check it. The answer it rests on has not reached this computer."
                    .into(),
            );
        };
        let drawn = view
            .game
            .rounds
            .iter()
            .rev()
            .find_map(|round| match &round.settle {
                Some(Settle::Scored(page)) if page.scores.iter().any(|row| row.2 == score) => {
                    page.seed
                }
                _ => None,
            });
        let holds = popperpad_kernels::score(terms, None, &raw, drawn.as_ref()).ok() == Some(score);
        if holds {
            let words = popperpad_kernels::get(&terms.family)
                .map(|family| family.words(&terms.params, score));
            (
                true,
                format!(
                    "Checked again here. It holds: {}.",
                    words.unwrap_or_else(|| grouped(score))
                ),
            )
        } else {
            (false, "It does not hold here. Don't build on this.".into())
        }
    }
}
