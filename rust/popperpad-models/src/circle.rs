//! Clearing debts in a circle, seen by one honest member.
//!
//! Everybody in the circle has to agree before anything is cleared. Ana has agreed, and Lou is the last who has not.
//! Lou, the closer and everybody else may show Ana old news, sign now and tell her later, or never write again. Ana
//! acts on what she has seen: she treats the circle as cleared, or as off and uses the promises again. She loses when
//! the full record says the opposite and nobody can be blamed.
//!
//! A line with a date before the deadline can be shown late, but only while its writer's feed has not passed the
//! deadline, because dates in a feed never go back.

use crate::arena::{Arena, Case, Game, Kind, Side};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Circle {
    pub closer: Closer,
    /// Ana takes the circle to be off as soon as her own clock passes the date.
    pub by_the_clock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closer {
    /// The circle is cleared once everybody has agreed.
    Nobody,
    Anybody,
    /// Says what is true, and keeps writing.
    Honest,
}

/// What the code does.
pub const CIRCLE: Circle = Circle {
    closer: Closer::Anybody,
    by_the_clock: false,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lou {
    Silent,
    /// Signed, and Ana has not seen it.
    Signed,
    Shown,
    /// Wrote on after the date without signing.
    Past,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Word {
    None,
    Yes,
    No,
    /// Yes to some and no to others.
    Both,
    Past,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ending {
    Cleared,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ring {
    pub lou: Lou,
    pub word: Word,
    /// What Ana has heard from the closer.
    pub told: Word,
    /// Ana's own clock is past the date.
    pub late: bool,
    /// What Ana took the ending to be, once she has acted.
    pub ana: Option<Ending>,
    pub over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Wait,
    TheDatePasses,
    LouSignsAndShowsIt,
    LouSignsInSecret,
    LouWritesOnWithoutSigning,
    LouShowsIt,
    LouSignsWithAnOldDate,
    CloserSays(Ending),
    CloserSaysYesInSecret,
    CloserShowsIt,
    CloserWritesOn,
    CloserSaysBothAndTellsAna(Ending),
    TreatItAs(Ending),
    NothingMore,
}

impl Circle {
    /// What the full record says in the end.
    #[must_use]
    pub fn truth(&self, s: &Ring) -> Ending {
        let signed = matches!(s.lou, Lou::Signed | Lou::Shown);
        if signed && (s.word == Word::Yes || self.closer == Closer::Nobody) {
            Ending::Cleared
        } else {
            Ending::Off
        }
    }

    /// Ana and the record disagree, and there is no closer who said two things.
    #[must_use]
    pub fn split(&self, s: &Ring) -> bool {
        s.over && s.ana.is_some_and(|ana| ana != self.truth(s)) && s.word != Word::Both
    }

    /// What Ana can conclude from what she has seen.
    fn sees(&self, s: &Ring) -> Option<Ending> {
        let yes = s.told == Word::Yes || self.closer == Closer::Nobody;
        if s.lou == Lou::Past || matches!(s.told, Word::No | Word::Past) {
            Some(Ending::Off)
        } else if s.lou == Lou::Shown && yes {
            Some(Ending::Cleared)
        } else {
            (self.by_the_clock && s.late).then_some(Ending::Off)
        }
    }

    fn closer(&self, s: Ring) -> Vec<(Move, Ring)> {
        let says = |word, told| Ring { word, told, ..s };
        if s.word == Word::Yes && s.told == Word::None {
            return vec![(Move::CloserShowsIt, says(Word::Yes, Word::Yes))];
        }
        if s.word != Word::None {
            return Vec::new();
        }
        let writes_on = (Move::CloserWritesOn, says(Word::Past, Word::Past));
        match self.closer {
            Closer::Nobody => Vec::new(),
            // Yes once every signature is there. Without them it passes the date and says nothing.
            Closer::Honest if s.lou == Lou::Shown => {
                vec![(
                    Move::CloserSays(Ending::Cleared),
                    says(Word::Yes, Word::Yes),
                )]
            }
            Closer::Honest => vec![writes_on],
            Closer::Anybody => vec![
                writes_on,
                (
                    Move::CloserSays(Ending::Cleared),
                    says(Word::Yes, Word::Yes),
                ),
                (Move::CloserSays(Ending::Off), says(Word::No, Word::No)),
                (Move::CloserSaysYesInSecret, says(Word::Yes, Word::None)),
                (
                    Move::CloserSaysBothAndTellsAna(Ending::Cleared),
                    says(Word::Both, Word::Yes),
                ),
                (
                    Move::CloserSaysBothAndTellsAna(Ending::Off),
                    says(Word::Both, Word::No),
                ),
            ],
        }
    }
}

impl Game for Circle {
    type State = Ring;
    type Move = Move;

    fn start(&self) -> Ring {
        Ring {
            lou: Lou::Silent,
            word: Word::None,
            told: Word::None,
            late: false,
            ana: None,
            over: false,
        }
    }

    fn moves(&self, state: &Ring) -> (Side, Vec<(Move, Ring)>) {
        let s = *state;
        if s.over {
            return (Side::Honest, Vec::new());
        }
        let lou = |lou| Ring { lou, ..s };
        if s.ana.is_some() {
            // Everything that was held back can still come out.
            let mut moves = vec![(Move::NothingMore, Ring { over: true, ..s })];
            if s.lou == Lou::Silent {
                let signed = Ring {
                    over: true,
                    ..lou(Lou::Signed)
                };
                moves.push((Move::LouSignsWithAnOldDate, signed));
            }
            return (Side::Others, moves);
        }
        if let Some(ending) = self.sees(&s) {
            let acted = Ring {
                ana: Some(ending),
                ..s
            };
            return (Side::Honest, vec![(Move::TreatItAs(ending), acted)]);
        }
        let mut moves = vec![(Move::Wait, s)];
        if self.by_the_clock {
            moves.push((Move::TheDatePasses, Ring { late: true, ..s }));
        }
        match s.lou {
            Lou::Silent => {
                moves.push((Move::LouSignsAndShowsIt, lou(Lou::Shown)));
                moves.push((Move::LouSignsInSecret, lou(Lou::Signed)));
                moves.push((Move::LouWritesOnWithoutSigning, lou(Lou::Past)));
            }
            Lou::Signed => moves.push((Move::LouShowsIt, lou(Lou::Shown))),
            Lou::Shown | Lou::Past => {}
        }
        moves.extend(self.closer(s));
        (Side::Others, moves)
    }
}

/// For the long run: good once Ana knows how it ended. An honest closer speaks sooner or later.
fn settled(game: &Circle, s: &Ring) -> u8 {
    if s.ana.is_some() {
        2
    } else {
        u8::from(game.closer != Closer::Honest || s.word != Word::None)
    }
}

// --- cases ---------------------------------------------------------------------------------------------------------

const SAME: &str = "Can a member of a circle never be told one ending while the record shows the other, without proof?";
const ENDS: &str = "Does a member always learn how the circle ended?";

#[must_use]
pub fn cases() -> Vec<Case> {
    use Kind::{Defect, Limit, Rule};
    let of = |closer, by_the_clock| Circle {
        closer,
        by_the_clock,
    };
    let mut out = Vec::new();
    for (name, kind, game) in [
        ("circle-with-a-closer", Rule, CIRCLE),
        (
            "circle-by-the-clock-without-a-closer",
            Defect,
            of(Closer::Nobody, true),
        ),
        (
            "circle-by-the-clock-with-a-closer",
            Defect,
            of(Closer::Anybody, true),
        ),
    ] {
        out.push(Case {
            name,
            asks: SAME,
            kind,
            arena: Arena::never(&game, |s| game.split(s)),
        });
    }
    for (name, kind, game) in [
        (
            "circle-ends-with-an-honest-closer",
            Rule,
            of(Closer::Honest, false),
        ),
        (
            "circle-never-ends-without-a-closer",
            Defect,
            of(Closer::Nobody, false),
        ),
        ("circle-closer-may-stall", Limit, CIRCLE),
    ] {
        out.push(Case {
            name,
            asks: ENDS,
            kind,
            arena: Arena::again(&game, |s| settled(&game, s)),
        });
    }
    out
}
