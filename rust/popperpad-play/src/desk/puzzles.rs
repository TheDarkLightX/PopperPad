//! Puzzles by hand. The right answer stays on this side until the owner has answered.

use super::{field, Answer, LocalDesk, Refuse};
use popperpad_commons::value::encode;
use popperpad_commons::{object, Json, Result};
use popperpad_core::json::Map;
use popperpad_kernels::puzzles::{self, Puzzle};
use std::collections::BTreeMap;

/// Puzzles that are open in some window. Older ones are forgotten and can be asked for again.
const MOST_OPEN: usize = 32;

#[derive(Default)]
pub struct Table {
    open: BTreeMap<String, Open>,
}

struct Open {
    puzzle: Puzzle,
    /// Results of a second look that the owner has turned over.
    looked: Vec<String>,
}

impl LocalDesk {
    pub(super) fn solved(&self) -> Result<u64> {
        Ok(self.by_hand().values().sum())
    }

    /// The next puzzle. The same number of solved puzzles always gives the same one, so reloading does not skip it.
    pub(super) fn puzzle(&self, kind: Option<&str>) -> Answer {
        let solved = self.solved()?;
        let tried: u64 = self
            .engine
            .store
            .setting("puzzles-tried")?
            .and_then(|text| text.parse().ok())
            .unwrap_or(0);
        let seed = u64::from_be_bytes(
            self.engine.store.me().private("puzzles")[..8]
                .try_into()
                .expect("8 bytes"),
        );
        let kind = if kind == Some("look") {
            Some("second-look")
        } else {
            kind
        };
        let puzzle = puzzles::make(kind, seed.wrapping_add(tried), solved)?;
        let mut table = self.table();
        if table.open.len() >= MOST_OPEN {
            table.open.pop_first();
        }
        let looked = table
            .open
            .get(&puzzle.id)
            .map(|open| open.looked.clone())
            .unwrap_or_default();
        let shown = puzzle.shown_after(&looked);
        table
            .open
            .insert(puzzle.id.clone(), Open { puzzle, looked });
        Ok(shown)
    }

    pub(super) fn solve(&self, id: &str, body: &Json) -> Answer {
        let (kind, verdict) = {
            let mut table = self.table();
            let gone = || {
                Refuse::new("gone", "That puzzle is no longer open.")
                    .act("Show me another")
                    .status(404)
            };
            let open = table.open.get_mut(id).ok_or_else(gone)?;
            if let Some(look) = body.get("look").and_then(Json::as_str) {
                return Ok(open.puzzle.look(look, &mut open.looked)?);
            }
            let (kind, verdict) = (
                open.puzzle.kind.to_owned(),
                open.puzzle.judge(field(body, "answer")?)?,
            );
            if verdict.over {
                table.open.remove(id);
            }
            (kind, verdict)
        };
        let store = &self.engine.store;
        if verdict.over {
            let tried: u64 = store
                .setting("puzzles-tried")?
                .and_then(|text| text.parse().ok())
                .unwrap_or(0);
            store.set_setting("puzzles-tried", Some(&(tried + 1).to_string()))?;
        }
        if verdict.right {
            let mut by_hand = self.by_hand();
            *by_hand.entry(kind).or_insert(0) += 1;
            let rows: Map = by_hand
                .into_iter()
                .map(|(kind, count)| (kind, count.into()))
                .collect();
            let text = String::from_utf8(encode(&rows.into())?).expect("JSON is text");
            store.set_setting("by-hand", Some(&text))?;
            self.engine.ring();
        }
        let more = object! {"xp" => u64::from(verdict.right), "next" => verdict.over.then(|| "next".to_owned())};
        Ok(super::with(verdict.shown, more))
    }
}
