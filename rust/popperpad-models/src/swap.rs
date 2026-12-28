//! One order between two people who do not trust each other.
//!
//! An order is a signed promise by the one who asks, so a right answer completes the deal and nobody has to approve
//! it. In the first game the helper is honest and must not give an answer away for nothing. In the second the one who
//! asks is honest and must not pay without a right answer.

use crate::arena::{Arena, Case, Game, Kind, Side};

/// One rule taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// The helper is paid when the other one says yes.
    Approval,
    /// Promises offered in an open order can still be spent elsewhere.
    NotSetAside,
    /// The price is due whether or not there is an answer.
    PayFirst,
}

/// The one who asks, against an honest helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Helper(pub Option<Broken>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Backing {
    /// New promises by whoever asks.
    Own,
    /// Somebody else's promises, which they hold.
    Held,
    /// They do not have what they offer.
    Short,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Start,
    Offered,
    Working,
    Ready,
    Delivered,
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Order {
    pub phase: Phase,
    pub backing: Backing,
    /// Others have read the answer.
    pub public: bool,
    pub entitled: bool,
    /// Somebody told two stories, and there is proof.
    pub proof: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Offer(Backing),
    Decline,
    Work,
    Wait,
    SpendThemAgain,
    TellTwoStories,
    KeepTheAnswer,
    Deliver,
    SayNothing,
    HandInTheSameAnswerAsAFriend,
    TheIssuerTellsTwoStories,
    Approve,
    Refuse,
}

impl Game for Helper {
    type State = Order;
    type Move = Move;

    fn start(&self) -> Order {
        Order {
            phase: Phase::Start,
            backing: Backing::Own,
            public: false,
            entitled: false,
            proof: false,
        }
    }

    fn moves(&self, state: &Order) -> (Side, Vec<(Move, Order)>) {
        let s = *state;
        let to = |phase| Order { phase, ..s };
        let over = to(Phase::Over);
        let entitled = |yes| Order {
            entitled: yes,
            ..over
        };
        let proven = |s: Order| Order { proof: true, ..s };
        // What a second use of the same promises leaves for this order.
        let again = |s: Order| Order {
            backing: if self.0 == Some(Broken::NotSetAside) {
                Backing::Short
            } else {
                s.backing
            },
            ..s
        };
        match s.phase {
            Phase::Start => {
                let offer = |backing| {
                    let next = Order {
                        backing,
                        ..to(Phase::Offered)
                    };
                    (Move::Offer(backing), next)
                };
                let all = [Backing::Own, Backing::Held, Backing::Short];
                (Side::Others, all.map(offer).into())
            }
            // Everybody can see whether the price is covered, so a careful helper looks first.
            Phase::Offered if s.backing == Backing::Short => {
                (Side::Honest, vec![(Move::Decline, over)])
            }
            Phase::Offered => (Side::Honest, vec![(Move::Work, to(Phase::Working))]),
            Phase::Working => {
                let ready = to(Phase::Ready);
                let mut moves = vec![
                    (Move::Wait, ready),
                    (Move::TellTwoStories, proven(ready)),
                ];
                if s.backing == Backing::Held {
                    moves.push((Move::SpendThemAgain, again(ready)));
                }
                (Side::Others, moves)
            }
            Phase::Ready => {
                let bad = s.proof || s.backing == Backing::Short;
                let out = Order {
                    public: true,
                    ..to(Phase::Delivered)
                };
                let step = if bad {
                    (Move::KeepTheAnswer, over)
                } else {
                    (Move::Deliver, out)
                };
                (Side::Honest, vec![step])
            }
            Phase::Delivered if self.0 == Some(Broken::Approval) => {
                let moves = vec![
                    (Move::Approve, entitled(true)),
                    (Move::Refuse, over),
                    (Move::SayNothing, over),
                ];
                (Side::Others, moves)
            }
            Phase::Delivered => {
                let mut moves = vec![
                    (Move::SayNothing, entitled(true)),
                    (Move::HandInTheSameAnswerAsAFriend, entitled(true)),
                    // The order may be cut off with the feed. The two stories show whose doing it was.
                    (Move::TellTwoStories, proven(over)),
                ];
                if s.backing == Backing::Held {
                    let spent = again(s).backing == Backing::Held;
                    moves.push((Move::SpendThemAgain, entitled(spent)));
                    moves.push((Move::TheIssuerTellsTwoStories, proven(over)));
                }
                (Side::Others, moves)
            }
            Phase::Over => (Side::Honest, Vec::new()),
        }
    }
}

/// The answer was given away for nothing.
#[must_use]
pub fn lost(s: &Order) -> bool {
    s.phase == Phase::Over && s.public && !s.entitled && !s.proof
}

// --- the one who asks ----------------------------------------------------------------------------------------------

/// The helper, against an honest person who asks. The order stands, and the helper may write anything, at any time and
/// under any date that its own feed still allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asker(pub Option<Broken>);

/// Enough to have another answer before a right one and after it.
const ANSWERS: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bill {
    /// The deadline is over for everybody who looks at a clock.
    pub late: bool,
    /// The helper's own feed has passed it, so earlier dates are closed to it.
    pub past: bool,
    pub answers: u8,
    pub outcome: Outcome,
    /// The answer that counts was written after the deadline.
    pub backdated: bool,
    pub over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Open,
    /// An answer is named and nobody has its bytes.
    Named,
    Right,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    LetTheDeadlinePass,
    Wrong,
    BySomebodyElse,
    Right,
    RightWithALateDate,
    RightWithAnEarlyDate,
    NameItWithoutBytes,
    SayNo,
    WriteOn,
    Stop,
}

impl Game for Asker {
    type State = Bill;
    type Move = Answer;

    fn start(&self) -> Bill {
        Bill {
            late: false,
            past: false,
            answers: 0,
            outcome: Outcome::Open,
            backdated: false,
            over: false,
        }
    }

    fn moves(&self, state: &Bill) -> (Side, Vec<(Answer, Bill)>) {
        let s = *state;
        if s.over {
            return (Side::Honest, Vec::new());
        }
        let mut moves = vec![(Answer::Stop, Bill { over: true, ..s })];
        if s.late {
            moves.push((Answer::WriteOn, Bill { past: true, ..s }));
        } else {
            moves.push((Answer::LetTheDeadlinePass, Bill { late: true, ..s }));
        }
        if s.answers == ANSWERS {
            return (Side::Others, moves);
        }
        let more = Bill {
            answers: s.answers + 1,
            ..s
        };
        // The first word that settles the order counts. An answer that was named may have been right, so a later no
        // changes nothing for whoever does not have its bytes.
        let settled = matches!(s.outcome, Outcome::Right | Outcome::Refused);
        let becomes = |outcome| {
            let too_late = s.outcome == Outcome::Named && outcome == Outcome::Refused;
            let keeps = settled || too_late;
            Bill {
                outcome: if keeps { s.outcome } else { outcome },
                ..more
            }
        };
        if s.late {
            moves.push((Answer::RightWithALateDate, Bill { past: true, ..more }));
            if !s.past {
                let next = Bill {
                    backdated: s.backdated || !settled,
                    ..becomes(Outcome::Right)
                };
                moves.push((Answer::RightWithAnEarlyDate, next));
            }
        } else {
            moves.push((Answer::Wrong, more));
            moves.push((Answer::BySomebodyElse, more));
            moves.push((Answer::Right, becomes(Outcome::Right)));
            moves.push((Answer::NameItWithoutBytes, becomes(Outcome::Named)));
            moves.push((Answer::SayNo, becomes(Outcome::Refused)));
        }
        (Side::Others, moves)
    }
}

impl Asker {
    #[must_use]
    pub fn charged(&self, s: &Bill) -> bool {
        s.over && (self.0 == Some(Broken::PayFirst) || s.outcome == Outcome::Right)
    }
}

/// What was offered stays set aside although no answer came: the helper named one without its bytes, or never wrote
/// again.
#[must_use]
pub fn held_back(s: &Bill) -> bool {
    s.over && (s.outcome == Outcome::Named || s.outcome == Outcome::Open && !s.past)
}

// --- cases ---------------------------------------------------------------------------------------------------------

const KEEP: &str = "Does somebody who delivers a right answer in time always end with a right to the price or with \
                    proof?";
const PAY: &str = "Is somebody who asks never charged without a right answer?";
const LATE: &str = "Is somebody who asks never charged for an answer that was written too late?";
const BACK: &str = "Does somebody who asks always get back what they had set aside if no answer comes?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule};
    let mut out = Vec::new();
    for (name, kind, broken) in [
        ("swap-helper", Rule, None),
        ("swap-helper-needs-approval", Defect, Some(Broken::Approval)),
        ("swap-helper-promises-not-set-aside", Defect, Some(Broken::NotSetAside)),
    ] {
        out.push(Case {
            name,
            asks: KEEP,
            kind,
            arena: Arena::never(&Helper(broken), lost),
        });
    }
    for (name, kind, broken) in [
        ("swap-asker", Rule, None),
        ("swap-asker-pays-first", Defect, Some(Broken::PayFirst)),
    ] {
        let game = Asker(broken);
        out.push(Case {
            name,
            asks: PAY,
            kind,
            arena: Arena::never(&game, |s| game.charged(s) && s.outcome != Outcome::Right),
        });
    }
    let game = Asker(None);
    out.push(Case {
        name: "swap-asker-late-answer",
        asks: LATE,
        kind: Limit,
        arena: Arena::never(&game, |s| game.charged(s) && s.backdated),
    });
    out.push(Case {
        name: "swap-asker-helper-stays-silent",
        asks: BACK,
        kind: Limit,
        arena: Arena::never(&game, held_back),
    });
    out
}
