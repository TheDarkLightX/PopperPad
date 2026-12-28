//! Low autocorrelation binary sequences: a row of +1 and −1 that hardly echoes itself.
//!
//! Settings `{"length": L, "beat": E}`. An answer is the row. Its energy is `Σ_k C_k²` over the shifts k from 1 to
//! L − 1, where `C_k = Σ_i s_i·s_(i+k)`. Lower is better, and the score is how far below `beat` it is. The merit factor
//! people quote is L²/(2E): ranking on E is the same ranking without fractions.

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

fn row(length: usize, answer: &Json) -> Result<Vec<i8>> {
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
        Ok(Box::new(Walk::new(length, beat, start, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let (length, _) = settings(params)?;
        let row = row(length, answer)?;
        // The echo at each shift, as the page draws bars.
        let echoes: Vec<i64> = (1..length)
            .map(|k| {
                row.iter()
                    .zip(&row[k..])
                    .map(|(a, b)| i64::from(a * b))
                    .sum()
            })
            .take(120)
            .collect();
        let note = format!("Echo at each shift. The energy is {}.", energy(&row));
        Ok(object! {"kind" => "bars", "bars" => echoes, "note" => note})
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

/// A self-avoiding walk (Borko Bošković, Franc Brglez and Janez Brest, 2017): from a random row, always flip the
/// sign that gives the lowest energy among rows not seen in this walk, and start afresh after a fixed number of steps.
///
/// Flipping sign j changes each C_k by `−2·s_j·(s_(j−k) + s_(j+k))`, so trying one flip costs L steps and trying all
/// of them L². Rows seen are remembered by a hash that a flip updates with one exclusive or.
struct Walk {
    length: usize,
    beat: u64,
    rng: Rng,
    row: Vec<i8>,
    c: Vec<i64>,
    energy: u64,
    hash: u64,
    keys: Vec<u64>,
    seen: Seen,
    steps: u64,
    best: Option<(u64, Vec<i8>)>,
    done: u64,
}

impl Walk {
    fn new(length: usize, beat: u64, start: Option<Vec<i8>>, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let keys = (0..length).map(|_| rng.word()).collect();
        let mut walk = Self {
            length,
            beat,
            rng,
            row: Vec::new(),
            c: Vec::new(),
            energy: 0,
            hash: 0,
            keys,
            seen: Seen::new(walk_length(length)),
            steps: 0,
            best: None,
            done: 0,
        };
        match start {
            Some(row) => walk.begin(row),
            None => walk.restart(),
        }
        walk
    }

    fn restart(&mut self) {
        let row = (0..self.length)
            .map(|_| if self.rng.below(2) == 0 { 1 } else { -1 })
            .collect();
        self.begin(row);
    }

    fn begin(&mut self, row: Vec<i8>) {
        self.c = (0..self.length)
            .map(|k| {
                if k == 0 {
                    0
                } else {
                    row.iter()
                        .zip(&row[k..])
                        .map(|(a, b)| i64::from(a * b))
                        .sum()
                }
            })
            .collect();
        self.energy = self.c.iter().map(|c| (c * c) as u64).sum();
        self.hash = row
            .iter()
            .zip(&self.keys)
            .filter(|(s, _)| **s < 0)
            .fold(0, |h, (_, k)| h ^ k);
        self.row = row;
        self.seen.clear();
        self.seen.insert(self.hash);
        self.steps = 0;
        self.keep();
    }

    fn keep(&mut self) {
        if self.energy <= self.beat && self.best.as_ref().is_none_or(|(e, _)| self.energy < *e) {
            self.best = Some((self.energy, self.row.clone()));
        }
    }

    /// The energy after flipping sign j.
    fn after(&self, j: usize) -> u64 {
        let (s, row, l) = (i64::from(self.row[j]), &self.row, self.length);
        let mut sum = 0;
        for k in 1..l {
            let mut d = 0;
            if j >= k {
                d += i64::from(row[j - k]);
            }
            if j + k < l {
                d += i64::from(row[j + k]);
            }
            let c = self.c[k] - 2 * s * d;
            sum += (c * c) as u64;
        }
        sum
    }

    fn flip(&mut self, j: usize) {
        let (s, l) = (i64::from(self.row[j]), self.length);
        for k in 1..l {
            let mut d = 0;
            if j >= k {
                d += i64::from(self.row[j - k]);
            }
            if j + k < l {
                d += i64::from(self.row[j + k]);
            }
            self.c[k] -= 2 * s * d;
        }
        self.row[j] = -self.row[j];
        self.energy = self.c.iter().map(|c| (c * c) as u64).sum();
        self.hash ^= self.keys[j];
    }

    /// One step of the walk. Returns the work done.
    fn walk(&mut self) -> u64 {
        let mut choice: Option<(u64, u64, usize)> = None;
        for j in 0..self.length {
            if self.seen.contains(self.hash ^ self.keys[j]) {
                continue;
            }
            let (energy, luck) = (self.after(j), self.rng.word());
            if choice.is_none_or(|(e, l, _)| (energy, luck) < (e, l)) {
                choice = Some((energy, luck, j));
            }
        }
        let work = (self.length * self.length) as u64;
        match choice {
            Some((_, _, j)) if self.steps < walk_length(self.length) => {
                self.flip(j);
                self.seen.insert(self.hash);
                self.steps += 1;
                self.keep();
            }
            _ => self.restart(),
        }
        work
    }
}

/// Steps of one walk before a fresh start: about 8 L², which Bošković and others found to work well, but at most a
/// million, so that the rows seen take at most 16 MiB.
fn walk_length(length: usize) -> u64 {
    (8 * length * length).clamp(1_000, 1_000_000) as u64
}

impl Search for Walk {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        let over = |walk: &Self| {
            walk.best
                .as_ref()
                .is_some_and(|(e, _)| Some(*e) == lowest(walk.length))
        };
        while spent < work && !over(self) {
            spent += self.walk();
        }
        self.done += spent;
        let best = self.best.as_ref().map(|(energy, row)| Found {
            answer: Json::Array(row.iter().map(|s| Json::from(i64::from(*s))).collect()),
            score: self.beat - energy,
        });
        Progress {
            done: self.done,
            total: 0,
            best,
            over: over(self),
        }
    }
}

fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let (length, beat) = settings(params)?;
    Ok((beat, lowest(length)))
}

/// The proved lowest energy, if it is known.
fn lowest(length: usize) -> Option<u64> {
    LOWEST.get(length.checked_sub(3)?).map(|e| u64::from(*e))
}

/// Hashes of rows seen in one walk, in a table that is cleared at every fresh start.
struct Seen {
    slots: Vec<u64>,
    mask: usize,
}

impl Seen {
    fn new(most: u64) -> Self {
        // Twice the most entries, so that the table is never more than half full.
        let size = (2 * most + 2).next_power_of_two() as usize;
        Self {
            slots: vec![0; size],
            mask: size - 1,
        }
    }

    fn clear(&mut self) {
        self.slots.fill(0);
    }

    fn place(&self, hash: u64) -> (usize, u64) {
        // 0 marks an empty slot, so 0 itself is stored as 1. Two rows that differ only there are rare enough to ignore:
        // a walk then avoids one more row than it should.
        let hash = hash.max(1);
        let mut at = (hash.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) as usize & self.mask;
        while self.slots[at] != 0 && self.slots[at] != hash {
            at = (at + 1) & self.mask;
        }
        (at, hash)
    }

    fn contains(&self, hash: u64) -> bool {
        let (at, hash) = self.place(hash);
        self.slots[at] == hash
    }

    fn insert(&mut self, hash: u64) {
        let (at, hash) = self.place(hash);
        self.slots[at] = hash;
    }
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
            let answer = Json::Array(row.iter().map(|s| Json::from(i64::from(*s))).collect());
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
    fn the_walk_finds_the_proved_best_for_short_rows() {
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
