//! Three unit fractions that add up to 4/n, for one number after another.
//!
//! Settings `{"first": u, "size": s, "numbers": "all" | "hard"}`. Shard `k` holds the units from `u + k * s` on. With
//! "all", unit `n` is the number n itself. With "hard", the units count the numbers that leave 1, 121, 169, 289, 361
//! or 529 when divided by 840. Every other number has a formula that has been known since Louis Mordell, so these are
//! the only ones that can break the claim.
//!
//! An answer has one row `[q, d, k]` for every number. It stands for the fractions 1/x, 1/y and 1/z with
//! `4x = n + q`, where 1/y + 1/z has to be q/(nx). For any divisor D of (nx)², `(nx + D)/q` and `(nx + (nx)²/D)/q` do
//! that whenever both are whole. D is d for k = 0 and n·d for k = 1, and d divides x². The fractions themselves can
//! have seventy digits, a row stays short.

use crate::read::items;
use crate::{choice, field, grouped, Cut, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, row, uint, Fields, MAX_INT};
use popperpad_core::{object, BigInt, Json, Result};

/// What is left over from 840 for the numbers without a known formula.
const HARD: [u64; 6] = [1, 121, 169, 289, 361, 529];
/// A row takes up to 25 bytes, so more could make an answer too long to send.
const MOST_IN_A_SHARD: u64 = 8_000;
/// Small primes to look for in x. The divisors they give nearly always include one that fits.
const PRIMES: [u64; 46] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167, 173, 179, 181, 191, 193,
    197, 199,
];
/// Enough divisors for one x. The next x is as good a place to look as the rest of them.
const MOST_DIVISORS: usize = 1_024;

pub struct Straus;

#[derive(Debug, Clone, Copy)]
struct Settings {
    first: u64,
    size: u64,
    hard: bool,
}

type Row = [u64; 3];

fn settings(params: &Json) -> Result<Settings> {
    let fields = Fields::of(params, &["first", "size", "numbers"], "fraction problem")?;
    let hard = match fields.at("numbers").as_str() {
        Some("all") => false,
        Some("hard") => true,
        _ => return bad("numbers is \"all\" or \"hard\""),
    };
    // 4/1 is more than three unit fractions can reach.
    let first = fields.between("first", if hard { 1 } else { 2 }, MAX_INT - MOST_IN_A_SHARD)?;
    let size = fields.between("size", 1, MOST_IN_A_SHARD)?;
    Ok(Settings { first, size, hard })
}

impl Settings {
    fn shards(&self) -> u64 {
        (MAX_INT - self.first) / self.size
    }

    /// The first unit of a shard.
    fn from(&self, shard: Option<u64>) -> Result<u64> {
        let shard = shard.unwrap_or(0);
        if shard >= self.shards() {
            return bad("there is no such piece");
        }
        Ok(self.first + shard * self.size)
    }

    /// Whether a number is a unit of work. Among the hard numbers only primes are: a composite n = a·p follows from a
    /// smaller one, since 4/p = 1/x + 1/y + 1/z gives 4/n = 1/ax + 1/ay + 1/az.
    fn counts(&self, n: u64) -> bool {
        !self.hard || prime(n)
    }

    fn number(&self, unit: u64) -> u64 {
        if self.hard {
            840 * (unit / 6) + HARD[(unit % 6) as usize]
        } else {
            unit
        }
    }
}

/// Deterministic Miller–Rabin: the first twelve primes as bases decide every number below 3.3·10^24 (Sorenson and
/// Webster, Math. Comp. 86, 2017), and the numbers here are below 2^61.
pub fn prime(n: u64) -> bool {
    const BASES: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    if n < 2 {
        return false;
    }
    if let Some(base) = BASES.iter().find(|b| n % **b == 0) {
        return n == *base;
    }
    let (mut odd, mut twos) = (n - 1, 0);
    while odd % 2 == 0 {
        odd /= 2;
        twos += 1;
    }
    let times = |a: u64, b: u64| (u128::from(a) * u128::from(b) % u128::from(n)) as u64;
    BASES.iter().all(|base| {
        let (mut x, mut e, mut power) = (1, odd, *base);
        while e > 0 {
            if e & 1 == 1 {
                x = times(x, power);
            }
            power = times(power, power);
            e >>= 1;
        }
        if x == 1 || x == n - 1 {
            return true;
        }
        (1..twos).any(|_| {
            x = times(x, x);
            x == n - 1
        })
    })
}

/// Whether a row gives three fractions for n. No product here leaves 128 bits: n and x are below 2^61.
fn holds(n: u64, [q, d, kind]: Row) -> bool {
    if q == 0 || d == 0 || kind > 1 || q > 3 * n || (n + q) % 4 != 0 {
        return false;
    }
    let (x, q) = (u128::from((n + q) / 4), u128::from(q));
    let (n, d) = (u128::from(n), u128::from(d));
    if x * x % d != 0 {
        return false;
    }
    let (rest, nx) = (x * x / d % q, n % q * (x % q) % q);
    if kind == 0 {
        (nx + d) % q == 0 && (nx + n % q * (n % q) % q * rest) % q == 0
    } else {
        (nx + n % q * (d % q)) % q == 0 && (nx + n % q * rest) % q == 0
    }
}

/// Every way to write 4/n with three unit fractions `x <= y <= z` and no denominator above `most`. For small n.
pub fn small(n: u64, most: u64) -> Vec<[u64; 3]> {
    let mut out = Vec::new();
    for x in n / 4 + 1..=3 * n / 4 {
        // What is left is a/b, and 1/y is at least half of it.
        let (a, b) = (4 * x - n, n * x);
        for y in (b / a + 1).max(x)..=(2 * b / a).min(most) {
            let (top, bottom) = (b * y, a * y - b);
            if top % bottom == 0 && (y..=most).contains(&(top / bottom)) {
                out.push([x, y, top / bottom]);
            }
        }
    }
    out
}

/// x, y and z.
fn fractions(n: u64, [q, d, kind]: Row) -> [BigInt; 3] {
    let x = BigInt::from((n + q) / 4);
    let nx = BigInt::from(n) * &x;
    let part = BigInt::from(d) * if kind == 1 { n } else { 1 };
    let other = &nx * &nx / &part;
    [x, (&nx + part) / q, (&nx + other) / q]
}

/// Try every fraction 1/x with `4x = n + q` for one q.
fn look(n: u64, q: u64) -> Option<Row> {
    let x = (n + q) / 4;
    let mut divisors = vec![1_u64];
    let mut rest = x;
    let mut extend = |prime: u64, times: u32| {
        let known = divisors.len();
        let mut power = 1;
        for _ in 0..2 * times {
            if divisors.len() >= MOST_DIVISORS {
                return;
            }
            power = match u64::checked_mul(power, prime) {
                Some(power) if power <= MAX_INT => power,
                _ => return,
            };
            for i in 0..known {
                match divisors[i].checked_mul(power) {
                    Some(d) if d <= MAX_INT => divisors.push(d),
                    _ => {}
                }
            }
        }
    };
    for prime in PRIMES {
        let mut times = 0;
        while rest % prime == 0 {
            rest /= prime;
            times += 1;
        }
        if times > 0 {
            extend(prime, times);
        }
    }
    if rest > 1 {
        extend(rest, 1);
    }
    let (n_left, x_left) = (n % q, x % q);
    // (nx + D) has to be a multiple of q, for D = d and for D = nd.
    let plain = (q - (u128::from(n_left) * u128::from(x_left) % u128::from(q)) as u64) % q;
    let times = |d: u64| (u128::from(n_left) * u128::from(d % q) % u128::from(q)) as u64;
    for d in divisors {
        for (kind, part) in [(1, times(d)), (0, d % q)] {
            if part == plain && holds(n, [q, d, kind]) {
                return Some([q, d, kind]);
            }
        }
    }
    None
}

impl Family for Straus {
    fn name(&self) -> &'static str {
        "erdos-straus"
    }

    fn title(&self) -> &'static str {
        "Three fractions that make 4/n"
    }

    fn about(&self) -> &'static str {
        "In 1948 Paul Erdős and Ernst Straus guessed that 4 divided by any whole number above 1 is three unit fractions \
         added together. It is still open, and has been checked by others up to 10^18. Below that this is practice. Above \
         it, most numbers still follow from smaller ones or from known formulas, and about one in ten of the hard ones is \
         a prime that nobody has checked. No pile of checked numbers can prove the guess. One without an answer would \
         break it."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Sweep), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        settings(params).map(|_| ())
    }

    fn cut(&self, params: &Json) -> Result<Cut> {
        let settings = settings(params)?;
        Ok(Cut {
            size: settings.size,
            count: settings.shards(),
        })
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        let settings = settings(params)?;
        let (from, size) = (settings.from(shard)?, settings.size as usize);
        let mut units = 0;
        for (unit, item) in (from..).zip(items(answer, size..=size)?) {
            let n = settings.number(unit);
            if !settings.counts(n) {
                if !item.is_null() {
                    return bad(format!(
                        "{n} follows from one of its factors, so its row is null"
                    ));
                }
                continue;
            }
            let [q, d, kind] = row::<3>(item)?;
            if !holds(n, [uint(q, MAX_INT)?, uint(d, MAX_INT)?, uint(kind, 1)?]) {
                return bad(format!("the row for {n} does not give 4/{n}"));
            }
            units += 1;
        }
        Ok(units)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        _seed: u64,
        _start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        let settings = settings(params)?;
        Ok(Box::new(Line {
            settings,
            unit: settings.from(shard)?,
            q: 0,
            rows: Vec::new(),
            stuck: false,
        }))
    }

    fn picture(&self, params: &Json, shard: Option<u64>, answer: &Json) -> Result<Json> {
        let settings = settings(params)?;
        let from = settings.from(shard)?;
        let mut lines = Vec::new();
        // Ten lines are enough to see how it goes.
        for (unit, item) in (from..).zip(items(answer, 0..=settings.size as usize)?.iter().take(10))
        {
            let n = settings.number(unit);
            if item.is_null() {
                lines.push(format!("{n} is not prime, so it follows from a factor"));
                continue;
            }
            let [q, d, kind] = row::<3>(item)?;
            let row = [uint(q, MAX_INT)?, uint(d, MAX_INT)?, uint(kind, 1)?];
            lines.push(if holds(n, row) {
                let [x, y, z] = fractions(n, row);
                format!("4/{n} = 1/{x} + 1/{y} + 1/{z}")
            } else {
                format!("4/{n}: this row is wrong")
            });
        }
        Ok(object! {"kind" => "text", "lines" => lines})
    }

    fn example(&self) -> Json {
        object! {"first" => 2_u64, "size" => 100_u64, "numbers" => "all"}
    }

    fn estimate(&self, _params: &Json, _shard: Option<u64>) -> u64 {
        // The largest shard takes about a fiftieth of a second.
        1
    }

    fn piece(&self) -> &'static str {
        "number"
    }

    fn cause(&self) -> &'static str {
        "Open mathematics"
    }

    fn describe(&self, params: &Json, shard: Option<u64>) -> String {
        let range = settings(params).and_then(|s| Ok((s, s.from(shard)?)));
        range.map_or_else(
            |_| self.title().to_owned(),
            |(s, from)| {
                format!(
                    "Looking for three fractions that make 4/n, for every {}n from {} to {}",
                    if s.hard { "hard " } else { "" },
                    grouped(s.number(from)),
                    grouped(s.number(from + s.size - 1))
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "numbers"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        format!("{} numbers", grouped(score))
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "first",
                "First number",
                2,
                MAX_INT - MOST_IN_A_SHARD,
                "With \"hard\", this counts hard numbers: 6 in every 840.",
            ),
            field(
                "size",
                "Numbers in one patch",
                1,
                MOST_IN_A_SHARD,
                "The same as in the reward.",
            ),
            choice(
                "numbers",
                "Which numbers",
                &[
                    ("all", "Every number"),
                    ("hard", "Only those that Mordell's formulas leave"),
                ],
            ),
        ])
    }
}

struct Line {
    settings: Settings,
    unit: u64,
    /// The last q tried for this unit, or 0.
    q: u64,
    /// None for a number that is not a unit.
    rows: Vec<Option<Row>>,
    stuck: bool,
}

impl Search for Line {
    fn step(&mut self, work: u64) -> Progress {
        let size = self.settings.size;
        let mut spent = 0;
        while spent < work && (self.rows.len() as u64) < size && !self.stuck {
            let n = self.settings.number(self.unit);
            if self.q == 0 && !self.settings.counts(n) {
                // A test for primes costs about as much as a thousand plain steps.
                spent += 1_000;
                self.rows.push(None);
                self.unit += 1;
                continue;
            }
            self.q += if self.q == 0 { 4 - n % 4 } else { 4 };
            // Looking up the small primes of one x costs a division each.
            spent += 200;
            if self.q > 3 * n {
                // No row of this form for n. For a number above 1 that would be news.
                self.stuck = true;
            } else if let Some(row) = look(n, self.q) {
                self.rows.push(Some(row));
                self.unit += 1;
                self.q = 0;
            }
        }
        let done = self.rows.len() as u64;
        let best = (done == size).then(|| Found {
            answer: Json::Array(
                self.rows
                    .iter()
                    .map(|r| r.map_or(Json::Null, |r| Json::from(r.to_vec())))
                    .collect(),
            ),
            score: self.rows.iter().filter(|r| r.is_some()).count() as u64,
        });
        Progress {
            done,
            total: size,
            over: self.stuck || best.is_some(),
            best,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::finish;

    fn shard(first: u64, size: u64, numbers: &str) -> Json {
        object! {"first" => first, "size" => size, "numbers" => numbers}
    }

    #[test]
    fn a_row_is_accepted_exactly_when_the_fractions_add_up() {
        // Every row with small numbers, against the sum worked out with large integers.
        let mut right = 0;
        for n in 2..=30 {
            for q in 1..=3 * n + 4 {
                for d in 1..=60 {
                    for kind in 0..=2 {
                        let row = [q, d, kind];
                        let whole = (n + q) % 4 == 0 && q <= 3 * n && kind < 2 && {
                            let nx = n * (n + q) / 4;
                            let part = if kind == 1 { n * d } else { d };
                            let x = (n + q) / 4;
                            x * x % d == 0 && (nx + part) % q == 0 && (nx + nx * nx / part) % q == 0
                        };
                        assert_eq!(holds(n, row), whole, "{n} {row:?}");
                        if whole {
                            let [x, y, z] = fractions(n, row);
                            assert_eq!(
                                BigInt::from(4) * &x * &y * &z,
                                (&y * &z + &x * &z + &x * &y) * n
                            );
                            right += 1;
                        }
                    }
                }
            }
        }
        assert!(right > 200, "{right}");
    }

    #[test]
    fn every_number_up_to_thirty_thousand_and_the_first_hard_ones_have_an_answer() {
        for (first, numbers) in [(2, "all"), (1, "hard")] {
            for piece in 0..4 {
                let params = shard(first, 8_000, numbers);
                let mut search = Straus.find(&params, Some(piece), 0, None).unwrap();
                assert!(search.step(u64::MAX).best.is_some(), "{numbers} {piece}");
            }
        }
    }

    #[test]
    fn it_works_beyond_ten_to_the_eighteen() {
        let params = shard(MAX_INT - 100_000, 1_000, "hard");
        let found = finish(&Straus, &params, Some(3)).unwrap();
        // Only the primes count, about one in ten of these numbers.
        assert!((50..250).contains(&found.score), "{}", found.score);
        assert_eq!(
            Straus.check(&params, Some(3), &found.answer, None).unwrap(),
            found.score
        );
        let last = settings(&params).unwrap().number(MAX_INT);
        assert!(last > 1_000_000_000_000_000_000 && u128::from(last).pow(2) < 1 << 122);
    }

    #[test]
    fn the_other_numbers_have_a_formula() {
        // For each class of numbers modulo 840 except the hard ones, one formula with fixed shape has to work every
        // time. Seen from here: a small q always does.
        let easy = (2..200_000).filter(|n| !HARD.contains(&(n % 840)));
        for n in easy {
            let first = 4 - n % 4;
            assert!((0..8).any(|i| look(n, first + 4 * i).is_some()), "{n}");
        }
    }

    #[test]
    fn the_test_for_primes_agrees_with_dividing() {
        for n in 0..20_000 {
            let by_hand = n > 1 && (2..n).take_while(|d| d * d <= n).all(|d| n % d > 0);
            assert_eq!(prime(n), by_hand, "{n}");
        }
        // Strong pseudoprimes to the first bases, and primes near the top.
        for n in [
            2_047,
            3_215_031_751,
            341_550_071_728_321,
            3_825_123_056_546_413_051,
        ] {
            assert!(!prime(n), "{n}");
        }
        assert!(prime((1 << 61) - 1));
        assert!(!prime((1 << 61) + 1));
    }

    #[test]
    fn a_hard_number_that_is_not_prime_has_no_row_and_a_prime_needs_one() {
        let params = shard(1, 200, "hard");
        let found = finish(&Straus, &params, Some(0)).unwrap();
        let Json::Array(rows) = &found.answer else {
            unreachable!()
        };
        let s = settings(&params).unwrap();
        let primes = (1..201).filter(|unit| prime(s.number(*unit))).count() as u64;
        assert_eq!(found.score, primes);
        let at = |want: bool| {
            (1..201)
                .position(|unit| prime(s.number(unit)) == want)
                .unwrap()
        };
        let mut skipped = rows.clone();
        skipped[at(true)] = Json::Null;
        assert!(Straus
            .check(&params, Some(0), &Json::Array(skipped), None)
            .is_err());
        let mut filled = rows.clone();
        filled[at(false)] = rows[at(true)].clone();
        assert!(Straus
            .check(&params, Some(0), &Json::Array(filled), None)
            .is_err());
    }

    #[test]
    fn a_skipped_or_borrowed_number_is_refused() {
        let params = shard(2, 50, "all");
        let mut rows = finish(&Straus, &params, Some(1)).unwrap().answer;
        let check = |rows: &Json, piece| Straus.check(&params, Some(piece), rows, None);
        assert_eq!(check(&rows, 1).unwrap(), 50);
        assert!(check(&rows, 2).is_err());
        let Json::Array(list) = &mut rows else {
            unreachable!()
        };
        list[7] = list[8].clone();
        assert!(check(&rows, 1).is_err());
        let Json::Array(list) = &mut rows else {
            unreachable!()
        };
        list.pop();
        assert!(check(&rows, 1).is_err());
    }
}
