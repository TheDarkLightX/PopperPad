//! What became of one answer, in one word and one plain sentence.
//!
//! [`decide`] is a table of seven yes or no questions. The crate `popperpad-models` has the rule it follows, one line
//! for each outcome, and a program that was derived from that rule. A test compares the two on all 128 inputs. The
//! questions are asked in the best of all 5,040 orders: none needs fewer tests in the code or fewer questions on
//! average.

/// What is known about one answer, as this reader sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known {
    /// The host has published how the round ended.
    pub page: bool,
    /// This reader works out the same.
    pub matches: bool,
    /// The time to hand in is over, for the host as well.
    pub closed: bool,
    /// The work was dealt to this person, or the sealed answer was locked in.
    pub named: bool,
    /// Somebody else has shown that the answer was there before the deadline.
    pub arrived: bool,
    /// This computer has every line and every file it takes to judge.
    pub here: bool,
    /// The answer passes the check.
    pub holds: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Waiting,
    Unconfirmed,
    NeedsBytes,
    Owed,
    Paid,
    Unasked,
    Late,
    Wrong,
    Missing,
    HostAtFault,
    /// The game ended before the round did. [`decide`] never says so: it knows about one round only.
    Stopped,
}

#[must_use]
pub const fn decide(known: &Known) -> Outcome {
    if known.page {
        if !known.matches {
            // Nobody is blamed while something is missing here.
            return if known.here {
                Outcome::HostAtFault
            } else {
                Outcome::NeedsBytes
            };
        }
        if !known.named {
            Outcome::Unasked
        } else if !known.arrived {
            Outcome::Late
        } else if !known.here {
            Outcome::Missing
        } else if known.holds {
            Outcome::Paid
        } else {
            Outcome::Wrong
        }
    } else if !known.closed {
        if known.arrived {
            Outcome::Waiting
        } else {
            Outcome::Unconfirmed
        }
    } else if !known.named {
        Outcome::Unasked
    } else if !known.arrived {
        Outcome::Unconfirmed
    } else if !known.here {
        Outcome::NeedsBytes
    } else if known.holds {
        Outcome::Owed
    } else {
        Outcome::Wrong
    }
}

impl Outcome {
    pub const ALL: [Self; 11] = [
        Self::Waiting,
        Self::Unconfirmed,
        Self::NeedsBytes,
        Self::Owed,
        Self::Paid,
        Self::Unasked,
        Self::Late,
        Self::Wrong,
        Self::Missing,
        Self::HostAtFault,
        Self::Stopped,
    ];

    /// A short name for programs.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Unconfirmed => "unconfirmed",
            Self::NeedsBytes => "needs-bytes",
            Self::Owed => "owed",
            Self::Paid => "paid",
            Self::Unasked => "not-paid-unasked",
            Self::Late => "not-paid-late",
            Self::Wrong => "not-paid-wrong",
            Self::Missing => "not-paid-missing",
            Self::HostAtFault => "host-at-fault",
            Self::Stopped => "stopped",
        }
    }

    /// The sentence for the person whose answer it is.
    #[must_use]
    pub const fn say(self) -> &'static str {
        match self {
            Self::Waiting => "Your answer is in. The result comes when the round is over.",
            Self::Unconfirmed => "Nobody has confirmed yet that your answer arrived.",
            Self::NeedsBytes => {
                "This computer is still fetching something it needs to check the result."
            }
            Self::Owed => {
                "Your answer is right and came in time. The host has not published the result yet."
            }
            Self::Paid => "Your answer is right and it counts. The result shows what it earned.",
            Self::Unasked => {
                "This answer was not entered in the round, or the work was not given to you, so it does not count."
            }
            Self::Late => {
                "Nobody confirmed your answer before the round ended, so it does not count."
            }
            Self::Wrong => "Your answer did not pass the check, so it does not count.",
            Self::Missing => {
                "Nobody could fetch your answer when the round ended, so it does not count."
            }
            Self::HostAtFault => {
                "The host published a result that breaks the rules. The proof is saved."
            }
            Self::Stopped => "The game ended before your answer could be counted.",
        }
    }

    /// One thing the person can do about it.
    #[must_use]
    pub const fn advice(self) -> Option<&'static str> {
        Some(match self {
            Self::Unconfirmed | Self::NeedsBytes => "Keep PopperPad open.",
            Self::Late => "Send the next one earlier.",
            Self::Wrong => "Try the next one on this computer first.",
            Self::Missing => "Keep PopperPad open until the round is over.",
            Self::HostAtFault => "Look at the proof.",
            Self::Waiting | Self::Owed | Self::Paid | Self::Unasked | Self::Stopped => return None,
        })
    }

    /// Nothing that anybody still writes can change it.
    #[must_use]
    pub const fn last(self) -> bool {
        !matches!(
            self,
            Self::Waiting | Self::Unconfirmed | Self::NeedsBytes | Self::Owed
        )
    }
}
