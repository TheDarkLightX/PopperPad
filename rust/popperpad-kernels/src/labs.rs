//! Low autocorrelation binary sequences: a row of +1 and −1 that hardly echoes itself.
//!
//! Settings `{"length": L, "beat": E}`. An answer is the row. Its energy is `Σ_k C_k²` over the shifts k from 1 to
//! L − 1, where `C_k = Σ_i s_i·s_(i+k)`. Lower is better, and the score is how far below `beat` it is. The merit factor
//! people quote is L²/(2E): ranking on E is the same ranking without fractions.

use crate::quiet::{Free, Mirror, Tabu};
use crate::read::{fewer, items, no_shard};
use crate::rng::Rng;
use crate::{field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// Published searches go up to about 500. A check costs L²/2 steps, which is a few milliseconds here.
const MOST_LENGTH: u64 = 2_048;

/// The lowest energy for L = 3 to 66, proved by exhaustive search: Tables 1 and 2 of Tom Packebusch and Stephan Mertens,
/// "Low autocorrelation binary sequences", J. Phys. A 49 (2016), <https://arxiv.org/abs/1512.02475>.
pub const LOWEST: [u16; 64] = [
    1, 2, 2, 7, 3, 8, 12, 13, 5, 10, 6, 19, 15, 24, 32, 25, 29, 26, 26, 39, 47, 36, 36, 45, 37, 50,
    62, 59, 67, 64, 64, 65, 73, 82, 86, 87, 99, 108, 108, 101, 109, 122, 118, 131, 135, 140, 136,
    153, 153, 166, 170, 175, 171, 192, 188, 197, 205, 218, 226, 235, 207, 208, 240, 257,
];

pub struct Labs;

fn settings(params: &Json) -> Result<(usize, u64)> {
    let fields = Fields::of(params, &["length", "beat"], "sequence problem")?;
    let length = fields.between("length", 3, MOST_LENGTH)?;
    // Every row has an energy below L³/3.
    let beat = fields.between("beat", 1, length.pow(3) / 3)?;
    Ok((length as usize, beat))
}

pub fn row(length: usize, answer: &Json) -> Result<Vec<i8>> {
    items(answer, length..=length)?
        .iter()
        .map(
            |value| match value.as_int().and_then(|x| i8::try_from(x).ok()) {
                Some(x @ (-1 | 1)) => Ok(x),
                _ => bad("every entry is 1 or -1"),
            },
        )
        .collect()
}

#[must_use]
pub fn energy(row: &[i8]) -> u64 {
    (1..row.len())
        .map(|k| {
            let c: i64 = row
                .iter()
                .zip(&row[k..])
                .map(|(a, b)| i64::from(a * b))
                .sum();
            (c * c) as u64
        })
        .sum()
}

/// The echo at each shift, as the page draws bars.
pub fn drawn(row: &[i8]) -> Json {
    let echoes: Vec<i64> = (1..row.len())
        .map(|k| {
            row.iter()
                .zip(&row[k..])
                .map(|(a, b)| i64::from(a * b))
                .sum()
        })
        .take(120)
        .collect();
    let note = format!("Echo at each shift. The energy is {}.", energy(row));
    object! {"kind" => "bars", "bars" => echoes, "note" => note}
}

/// The row written as the lengths of its runs, the way the tables print it: 5221111 is +++++−−++−+−+.
#[cfg(test)]
fn runs(code: &str) -> Vec<i8> {
    let mut out = Vec::new();
    let mut sign = 1;
    for digit in code.chars().filter_map(|c| c.to_digit(36)) {
        out.extend(std::iter::repeat_n(sign, digit as usize));
        sign = -sign;
    }
    out
}

impl Family for Labs {
    fn name(&self) -> &'static str {
        "labs"
    }

    fn title(&self) -> &'static str {
        "A pulse that hardly echoes"
    }

    fn about(&self) -> &'static str {
        "A row of plus and minus signs whose shifted copies cancel out. Radar and sonar use such rows to hear echoes \
         clearly. The best rows are proved for lengths up to 66, and beyond that only the best found so far is known."
    }

    fn fits(&self, play: Play, params: &Json) -> Result<()> {
        let (beat, proved) = best(params)?;
        crate::read::beatable(play, beat, proved, true)
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Relay), Use::Game(Play::Duel), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        let (beat, proved) = best(params)?;
        crate::read::possible(beat, proved, true)
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        no_shard(shard)?;
        let (length, beat) = settings(params)?;
        fewer(beat, energy(&row(length, answer)?), "as its energy")
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let (length, beat) = settings(params)?;
        let start = match start {
            Some(answer) => {
                self.check(params, None, answer, None)?;
                Some(row(length, answer)?)
            }
            None => None,
        };
        Ok(Box::new(Hunt::new(length, beat, start, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let (length, _) = settings(params)?;
        let row = row(length, answer)?;
        Ok(drawn(&row))
    }

    fn example(&self) -> Json {
        object! {"length" => 13_u64, "beat" => 20_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        // The best known rows take longer as L grows, about twice as long for every 8 more.
        settings(params).map_or(0, |(length, _)| 1_u64 << (length / 8).min(40))
    }

    fn piece(&self) -> &'static str {
        "row"
    }

    fn cause(&self) -> &'static str {
        "Clearer signals"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        settings(params).map_or_else(
            |_| self.title().to_owned(),
            |(length, beat)| {
                format!(
                    "Looking for {length} plus and minus signs with an echo energy below {beat}"
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "less echo"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        settings(params).map_or_else(
            |_| score.to_string(),
            |(_, beat)| format!("energy {}", beat.saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "length",
                "Signs in the row",
                3,
                MOST_LENGTH,
                "Above 66 nobody knows the best.",
            ),
            field(
                "beat",
                "Energy to beat",
                1,
                MOST_LENGTH.pow(3) / 3,
                "The lowest you know of.",
            ),
        ])
    }
}

/// Tabu search with fresh starts, see [`crate::quiet`]. For an odd length half of the work goes to rows with a mirror
/// symmetry, where many of the best rows known are, and the other half to all rows, since not every best row has it.
struct Hunt {
    length: usize,
    beat: u64,
    rng: Rng,
    any: Tabu<Free>,
    mirrored: Option<Tabu<Mirror>>,
    /// Work done on all rows less the work done on mirrored ones.
    ahead: i64,
    done: u64,
}

impl Hunt {
    fn new(length: usize, beat: u64, start: Option<Vec<i8>>, seed: u64) -> Self {
        let mut hunt = Self {
            length,
            beat,
            rng: Rng::new(seed),
            any: Tabu::new(Free::new(length, 0)),
            mirrored: (length % 2 == 1).then(|| Tabu::new(Mirror::new(length))),
            ahead: 0,
            done: 0,
        };
        if let Some(row) = start {
            hunt.any.begin(&row, &mut hunt.rng);
        }
        hunt
    }

    /// The best row so far that is no worse than the one to beat.
    fn best(&self) -> Option<&(u64, Vec<i8>)> {
        let mirrored = self.mirrored.as_ref().and_then(|tabu| tabu.best.as_ref());
        [self.any.best.as_ref(), mirrored]
            .into_iter()
            .flatten()
            .min_by_key(|(energy, _)| *energy)
            .filter(|(energy, _)| *energy <= self.beat)
    }

    fn go(&mut self) -> u64 {
        match &mut self.mirrored {
            Some(tabu) if self.ahead > 0 => {
                let work = tabu.go_on(&[], &mut self.rng);
                self.ahead -= work as i64;
                work
            }
            _ => {
                let work = self.any.go_on(&[], &mut self.rng);
                self.ahead += work as i64;
                work
            }
        }
    }
}

impl Search for Hunt {
    fn step(&mut self, work: u64) -> Progress {
        let lowest = lowest(self.length);
        let over = |hunt: &Self| hunt.best().is_some_and(|(e, _)| Some(*e) == lowest);
        let mut spent = 0;
        while spent < work && !over(self) {
            spent += self.go();
        }
        self.done += spent;
        Progress {
            done: self.done,
            total: 0,
            best: self.best().map(|(energy, row)| Found {
                answer: written(row),
                score: self.beat - energy,
            }),
            over: over(self),
        }
    }
}

pub fn written(row: &[i8]) -> Json {
    Json::Array(row.iter().map(|s| Json::from(i64::from(*s))).collect())
}

fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let (length, beat) = settings(params)?;
    Ok((beat, lowest(length)))
}

/// The proved lowest energy, if it is known.
pub fn lowest(length: usize) -> Option<u64> {
    LOWEST.get(length.checked_sub(3)?).map(|e| u64::from(*e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(length: u64, beat: u64) -> Json {
        object! {"length" => length, "beat" => beat}
    }

    #[test]
    fn the_rows_of_the_table_have_the_energies_it_gives() {
        // Barker's row of 13, and the proved best for 64 and 66 from the same paper.
        for (code, length, energy) in [
            ("5221111", 13, 6),
            ("212212212711111511121143111422322", 64, 208),
            ("2112111211222b2221111111112224542", 66, 257),
        ] {
            let row = runs(code);
            assert_eq!(row.len(), length);
            assert_eq!(super::energy(&row), energy);
            assert_eq!(lowest(length), Some(energy));
            let answer = written(&row);
            assert_eq!(
                Labs.check(&params(length as u64, energy + 5), None, &answer, None)
                    .unwrap(),
                5
            );
        }
    }

    #[test]
    fn no_row_of_up_to_sixteen_signs_beats_the_table() {
        for length in 3..=16 {
            let best = (0_u32..1 << length)
                .map(|bits| {
                    energy(
                        &(0..length)
                            .map(|i| if bits >> i & 1 == 1 { -1 } else { 1 })
                            .collect::<Vec<i8>>(),
                    )
                })
                .min()
                .unwrap();
            assert_eq!(Some(best), lowest(length), "{length}");
        }
    }

    #[test]
    fn the_search_finds_the_proved_best_for_short_rows() {
        for length in [13_u64, 21, 27] {
            let lowest = lowest(length as usize).unwrap();
            let mut walk = Labs
                .find(&params(length, lowest + 50), None, 7, None)
                .unwrap();
            let last = (0..2_000)
                .map(|_| walk.step(1_000_000))
                .find(|p| p.over)
                .expect("the best row");
            assert_eq!(last.best.unwrap().score, 50);
        }
    }

    #[test]
    fn a_zero_a_wrong_length_or_a_true_is_refused() {
        let good = Json::Array(
            runs("5221111")
                .iter()
                .map(|s| Json::from(i64::from(*s)))
                .collect(),
        );
        let p = params(13, 6);
        assert_eq!(Labs.check(&p, None, &good, None).unwrap(), 0);
        let Json::Array(row) = good else {
            unreachable!()
        };
        for bad in [
            Json::from(0_u64),
            Json::from(true),
            Json::from(2_u64),
            Json::from(-2_i64),
        ] {
            let mut damaged = row.clone();
            damaged[4] = bad;
            assert!(Labs.check(&p, None, &Json::Array(damaged), None).is_err());
        }
        assert!(Labs
            .check(&p, None, &Json::Array(row[..12].to_vec()), None)
            .is_err());
        assert!(Labs
            .check(&params(13, 5), None, &Json::Array(row), None)
            .is_err());
    }
}
