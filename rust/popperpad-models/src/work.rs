//! Somebody who does small pieces of work: getting them round after round, and being paid for them.

use crate::arena::{Arena, Case, Game, Kind, Side};
use crate::sealed::{Broken, Sealed, RELAY};

/// Who gets work when more people ask than the host can pay for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Whoever has waited longest since they first asked or were last served.
    LongestWait,
    /// The same, but a seat that was never served goes before everybody else.
    NewSeatsFirst,
    /// A new shuffle in every round.
    Shuffle,
    /// Whoever is fastest takes what they want.
    FirstCome,
}

/// A player with a seat who asks in every round. The host picks who else asks and what it publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub order: Order,
    /// Seats the host can pay for in a round.
    pub budget: u8,
    /// Other seats that may ask, each for as much as they like.
    pub others: u8,
    /// Leaving out a request that an honest witness stamped can be seen by everybody.
    pub marks: bool,
    /// The seat is shared with any number of new keys.
    pub lobby: bool,
}

/// More seats than the host can pay for in two rounds.
pub const ACCESS: Access = Access {
    order: Order::LongestWait,
    budget: 3,
    others: 7,
    marks: true,
    lobby: false,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turn {
    Ask,
    Asked,
    Dealt,
    Empty,
    /// The request was left out, and everybody can see that a witness had stamped it.
    Marked,
    /// The host broke a rule, and there is proof.
    Halted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Queue {
    pub turn: Turn,
    /// Seats that have waited longer than the player.
    pub ahead: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Ask,
    NextRound,
    /// The host does not deal for now.
    Wait,
    LeaveItOutAfterStampingIt,
    /// Leave the request out and quote witnesses from before they stamped it.
    LeaveItOut,
    /// Deal by the rules while so many seats ask that go before the player.
    Deal {
        before: u8,
    },
    /// The shuffle, or a crowd of new keys on the same seat, decides against the player.
    DealWithoutLuck {
        others: u8,
    },
}

impl Access {
    fn deal(&self, s: Queue) -> Vec<(Step, Queue)> {
        let to = |turn, ahead| Queue { turn, ahead };
        let served = to(Turn::Dealt, self.others);
        match self.order {
            _ if self.lobby => vec![
                (Step::Deal { before: 0 }, served),
                (Step::DealWithoutLuck { others: 0 }, to(Turn::Empty, 0)),
            ],
            Order::LongestWait | Order::NewSeatsFirst => {
                let new = if self.order == Order::NewSeatsFirst {
                    self.budget
                } else {
                    0
                };
                let deal = |before: u8| {
                    // Seats that are served go behind the player.
                    let after = if before < self.budget {
                        served
                    } else {
                        to(Turn::Empty, s.ahead - self.budget.min(s.ahead))
                    };
                    (Step::Deal { before }, after)
                };
                (0..=s.ahead.max(new)).map(deal).collect()
            }
            Order::Shuffle => {
                let deal = |others: u8| {
                    let bad = others >= self.budget;
                    let lost = (Step::DealWithoutLuck { others }, to(Turn::Empty, 0));
                    [(Step::Deal { before: others }, served)]
                        .into_iter()
                        .chain(bad.then_some(lost))
                };
                (0..=self.others).flat_map(deal).collect()
            }
            Order::FirstCome => vec![
                (Step::Deal { before: 0 }, served),
                (Step::DealWithoutLuck { others: 1 }, to(Turn::Empty, 0)),
            ],
        }
    }
}

impl Game for Access {
    type State = Queue;
    type Move = Step;

    fn start(&self) -> Queue {
        Queue {
            turn: Turn::Ask,
            ahead: self.others,
        }
    }

    fn moves(&self, state: &Queue) -> (Side, Vec<(Step, Queue)>) {
        let to = |turn| Queue { turn, ..*state };
        match state.turn {
            Turn::Halted => (Side::Honest, Vec::new()),
            Turn::Ask => (Side::Honest, vec![(Step::Ask, to(Turn::Asked))]),
            Turn::Asked => {
                let quietly = if self.marks {
                    Turn::Marked
                } else {
                    Turn::Empty
                };
                let mut moves = vec![
                    (Step::Wait, *state),
                    (Step::LeaveItOutAfterStampingIt, to(Turn::Halted)),
                    (Step::LeaveItOut, to(quietly)),
                ];
                moves.extend(self.deal(*state));
                (Side::Others, moves)
            }
            Turn::Dealt | Turn::Empty | Turn::Marked => {
                (Side::Others, vec![(Step::NextRound, to(Turn::Ask))])
            }
        }
    }
}

/// For the long run: work or a visible mark is good, a round that was dealt without either is not.
fn again(s: &Queue) -> u8 {
    match s.turn {
        Turn::Dealt | Turn::Marked | Turn::Halted => 2,
        Turn::Empty => 1,
        Turn::Ask | Turn::Asked => 0,
    }
}

// --- being paid ----------------------------------------------------------------------------------------------------

/// A piece of work that was dealt, done and handed in before the deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paid(pub Sealed);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    Dealt,
    HandedIn,
    Over { entitled: bool, proof: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pay {
    HandIn,
    Settle,
    SayItNeverCame,
    SayItNeverCameAfterStampingIt,
    /// The answer is a named file that anybody can check again.
    SayItIsWrong,
    SettleBeforeTime,
    Vanish,
}

impl Game for Paid {
    type State = Work;
    type Move = Pay;

    fn start(&self) -> Work {
        Work::Dealt
    }

    fn moves(&self, state: &Work) -> (Side, Vec<(Pay, Work)>) {
        let game = &self.0;
        let entitled = game.strong();
        let over = |proof| Work::Over { entitled, proof };
        let judged = game.broken != Some(Broken::TrustsThePage);
        match state {
            Work::Dealt => (Side::Honest, vec![(Pay::HandIn, Work::HandedIn)]),
            Work::HandedIn => {
                let paid = Work::Over {
                    entitled: true,
                    proof: false,
                };
                let hidden = if judged && game.named > 0 && game.honest >= game.few() {
                    over(true)
                } else {
                    Work::Over {
                        entitled: false,
                        proof: false,
                    }
                };
                let mut moves = vec![
                    (Pay::Settle, paid),
                    (Pay::SayItNeverCame, hidden),
                    (Pay::SayItNeverCameAfterStampingIt, over(true)),
                    (Pay::SayItIsWrong, over(true)),
                    (Pay::Vanish, over(false)),
                ];
                if game.named > 0 {
                    moves.push((Pay::SettleBeforeTime, over(true)));
                }
                (Side::Others, moves)
            }
            Work::Over { .. } => (Side::Honest, Vec::new()),
        }
    }
}

/// Work was done for nothing, and nothing shows it.
#[must_use]
pub const fn unpaid(state: &Work) -> bool {
    matches!(
        state,
        Work::Over {
            entitled: false,
            proof: false
        }
    )
}

// --- cases ---------------------------------------------------------------------------------------------------------

const AGAIN: &str = "Does a player with a seat who keeps asking get work, or a visible mark on the host, again and \
                     again while the host keeps dealing?";
const DEALS: &str = "Can a player force a host to go on dealing?";
const PAID: &str = "Does work that was dealt and handed in on time always end with a right to its price or with proof?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule};
    let ordered = |order| Access { order, ..ACCESS };
    let mut out = Vec::new();
    for (name, kind, game) in [
        ("access-longest-wait-first", Rule, ACCESS),
        (
            "access-new-seats-first",
            Defect,
            ordered(Order::NewSeatsFirst),
        ),
        ("access-shuffle", Defect, ordered(Order::Shuffle)),
        ("access-first-come", Defect, ordered(Order::FirstCome)),
        (
            "access-omissions-leave-no-mark",
            Defect,
            Access {
                marks: false,
                ..ACCESS
            },
        ),
        (
            "access-from-the-lobby",
            Limit,
            Access {
                lobby: true,
                ..ACCESS
            },
        ),
    ] {
        out.push(Case {
            name,
            asks: AGAIN,
            kind,
            arena: Arena::again(&game, again),
        });
    }
    out.push(Case {
        name: "access-host-may-stop",
        asks: DEALS,
        kind: Limit,
        arena: Arena::again(&ACCESS, |s| again(s).max(1)),
    });
    let of = |named, honest| Sealed {
        named,
        honest,
        ..RELAY
    };
    let trusting = Sealed {
        broken: Some(Broken::TrustsThePage),
        ..RELAY
    };
    for (name, kind, game) in [
        ("work-two-honest-of-three", Rule, RELAY),
        ("work-one-witness", Rule, of(1, 1)),
        ("work-half-of-eight-honest", Limit, of(8, 4)),
        ("work-no-witness", Limit, of(0, 0)),
        ("work-the-page-is-trusted", Defect, trusting),
    ] {
        out.push(Case {
            name,
            asks: PAID,
            kind,
            arena: Arena::never(&Paid(game), unpaid),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However long the queue is and however little the host can pay for.
    #[test]
    fn nobody_with_a_seat_starves() {
        for budget in 1..=4 {
            for others in 0..=12 {
                let game = Access {
                    budget,
                    others,
                    ..ACCESS
                };
                assert!(Arena::again(&game, again).holds(), "{game:?}");
                let shuffled = Access {
                    order: Order::Shuffle,
                    ..game
                };
                assert_eq!(Arena::again(&shuffled, again).holds(), others < budget);
            }
        }
    }

    #[test]
    fn work_is_safe_with_more_than_half_honest() {
        for named in 0..=8 {
            for honest in 0..=named {
                let game = Sealed {
                    named,
                    honest,
                    ..RELAY
                };
                let safe = Arena::never(&Paid(game), unpaid).holds();
                assert_eq!(safe, game.strong(), "{game:?}");
            }
        }
    }
}
