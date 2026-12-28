//! Keeping a file for pay, one window after another.
//!
//! In each window the owner may ask for random pieces. A right answer earns the price of that window, and so does a
//! window the owner let pass without asking. Whether it passed can only be read from the owner's own feed, so a quiet
//! owner can still put a question into an old window.

use crate::arena::{Arena, Case, Game, Kind, Side};

/// Enough to lose one window, notice it, and be tempted again.
pub const WINDOWS: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// The keeper goes on although the owner has fallen silent.
    NeverLooks,
    /// An answer counts when the owner says so.
    Confirms,
    /// A window is paid although its question was never answered.
    UnansweredPays,
}

/// The owner, against an honest keeper who has the file and answers every question it sees in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keeper(pub Option<Broken>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// A window has begun.
    Open,
    Asked,
    /// It is over, and the keeper decides whether to go on.
    Ended,
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shelf {
    pub phase: Phase,
    pub window: u8,
    /// Windows that are over, had no question, and are not behind the owner's feed yet.
    pub quiet: u8,
    pub paid: u8,
    /// Questions that were answered right and in time.
    pub answered: u8,
    /// Windows in which the file was kept and that will not be paid.
    pub lost: u8,
    /// Windows whose question went unanswered.
    pub failed: u8,
    pub proof: bool,
}

const START: Shelf = Shelf {
    phase: Phase::Open,
    window: 0,
    quiet: 0,
    paid: 0,
    answered: 0,
    lost: 0,
    failed: 0,
    proof: false,
};

impl Shelf {
    const fn next(self) -> Self {
        Self {
            window: self.window + 1,
            phase: Phase::Ended,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Ask,
    WriteOnWithoutAsking,
    GoQuiet,
    Answer,
    GoOn,
    StayQuiet,
    AskWithOldDates,
    WriteOn,
    TellTwoStories,
    ConfirmTheAnswer,
    SayItNeverCame,
}

impl Game for Keeper {
    type State = Shelf;
    type Move = Move;

    fn start(&self) -> Shelf {
        START
    }

    fn moves(&self, state: &Shelf) -> (Side, Vec<(Move, Shelf)>) {
        let s = *state;
        let looks = self.0 != Some(Broken::NeverLooks);
        // A line of the owner passes every window before it.
        let heard = Shelf {
            paid: s.paid + s.quiet,
            quiet: 0,
            ..s
        };
        match s.phase {
            Phase::Over => (Side::Honest, Vec::new()),
            Phase::Open => {
                let asked = Shelf {
                    phase: Phase::Asked,
                    ..heard
                };
                let quiet = Shelf {
                    quiet: s.quiet + 1,
                    ..s
                };
                let passed = Shelf {
                    paid: heard.paid + 1,
                    ..heard
                };
                let moves = vec![
                    (Move::Ask, asked),
                    (Move::WriteOnWithoutAsking, passed.next()),
                    (Move::GoQuiet, quiet.next()),
                ];
                (Side::Others, moves)
            }
            Phase::Asked => {
                let answered = Shelf {
                    answered: s.answered + 1,
                    ..s
                };
                let paid = Shelf {
                    paid: s.paid + 1,
                    ..answered
                };
                if self.0 == Some(Broken::Confirms) {
                    let moves = vec![
                        (Move::ConfirmTheAnswer, paid.next()),
                        (Move::SayItNeverCame, answered.next()),
                    ];
                    (Side::Others, moves)
                } else {
                    (Side::Honest, vec![(Move::Answer, paid.next())])
                }
            }
            Phase::Ended if s.window < WINDOWS && !(looks && s.quiet > 0) => {
                let next = Shelf {
                    phase: Phase::Open,
                    ..s
                };
                (Side::Honest, vec![(Move::GoOn, next)])
            }
            Phase::Ended => {
                let gone = Shelf {
                    lost: s.quiet,
                    quiet: 0,
                    phase: Phase::Over,
                    ..s
                };
                let back = Shelf {
                    phase: Phase::Over,
                    ..heard
                };
                let caught = Shelf {
                    paid: 0,
                    proof: true,
                    ..gone
                };
                let moves = vec![
                    (Move::StayQuiet, gone),
                    (Move::AskWithOldDates, gone),
                    (Move::WriteOn, back),
                    (Move::TellTwoStories, caught),
                ];
                (Side::Others, moves)
            }
        }
    }
}

/// The keeper, against an honest owner who asks in every window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner(pub Option<Broken>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Ask,
    Right,
    Wrong,
    Late,
    Nothing,
    PiecesOfAnotherFile,
}

impl Game for Owner {
    type State = Shelf;
    type Move = Reply;

    fn start(&self) -> Shelf {
        START
    }

    fn moves(&self, state: &Shelf) -> (Side, Vec<(Reply, Shelf)>) {
        let s = *state;
        if s.window == WINDOWS {
            return (Side::Honest, Vec::new());
        }
        if s.phase != Phase::Asked {
            let asked = Shelf {
                phase: Phase::Asked,
                ..s
            };
            return (Side::Honest, vec![(Reply::Ask, asked)]);
        }
        let paid = Shelf {
            paid: s.paid + 1,
            ..s
        };
        let pays = self.0 == Some(Broken::UnansweredPays);
        let missed = Shelf {
            failed: s.failed + 1,
            paid: s.paid + u8::from(pays),
            ..s
        };
        let bad = [
            Reply::Wrong,
            Reply::Late,
            Reply::Nothing,
            Reply::PiecesOfAnotherFile,
        ];
        let mut moves = vec![(Reply::Right, paid.next())];
        moves.extend(bad.map(|reply| (reply, missed.next())));
        (Side::Others, moves)
    }
}

// --- cases ---------------------------------------------------------------------------------------------------------

const QUIET: &str = "Does a quiet owner cost the keeper one window's pay at most?";
const EARNS: &str = "Does every right answer earn its window, or leave proof?";
const CHARGED: &str = "Is an owner never charged for a question that went unanswered?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Rule};
    let keeper = |name, asks, kind, broken, bad: fn(&Shelf) -> bool| Case {
        name,
        asks,
        kind,
        arena: Arena::never(&Keeper(broken), bad),
    };
    let owner = |name, kind, broken| Case {
        name,
        asks: CHARGED,
        kind,
        arena: Arena::never(&Owner(broken), |s| s.paid + s.failed > s.window),
    };
    let costly = |s: &Shelf| s.lost > 1 && !s.proof;
    let cheated = |s: &Shelf| s.paid < s.answered && !s.proof;
    vec![
        keeper("keep-quiet-owner", QUIET, Rule, None, costly),
        keeper(
            "keep-quiet-owner-keeper-never-looks",
            QUIET,
            Defect,
            Some(Broken::NeverLooks),
            costly,
        ),
        keeper("keep-answered-is-paid", EARNS, Rule, None, cheated),
        keeper(
            "keep-owner-must-confirm",
            EARNS,
            Defect,
            Some(Broken::Confirms),
            cheated,
        ),
        owner("keep-owner", Rule, None),
        owner(
            "keep-owner-unanswered-pays",
            Defect,
            Some(Broken::UnansweredPays),
        ),
    ]
}
