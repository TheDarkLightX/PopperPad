//! How the tests of a level field are drawn, second by second.
//!
//! Every witness has promised a chain of secret values. The lock holds if most witnesses stamped it before the middle
//! of the window. A witness who sees the lock shows its value for the round. The seed mixes the lock with
//! the values that count, and a value counts when another witness stamped it before the end. A round needs `few` such
//! values, because then one of them comes from an honest witness, and honest values are secret until the lock is out.
//! A host cannot write a second lock for the same round without telling two stories.
//!
//! The honest witnesses follow a program here. What one of them sees, all of them see in the next part of the window.
//! The others choose who sees what, and when.

use crate::arena::{Arena, Case, Game, Kind, Side};
use std::collections::BTreeSet;

/// When the program of an honest witness shows its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// As soon as it sees the lock, unless it can prove that too many witnesses missed it.
    MayHold,
    /// Only once it sees that most witnesses stamped the lock in time.
    Holds,
    /// The same, but after the middle it also wants to see the values of others: one in the first part, two in the
    /// second and so on. If one honest witness shows its value, there is time for all of them.
    HoldsAndOthersShow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draw {
    pub named: u8,
    pub honest: u8,
    pub when: When,
    /// The lock has to be stamped by the middle, and not just by the end.
    pub middle: bool,
    /// A round needs `few` values.
    pub floor: bool,
    /// Players open when they see `few` values with `few` stamps each, and not already on the lock.
    pub patient: bool,
}

/// What the code does, with one bad witness of three.
pub const DRAW: Draw = Draw {
    named: 3,
    honest: 2,
    when: When::MayHold,
    middle: true,
    floor: true,
    patient: true,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Before the middle is part 0.
    Part(u8),
    Page,
    Scored {
        honest: u8,
        others: u8,
    },
    PutOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct State {
    pub phase: Phase,
    /// Honest witnesses that stamped the lock in time. Before that the lock is not out.
    pub stamped: u8,
    /// Honest values that every honest witness has seen and stamped.
    pub known: u8,
    /// Honest values that came too late for another honest stamp.
    pub alone: u8,
    /// Values of the others that every honest witness has stamped.
    pub given: u8,
    /// Values of the others that only one honest witness saw in time.
    pub slipped: u8,
    /// Every honest witness has seen that the lock is in time.
    pub sure: bool,
    /// Every honest witness has seen the lock.
    pub out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// What happens in one part of the window.
    Pass {
        /// So many honest witnesses see the lock in time to stamp it.
        stamp: u8,
        /// So many honest witnesses are shown what they wait for, and nobody else yet.
        drop: u8,
        /// So many values of the others are out by now.
        give: u8,
    },
    /// The host names the values that count.
    Name { honest: u8, others: u8 },
    /// The others do not show their stamps on the lock, so it did not hold.
    LetTheLockFail,
}

impl Draw {
    #[must_use]
    pub const fn most(&self) -> u8 {
        self.named / 2 + 1
    }

    #[must_use]
    pub const fn few(&self) -> u8 {
        self.named - self.most() + 1
    }

    #[must_use]
    pub const fn others(&self) -> u8 {
        self.named - self.honest
    }

    #[must_use]
    pub const fn strong(&self) -> bool {
        self.honest >= self.most()
    }

    /// One part for each witness that may be bad, one more for the honest answer and one for the last stamps.
    const fn last(&self) -> u8 {
        self.few() + 1
    }

    /// How many values of others the program wants to see in this part. `None`: it keeps its own.
    fn wants(&self, part: u8) -> Option<u8> {
        match self.when {
            When::MayHold | When::Holds => Some(0),
            When::HoldsAndOthersShow => (part < self.last()).then_some(part),
        }
    }

    fn pass(&self, s: State, part: u8) -> Vec<(Move, State)> {
        let last = part == self.last();
        // Whoever waits for the proof that the lock holds has it when it shows its value.
        let shows_proof = self.when != When::MayHold;
        let stamps = if s.stamped == 0 && (part == 0 || !self.middle) {
            0..=self.honest
        } else {
            0..=0
        };
        let mut out = Vec::new();
        for stamp in stamps {
            let stamped = s.stamped + stamp;
            // The others can add their own stamps with old dates whenever it suits them.
            let provable = stamped + self.others() >= self.most();
            for give in s.given..=self.others() {
                let left = self.honest - s.known;
                let enough = |seen: u8| self.wants(part).is_some_and(|want| seen >= want);
                let drops = if self.when == When::MayHold {
                    // Whoever has seen it by now, and perhaps those who are seeing it just now.
                    if s.out {
                        left..=left
                    } else {
                        0..=stamp.min(left)
                    }
                } else if s.sure && enough(s.known + s.given) {
                    left..=left
                } else if provable && enough(s.known + give) {
                    0..=left
                } else {
                    0..=0
                };
                for drop in drops {
                    let next = State {
                        phase: if last {
                            Phase::Page
                        } else {
                            Phase::Part(part + 1)
                        },
                        stamped,
                        known: if last { s.known } else { s.known + drop },
                        alone: if last { drop } else { 0 },
                        given: if last { s.given } else { give },
                        slipped: if last { give - s.given } else { 0 },
                        sure: s.sure
                            || !last && (stamped >= self.most() || shows_proof && drop > 0),
                        out: s.out || !last && stamped > 0,
                    };
                    out.push((Move::Pass { stamp, drop, give }, next));
                }
            }
        }
        out
    }

    /// Values that cannot be left out, honest ones and the others'. The own date of whoever shows a value counts as well.
    #[must_use]
    pub fn fixed(&self, s: &State) -> (u8, u8) {
        let had = |witnesses: u8, values: u8| if witnesses >= self.few() { values } else { 0 };
        let honest = had(self.honest, s.known) + had(1, s.alone);
        let others = had(self.honest + 1, s.given) + had(2, s.slipped);
        (honest, others)
    }

    /// Values that may count. Two bad witnesses can confirm each other at any time, with old dates.
    #[must_use]
    pub fn possible(&self, s: &State) -> (u8, u8) {
        let confirmed = self.others() > 0 || self.named == 1;
        let others = if self.others() > 1 {
            self.others()
        } else {
            s.given + s.slipped
        };
        (s.known + if confirmed { s.alone } else { 0 }, others)
    }

    /// The others can still say that the lock did not hold.
    fn may_fail(&self, s: &State) -> bool {
        let proven = s.sure || s.alone > 0 && self.when != When::MayHold;
        s.stamped < self.most() && !proven
    }

    fn page(&self, s: State) -> Vec<(Move, State)> {
        let (low, high) = (self.fixed(&s), self.possible(&s));
        let mut out = Vec::new();
        if self.may_fail(&s) {
            let phase = Phase::PutOff;
            out.push((Move::LetTheLockFail, State { phase, ..s }));
        }
        if s.stamped + self.others() < self.most() {
            return out;
        }
        for honest in low.0..=high.0 {
            for others in low.1..=high.1 {
                let scored = !self.floor || honest + others >= self.few();
                let phase = if scored {
                    Phase::Scored { honest, others }
                } else {
                    Phase::PutOff
                };
                out.push((Move::Name { honest, others }, State { phase, ..s }));
            }
        }
        out
    }

    /// Whether a player had a reason to open.
    #[must_use]
    pub fn opened(&self, s: &State) -> bool {
        let (honest, others) = self.fixed(s);
        // The program shows a player that the lock holds as soon as honest witnesses can prove it.
        let holds = !self.may_fail(s) && s.stamped + self.others() >= self.most();
        holds && (!self.patient || honest + others >= self.few())
    }

    /// The most outcomes the others can choose from in one round once they know the honest values: seeds, and putting
    /// the round off.
    #[must_use]
    pub fn choices(&self) -> u64 {
        let (states, _) = crate::arena::reach(self);
        let out = states.iter().filter(|s| s.known + s.alone > 0);
        out.map(|s| self.outcomes(s)).max().unwrap_or(1)
    }

    fn outcomes(&self, from: &State) -> u64 {
        let (mut ends, mut seen) = (BTreeSet::new(), BTreeSet::from([*from]));
        let mut next = vec![*from];
        while let Some(s) = next.pop() {
            for (step, to) in self.moves(&s).1 {
                match (step, to.phase) {
                    (_, Phase::PutOff) => drop(ends.insert(None)),
                    (_, Phase::Scored { honest, others }) => {
                        ends.insert(Some((honest - from.known, others)));
                    }
                    // Before another honest value is out, nobody can choose with an eye on it.
                    (Move::Pass { drop: 0, .. }, _) if seen.insert(to) => next.push(to),
                    _ => {}
                }
            }
        }
        let ways = |(honest, others)| pick(from.alone, honest) * pick(self.others(), others);
        ends.into_iter().map(|end| end.map_or(1, ways)).sum()
    }
}

/// Ways to pick `some` out of `all`.
fn pick(all: u8, some: u8) -> u64 {
    (0..u64::from(some)).fold(1, |ways, k| ways * (u64::from(all) - k) / (k + 1))
}

impl Game for Draw {
    type State = State;
    type Move = Move;

    fn start(&self) -> State {
        State {
            phase: Phase::Part(0),
            stamped: 0,
            known: 0,
            alone: 0,
            given: 0,
            slipped: 0,
            sure: false,
            out: false,
        }
    }

    fn moves(&self, state: &State) -> (Side, Vec<(Move, State)>) {
        match state.phase {
            Phase::Part(part) => (Side::Others, self.pass(*state, part)),
            Phase::Page => (Side::Others, self.page(*state)),
            Phase::Scored { .. } | Phase::PutOff => (Side::Honest, Vec::new()),
        }
    }
}

/// No honest value is in the seed, so the others knew it before they wrote the lock.
#[must_use]
pub fn rigged(s: &State) -> bool {
    matches!(s.phase, Phase::Scored { honest: 0, .. })
}

/// An honest witness did everything right, and its value does not count.
#[must_use]
pub fn wronged(game: &Draw, s: &State) -> bool {
    matches!(s.phase, Phase::Scored { honest, .. } if honest < game.honest)
}

/// The others have seen honest values and get another draw.
#[must_use]
pub fn drawn_again(s: &State) -> bool {
    s.phase == Phase::PutOff && s.known + s.alone > 0
}

// --- cases ---------------------------------------------------------------------------------------------------------

const RIGGED: &str = "Can the others never know the tests before the answers are locked in?";
const SCORED: &str = "Is every answer that was opened by the rules scored?";
const STRUCK: &str =
    "Does the value of every honest witness count, so that none is struck for nothing?";
const AGAIN: &str = "Once an honest value is out, do the others never get another draw?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule, Wanted};
    let of = |named, honest| Draw {
        named,
        honest,
        ..DRAW
    };
    let steps = |game: Draw| Draw {
        when: When::HoldsAndOthersShow,
        ..game
    };
    let mut out = Vec::new();
    for (name, kind, game) in [
        ("draw-two-honest-of-three", Rule, DRAW),
        ("draw-five-honest-of-eight", Rule, of(8, 5)),
        ("draw-one-witness", Rule, of(1, 1)),
        ("draw-half-of-four-honest", Rule, of(4, 2)),
        ("draw-one-honest-of-three", Limit, of(3, 1)),
        // Either of the two is enough while all honest witnesses are awake.
        (
            "draw-in-one-moment-without-a-floor",
            Defect,
            Draw {
                floor: false,
                middle: false,
                ..DRAW
            },
        ),
    ] {
        out.push(Case {
            name,
            asks: RIGGED,
            kind,
            arena: Arena::never(&game, rigged),
        });
    }
    let hasty = Draw {
        patient: false,
        ..DRAW
    };
    for (name, kind, game) in [
        ("draw-open-on-values", Rule, DRAW),
        (
            "draw-open-on-the-lock-in-one-moment",
            Defect,
            Draw {
                middle: false,
                ..hasty
            },
        ),
    ] {
        out.push(Case {
            name,
            asks: SCORED,
            kind,
            arena: Arena::never(&game, |s| s.phase == Phase::PutOff && game.opened(s)),
        });
    }
    let one_moment = Draw {
        middle: false,
        ..DRAW
    };
    let proof = Draw {
        when: When::Holds,
        ..DRAW
    };
    for (name, kind, game) in [
        ("draw-honest-values-count", Rule, DRAW),
        ("draw-honest-values-count-in-one-moment", Defect, one_moment),
        ("draw-honest-values-wait-for-proof", Defect, proof),
    ] {
        out.push(Case {
            name,
            asks: STRUCK,
            kind,
            arena: Arena::never(&game, |s| wronged(&game, s)),
        });
    }
    for (name, kind, game) in [
        ("draw-again", Limit, DRAW),
        ("draw-again-step-by-step", Wanted, steps(DRAW)),
    ] {
        out.push(Case {
            name,
            asks: AGAIN,
            kind,
            arena: Arena::never(&game, drawn_again),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three and five witnesses are what the form offers. Eight is the most that a game can name.
    fn games() -> impl Iterator<Item = Draw> {
        let small = (1..=5).flat_map(|named| (0..=named).map(move |honest| (named, honest)));
        small.chain([(7, 4), (8, 5)]).map(|(named, honest)| Draw {
            named,
            honest,
            ..DRAW
        })
    }

    #[test]
    fn what_holds_if_most_witnesses_are_honest() {
        for game in games() {
            let holds = |bad: &dyn Fn(&State) -> bool| Arena::never(&game, bad).holds();
            // Half is enough: a lock cannot hold unless one of them has seen it.
            assert_eq!(holds(&rigged), game.honest >= game.few(), "{game:?}");
            if game.strong() {
                assert!(holds(&|s| s.phase == Phase::PutOff && game.opened(s)));
                assert!(holds(&|s| wronged(&game, s)));
            }
        }
    }

    /// How many outcomes the others can choose from in one round: each of their own values counts or not, and today
    /// they can also let the lock fail.
    #[test]
    fn how_much_choice_a_draw_leaves() {
        for game in games().filter(Draw::strong) {
            let bad = game.others();
            let as_is = 1 << bad;
            assert_eq!(game.choices(), as_is + u64::from(bad > 0), "{game:?}");
            let steps = Draw {
                when: When::HoldsAndOthersShow,
                ..game
            };
            assert_eq!(steps.choices(), as_is, "{game:?}");
            assert!(Arena::never(&steps, drawn_again).holds());
            // Waiting for the proof alone is worse: the proof can come in the last moment, to one witness at a time.
            let proof = Draw {
                when: When::Holds,
                ..game
            };
            assert_eq!(proof.choices() > game.choices(), bad > 0, "{game:?}");
        }
        let proof = |named, honest| {
            let when = When::Holds;
            let game = Draw {
                named,
                honest,
                when,
                ..DRAW
            };
            game.choices()
        };
        assert_eq!([proof(3, 2), proof(5, 3)], [4, 17]);
    }
}
