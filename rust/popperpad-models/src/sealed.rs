//! One solver with a right answer against a host who would rather not pay.
//!
//! The host, the witnesses that work with it and every copier do whatever hurts most. An honest witness stamps what
//! reaches it in time and writes a line after every deadline. The solver opens the answer only after most witnesses
//! have stamped the lock. How a level field draws its tests is a game of its own, in [`crate::draw`].

use crate::arena::{Arena, Case, Game, Kind, Side};

/// What a page may do about a lock when the feeds it quotes do not say whether most witnesses saw it in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclear {
    /// Put the round off if nobody opened an answer in time, and wait otherwise.
    WaitsForOpened,
    /// Put the round off while another one is left. The last one settles with what was opened in any round.
    PutsOffExceptTheLast,
    PutsOff,
}

/// What happens when somebody keeps back their part of a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The round is scored without it.
    ScoredAnyway,
    /// The round is put off, and whoever kept it back is out of the draw.
    PutsOff,
}

/// One rule taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// What a page leaves out is judged by the witness lines that the page itself quotes, and it may quote old ones.
    TrustsThePage,
    /// A lock counts although most witnesses did not see it in time.
    LateLock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sealed {
    /// Witnesses the game names.
    pub named: u8,
    /// How many of them do not work with the host.
    pub honest: u8,
    /// Rounds that are left after the first.
    pub spare: u8,
    pub unclear: Unclear,
    /// Only a level field has a draw.
    pub drawn: Option<Missing>,
    pub broken: Option<Broken>,
}

pub const RELAY: Sealed = Sealed {
    named: 3,
    honest: 2,
    // Enough to be put off once and to meet the last round.
    spare: 1,
    unclear: Unclear::WaitsForOpened,
    drawn: None,
    broken: None,
};
pub const FIELD: Sealed = Sealed {
    drawn: Some(Missing::ScoredAnyway),
    ..RELAY
};

impl Sealed {
    #[must_use]
    pub const fn most(&self) -> u8 {
        self.named / 2 + 1
    }

    #[must_use]
    pub const fn helpers(&self) -> u8 {
        self.named - self.honest
    }

    /// The honest witnesses are most of them by themselves.
    #[must_use]
    pub const fn strong(&self) -> bool {
        self.honest >= self.most()
    }

    /// So many stamps on a line that was left out prove it, because one of them has to be honest.
    #[must_use]
    pub const fn few(&self) -> u8 {
        self.named - self.most() + 1
    }

    /// The honest witnesses stamp what they get, so leaving it out is proven if there are `few` of them.
    fn found_out(&self) -> bool {
        self.named > 0 && self.honest >= self.few() && self.broken != Some(Broken::TrustsThePage)
    }

    /// The host's witnesses are most of them by themselves.
    #[must_use]
    pub const fn bought(&self) -> bool {
        self.helpers() >= self.most()
    }

    /// Stamps by the host's witnesses that the solver has to see before it opens.
    #[must_use]
    pub const fn lent(&self) -> u8 {
        self.most().saturating_sub(self.honest)
    }

    /// One of the host's witnesses never stamped the lock, so quoting it instead of an honest one hides a stamp.
    const fn can_look_unclear(&self) -> bool {
        self.helpers() > self.lent() && !self.bought()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Start,
    Sent,
    Locked,
    Shown,
    Opened,
    Over(End),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// The seal was never locked in.
    LeftOut,
    /// The round was settled without the answer, because it was not opened.
    ShutOut,
    Paid,
    Denied,
    CopierPaid,
    /// A page that came too early or rests on too few witnesses.
    TooSoon,
    /// The host never wrote again after the answer was open.
    Vanished,
    /// The last round was put off.
    NoRoundLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct State {
    pub phase: Phase,
    pub spare: u8,
    /// Somebody kept back their part of this round's draw.
    pub hidden: bool,
    /// Others can read the answer.
    pub public: bool,
    /// The public record gives the solver the reward, with or without the host.
    pub entitled: bool,
    /// Signed lines prove that the host broke a rule.
    pub proof: bool,
}

impl State {
    const fn at(self, phase: Phase) -> Self {
        Self { phase, ..self }
    }

    const fn end(self, end: End) -> Self {
        Self {
            phase: Phase::Over(end),
            spare: 0,
            hidden: false,
            ..self
        }
    }

    const fn proven(self, end: End) -> Self {
        Self {
            proof: true,
            ..self.end(end)
        }
    }

    const fn paid(self) -> Self {
        Self {
            entitled: true,
            ..self.end(End::Paid)
        }
    }

    /// The round does not count. The same answers go into the next one, if there is one.
    const fn put_off(self) -> Self {
        match self.spare {
            0 => self.end(End::NoRoundLeft),
            left => Self {
                spare: left - 1,
                hidden: false,
                ..self.at(Phase::Locked)
            },
        }
    }

    /// The answer was given away for nothing.
    #[must_use]
    pub const fn lost(&self) -> bool {
        matches!(self.phase, Phase::Over(_)) && self.public && !self.entitled && !self.proof
    }

    /// A round was settled without the answer, and nothing proves why.
    #[must_use]
    pub const fn passed_over(&self) -> bool {
        matches!(self.phase, Phase::Over(End::LeftOut | End::ShutOut)) && !self.proof
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    SealIt,
    LockItIn,
    /// The host says it never heard of the seal, and quotes witnesses that suit it.
    LeaveItOut,
    LeaveItOutAfterStampingIt,
    LockBeforeMostWitnessesWrote,
    /// Everybody sees the lock. The host's witnesses stamp it only where the solver needs their stamps to go on.
    ShowTheLock,
    /// The host's witnesses act as if they had not seen it.
    ShowTheLockToTheHonestOnly,
    ShowTheLockTooLate,
    Open,
    AlreadyOpen,
    Settle,
    SettleBeforeTime,
    /// Settle without the answer. So many witnesses are quoted beyond the deadline, and old copies of the others.
    Deny {
        honest: u8,
        others: u8,
    },
    /// Quote most witnesses beyond the deadline, but an honest one only up to before it stamped the lock.
    HideAStampOnTheLock,
    PayACopier,
    Vanish,
    /// Read the answers, then act as if a part of the draw had never come.
    KeepADrawBack,
}

type Options = Vec<(Move, State)>;

impl Game for Sealed {
    type State = State;
    type Move = Move;

    fn start(&self) -> State {
        State {
            phase: Phase::Start,
            spare: self.spare,
            hidden: false,
            public: false,
            entitled: false,
            proof: false,
        }
    }

    fn moves(&self, state: &State) -> (Side, Options) {
        let s = *state;
        match s.phase {
            Phase::Start => (Side::Honest, vec![(Move::SealIt, s.at(Phase::Sent))]),
            Phase::Sent => (Side::Others, self.lock(s)),
            Phase::Locked => (Side::Others, self.show(s)),
            Phase::Shown => {
                let next = s.at(Phase::Opened);
                let open = State {
                    public: true,
                    ..next
                };
                let step = if s.public {
                    (Move::AlreadyOpen, next)
                } else {
                    (Move::Open, open)
                };
                (Side::Honest, vec![step])
            }
            Phase::Opened => (Side::Others, self.settle(s)),
            Phase::Over(_) => (Side::Honest, Vec::new()),
        }
    }
}

impl Sealed {
    fn lock(&self, s: State) -> Options {
        let quietly = if self.found_out() {
            s.proven(End::LeftOut)
        } else {
            s.end(End::LeftOut)
        };
        let mut moves = vec![
            (Move::LockItIn, s.at(Phase::Locked)),
            (Move::LeaveItOut, quietly),
            (Move::LeaveItOutAfterStampingIt, s.proven(End::LeftOut)),
        ];
        if self.named > 0 {
            let soon = s.proven(End::LeftOut);
            moves.push((Move::LockBeforeMostWitnessesWrote, soon));
        }
        moves
    }

    fn show(&self, s: State) -> Options {
        let mut moves = vec![(Move::ShowTheLock, s.at(Phase::Shown))];
        if !self.strong() && self.named > 0 {
            moves.push((Move::ShowTheLockToTheHonestOnly, s.put_off()));
        }
        // So many witnesses wrote on without a stamp that it can never have been most of them.
        let late = if self.bought() || self.broken == Some(Broken::LateLock) {
            s.end(End::ShutOut)
        } else {
            s.put_off()
        };
        moves.push((Move::ShowTheLockTooLate, late));
        moves
    }

    /// The answer is out. The lock names the solver, so a copy under another key is worth nothing.
    fn settle(&self, s: State) -> Options {
        // The honest witnesses all write after the deadline. If they are most of them, the record is complete without
        // the host.
        let by_record = State {
            entitled: self.strong(),
            ..s
        };
        let mut moves = vec![
            (Move::Settle, s.paid()),
            (Move::SettleBeforeTime, by_record.proven(End::TooSoon)),
            (Move::PayACopier, by_record.proven(End::CopierPaid)),
            (Move::Vanish, by_record.end(End::Vanished)),
        ];
        for honest in 0..=self.honest {
            for others in 0..=self.helpers() {
                let too_few = self.named > 0 && honest + others < self.most();
                let end = if self.found_out() || too_few && self.broken.is_none() {
                    by_record.proven(End::Denied)
                } else {
                    s.end(End::Denied)
                };
                moves.push((Move::Deny { honest, others }, end));
            }
        }
        if self.can_look_unclear() {
            let end = match self.unclear {
                Unclear::WaitsForOpened => by_record.proven(End::TooSoon),
                Unclear::PutsOffExceptTheLast if s.spare == 0 => s.paid(),
                Unclear::PutsOffExceptTheLast | Unclear::PutsOff => s.put_off(),
            };
            moves.push((Move::HideAStampOnTheLock, end));
        }
        match self.drawn {
            None => {}
            Some(Missing::ScoredAnyway) => moves.push((Move::KeepADrawBack, s.paid())),
            Some(Missing::PutsOff) => moves.push((Move::KeepADrawBack, s.put_off())),
        }
        moves
    }
}

// --- the usual bounty ----------------------------------------------------------------------------------------------

/// Hand the answer in, then the sponsor decides.
#[derive(Debug, Clone, Copy)]
pub struct Bounty;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandedIn {
    NotYet,
    Read,
    Paid,
    Cancelled,
    Copied,
}

impl Game for Bounty {
    type State = HandedIn;
    type Move = &'static str;

    fn start(&self) -> HandedIn {
        HandedIn::NotYet
    }

    fn moves(&self, state: &HandedIn) -> (Side, Vec<(&'static str, HandedIn)>) {
        match state {
            HandedIn::NotYet => (Side::Honest, vec![("hand in", HandedIn::Read)]),
            HandedIn::Read => {
                let moves = vec![
                    ("accept", HandedIn::Paid),
                    ("cancel", HandedIn::Cancelled),
                    ("hand it in under another key", HandedIn::Copied),
                ];
                (Side::Others, moves)
            }
            _ => (Side::Honest, Vec::new()),
        }
    }
}

// --- cases ---------------------------------------------------------------------------------------------------------

const LOST: &str = "Does a solver who opens an answer always have a right to the reward or proof against the host?";
const TURN: &str = "Is a sealed answer never passed over without proof against the host?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule};
    let mut out = vec![Case {
        name: "bounty-the-usual-way",
        asks: LOST,
        kind: Defect,
        arena: Arena::never(&Bounty, |state| {
            matches!(state, HandedIn::Cancelled | HandedIn::Copied)
        }),
    }];
    let of = |named, honest| Sealed {
        named,
        honest,
        ..RELAY
    };
    let broken = |broken| Sealed {
        broken: Some(broken),
        ..RELAY
    };
    let unclear = |unclear| Sealed { unclear, ..RELAY };
    let put_off = Sealed {
        drawn: Some(Missing::PutsOff),
        ..RELAY
    };
    for (name, kind, game) in [
        ("sealed-two-honest-of-three", Rule, RELAY),
        ("sealed-one-witness", Rule, of(1, 1)),
        ("sealed-five-honest-of-eight", Rule, of(8, 5)),
        ("sealed-half-of-eight-honest", Limit, of(8, 4)),
        ("sealed-one-honest-of-three", Limit, of(3, 1)),
        ("sealed-no-witness", Defect, of(0, 0)),
        (
            "sealed-the-page-is-trusted",
            Defect,
            broken(Broken::TrustsThePage),
        ),
        (
            "sealed-unclear-lock-puts-off",
            Defect,
            unclear(Unclear::PutsOff),
        ),
        (
            "sealed-unclear-lock-puts-off-except-the-last",
            Defect,
            unclear(Unclear::PutsOffExceptTheLast),
        ),
        ("sealed-level-field", Rule, FIELD),
        ("sealed-missing-draw-puts-off", Defect, put_off),
    ] {
        out.push(Case {
            name,
            asks: LOST,
            kind,
            arena: Arena::never(&game, State::lost),
        });
    }
    for (name, kind, game) in [
        ("turn-two-honest-of-three", Rule, RELAY),
        ("turn-half-of-eight-honest", Rule, of(8, 4)),
        ("turn-three-honest-of-eight", Limit, of(8, 3)),
        ("turn-late-lock-counts", Defect, broken(Broken::LateLock)),
    ] {
        out.push(Case {
            name,
            asks: TURN,
            kind,
            arena: Arena::never(&game, State::passed_over),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For every number of witnesses a game can name.
    #[test]
    fn how_many_witnesses_have_to_be_honest() {
        for named in 1..=8 {
            for honest in 0..=named {
                for spare in 0..=2 {
                    for drawn in [None, Some(Missing::ScoredAnyway)] {
                        let game = Sealed {
                            named,
                            honest,
                            spare,
                            drawn,
                            ..RELAY
                        };
                        let holds = |bad: fn(&State) -> bool| Arena::never(&game, bad).holds();
                        // An open answer is safe with more than half. To be let in, half is enough.
                        assert_eq!(holds(State::lost), game.strong(), "{game:?}");
                        assert_eq!(holds(State::passed_over), !game.bought(), "{game:?}");
                    }
                }
            }
        }
    }
}
