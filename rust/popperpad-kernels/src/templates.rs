//! Games ready to host. The text says honestly what a result would mean.
//!
//! [`all`] has slow rounds for computers that are on once a day, [`club_night`] has rounds of a few minutes for people
//! in one room.

use popperpad_commons::name::Key;
use popperpad_commons::seed::step as next_draw;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, MAX_INT};
use popperpad_core::{object, Json, Result};

const DAY: u64 = 86_400;
const HOUR: u64 = 3_600;
const MINUTE: u64 = 60;
/// Newcomers share this many seats, so a crowd of new keys gets no more than four people do.
const LOBBY: u64 = 4;

/// Checked pieces that earn a seat of your own: all that one place in the lobby can be dealt in a round. So the work of
/// one round earns at most as many seats as the lobby has, and a large computer cannot collect them quickly. At least
/// two, or a seat would cost no more than it gives at once.
fn seat_pieces(budget: u64) -> u64 {
    (budget / LOBBY).max(2)
}

/// Counting hard numbers, 840 · (this / 6) is the first multiple of 840 above 10^18.
const FRACTIONS_FROM: u64 = 7_142_857_142_857_146;
const FRACTIONS_PIECES: u64 = 2_000;
/// Places a fractions game can start at. They all end below the largest number of the commons.
const FRACTIONS_PLACES: u64 = (MAX_INT - FRACTIONS_FROM) / (FRACTIONS_PIECES * 1_000) - 1;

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
        self.body_for(now, witnesses, &Key([0; 32]))
    }

    /// The same for a host. Where a template covers numbers that any game could cover, the host's key and the day
    /// decide where this one starts.
    pub fn body_for(&self, now: u64, witnesses: &[Key], host: &Key) -> Result<Json> {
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
                (size, count, size * seat_pieces(budget), reward)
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
                "family" => self.family, "params" => self.start(now, host), "size" => size, "count" => count,
            },
            "reward" => reward,
            "clock" => self.clock(now),
            "witnesses" => witnesses,
            "seats" => object! {"lobby" => LOBBY, "bar" => bar, "honors" => Vec::<Key>::new()},
        })
    }

    /// The settings, with what this host and day decide: where the fractions start, and which signs begin the rows.
    fn start(&self, now: u64, host: &Key) -> Json {
        let Json::Object(mut params) = self.params.clone() else {
            return self.params.clone();
        };
        let mut seed = host.0;
        seed[..8].copy_from_slice(&(now / DAY).to_be_bytes());
        let drawn = next_draw(&seed);
        let drawn = u64::from_be_bytes(drawn[..8].try_into().expect("8 bytes"));
        if self.name == "fractions" {
            let place = drawn % FRACTIONS_PLACES;
            let first = FRACTIONS_FROM + place * FRACTIONS_PIECES * 1_000;
            params.insert("first".into(), Json::from(first));
        }
        if self.family == "labs-starts" {
            // MAX_INT is 2^53 - 1, so this keeps 53 fair bits.
            params.insert("salt".into(), Json::from(drawn & MAX_INT));
        }
        Json::Object(params)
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
                    for here are shorter than the ones the United States standards institute offers as files, and none \
                    is shorter than the best known. A finished list can be used by anybody who tests software or \
                    devices. It does not show that no shorter one exists. A piece takes this computer well under a \
                    second, so the game pays nothing, only thanks, and a list found in an earlier game counts again.",
            play: Play::Sweep,
            family: "covering-library",
            params: object! {"cells" => library()},
            pay: Pay::Dealt { count: library().len() as u64, rate: 0, budget: 12 },
            club: false,
        },
        Template {
            name: "fractions",
            title: "Three fractions, beyond the last number checked",
            about: "In 1948 Paul Erdős and Ernst Straus guessed that 4/n is always three unit fractions added together. A \
                    preprint of 2025 reports that nobody finds an exception up to 10^18. This game goes on above that, \
                    with the numbers that Louis Mordell's formulas leave. Only the primes among them count, about one in \
                    ten, because any other number follows from one of its factors. Nobody has checked these primes, \
                    though newer formulas may cover some. A piece of 1,000 numbers takes this computer a few \
                    hundredths of a second, so the game pays nothing, only thanks. \
                    Each game starts at a place drawn from the host's key and the day, so two games rarely cover the \
                    same numbers. No pile of checked numbers can prove the guess.",
            play: Play::Sweep,
            family: "erdos-straus",
            params: object! {"first" => FRACTIONS_FROM, "size" => 1_000_u64, "numbers" => "hard"},
            pay: Pay::Dealt { count: FRACTIONS_PIECES, rate: 0, budget: 400 },
            club: false,
        },
        quiet_rows(false),
        vans(false),
        Template {
            name: "matmul-3-3-4",
            title: "Three by three times three by four with 28 multiplications",
            about: "Multiplying a 3 by 3 matrix by a 3 by 4 one takes 36 multiplications the school way. The best way known \
                    needs 29 (Alexey Smirnov, 2013, in the Lille catalogue of such ways), and nobody knows one with 28. \
                    Only ways with whole numbers count here, which is what a program can use as it is. Proofs give far \
                    fewer than 28 as the least possible, so it is open, but people have searched hard: expect nothing, \
                    and know that an answer would be checked in a millisecond.",
            play: Play::Duel,
            family: "matmul",
            params: object! {"rows" => 3_u64, "inner" => 3_u64, "columns" => 4_u64, "ring" => "integers", "beat" => 29_u64},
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
                    institute offers a file with 21 tests. The shortest possible has 15, and that is proved (Kokkala, \
                    Meagher, Naserasr, Nurmela, Östergård and Stevens, 2019), so this is practice with a real use: every \
                    test saved down to 15 is time saved whenever the list is run.",
            play: Play::Relay,
            family: "covering-array",
            params: object! {
                "strength" => 2_u64, "settings" => 20_u64, "positions" => 3_u64, "beat" => 21_u64,
            },
            pay: Pay::Sealed { pot: 1_000, target: 6 },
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
                    the answer has long been known. This is practice: see how work is handed out and checked. A piece \
                    takes a few milliseconds, so it pays nothing.",
            play: Play::Sweep,
            family: "erdos-straus",
            params: object! {"first" => 2_u64, "size" => 500_u64, "numbers" => "all"},
            pay: Pay::Dealt { count: 120, rate: 0, budget: 12 },
            club: true,
        },
        Template {
            name: "club-tests",
            title: "Ten settings, three positions, fewer tests",
            about: "Find a short list of tests in which any two of ten settings meet in all nine ways. The standards \
                    institute of the United States offers one with 19 tests, and 14 is proved to be the fewest. This is \
                    practice, and a person with patience can save a test by hand.",
            play: Play::Relay,
            family: "covering-array",
            params: object! {
                "strength" => 2_u64, "settings" => 10_u64, "positions" => 3_u64, "beat" => 19_u64,
            },
            pay: Pay::Sealed { pot: 500, target: 5 },
            club: true,
        },
        quiet_rows(true),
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

/// Rows of 92 signs with quiet echoes, each piece with other first signs. The energies are measured, see
/// [`crate::Family::estimate`]: a piece takes one core about a minute at home and about five seconds on a club night.
fn quiet_rows(club: bool) -> Template {
    let (energy, seconds) = if club { (702_u64, 5) } else { (682, 60) };
    Template {
        name: if club {
            "club-quiet-rows"
        } else {
            "quiet-rows"
        },
        title: "Pulses that hardly echo",
        about: if club {
            "Each piece is a row of 92 plus and minus signs that begins with signs of its own and hardly echoes: laid over a \
             shifted copy of itself, it nearly cancels out. Radar and sonar use such rows. This is a small taste of the \
             search for a record. A piece counts at an echo energy of 702 and takes one core about five seconds, more or \
             less by luck. The best row known has 490, so do not expect a record tonight. Checking a row takes a moment, \
             and everybody can do it."
        } else {
            "Each piece is a row of 92 plus and minus signs that begins with signs of its own and hardly echoes: laid over a \
             shifted copy of itself, it nearly cancels out. Radar and sonar use such rows to hear echoes clearly. A row \
             counts at an echo energy of 682 or less. The best row known has 490. It was found in 2025 on graphics \
             processors, and nobody knows whether there is a better one. So every piece is also a try at the record, but \
             a small one: expect useful practice for the search, and no record. It is a search and not a proof. A piece \
             takes one core about a minute, sometimes several, and pays one credit for a second of that. Checking a row \
             takes a moment. The host's key and the day decide how the rows begin, so rows from another game hardly ever \
             count again."
        },
        play: Play::Sweep,
        family: "labs-starts",
        params: object! {"length" => 92_u64, "energy" => energy, "given" => 20_u64, "salt" => 0_u64},
        // One credit for a core-second.
        pay: Pay::Dealt {
            count: if club { 240 } else { 600 },
            rate: seconds,
            budget: if club { 24 } else { 40 },
        },
        club,
    }
}

/// Strength, settings, positions and the most tests: at least one test less than the file that NIST offers
/// (<https://math.nist.gov/coveringarrays/ipof/>), and never less than the shortest list known in Charles Colbourn's
/// tables or by K. A. Bush's construction, read on 2026-12-28.
fn library() -> Vec<Vec<u64>> {
    // One cell for each number of positions and of settings that meet, so that no list answers two cells.
    [
        [2, 10, 2, 6],
        [3, 11, 2, 16],
        [2, 10, 3, 15],
        [3, 6, 3, 40],
        [2, 10, 4, 27],
        [2, 6, 5, 25],
        [2, 8, 7, 49],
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

    /// Steps of a search are about a nanosecond each, so a billion is about a core-second.
    const SECOND: u64 = 1_000_000_000;

    #[test]
    fn a_dealt_piece_pays_one_credit_for_about_a_core_second() {
        for template in all().into_iter().chain(club_night()) {
            let Pay::Dealt { rate, .. } = template.pay else {
                continue;
            };
            let family = crate::get(template.family).unwrap();
            let params = template.start(1_800_000_000, &Key([3; 32]));
            let credits = rate * family.cut(&params).unwrap().size;
            if credits == 0 {
                // A piece that pays nothing must say so in the text, and it is light.
                let mut search = family.find(&params, Some(0), 1, None).unwrap();
                let steps = (0..1_000)
                    .map(|_| search.step(1_000_000))
                    .find(|p| p.over)
                    .unwrap()
                    .done;
                assert!(
                    steps < SECOND && template.about.contains("pays nothing"),
                    "{} {steps}",
                    template.name
                );
                continue;
            }
            // One that pays takes as many core-seconds as it pays credits, by the measurements behind the estimate.
            let seconds = family.estimate(&params, Some(0));
            assert!(
                (credits * 2 / 3..=credits * 3 / 2).contains(&seconds),
                "{} {seconds} s for {credits} credits",
                template.name
            );
            // Here there is only time to see that it does not come for much less: ten pieces, each searched for a
            // small part of that time.
            for piece in 0..10 {
                let mut search = family.find(&params, Some(piece), 1, None).unwrap();
                assert!(
                    !search.step(credits * SECOND / 1_000).over,
                    "{} {piece}",
                    template.name
                );
            }
        }
    }

    #[test]
    fn two_hosts_or_two_days_ask_for_different_quiet_rows() {
        for template in [quiet_rows(false), quiet_rows(true)] {
            let salt = |now: u64, host: u8| {
                let params = template.start(now, &Key([host; 32]));
                params.get("salt").and_then(Json::as_u64).unwrap()
            };
            let first = salt(1_800_000_000, 1);
            assert_eq!(first, salt(1_800_050_000, 1));
            assert_ne!(first, salt(1_800_000_000, 2));
            assert_ne!(first, salt(1_800_086_400, 1));
        }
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
    fn two_hosts_or_two_days_start_the_fractions_in_different_places() {
        let fractions = all().into_iter().find(|t| t.name == "fractions").unwrap();
        let first = |now: u64, host: u8| {
            let body = fractions.body_for(now, &[], &Key([host; 32])).unwrap();
            body.get("task")
                .and_then(|t| t.get("params"))
                .and_then(|p| p.get("first"))
                .and_then(Json::as_u64)
                .unwrap()
        };
        let starts = [
            first(1_800_000_000, 1),
            first(1_800_000_000, 2),
            first(1_800_086_400, 1),
        ];
        assert!(starts[0] != starts[1] && starts[0] != starts[2]);
        assert_eq!(first(1_800_000_000, 1), first(1_800_050_000, 1));
        for start in starts {
            // Above 10^18, and the last piece still inside the numbers of the commons.
            assert!(840 * u128::from(start / 6) > 1_000_000_000_000_000_000);
            assert!(start + FRACTIONS_PIECES * 1_000 < MAX_INT);
        }
    }
}
