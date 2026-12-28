//! Games ready to host. The text says honestly what a result would mean.
//!
//! [`all`] has slow rounds for computers that are on once a day, [`club_night`] has rounds of a few minutes for people
//! in one room.

use popperpad_commons::name::Key;
use popperpad_commons::terms::Play;
use popperpad_commons::value::bad;
use popperpad_core::{object, Json, Result};

const DAY: u64 = 86_400;
const HOUR: u64 = 3_600;
const MINUTE: u64 = 60;
/// Newcomers share this many seats, so a crowd of new keys gets no more than four people do.
const LOBBY: u64 = 4;
/// Checked units that earn a seat of your own: two pieces, so that a seat costs more than it gives at once.
const SEAT_PIECES: u64 = 2;

/// A game body that needs only a time and witnesses.
#[derive(Debug, Clone)]
pub struct Template {
    pub name: &'static str,
    pub title: &'static str,
    /// What it is, and what a result would and would not mean.
    pub about: &'static str,
    pub play: Play,
    pub family: &'static str,
    pub params: Json,
    pub pay: Pay,
    club: bool,
}

/// What the host promises. The template names small amounts, and the host can change them before signing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pay {
    Dealt { count: u64, rate: u64, budget: u64 },
    Sealed { pot: u64, target: u64 },
}

impl Template {
    /// The body of a `game` line that opens soon after `now`. A game with sealed answers needs a witness.
    pub fn body(&self, now: u64, witnesses: &[Key]) -> Result<Json> {
        if witnesses.is_empty() && self.play != Play::Sweep {
            return bad("sealed answers need somebody besides you who sees them arrive");
        }
        let Some(family) = crate::get(self.family) else {
            return bad("this version does not know that kind of problem");
        };
        let mut witnesses = witnesses.to_vec();
        witnesses.sort_unstable();
        witnesses.dedup();
        let (size, count, bar, reward) = match self.pay {
            Pay::Dealt {
                count,
                rate,
                budget,
            } => {
                let size = family.cut(&self.params)?.size;
                let reward = object! {"unit" => "credits", "rate" => rate, "budget" => budget};
                (size, count, size * SEAT_PIECES, reward)
            }
            Pay::Sealed { pot, target } => {
                let reward = object! {
                    "unit" => "credits", "pot" => pot, "start" => 0_u64, "target" => target,
                };
                (1, 1, 1, reward)
            }
        };
        Ok(object! {
            "title" => self.title,
            // The desk reads the last line as the good cause.
            "about" => format!("{}\nGood for: {}", self.about, family.cause()),
            "play" => self.play.name(),
            "task" => object! {
                "family" => self.family, "params" => self.params.clone(), "size" => size, "count" => count,
            },
            "reward" => reward,
            "clock" => self.clock(now),
            "witnesses" => witnesses,
            "seats" => object! {"lobby" => LOBBY, "bar" => bar, "honors" => Vec::<Key>::new()},
        })
    }

    fn clock(&self, now: u64) -> Json {
        let dealt = self.play == Play::Sweep;
        let (opens, ask, work, open, rounds) = match (self.club, dealt) {
            // Asking, working, sealing and opening each last a day, so that a computer that is on for an hour every
            // evening can do all of them. The first round leaves an hour for the word to get round.
            (false, true) => (HOUR, DAY, DAY, DAY, 30),
            (false, false) => (HOUR, DAY, DAY, DAY, 14),
            // Everybody is there and online. A round leaves time to try something, the pauses only have to be long
            // enough for the messages. All rounds together take about an hour.
            (true, true) => (2 * MINUTE, MINUTE, 3 * MINUTE, MINUTE, 20),
            (true, false) => (2 * MINUTE, MINUTE, 5 * MINUTE, 2 * MINUTE, 8),
        };
        // Between lock and opening only witnesses have to act, and they are always on.
        let ask = if dealt { ask } else { ask.min(2 * HOUR) };
        object! {
            "opens" => now + opens, "ask" => ask, "work" => work, "open" => open, "rounds" => rounds as u64,
        }
    }
}

/// Games for computers at home.
#[must_use]
pub fn all() -> Vec<Template> {
    vec![
        Template {
            name: "test-lists",
            title: "A public library of short test lists",
            about: "Each piece is one list of tests in which every few settings meet in every combination. The lists asked \
                    for here are shorter than the ones the United States standards institute offers as files. A finished \
                    list can be used by anybody who tests software or devices. It does not show that no shorter one \
                    exists.",
            play: Play::Sweep,
            family: "covering-library",
            params: object! {"cells" => library()},
            pay: Pay::Dealt { count: library().len() as u64, rate: 10, budget: 12 },
            club: false,
        },
        Template {
            name: "fractions",
            title: "Three fractions, beyond the last number checked",
            about: "In 1948 Paul Erdős and Ernst Straus guessed that 4/n is always three unit fractions added together. A \
                    preprint of 2025 reports that nobody finds an exception up to 10^18. This game goes on from there, \
                    with the numbers for which no formula is known. Every checked number is new, and no pile of them can \
                    prove the guess. One number without an answer would be a surprise worth a second look.",
            play: Play::Sweep,
            family: "erdos-straus",
            // 840 * (first / 6) is the first multiple of 840 above 10^18.
            params: object! {"first" => 7_142_857_142_857_146_u64, "size" => 1_000_u64, "numbers" => "hard"},
            pay: Pay::Dealt { count: 200, rate: 1, budget: 40 },
            club: false,
        },
        vans(false),
        Template {
            name: "law-677",
            title: "A finite table where law 677 holds and law 255 fails",
            about: "Take one operation ◇ on a finite set. If x = y ◇ (x ◇ ((y ◇ x) ◇ y)) always holds, must x = ((x ◇ x) ◇ x) ◇ x \
                    hold too? The Equational Theories Project settled 22 million questions like this one. This one is one \
                    of two it left open for finite sets (December 2025), and its authors guess that such a table exists. \
                    A table that shows it would settle it. Nobody can win this by proving the opposite here: that needs a \
                    proof assistant.",
            play: Play::Duel,
            family: "magma",
            params: object! {"if" => "x = y ◇ (x ◇ ((y ◇ x) ◇ y))", "then" => "x = ((x ◇ x) ◇ x) ◇ x"},
            pay: Pay::Sealed { pot: 1_000, target: 1 },
            club: false,
        },
        Template {
            name: "matmul-22",
            title: "Three by three matrices with 22 multiplications",
            about: "The best known way to multiply two 3 by 3 matrices needs 23 multiplications (Julian Laderman, 1976). \
                    Nobody knows whether 22 are enough: the best proof says at least 19. A way with 22 over the integers \
                    would be news, and the search here is a random walk that people have tried for years. Expect nothing, \
                    and know that an answer would be checked in a millisecond.",
            play: Play::Duel,
            family: "matmul",
            params: object! {"rows" => 3_u64, "inner" => 3_u64, "columns" => 3_u64, "ring" => "integers", "beat" => 23_u64},
            pay: Pay::Sealed { pot: 1_000, target: 1 },
            club: false,
        },
        Template {
            name: "queens-27",
            title: "The 27 by 27 board with 27 colours",
            about: "Colour the squares of a 27 by 27 board so that no queen can move between two squares of one colour. For \
                    every board up to 26 by 26 the fewest colours are known, and 27 by 27 is the first open case: are 27 \
                    colours enough, or does it need 28? A colouring with 27 would settle it, and would also be 27 ways to \
                    place 27 queens that never attack and fill the board.",
            play: Play::Duel,
            family: "colouring",
            params: object! {"graph" => "queens", "size" => 27_u64, "beat" => 28_u64},
            pay: Pay::Sealed { pot: 1_000, target: 1 },
            club: false,
        },
        Template {
            name: "code-18-6-5",
            title: "A 70th word for a code of length 18",
            about: "Words of 18 bits with 5 ones each, any two differing in at least 6 places. Andries Brouwer's table gives \
                    69 words as the best known and 72 as the most possible. A code with 70 would close part of that gap and \
                    go into the table.",
            play: Play::Relay,
            family: "constant-weight-code",
            params: object! {"length" => 18_u64, "distance" => 6_u64, "weight" => 5_u64, "beat" => 69_u64},
            pay: Pay::Sealed { pot: 1_000, target: 3 },
            club: false,
        },
        Template {
            name: "fewer-tests",
            title: "Twenty settings, three positions, fewer tests",
            about: "A device has 20 settings with 3 positions each. Trying everything takes 3,486,784,401 tests. A list in \
                    which every two settings meet in all nine ways finds most faults. The United States standards \
                    institute offers a file with 21 tests, and the best list known has 15 (Kari Nurmela's tabu search, in \
                    Charles Colbourn's tables). So the first six tests saved are practice, and the seventh, a list of 14, \
                    would be new.",
            play: Play::Relay,
            family: "covering-array",
            params: object! {
                "strength" => 2_u64, "settings" => 20_u64, "positions" => 3_u64, "beat" => 21_u64,
            },
            pay: Pay::Sealed { pot: 1_000, target: 7 },
            club: false,
        },
    ]
}

/// Games for an evening with people in one room.
#[must_use]
pub fn club_night() -> Vec<Template> {
    vec![
        Template {
            name: "club-fractions",
            title: "Every number up to 60,000 as three fractions",
            about: "Can 4/n always be written as three unit fractions, like 4/5 = 1/2 + 1/4 + 1/20? For numbers this small \
                    the answer has long been known. This is practice: see how work is handed out, checked and paid.",
            play: Play::Sweep,
            family: "erdos-straus",
            params: object! {"first" => 2_u64, "size" => 500_u64, "numbers" => "all"},
            pay: Pay::Dealt { count: 120, rate: 1, budget: 12 },
            club: true,
        },
        Template {
            name: "club-tests",
            title: "Ten settings, three positions, fewer tests",
            about: "Find a short list of tests in which any two of ten settings meet in all nine ways. The standards \
                    institute of the United States offers one with 19 tests, and lists of 14 are known. This is practice, \
                    and a person with patience can save a test by hand.",
            play: Play::Relay,
            family: "covering-array",
            params: object! {
                "strength" => 2_u64, "settings" => 10_u64, "positions" => 3_u64, "beat" => 19_u64,
            },
            pay: Pay::Sealed { pot: 500, target: 5 },
            club: true,
        },
        vans(true),
        Template {
            name: "club-ruler",
            title: "No ruler with 9 marks is shorter than 45",
            about: "Somebody claims: if all gaps between 9 marks are different, the ruler is at least 45 long. One shorter \
                    ruler breaks the claim. The answer is known, so this is practice.",
            play: Play::Duel,
            family: "golomb",
            params: object! {"marks" => 9_u64, "beat" => 45_u64},
            pay: Pay::Sealed { pot: 100, target: 1 },
            club: true,
        },
    ]
}

/// Programs that pack parcels into vans, all with the same steps, on parcels drawn after the lock.
fn vans(club: bool) -> Template {
    use crate::pocket::{program, CHECK, MAKE, ONE_EACH};
    let params = object! {
        "make" => program(MAKE).unwrap_or(Json::Null), "check" => program(CHECK).unwrap_or(Json::Null),
        // Vans hold 100. A program gets 200,000 steps for each list of 20 parcels, about a fifth of a millisecond.
        "args" => vec![100_u64], "cases" => 16_u64, "fuel" => 200_000_u64, "work" => 50_000_u64, "memory" => 20_000_u64,
        "starter" => ONE_EACH,
    };
    Template {
        name: if club { "club-vans" } else { "vans" },
        title: "Pack the vans",
        about: "Twenty parcels at a time, and vans that hold 100. Your program says which van each parcel goes into. Fuller \
                vans mean fewer trips. Every program gets the same steps and the same parcels, drawn after all programs \
                are sealed, so the best idea wins and not the biggest computer. This is a contest of ideas, not a \
                problem anybody needs solved.",
        play: Play::Field,
        family: "pocket",
        params,
        // 1,000 points for a case with every van full.
        pay: Pay::Sealed { pot: if club { 0 } else { 100 }, target: 16_000 },
        club,
    }
}

/// Strength, settings, positions and the most tests: always at least one test less than the file that NIST offers. The
/// number of tests in those files is from <https://math.nist.gov/coveringarrays/ipof/>, read on 2026-12-28.
fn library() -> Vec<Vec<u64>> {
    [
        [2, 5, 3, 12],
        [2, 6, 3, 13],
        [2, 7, 3, 13],
        [2, 9, 3, 14],
        [2, 10, 3, 15],
        [2, 20, 3, 18],
        [2, 5, 4, 19],
        [2, 6, 4, 21],
        [2, 8, 4, 25],
        [2, 10, 4, 27],
        [3, 5, 2, 10],
        [3, 6, 2, 12],
        [3, 8, 2, 14],
        [3, 11, 2, 16],
        [3, 5, 3, 36],
        [3, 6, 3, 40],
    ]
    .iter()
    .map(|row| row.to_vec())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::entry::{write, Draft};
    use popperpad_commons::terms::{read, Reward};
    use popperpad_commons::Entry;

    fn sign(body: Json, now: u64) -> Entry {
        let draft = Draft {
            feed: Key([7; 32]),
            seq: 0,
            prev: None,
            at: now,
            kind: "game",
            body,
        };
        write(draft, |_| [0; 64]).unwrap()
    }

    #[test]
    fn every_template_is_a_game_that_this_program_can_check() {
        let now = 1_800_000_000;
        let mut names = Vec::new();
        for template in all().into_iter().chain(club_night()) {
            let entry = sign(
                template.body(now, &[Key([9; 32]), Key([8; 32])]).unwrap(),
                now,
            );
            let terms = read(&entry).unwrap();
            let family = crate::admit(&terms).unwrap();
            assert_eq!(family.name(), template.family);
            assert!(!family
                .describe(&terms.params, terms.dealt().then_some(0))
                .is_empty());
            assert!(terms.about.ends_with(family.cause()), "{}", template.name);
            // One click must not promise more than a home computer can give back.
            assert!(terms.most_paid() <= 200_000, "{}", template.name);
            if let Reward::Dealt { budget, .. } = terms.reward {
                let rounds = terms.count.div_ceil(budget);
                assert!(rounds <= terms.clock.rounds, "{} never ends", template.name);
            }
            names.push(template.name);
        }
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn sealed_answers_need_a_witness_and_dealt_work_does_not() {
        for template in all().into_iter().chain(club_night()) {
            let alone = template.body(1_800_000_000, &[]);
            assert_eq!(
                alone.is_ok(),
                template.play == Play::Sweep,
                "{}",
                template.name
            );
        }
    }

    #[test]
    fn the_fractions_begin_above_the_last_number_checked() {
        let fractions = all().into_iter().find(|t| t.name == "fractions").unwrap();
        let first = fractions
            .params
            .get("first")
            .and_then(Json::as_u64)
            .unwrap();
        assert_eq!(first % 6, 0);
        let multiple = 840 * u128::from(first / 6);
        assert!(
            multiple > 1_000_000_000_000_000_000 && multiple - 840 <= 1_000_000_000_000_000_000
        );
    }
}
