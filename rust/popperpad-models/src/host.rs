//! An honest host who misses a line that witnesses speak of.
//!
//! A page has to name every line that arrived in time, and leaving one out stops the game if `few` witnesses stamped
//! it. Bad witnesses can stamp a line and never send it to the host, or stamp it afterwards with an old date. So an
//! honest host may publish without a line only when not even that can make it look guilty, and must still get on.

use crate::arena::{Arena, Case, Game, Kind, Side};

/// When the host publishes without a line it does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waits {
    /// While the witnesses who stamped it, and those who have not written since the deadline, are `few` together.
    ByCount,
    /// For some time.
    ByPatience,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    pub named: u8,
    pub honest: u8,
    pub waits: Waits,
    /// Whoever stamps a line has it and hands it out.
    pub stamps_mean_bytes: bool,
    /// The stamp of a witness counts although the page quotes another story of the same witness.
    pub forks_count: bool,
}

pub const HOST: Host = Host {
    named: 3,
    honest: 2,
    waits: Waits::ByCount,
    stamps_mean_bytes: true,
    forks_count: false,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Sent,
    /// The network brings the next thing.
    Listening,
    /// The host looks at what it has.
    Deciding,
    Published,
    /// The page names the line.
    Named,
    Over,
}

/// Counts of witnesses. `heard` means that the host has a line of theirs from after the deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct State {
    pub phase: Phase,
    /// Honest witnesses who got the line in time and stamped it.
    pub stamped: u8,
    pub heard_with: u8,
    pub heard_without: u8,
    pub bad_with: u8,
    pub bad_without: u8,
    pub has_line: bool,
    pub late: bool,
    /// All stamps that come out in the end.
    pub stamps: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// The line reaches so many honest witnesses in time.
    Send(u8),
    HonestWithTheStamp,
    HonestWithout,
    BadWithTheStamp,
    BadWithout,
    TheLineArrives,
    TimeRunsOut,
    KeepWaiting,
    Publish,
    /// So many bad witnesses stamp it now, with an old date.
    StampItAfterwards(u8),
}

impl Host {
    #[must_use]
    pub const fn most(&self) -> u8 {
        self.named / 2 + 1
    }

    #[must_use]
    pub const fn few(&self) -> u8 {
        self.named - self.most() + 1
    }

    #[must_use]
    pub const fn bad(&self) -> u8 {
        self.named - self.honest
    }

    const fn heard(s: &State) -> u8 {
        s.heard_with + s.heard_without + s.bad_with + s.bad_without
    }

    fn publishes(&self, s: &State) -> bool {
        let enough = Self::heard(s) >= self.most();
        let blamed = s.heard_with + s.bad_with + self.named - Self::heard(s) >= self.few();
        enough
            && match self.waits {
                Waits::ByCount => s.has_line || !blamed,
                Waits::ByPatience => s.has_line || s.late,
            }
    }

    /// Everything that honest people send has arrived.
    const fn all_in(&self, s: &State) -> bool {
        let line = s.has_line || s.stamped == 0 || !self.stamps_mean_bytes;
        s.heard_with + s.heard_without == self.honest && line && s.late
    }

    /// The host waits for something that may never come.
    #[must_use]
    pub fn stuck(&self, s: &State) -> bool {
        s.phase == Phase::Listening && self.all_in(s)
    }

    fn news(&self, s: State) -> Vec<(Move, State)> {
        let heard = State {
            phase: Phase::Deciding,
            ..s
        };
        let mut out = Vec::new();
        if s.heard_with < s.stamped {
            let next = State {
                heard_with: s.heard_with + 1,
                ..heard
            };
            out.push((Move::HonestWithTheStamp, next));
        }
        if s.heard_without < self.honest - s.stamped {
            let next = State {
                heard_without: s.heard_without + 1,
                ..heard
            };
            out.push((Move::HonestWithout, next));
        }
        if s.bad_with + s.bad_without < self.bad() {
            let with = State {
                bad_with: s.bad_with + 1,
                ..heard
            };
            let without = State {
                bad_without: s.bad_without + 1,
                ..heard
            };
            out.push((Move::BadWithTheStamp, with));
            out.push((Move::BadWithout, without));
        }
        if !s.has_line {
            let next = State {
                has_line: true,
                ..heard
            };
            out.push((Move::TheLineArrives, next));
        }
        if !s.late {
            let next = State {
                late: true,
                ..heard
            };
            out.push((Move::TimeRunsOut, next));
        }
        out
    }
}

impl Game for Host {
    type State = State;
    type Move = Move;

    fn start(&self) -> State {
        State {
            phase: Phase::Sent,
            stamped: 0,
            heard_with: 0,
            heard_without: 0,
            bad_with: 0,
            bad_without: 0,
            has_line: false,
            late: false,
            stamps: 0,
        }
    }

    fn moves(&self, state: &State) -> (Side, Vec<(Move, State)>) {
        let s = *state;
        match s.phase {
            Phase::Sent => {
                let send = |stamped| {
                    let next = State {
                        phase: Phase::Listening,
                        stamped,
                        ..s
                    };
                    (Move::Send(stamped), next)
                };
                (Side::Others, (0..=self.honest).map(send).collect())
            }
            Phase::Listening => (Side::Others, self.news(s)),
            Phase::Deciding if self.publishes(&s) => {
                let phase = if s.has_line {
                    Phase::Named
                } else {
                    Phase::Published
                };
                (Side::Honest, vec![(Move::Publish, State { phase, ..s })])
            }
            Phase::Deciding => {
                let next = State {
                    phase: Phase::Listening,
                    ..s
                };
                (Side::Honest, vec![(Move::KeepWaiting, next)])
            }
            Phase::Published => {
                let silent = self.bad() - s.bad_with - s.bad_without;
                let two_faced = if self.forks_count { s.bad_without } else { 0 };
                let stamp = |more| {
                    let next = State {
                        phase: Phase::Over,
                        stamps: s.stamped + s.bad_with + more,
                        ..s
                    };
                    (Move::StampItAfterwards(more), next)
                };
                let moves = (0..=silent + two_faced).map(stamp).collect();
                (Side::Others, moves)
            }
            Phase::Named | Phase::Over => (Side::Honest, Vec::new()),
        }
    }
}

impl Host {
    /// The game stops with proof against a host that did nothing wrong.
    #[must_use]
    pub fn framed(&self, s: &State) -> bool {
        s.phase == Phase::Over && s.stamps >= self.few()
    }
}

// --- cases ---------------------------------------------------------------------------------------------------------

const FRAMED: &str = "Is a host that follows the rules never stopped?";
const STUCK: &str = "Can an honest host always go on once the honest witnesses have written?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule};
    let of = |named, honest| Host {
        named,
        honest,
        ..HOST
    };
    let patient = Host {
        waits: Waits::ByPatience,
        ..HOST
    };
    let forks = Host {
        forks_count: true,
        // With three witnesses the others are too few for this.
        ..of(4, 3)
    };
    let mut out = Vec::new();
    for (name, kind, game) in [
        ("host-two-honest-of-three", Rule, HOST),
        ("host-five-honest-of-eight", Rule, of(8, 5)),
        ("host-waits-for-some-time", Defect, patient),
        ("host-two-stories-count", Defect, forks),
    ] {
        out.push(Case {
            name,
            asks: FRAMED,
            kind,
            arena: Arena::never(&game, |s| game.framed(s)),
        });
    }
    let empty = Host {
        stamps_mean_bytes: false,
        ..HOST
    };
    for (name, kind, game) in [
        ("host-gets-on-two-honest-of-three", Rule, HOST),
        ("host-gets-on-five-honest-of-eight", Rule, of(8, 5)),
        ("host-gets-on-half-of-eight-honest", Limit, of(8, 4)),
        ("host-gets-on-stamps-without-bytes", Defect, empty),
    ] {
        out.push(Case {
            name,
            asks: STUCK,
            kind,
            arena: Arena::never(&game, |s| game.stuck(s)),
        });
    }
    out
}
