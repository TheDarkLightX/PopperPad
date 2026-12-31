//! Rows with quiet echoes whose first signs are given: the search for a record row, cut into pieces.
//!
//! Settings `{"length": L, "energy": E, "given": b, "salt": s}`. Piece i asks for a row of L signs with an echo energy
//! of at most E (see [`crate::labs`]) that begins with two pluses and then the b signs of piece i. Such a row takes a
//! long search and is checked in L²/2 additions, so a host can pay for the row and not for the time somebody says it
//! took.
//!
//! **No row answers two pieces.** Piece i gets the signs `pattern(b, s, i)`, and for one salt that is a different pattern
//! for every i.
//!
//! **Eight rows have the same energy**: turn all signs round, turn every second one round, read the row backwards, or
//! any mix of these. The first two change the first two signs, and exactly one of those four rows begins with two
//! pluses. So a row found for one piece gives one more row that begins with two pluses, its own mirror image. Its next b
//! signs come from the end of the row, where nobody chose them, and they are the pattern of another piece of the same
//! game with a chance of (pieces in the game) / 2^b. A game may use at most one pattern in 64, so that is at most 1.6 %
//! more pay for the same search. The same bound holds for rows kept from an earlier game with another salt, and for
//! rows that somebody finds without looking at the given signs.
//!
//! **The more signs are given, the less equal the pieces are.** With 92 signs, 20 of them given, and an energy of at most
//! 702, twenty pieces were searched for 15 core-seconds each. Together they gave 43 rows, one for every 7 seconds, but 8
//! of the pieces gave none, where equal chances would leave about 2. With 14 given, each of 60 pieces was finished, in 4.8
//! seconds on average and 25 at most. With 17 of 128 given and an energy of at most 1,364, each of 72 was, in 172 seconds
//! on average and 1,258 at most: half of them in under 113 and 79 seconds in two games, nine tenths in under 379 and 415.
//! Equal chances spread about like that. So give few signs, about one in eight. Even then the time for one piece is luck.
//!
//! **A fixed pay for a row is no fair pay for work.** All of these times are those of our own search. A row whose second
//! half is nearly its first half backwards, with every second sign turned round, is quiet much more often than another
//! one, and the given signs do not stand in the way: they fix the last signs as well. A search that looks only at such
//! rows had 43 of 100 pieces of the last kind above in 67 core-seconds, 1.6 seconds each and not 172. The other pieces
//! have no such row that is quiet enough, or it takes longer. Nobody can say what the next idea saves, so the ready-made
//! game pays only thanks, and a host who does promise something pays for the row and not for the time.
//!
//! `examples/patch_time.rs` measures this for any settings.

use crate::labs::{drawn, energy, lowest, row, written};
use crate::quiet::{Free, Tabu};
use crate::read::possible;
use crate::rng::Rng;
use crate::{field, Cut, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};

/// Below this, a third of the row is less than the two pluses and 8 given signs.
const LEAST_LENGTH: u64 = 30;
/// Twice the 120 signs up to which the search of 2025 went that did not lean on a mirror symmetry (see records.rs).
const MOST_LENGTH: u64 = 240;
/// Turned by the first two signs, see above.
const PLUSES: usize = 2;
/// 2^40 patterns are enough for more pieces than all computers could ever be dealt.
const MOST_GIVEN: u64 = 40;
/// A game may use one pattern in so many.
const SPARE: u64 = 64;

pub struct Starts;

struct Settings {
    length: usize,
    energy: u64,
    given: u32,
    salt: u64,
}

fn settings(params: &Json) -> Result<Settings> {
    let fields = Fields::of(
        params,
        &["length", "energy", "given", "salt"],
        "sequence search",
    )?;
    let length = fields.between("length", LEAST_LENGTH, MOST_LENGTH)?;
    let energy = fields.between("energy", 1, MAX_INT)?;
    // A merit factor L²/(2E) of 6. Long rows made from the squares modulo a prime reach about that by a formula (Tom
    // Høholdt and Helge Jensen, 1988), and the average row has a merit factor of 1.
    let loudest = length * length / 12;
    if energy > loudest {
        return bad(format!(
            "an energy above {loudest} asks too little of a row of {length} signs for anybody to be paid for it"
        ));
    }
    possible(energy, lowest(length as usize), true)?;
    // With fewer than 8 there are not even four pieces. With more than a third of the row, too little is left to search,
    // and for some patterns no quiet row exists.
    let given = fields.between("given", 8, MOST_GIVEN.min(length / 3 - PLUSES as u64))?;
    Ok(Settings {
        length: length as usize,
        energy,
        given: given as u32,
        salt: fields.between("salt", 0, MAX_INT)?,
    })
}

/// The given signs of a piece, one bit each. Every step can be undone, so two pieces of one game never get the same
/// signs. The salt changes the steps, so two games share pieces only by chance.
fn pattern(given: u32, salt: u64, piece: u64) -> u64 {
    // From the golden ratio, as in Rng. Any odd number would do.
    const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
    let (mask, mut salts, mut x) = ((1 << given) - 1, Rng::new(salt), piece);
    for _ in 0..3 {
        x = x.wrapping_add(salts.word()).wrapping_mul(ODD) & mask;
        x ^= x >> given.div_ceil(2);
    }
    x
}

impl Settings {
    fn patterns(&self) -> u64 {
        1 << self.given
    }

    /// Core-seconds for one row, on average over all beginnings. Some take several times as long, see above.
    fn seconds(&self) -> u64 {
        // Measured with about one sign in seven given. 92 signs: 4.8 s for an energy of 702 and 26 s for 682, 60 rows each.
        // The same merit factor L²/(2E) of 6 took 23 s with 110 signs (40 rows) and 172 s with 128 (72 rows). So the time
        // doubles with about every 7 signs, and grows e-fold when a row of 92 signs has to be quieter by 13. Longer or much
        // quieter rows are only guessed.
        let (length, energy) = (self.length as f64, self.energy as f64);
        let alike = energy * (92.0 / length).powi(2);
        let seconds = 4.8 * ((702.0 - alike) / 13.0).exp() * ((length - 92.0) / 6.6).exp2();
        seconds.clamp(1.0, 1e9) as u64
    }

    /// The first signs of a row for a piece.
    fn first(&self, shard: Option<u64>) -> Result<Vec<i8>> {
        // A piece outside a game, for an order, is the first one.
        let piece = shard.unwrap_or(0);
        if piece >= self.patterns() / SPARE {
            return bad("there is no such piece");
        }
        let bits = pattern(self.given, self.salt, piece);
        let mut signs = vec![1; PLUSES];
        signs.extend((0..self.given).map(|i| if bits >> i & 1 == 1 { -1 } else { 1 }));
        Ok(signs)
    }

    fn right(&self, shard: Option<u64>, answer: &Json) -> Result<Vec<i8>> {
        let first = self.first(shard)?;
        let row = row(self.length, answer)?;
        if row[..first.len()] != first {
            return bad("this row does not begin with the signs given for this piece");
        }
        let energy = energy(&row);
        if energy > self.energy {
            return bad(format!(
                "this row has an energy of {energy}, and at most {} is asked for",
                self.energy
            ));
        }
        Ok(row)
    }
}

/// Plus and minus signs as text.
fn signs(row: &[i8]) -> String {
    row.iter()
        .map(|sign| if *sign > 0 { '+' } else { '−' })
        .collect()
}

impl Family for Starts {
    fn name(&self) -> &'static str {
        "labs-starts"
    }

    fn title(&self) -> &'static str {
        "Quiet pulses from given first signs"
    }

    fn about(&self) -> &'static str {
        "Rows of plus and minus signs whose shifted copies nearly cancel out, as radar and sonar use them to hear echoes \
         clearly. Each piece begins with other signs, so no two people search the same rows. A row counts when its echo \
         is weak enough, which takes a long search and a moment to check. Above 66 signs nobody knows the best row, so \
         every row found is also a try at a better one. It is a search and not a proof: no number of rows shows that a \
         better one does not exist. How long one piece takes is luck: some take ten times as long as others."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Sweep), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        settings(params).map(|_| ())
    }

    fn cut(&self, params: &Json) -> Result<Cut> {
        Ok(Cut {
            size: 1,
            count: settings(params)?.patterns() / SPARE,
        })
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        settings(params)?.right(shard, answer).map(|_| 1)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        let settings = settings(params)?;
        let first = settings.first(shard)?;
        let (mut rng, mut tabu) = (
            Rng::new(seed),
            Tabu::new(Free::new(settings.length, first.len())),
        );
        if let Some(answer) = start {
            tabu.begin(&settings.right(shard, answer)?, &mut rng);
        }
        Ok(Box::new(Hunt {
            energy: settings.energy,
            first,
            rng,
            tabu,
            done: 0,
        }))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        Ok(drawn(&row(settings(params)?.length, answer)?))
    }

    fn example(&self) -> Json {
        // The best row of 48 signs has 140. This one takes a moment.
        object! {"length" => 48_u64, "energy" => 192_u64, "given" => 8_u64, "salt" => 1_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        settings(params).map_or(0, |settings| settings.seconds())
    }

    fn piece(&self) -> &'static str {
        "row"
    }

    fn cause(&self) -> &'static str {
        "Clearer signals"
    }

    fn measure(&self) -> &'static str {
        "quiet rows"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        format!("{score} {}", if score == 1 { "row" } else { "rows" })
    }

    fn describe(&self, params: &Json, shard: Option<u64>) -> String {
        let told = settings(params).and_then(|settings| {
            Ok(format!(
                "Looking for {} plus and minus signs that begin with {} and have an echo energy of at most {}",
                settings.length,
                signs(&settings.first(shard)?),
                settings.energy
            ))
        });
        told.unwrap_or_else(|_| self.title().to_owned())
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "length",
                "Signs in the row",
                LEAST_LENGTH,
                MOST_LENGTH,
                "Above 66 nobody knows the best.",
            ),
            field(
                "energy",
                "Most energy that counts",
                1,
                MOST_LENGTH * MOST_LENGTH / 12,
                "Lower takes much longer. At most the length times itself, divided by 12.",
            ),
            field(
                "given",
                "Signs given for each piece",
                8,
                MOST_GIVEN,
                "Each one more doubles the number of different pieces. A game uses at most one in 64 of them.",
            ),
            field(
                "salt",
                "Which pieces",
                0,
                MAX_INT,
                "Any number. Another number gives other pieces, so that old rows do not count again.",
            ),
        ])
    }
}

struct Hunt {
    energy: u64,
    first: Vec<i8>,
    rng: Rng,
    tabu: Tabu<Free>,
    done: u64,
}

impl Search for Hunt {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work && self.found().is_none() {
            spent += self.tabu.go_on(&self.first, &mut self.rng);
        }
        self.done += spent;
        let best = self.found().map(|row| Found {
            answer: written(row),
            score: 1,
        });
        Progress {
            done: self.done,
            // Every fresh start has the same chance, so nobody can say how much is left.
            total: 0,
            over: best.is_some(),
            best,
        }
    }
}

impl Hunt {
    fn found(&self) -> Option<&[i8]> {
        let (energy, row) = self.tabu.best.as_ref()?;
        (*energy <= self.energy).then_some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(length: u64, energy: u64, given: u64, salt: u64) -> Json {
        object! {"length" => length, "energy" => energy, "given" => given, "salt" => salt}
    }

    fn found(params: &Json, piece: u64) -> Vec<i8> {
        let mut search = Starts.find(params, Some(piece), 1, None).unwrap();
        let last = (0..1_000)
            .map(|_| search.step(100_000))
            .find(|progress| progress.over)
            .expect("a quiet row");
        row(settings(params).unwrap().length, &last.best.unwrap().answer).unwrap()
    }

    #[test]
    fn every_piece_gets_signs_of_its_own() {
        for given in 8..=12 {
            for salt in [0, 1, MAX_INT] {
                let mut all: Vec<u64> = (0..1 << given).map(|i| pattern(given, salt, i)).collect();
                all.sort_unstable();
                assert!(all.into_iter().eq(0..1 << given), "{given} {salt}");
            }
        }
    }

    #[test]
    fn another_salt_shares_pieces_only_by_chance() {
        // Games of 1,024 pieces out of 2^16: 16 shared ones are the average, with a spread of 4.
        let game = |salt| -> std::collections::BTreeSet<u64> {
            (0..1_024).map(|i| pattern(16, salt, i)).collect()
        };
        let first = game(1);
        for salt in 2..40 {
            let shared = game(salt).intersection(&first).count();
            assert!(shared < 16 + 6 * 4, "{salt} {shared}");
        }
    }

    #[test]
    fn of_the_eight_rows_with_one_energy_only_a_row_and_its_mirror_image_can_count() {
        let settings = params(48, 192, 8, 1);
        let row = found(&settings, 0);
        let mut images = Vec::new();
        for all in [false, true] {
            for second in [false, true] {
                for back in [false, true] {
                    let mut image = row.clone();
                    if back {
                        image.reverse();
                    }
                    for (i, sign) in image.iter_mut().enumerate() {
                        if all != (second && i % 2 == 1) {
                            *sign = -*sign;
                        }
                    }
                    assert_eq!(energy(&image), energy(&row));
                    images.push(image);
                }
            }
        }
        let begins = images.iter().filter(|image| image[..2] == [1, 1]).count();
        assert_eq!(begins, 2);
        // The game uses four of 256 patterns, and one of them is this row's.
        let pieces = Starts.cut(&settings).unwrap().count;
        assert_eq!(pieces, 4);
        let counts = |row: &[i8]| {
            (0..pieces)
                .filter(|i| {
                    Starts
                        .check(&settings, Some(*i), &written(row), None)
                        .is_ok()
                })
                .count()
        };
        assert_eq!(counts(&row), 1);
        assert!(images.iter().map(|image| counts(image)).sum::<usize>() <= 2);
    }

    #[test]
    fn a_row_for_another_piece_and_a_louder_row_are_refused() {
        let settings = params(48, 192, 8, 1);
        let row = found(&settings, 2);
        let check = |piece, row: &[i8]| Starts.check(&settings, piece, &written(row), None);
        assert_eq!(check(Some(2), &row).unwrap(), 1);
        for other in [Some(0), Some(1), Some(3), Some(4), Some(u64::MAX), None] {
            assert!(check(other, &row).is_err(), "{other:?}");
        }
        // Every single sign turned: a given one is wrong at once, any other counts only if the row stays quiet.
        for place in 0..48 {
            let mut turned = row.clone();
            turned[place] = -turned[place];
            assert_eq!(
                check(Some(2), &turned).is_ok(),
                place >= 10 && energy(&turned) <= 192,
                "{place}"
            );
        }
        let another_salt = params(48, 192, 8, 2);
        assert!(Starts
            .check(&another_salt, Some(2), &written(&row), None)
            .is_err());
    }

    #[test]
    fn an_energy_that_needs_no_search_is_refused() {
        for length in [30, 32, 67, 92, 240] {
            let loudest = length * length / 12;
            assert!(Starts.admit(&params(length, loudest, 8, 0)).is_ok());
            assert!(Starts.admit(&params(length, loudest + 1, 8, 0)).is_err());
            // The luckiest of many random rows is far from it.
            let mut rng = Rng::new(length);
            let luckiest = (0..5_000)
                .map(|_| {
                    let row: Vec<i8> = (0..length)
                        .map(|_| if rng.below(2) == 0 { 1 } else { -1 })
                        .collect();
                    energy(&row)
                })
                .min()
                .unwrap();
            assert!(luckiest > loudest, "{length}: {luckiest}");
        }
        // And one that is proved impossible.
        assert!(Starts.admit(&params(32, 63, 8, 0)).is_err());
        assert!(Starts.admit(&params(32, 64, 8, 0)).is_ok());
    }

    #[test]
    fn settings_from_strangers_have_bounds() {
        for bad in [
            params(29, 60, 8, 0),
            params(241, 600, 20, 0),
            params(92, 600, 7, 0),
            params(92, 600, 29, 0),
            params(240, 600, 41, 0),
            params(92, 0, 20, 0),
            params(92, 600, 20, MAX_INT + 1),
        ] {
            assert!(Starts.admit(&bad).is_err(), "{bad:?}");
        }
        assert!(Starts
            .find(&params(92, 600, 20, 0), Some(1 << 14), 1, None)
            .is_err());
        assert!(Starts
            .find(&params(92, 600, 20, 0), Some((1 << 14) - 1), 1, None)
            .is_ok());
    }
}
