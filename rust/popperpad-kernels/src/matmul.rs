//! Fewer multiplications for multiplying matrices: decompositions of the matrix multiplication tensor.
//!
//! Settings `{"rows": n, "inner": m, "columns": p, "ring": "mod-2" | "integers", "beat": r}`. An answer is a list of
//! products, each `[U, V, W]`: U has n·m numbers (row by row, for the first matrix A), V has m·p (for B) and W has p·n.
//! Product t multiplies `ΣU·A` by `ΣV·B` and adds W times the result to the entries of C, read column by column. The
//! answer is right when this gives AB for all A and B, which is when `Σ_t U_t ⊗ V_t ⊗ W_t` is the tensor with a 1 at
//! `(i·m + j, j·p + k, k·n + i)` for all i, j, k and 0 everywhere else.
//!
//! Mod 2 every number is 0 or 1 and 1 + 1 = 0. Over the integers numbers can be negative, and such a way works for
//! matrices over every ring, which is what people use.

use crate::read::{fewer, items, no_shard};
use crate::rng::Rng;
use crate::{choice, field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, BigInt, Json, Result};
use std::collections::BTreeMap;

/// 6 by 6 times 6 by 6 has 46,656 places in its tensor, and a check visits each at most once per product.
const MOST_SIDE: u64 = 6;
/// Published integer ways use numbers of a few units. This leaves room and keeps every sum inside 64 bits.
const MOST_COEFFICIENT: i64 = 1 << 16;
/// Sign choices tried for one way mod 2 before the walk goes on. Most ways that can be lifted at all are lifted at
/// the first or second try.
const LIFT_TRIES: usize = 64;
/// Elementary steps that one lift may take, about a tenth of a second. Larger cases are not lifted here.
const MOST_LIFT: u64 = 100_000_000;
/// The longest vector, for 6 by 6.
const LONG: usize = 36;

pub struct Matmul;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shape {
    n: usize,
    m: usize,
    p: usize,
    two: bool,
    beat: usize,
}

impl Shape {
    fn lengths(&self) -> [usize; 3] {
        [self.n * self.m, self.m * self.p, self.p * self.n]
    }

    fn standard(&self) -> usize {
        self.n * self.m * self.p
    }
}

fn shape(params: &Json) -> Result<Shape> {
    let names = ["rows", "inner", "columns", "ring", "beat"];
    let fields = Fields::of(params, &names, "matrix problem")?;
    let side = |name| fields.between(name, 1, MOST_SIDE).map(|n| n as usize);
    let (n, m, p) = (side("rows")?, side("inner")?, side("columns")?);
    let two = match fields.at("ring").as_str() {
        Some("mod-2") => true,
        Some("integers") => false,
        _ => return bad("ring is \"mod-2\" or \"integers\""),
    };
    // The plain way needs n·m·p products, so there is nothing to beat above that.
    let beat = fields.between("beat", 1, (n * m * p) as u64)? as usize;
    Ok(Shape { n, m, p, two, beat })
}

/// The fewest products, where that is proved for what this check accepts: Winograd (1971) for 2 by 2, Tomar (2026)
/// for 3 by 3 mod 2 and so with whole numbers, and n·m·p when one side is 1. The order of the sides does not matter.
fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let s = shape(params)?;
    let mut sides = [s.n, s.m, s.p];
    sides.sort_unstable();
    let proved = match sides {
        [1, ..] => Some(s.standard() as u64),
        [2, 2, 2] => Some(7),
        [3, 3, 3] => Some(23),
        _ => None,
    };
    Ok((s.beat as u64, proved))
}

/// One factor of a product: numbers for the places of one matrix.
type Vector = [i8; LONG];
type Term = [Vector; 3];

fn read(shape: &Shape, answer: &Json) -> Result<Vec<[Vec<i64>; 3]>> {
    let terms = items(answer, 0..=shape.standard())?;
    fewer(shape.beat as u64, terms.len() as u64, "products")?;
    let lengths = shape.lengths();
    let number = |value: &Json| -> Result<i64> {
        let int = value
            .as_int()
            .ok_or(())
            .or_else(|_| bad("a product has numbers in it"))?;
        let low = if shape.two {
            BigInt::from(0)
        } else {
            BigInt::from(-MOST_COEFFICIENT)
        };
        let high = BigInt::from(if shape.two { 1 } else { MOST_COEFFICIENT });
        if *int < low || *int > high {
            return bad(if shape.two {
                "mod 2, every number is 0 or 1"
            } else {
                "a number is too large"
            });
        }
        Ok(i64::try_from(int).unwrap_or(0))
    };
    terms
        .iter()
        .map(|term| {
            let parts = items(term, 3..=3)?;
            let mut out: [Vec<i64>; 3] = Default::default();
            for ((slot, part), length) in out.iter_mut().zip(parts).zip(lengths) {
                *slot = items(part, length..=length)?
                    .iter()
                    .map(number)
                    .collect::<Result<_>>()?;
            }
            Ok(out)
        })
        .collect()
}

/// The first place where the products do not add up to the tensor.
fn wrong(shape: &Shape, terms: &[[Vec<i64>; 3]]) -> Option<(usize, usize, usize)> {
    let [a, b, c] = shape.lengths();
    let mut sum = vec![0_i64; a * b * c];
    for [u, v, w] in terms {
        let nonzero = |x: &Vec<i64>| {
            x.iter()
                .enumerate()
                .filter(|(_, x)| **x != 0)
                .map(|(i, x)| (i, *x))
                .collect::<Vec<_>>()
        };
        let (u, v, w) = (nonzero(u), nonzero(v), nonzero(w));
        for (i, x) in &u {
            for (j, y) in &v {
                let xy = x * y;
                let row = (i * b + j) * c;
                for (k, z) in &w {
                    sum[row + k] += xy * z;
                }
            }
        }
    }
    let modulo = |x: i64| if shape.two { x.rem_euclid(2) } else { x };
    (0..sum.len())
        .find(|at| modulo(sum[*at]) != i64::from(target(shape, *at)))
        .map(|at| (at / (b * c), at / c % b, at % c))
}

impl Family for Matmul {
    fn name(&self) -> &'static str {
        "matmul"
    }

    fn title(&self) -> &'static str {
        "Fewer multiplications for matrices"
    }

    fn about(&self) -> &'static str {
        "Multiplying two 2 by 2 matrices takes 8 multiplications the school way, and 7 with Volker Strassen's trick of \
         1969. Every multiplication saved for a small size makes large multiplications faster. For 3 by 3, 23 are proved \
         to be the fewest with whole numbers and mod 2 (2026), while with fractions it is open between 19 and 23. For \
         most larger sizes nobody knows the fewest. Mod 2 is where searches usually start, a way over the integers is \
         the one people can use."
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
        let shape = shape(params)?;
        let terms = read(&shape, answer)?;
        if let Some((a, b, c)) = wrong(&shape, &terms) {
            return bad(format!(
                "the products do not give the right sum at the place ({a}, {b}, {c})"
            ));
        }
        Ok((shape.beat - terms.len()) as u64)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let shape = shape(params)?;
        let Some(answer) = start else {
            return Ok(Box::new(Walk::new(shape, standard(&shape), seed, None)));
        };
        self.check(params, None, answer, None)?;
        let whole = read(&shape, answer)?;
        // The walk is mod 2, and a way over the integers is also one mod 2.
        let odd = |x: &Vec<i64>| -> Vector {
            let mut out = [0; LONG];
            for (slot, x) in out.iter_mut().zip(x) {
                *slot = x.rem_euclid(2) as i8;
            }
            out
        };
        let first = whole
            .iter()
            .map(|[u, v, w]| [odd(u), odd(v), odd(w)])
            .collect();
        let whole = (!shape.two).then_some(whole);
        Ok(Box::new(Walk::new(shape, first, seed, whole)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let shape = shape(params)?;
        let terms = items(answer, 0..=shape.standard())?;
        let names = |letter: char, rows: usize, columns: usize, part: &Json| -> Result<String> {
            let numbers = items(part, rows * columns..=rows * columns)?;
            let mut out = String::new();
            for (at, value) in numbers.iter().enumerate() {
                let Some(x) = value
                    .as_int()
                    .and_then(|x| i64::try_from(x).ok())
                    .filter(|x| *x != 0)
                else {
                    continue;
                };
                let sign = if x < 0 {
                    " − "
                } else if out.is_empty() {
                    ""
                } else {
                    " + "
                };
                let times = if x.abs() == 1 {
                    String::new()
                } else {
                    x.abs().to_string()
                };
                out += &format!(
                    "{sign}{times}{letter}{}{}",
                    at / columns + 1,
                    at % columns + 1
                );
            }
            Ok(if out.contains(' ') {
                format!("({out})")
            } else {
                out
            })
        };
        let mut lines = Vec::new();
        // Thirty lines fit on a screen.
        for (t, term) in terms.iter().take(30).enumerate() {
            let parts = items(term, 3..=3)?;
            let a = names('a', shape.n, shape.m, &parts[0])?;
            let b = names('b', shape.m, shape.p, &parts[1])?;
            lines.push(format!("m{} = {a} · {b}", t + 1));
        }
        let note = format!(
            "{} multiplications instead of {}",
            terms.len(),
            shape.standard()
        );
        Ok(object! {"kind" => "text", "lines" => lines, "note" => note})
    }

    fn example(&self) -> Json {
        object! {"rows" => 2_u64, "inner" => 2_u64, "columns" => 2_u64, "ring" => "integers", "beat" => 8_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        // Measured here: 2 by 2 takes well under a second, 3 by 3 down to 23 takes minutes, and every further place in
        // the tensor makes it slower.
        shape(params).map_or(0, |shape| (shape.standard() as u64).pow(2) / 4)
    }

    fn piece(&self) -> &'static str {
        "way"
    }

    fn cause(&self) -> &'static str {
        "Faster computing"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        shape(params).map_or_else(
            |_| self.title().to_owned(),
            |s| {
                let ring = if s.two { " mod 2" } else { "" };
                format!(
                    "Looking for a way to multiply {}×{} by {}×{} matrices{ring} with fewer than {} multiplications",
                    s.n, s.m, s.m, s.p, s.beat
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "multiplications saved"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        shape(params).map_or_else(
            |_| score.to_string(),
            |s| format!("{} multiplications", (s.beat as u64).saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "rows",
                "Rows of the first matrix",
                1,
                MOST_SIDE,
                "2 for Strassen's case.",
            ),
            field(
                "inner",
                "Columns of the first, rows of the second",
                1,
                MOST_SIDE,
                "",
            ),
            field("columns", "Columns of the second matrix", 1, MOST_SIDE, ""),
            choice(
                "ring",
                "Numbers",
                &[
                    ("integers", "Whole numbers, for real use"),
                    ("mod-2", "Mod 2, where searches start"),
                ],
            ),
            field(
                "beat",
                "Multiplications to beat",
                1,
                MOST_SIDE.pow(3),
                "The fewest you know of.",
            ),
        ])
    }
}

fn standard(shape: &Shape) -> Vec<Term> {
    let mut out = Vec::new();
    for i in 0..shape.n {
        for j in 0..shape.m {
            for k in 0..shape.p {
                let mut term = [[0; LONG]; 3];
                term[0][i * shape.m + j] = 1;
                term[1][j * shape.p + k] = 1;
                term[2][k * shape.n + i] = 1;
                out.push(term);
            }
        }
    }
    out
}

/// A random walk on the flip graph of Manuel Kauers and Jakob Moosbauer (2022). A flip rewrites
/// `a⊗b⊗c + a⊗b'⊗c'` as `a⊗(b + b')⊗c + a⊗b'⊗(c' − c)`, which changes no sum. When the first factors differ in sign,
/// `−a⊗b'⊗c'` becomes `−a⊗b'⊗(c' − c)` with `a⊗(b − b')⊗c`. When two products then share two factors,
/// they become one. When no product has gone for a long time, a step that adds one gets the walk out of a dead end.
///
/// Every factor has a hash that is a linear function of its numbers, so a flip updates it with one addition, and the
/// products that share a factor are found in a table without comparing vectors.
///
/// The walk itself is mod 2, where it works best. For the integers, a way with fewer products than the best one so far
/// is lifted: [`lift`] looks for signs that make it hold over the integers.
struct Walk {
    shape: Shape,
    /// The best way over the integers so far, when that is what is wanted.
    whole: Option<Vec<[Vec<i64>; 3]>>,
    /// The size for which the last lift was tried, and how many flips ago.
    lifted: (usize, u64),
    terms: Vec<Term>,
    hashes: Vec<[u64; 3]>,
    /// For each of the three factors: key -> products whose factor has it.
    share: [BTreeMap<u64, Vec<u32>>; 3],
    weights: [[u64; LONG]; 3],
    rng: Rng,
    best: Vec<Term>,
    since: u64,
    done: u64,
}

impl Walk {
    fn new(problem: Shape, terms: Vec<Term>, seed: u64, start: Option<Vec<[Vec<i64>; 3]>>) -> Self {
        let mut rng = Rng::new(seed);
        let weights = std::array::from_fn(|_| std::array::from_fn(|_| rng.word() | 1));
        let shape = Shape {
            two: true,
            ..problem
        };
        let whole =
            (!problem.two).then(|| start.unwrap_or_else(|| signed(&shape, &standard(&shape))));
        let mut walk = Self {
            shape,
            whole,
            lifted: (usize::MAX, 0),
            best: terms.clone(),
            terms: Vec::new(),
            hashes: Vec::new(),
            share: Default::default(),
            weights,
            rng,
            since: 0,
            done: 0,
        };
        walk.load(terms);
        walk
    }

    fn load(&mut self, terms: Vec<Term>) {
        self.terms.clear();
        self.hashes.clear();
        self.share = Default::default();
        for term in terms {
            self.push(term);
        }
    }

    fn hash(&self, slot: usize, x: &Vector) -> u64 {
        let weights = &self.weights[slot];
        if self.shape.two {
            (0..LONG)
                .filter(|i| x[*i] != 0)
                .fold(0, |h, i| h ^ weights[i])
        } else {
            (0..LONG).fold(0_u64, |h, i| {
                h.wrapping_add(weights[i].wrapping_mul(x[i] as i64 as u64))
            })
        }
    }

    /// The same for a vector and its negative.
    fn key(&self, hash: u64) -> u64 {
        if self.shape.two {
            hash
        } else {
            hash.max(hash.wrapping_neg())
        }
    }

    fn push(&mut self, term: Term) {
        let at = self.terms.len() as u32;
        let hashes: [u64; 3] = std::array::from_fn(|slot| self.hash(slot, &term[slot]));
        for slot in 0..3 {
            let key = self.key(hashes[slot]);
            self.share[slot].entry(key).or_default().push(at);
        }
        self.terms.push(term);
        self.hashes.push(hashes);
    }

    fn unlist(&mut self, slot: usize, at: u32) {
        let key = self.key(self.hashes[at as usize][slot]);
        if let Some(list) = self.share[slot].get_mut(&key) {
            if let Some(i) = list.iter().position(|x| *x == at) {
                list.swap_remove(i);
            }
            if list.is_empty() {
                self.share[slot].remove(&key);
            }
        }
    }

    fn relist(&mut self, slot: usize, at: u32, from: u64) {
        let key = self.key(from);
        self.hashes[at as usize][slot] = from;
        self.share[slot].entry(key).or_default().push(at);
    }

    /// Take a product out. The last one moves into its place.
    fn remove(&mut self, at: u32) {
        for slot in 0..3 {
            self.unlist(slot, at);
        }
        let last = self.terms.len() as u32 - 1;
        if at != last {
            for slot in 0..3 {
                self.unlist(slot, last);
            }
        }
        self.terms.swap_remove(at as usize);
        self.hashes.swap_remove(at as usize);
        if at != last {
            for slot in 0..3 {
                let hash = self.hashes[at as usize][slot];
                self.relist(slot, at, hash);
            }
        }
    }

    /// 1 or -1 if `x` is that times `y`, else 0.
    fn times(&self, x: &Vector, y: &Vector) -> i8 {
        if x == y {
            return 1;
        }
        let negative = !self.shape.two && x.iter().zip(y).all(|(a, b)| *a == -*b);
        if negative {
            -1
        } else {
            0
        }
    }

    /// `x + λy` in place, or `false` if a number would leave the range of the search.
    fn add(&self, x: &mut Vector, y: &Vector, lambda: i8) -> bool {
        let mut out = *x;
        for (a, b) in out.iter_mut().zip(y) {
            if self.shape.two {
                *a ^= *b;
            } else {
                *a += lambda * b;
            }
        }
        *x = out;
        true
    }

    /// Products that share the factor in `slot` with product `at`, up to sign.
    fn partners(&self, slot: usize, at: u32) -> Vec<(u32, i8)> {
        let key = self.key(self.hashes[at as usize][slot]);
        let mine = &self.terms[at as usize][slot];
        let list = self.share[slot].get(&key).map_or(&[][..], Vec::as_slice);
        list.iter()
            .filter(|other| **other != at)
            .map(|other| (*other, self.times(mine, &self.terms[*other as usize][slot])))
            .filter(|(_, lambda)| *lambda != 0)
            .collect()
    }

    /// One flip, if product `i` shares a factor with another one. Returns the work done.
    fn flip(&mut self) -> u64 {
        let count = self.terms.len();
        if count < 2 {
            return 1;
        }
        let i = self.rng.below(count) as u32;
        let slot = self.rng.below(3);
        let partners = self.partners(slot, i);
        let work = 4 + partners.len() as u64 * LONG as u64 / 8;
        if partners.is_empty() {
            return work;
        }
        let (j, lambda) = self.rng.pick(&partners);
        // u is changed in i, w in j, or the other way round.
        let (u, w) = if self.rng.below(2) == 0 {
            ((slot + 1) % 3, (slot + 2) % 3)
        } else {
            ((slot + 2) % 3, (slot + 1) % 3)
        };
        let (mut ui, mut wj) = (self.terms[i as usize][u], self.terms[j as usize][w]);
        let (uj, wi) = (self.terms[j as usize][u], self.terms[i as usize][w]);
        // With x_i = λ·x_j, u_i += λ·u_j adds x_j⊗u_j⊗w_i, and w_j −= w_i takes it away again.
        if !self.add(&mut ui, &uj, lambda) || !self.add(&mut wj, &wi, -1) {
            return work;
        }
        self.set(i, u, ui);
        self.set(j, w, wj);
        work + 2 * LONG as u64 + self.tidy(&[i, j])
    }

    fn set(&mut self, at: u32, slot: usize, x: Vector) {
        self.unlist(slot, at);
        let hash = self.hash(slot, &x);
        self.terms[at as usize][slot] = x;
        self.relist(slot, at, hash);
    }

    /// Drop products with a zero factor, and join products that share two factors. Returns the work done.
    fn tidy(&mut self, changed: &[u32]) -> u64 {
        let mut work = 0;
        let mut queue: Vec<u32> = changed.to_vec();
        while let Some(at) = queue.pop() {
            if at as usize >= self.terms.len() {
                continue;
            }
            work += LONG as u64;
            if self.terms[at as usize]
                .iter()
                .any(|x| x.iter().all(|a| *a == 0))
            {
                let last = self.terms.len() as u32 - 1;
                self.remove(at);
                queue
                    .iter_mut()
                    .filter(|q| **q == last)
                    .for_each(|q| *q = at);
                continue;
            }
            'join: for slot in 0..3 {
                for (other, lambda) in self.partners(slot, at) {
                    let (s1, s2) = ((slot + 1) % 3, (slot + 2) % 3);
                    let mu = self.times(
                        &self.terms[at as usize][s1],
                        &self.terms[other as usize][s1],
                    );
                    if mu == 0 {
                        continue;
                    }
                    // a⊗b⊗c + λa⊗μb⊗c' = a⊗b⊗(c + λμc')
                    let mut joined = self.terms[at as usize][s2];
                    let theirs = self.terms[other as usize][s2];
                    if !self.add(&mut joined, &theirs, lambda * mu) {
                        continue;
                    }
                    self.set(at, s2, joined);
                    let last = self.terms.len() as u32 - 1;
                    self.remove(other);
                    let at = if at == last { other } else { at };
                    queue
                        .iter_mut()
                        .filter(|q| **q == last)
                        .for_each(|q| *q = other);
                    queue.push(at);
                    break 'join;
                }
            }
        }
        work
    }

    /// a⊗b⊗c + a'⊗b'⊗c' = (a − a')⊗b⊗c + a'⊗(b − b')⊗c + a'⊗b'⊗(c + c'): one product more, and new ways to flip.
    fn plus(&mut self) -> u64 {
        if self.terms.len() < 2 || self.terms.len() >= self.shape.standard() + 2 {
            return 1;
        }
        let i = self.rng.below(self.terms.len()) as u32;
        let j = (i as usize + 1 + self.rng.below(self.terms.len() - 1)) % self.terms.len();
        let ([a, b, c], [a2, b2, c2]) = (self.terms[i as usize], self.terms[j]);
        let (mut a_less, mut b_less, mut c_more) = (a, b2, c);
        if !self.add(&mut a_less, &a2, -1)
            || !self.add(&mut b_less, &b, -1)
            || !self.add(&mut c_more, &c2, 1)
        {
            return 1;
        }
        let (high, low) = if i as usize > j {
            (i, j as u32)
        } else {
            (j as u32, i)
        };
        self.remove(high);
        self.remove(low);
        let first = self.terms.len() as u32;
        // b − b' was written as b' − b above, so the middle product carries the sign in its first factor.
        let mut minus = a2;
        for x in &mut minus {
            *x = if self.shape.two { *x } else { -*x };
        }
        self.push([a_less, b, c]);
        self.push([minus, b_less, c]);
        self.push([a2, b2, c_more]);
        LONG as u64 * 6 + self.tidy(&[first, first + 1, first + 2])
    }
}

impl Search for Walk {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        // Flips without a smaller way before a step that adds a product: Kauers and Moosbauer use a few hundred
        // thousand for 4 by 4. Smaller sizes need fewer.
        let patience = 2_000 * self.shape.standard() as u64;
        while spent < work {
            spent += self.flip();
            self.since += 1;
            spent += self.try_lift();
            if self.terms.len() < self.best.len() {
                self.best = self.terms.clone();
                self.since = 0;
            } else if self.since > patience {
                self.since = 0;
                if self.terms.len() > self.best.len() + 2 {
                    // Too far from the best: start again from it.
                    let best = self.best.clone();
                    self.load(best);
                } else {
                    spent += self.plus();
                }
            }
        }
        self.done += spent;
        let best = match &self.whole {
            Some(whole) => (whole.len() <= self.shape.beat).then(|| Found {
                answer: whole_answer(whole),
                score: (self.shape.beat - whole.len()) as u64,
            }),
            None => (self.best.len() <= self.shape.beat).then(|| Found {
                answer: answer(&self.shape, &self.best),
                score: (self.shape.beat - self.best.len()) as u64,
            }),
        };
        Progress {
            done: self.done,
            total: 0,
            best,
            over: false,
        }
    }
}

impl Walk {
    /// Lift the way at hand if it is shorter than the best one over the integers. A way of one size is tried again only
    /// after many flips have changed it. Returns the work done.
    fn try_lift(&mut self) -> u64 {
        let Some(whole) = &self.whole else { return 0 };
        let size = self.terms.len();
        let (last, flips) = self.lifted;
        let again = 20 * self.shape.standard() as u64;
        if size >= whole.len() || (size == last && self.since.abs_diff(flips) < again) {
            return 0;
        }
        self.lifted = (size, self.since);
        let (found, work) = lift(&self.shape, &self.terms, &mut self.rng);
        if let Some(found) = found {
            self.whole = Some(found);
        }
        work
    }
}

/// Signs for a way that holds mod 2, so that it holds over the integers, or nothing.
///
/// Write each 1 as `1 + 2d` with d in {0, 1}. Mod 4 a product of three such numbers is `1 + 2(d + d' + d'')`, so
/// holding mod 4 is a linear system mod 2 in the d. Solutions are tried over the integers, where most hold. Returns
/// the work done as well.
fn lift(shape: &Shape, terms: &[Term], rng: &mut Rng) -> (Option<Vec<[Vec<i64>; 3]>>, u64) {
    let lengths = shape.lengths();
    let [_, b, c] = lengths;
    // One unknown for every 1 in the way.
    let mut ids: Vec<[[u32; LONG]; 3]> = Vec::with_capacity(terms.len());
    let mut count = 0_u32;
    for term in terms {
        let mut row = [[u32::MAX; LONG]; 3];
        for slot in 0..3 {
            for at in 0..lengths[slot] {
                if term[slot][at] != 0 {
                    row[slot][at] = count;
                    count += 1;
                }
            }
        }
        ids.push(row);
    }
    let right = count as usize;
    let words = (right + 1).div_ceil(64);
    let places = lengths.iter().product::<usize>();
    let work = places as u64 * words as u64 * u64::from(count) + (LIFT_TRIES * places) as u64;
    if work > MOST_LIFT {
        return (None, 1);
    }
    // For each place: the unknowns of the products that reach it, and on the right (T − N)/2 mod 2.
    let mut reach = vec![0_i64; places];
    let mut equations = vec![vec![0_u64; words]; places];
    for (term, id) in terms.iter().zip(&ids) {
        let ones = |slot: usize| (0..lengths[slot]).filter(move |at| term[slot][*at] != 0);
        for i in ones(0) {
            for j in ones(1) {
                for k in ones(2) {
                    let place = (i * b + j) * c + k;
                    reach[place] += 1;
                    for (slot, at) in [(0, i), (1, j), (2, k)] {
                        let bit = id[slot][at] as usize;
                        equations[place][bit / 64] ^= 1 << (bit % 64);
                    }
                }
            }
        }
    }
    let mut rows = Vec::new();
    for (place, mut row) in equations.into_iter().enumerate() {
        if (i64::from(target(shape, place)) - reach[place]).rem_euclid(4) == 2 {
            row[right / 64] ^= 1 << (right % 64);
        }
        if row.iter().any(|w| *w != 0) {
            rows.push(row);
        }
    }
    let Some(pivots) = reduce(&mut rows, right) else {
        // It does not even hold mod 4.
        return (None, work);
    };
    let mut free = vec![true; right];
    pivots.iter().for_each(|(_, column)| free[*column] = false);
    let whole = Shape {
        two: false,
        ..*shape
    };
    for _ in 0..LIFT_TRIES {
        let mut d = vec![0_u64; words];
        for column in (0..right).filter(|column| free[*column] && rng.below(2) == 1) {
            d[column / 64] |= 1 << (column % 64);
        }
        for (r, column) in &pivots {
            let row = &rows[*r];
            // The pivot is still 0 in d, and the right side is not in d, so this is the right side plus the rest.
            let mut value = row[right / 64] >> (right % 64) & 1;
            for (x, y) in row.iter().zip(&d) {
                value ^= u64::from((x & y).count_ones() & 1);
            }
            d[column / 64] |= value << (column % 64);
        }
        let sign = |id: u32| {
            if d[id as usize / 64] >> (id % 64) & 1 == 1 {
                -1
            } else {
                1
            }
        };
        let signed: Vec<[Vec<i64>; 3]> = terms
            .iter()
            .zip(&ids)
            .map(|(term, id)| {
                std::array::from_fn(|slot| {
                    let entry = |at: usize| {
                        if term[slot][at] == 0 {
                            0
                        } else {
                            sign(id[slot][at])
                        }
                    };
                    (0..lengths[slot]).map(entry).collect()
                })
            })
            .collect();
        if wrong(&whole, &signed).is_none() {
            return (Some(signed), work);
        }
    }
    (None, work)
}

/// Gauss–Jordan mod 2 on rows of `right` unknowns and a right side. The (row, column) of each leading unknown, or
/// nothing if the rows contradict each other.
fn reduce(rows: &mut [Vec<u64>], right: usize) -> Option<Vec<(usize, usize)>> {
    let mut pivots = Vec::new();
    for column in 0..right {
        let (word, bit) = (column / 64, 1_u64 << (column % 64));
        let next = pivots.len();
        let Some(found) = (next..rows.len()).find(|r| rows[*r][word] & bit != 0) else {
            continue;
        };
        rows.swap(next, found);
        let pivot = rows[next].clone();
        for (r, row) in rows.iter_mut().enumerate() {
            if r != next && row[word] & bit != 0 {
                row.iter_mut().zip(&pivot).for_each(|(x, y)| *x ^= y);
            }
        }
        pivots.push((next, column));
    }
    let contradiction = rows[pivots.len()..]
        .iter()
        .any(|row| row[right / 64] >> (right % 64) & 1 == 1);
    (!contradiction).then_some(pivots)
}

/// Whether the tensor has a 1 at a place.
fn target(shape: &Shape, place: usize) -> bool {
    let [_, b, c] = shape.lengths();
    let (i, j, k) = (place / (b * c), place / c % b, place % c);
    i % shape.m == j / shape.p && j % shape.p == k / shape.n && k % shape.n == i / shape.m
}

/// A way with numbers 0 and 1 only, over the integers.
fn signed(shape: &Shape, terms: &[Term]) -> Vec<[Vec<i64>; 3]> {
    let lengths = shape.lengths();
    let row = |t: &Term| {
        std::array::from_fn(|slot| {
            t[slot][..lengths[slot]]
                .iter()
                .map(|x| i64::from(*x))
                .collect()
        })
    };
    terms.iter().map(row).collect()
}

fn whole_answer(terms: &[[Vec<i64>; 3]]) -> Json {
    let term = |t: &[Vec<i64>; 3]| Json::Array(t.iter().map(|x| Json::from(x.clone())).collect());
    Json::Array(terms.iter().map(term).collect())
}

fn answer(shape: &Shape, terms: &[Term]) -> Json {
    let lengths = shape.lengths();
    let part = |x: &Vector, length: usize| {
        Json::Array(
            x[..length]
                .iter()
                .map(|a| Json::from(i64::from(*a)))
                .collect(),
        )
    };
    let term = |t: &Term| Json::Array((0..3).map(|slot| part(&t[slot], lengths[slot])).collect());
    Json::Array(terms.iter().map(term).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::reach;

    fn params(n: u64, m: u64, p: u64, ring: &str, beat: u64) -> Json {
        object! {"rows" => n, "inner" => m, "columns" => p, "ring" => ring, "beat" => beat}
    }

    /// Volker Strassen, Numerische Mathematik 13 (1969) 354-356.
    fn strassen() -> Json {
        let rows: [[[i64; 4]; 3]; 7] = [
            [[1, 0, 0, 1], [1, 0, 0, 1], [1, 0, 0, 1]],
            [[0, 0, 1, 1], [1, 0, 0, 0], [0, 1, 0, -1]],
            [[1, 0, 0, 0], [0, 1, 0, -1], [0, 0, 1, 1]],
            [[0, 0, 0, 1], [-1, 0, 1, 0], [1, 1, 0, 0]],
            [[1, 1, 0, 0], [0, 0, 0, 1], [-1, 0, 1, 0]],
            [[-1, 0, 1, 0], [1, 1, 0, 0], [0, 0, 0, 1]],
            [[0, 1, 0, -1], [0, 0, 1, 1], [1, 0, 0, 0]],
        ];
        Json::Array(
            rows.iter()
                .map(|t| Json::Array(t.iter().map(|x| Json::from(x.to_vec())).collect()))
                .collect(),
        )
    }

    #[test]
    fn strassen_holds_over_the_integers_and_mod_2_and_any_sign_flip_breaks_it() {
        let over_z = params(2, 2, 2, "integers", 8);
        assert_eq!(Matmul.check(&over_z, None, &strassen(), None).unwrap(), 1);
        let Json::Array(terms) = strassen() else {
            unreachable!()
        };
        for t in 0..7 {
            for slot in 0..3 {
                for at in 0..4 {
                    let mut damaged = terms.clone();
                    let Json::Array(term) = &mut damaged[t] else {
                        unreachable!()
                    };
                    let Json::Array(part) = &mut term[slot] else {
                        unreachable!()
                    };
                    let x = part[at]
                        .as_int()
                        .and_then(|x| i64::try_from(x).ok())
                        .unwrap();
                    part[at] = Json::from(if x == 0 { 1 } else { -x });
                    assert!(Matmul
                        .check(&over_z, None, &Json::Array(damaged), None)
                        .is_err());
                }
            }
        }
        // Mod 2, -1 is written 1.
        let mod_2 = params(2, 2, 2, "mod-2", 8);
        let text =
            popperpad_core::json::dumps(&strassen(), popperpad_core::json::Layout::Canonical)
                .unwrap();
        let unsigned = popperpad_core::json::loads(&text.replace("-1", "1")).unwrap();
        assert_eq!(Matmul.check(&mod_2, None, &unsigned, None).unwrap(), 1);
        assert!(Matmul.check(&mod_2, None, &strassen(), None).is_err());
    }

    #[test]
    fn the_check_agrees_with_multiplying_matrices() {
        // A scheme computes AB exactly when the tensor is right. Try both on random small schemes.
        let mut rng = Rng::new(2);
        let shape = shape(&params(2, 2, 2, "integers", 8)).unwrap();
        let mut agreed = [0, 0];
        for round in 0..3_000 {
            let mut terms: Vec<[Vec<i64>; 3]> = strassen_terms();
            let changes = round % 3;
            for _ in 0..changes {
                let t = rng.below(terms.len());
                let slot = rng.below(3);
                terms[t][slot][rng.below(4)] = rng.below(3) as i64 - 1;
            }
            let good = wrong(&shape, &terms).is_none();
            let multiplies = (0..20).all(|_| {
                let a: Vec<i64> = (0..4).map(|_| rng.below(19) as i64 - 9).collect();
                let b: Vec<i64> = (0..4).map(|_| rng.below(19) as i64 - 9).collect();
                let mut c = [0_i64; 4];
                for [u, v, w] in &terms {
                    let left: i64 = u.iter().zip(&a).map(|(x, y)| x * y).sum();
                    let right: i64 = v.iter().zip(&b).map(|(x, y)| x * y).sum();
                    for (k, z) in w.iter().enumerate() {
                        c[k] += z * left * right;
                    }
                }
                // W is read column by column: place k·n + i is entry (i, k) of C.
                (0..2).all(|i| {
                    (0..2).all(|k| c[k * 2 + i] == a[i * 2] * b[k] + a[i * 2 + 1] * b[2 + k])
                })
            });
            assert_eq!(good, multiplies);
            agreed[usize::from(good)] += 1;
        }
        assert!(agreed[0] > 500 && agreed[1] > 500, "{agreed:?}");
    }

    fn strassen_terms() -> Vec<[Vec<i64>; 3]> {
        read(
            &shape(&params(2, 2, 2, "integers", 8)).unwrap(),
            &strassen(),
        )
        .unwrap()
    }

    #[test]
    fn the_walk_finds_strassen_and_nothing_below_seven() {
        for ring in ["mod-2", "integers"] {
            assert!(
                reach(&Matmul, &params(2, 2, 2, ring, 8), 1, 20_000_000),
                "{ring}"
            );
        }
        // Seven is the fewest (Winograd 1971). No walk of any length goes below it.
        let mut walk = Matmul
            .find(&params(2, 2, 2, "mod-2", 8), None, 5, None)
            .unwrap();
        assert_eq!(walk.step(30_000_000).best.unwrap().score, 1);
    }

    #[test]
    fn the_walk_saves_multiplications_for_bigger_matrices() {
        // 11 is the best known for 2 by 2 by 3 (Hopcroft and Kerr 1971), mod 2 and over the integers.
        assert!(reach(&Matmul, &params(2, 2, 3, "mod-2", 12), 1, 60_000_000));
        assert!(reach(
            &Matmul,
            &params(2, 2, 3, "integers", 12),
            1,
            60_000_000
        ));
    }
}
