//! Constant-weight codes: many words of n bits, each with w ones, any two differing in at least d places.
//!
//! Settings `{"length": n, "distance": d, "weight": w, "beat": M}`. An answer is the list of words, each written as the
//! places of its ones, from 0 up. More words are better, and the score is how many more than `beat` there are.

use crate::read::{items, no_shard, numbers};
use crate::rng::Rng;
use crate::{field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// A word fits in 64 bits. Andries Brouwer's tables go up to 28.
const MOST_LENGTH: u64 = 63;
/// A check compares every pair of words: 8,192 words are 33 million pairs, a few hundredths of a second.
const MOST_WORDS: u64 = 8_192;
/// Words of weight w that the search keeps two bytes about each. Four million take eight megabytes.
const MOST_SPACE: u64 = 1 << 22;
/// Words too close to one word, which the search visits often. More would make every step slow.
const MOST_CLOSE: u64 = 40_000;

pub struct Codes;

#[derive(Debug, Clone, Copy)]
struct Settings {
    n: u32,
    d: u32,
    w: u32,
    beat: u64,
}

fn settings(params: &Json) -> Result<Settings> {
    let fields = Fields::of(
        params,
        &["length", "distance", "weight", "beat"],
        "code problem",
    )?;
    let n = fields.between("length", 2, MOST_LENGTH)? as u32;
    let w = fields.between("weight", 1, u64::from(n) - 1)? as u32;
    // Two words of weight w differ in an even number of places, and in at most 2w.
    let d = fields.between("distance", 2, 2 * u64::from(w))? as u32;
    if d % 2 == 1 {
        return bad("words of one weight always differ in an even number of places, so the distance is even");
    }
    let beat = fields.between("beat", 1, MOST_WORDS)?;
    // A word is written with brackets and up to three characters for each one, and the answer has more words than this.
    if (beat + 1) * (3 * u64::from(w) + 2) + 2 > crate::MAX_ANSWER as u64 {
        return bad("a code this large could not be sent");
    }
    Ok(Settings { n, d, w, beat })
}

fn words(s: &Settings, answer: &Json) -> Result<Vec<u64>> {
    let list = items(answer, 0..=MOST_WORDS as usize)?;
    if (list.len() as u64) < s.beat {
        return bad(format!(
            "this has {} words, and the code to beat has {}",
            list.len(),
            s.beat
        ));
    }
    let w = s.w as usize;
    list.iter()
        .map(|word| {
            let ones = numbers(word, w..=w, u64::from(s.n) - 1)?;
            popperpad_commons::value::rising(&ones)?;
            Ok(ones.iter().fold(0_u64, |mask, one| mask | 1 << one))
        })
        .collect()
}

/// The first two words that are too close, by their places in the list.
fn close(s: &Settings, words: &[u64]) -> Option<(usize, usize)> {
    (1..words.len()).find_map(|j| {
        (0..j)
            .find(|i| (words[*i] ^ words[j]).count_ones() < s.d)
            .map(|i| (i, j))
    })
}

/// n choose k, or `u64::MAX` when it does not fit.
fn binomial(n: u64, k: u64) -> u64 {
    if k > n {
        return 0;
    }
    let k = k.min(n - k);
    let exact = (0..k).try_fold(1_u128, |out, i| {
        out.checked_mul(u128::from(n - i))
            .map(|x| x / u128::from(i + 1))
    });
    exact
        .and_then(|x| u64::try_from(x).ok())
        .unwrap_or(u64::MAX)
}

impl Settings {
    fn space(&self) -> u64 {
        binomial(u64::from(self.n), u64::from(self.w))
    }

    /// The most words, where that is proved: all words for distance 2, words without a common one for distance 2w,
    /// and Andries Brouwer's table for distance 4 and weight 3.
    fn proved(&self) -> Option<u64> {
        let (n, d, w) = (u64::from(self.n), self.d, self.w);
        match (d, w, n) {
            (2, _, _) => Some(self.space()),
            (d, w, n) if d == 2 * w => Some(n / u64::from(w)),
            (4, 3, 6..=12) => Some([4, 7, 8, 12, 13, 17, 20][n as usize - 6]),
            _ => None,
        }
    }

    /// Words that differ from one word in fewer than d places.
    fn neighbours(&self) -> u64 {
        let (n, w) = (u64::from(self.n), u64::from(self.w));
        (1..u64::from(self.d / 2))
            .map(|i| binomial(w, i).saturating_mul(binomial(n - w, i)))
            .sum()
    }
}

impl Family for Codes {
    fn name(&self) -> &'static str {
        "constant-weight-code"
    }

    fn title(&self) -> &'static str {
        "Codes with words of one weight"
    }

    fn about(&self) -> &'static str {
        "As many words of zeros and ones as possible, all with the same number of ones, and any two far apart. Such codes \
         correct errors in storage and radio, and they are designs in their own right. Andries Brouwer keeps a public \
         table of the best known sizes. Many cells there are open, with a gap between the best code and the best bound."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Relay), Use::Game(Play::Duel), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        let s = settings(params)?;
        crate::read::possible(s.beat, s.proved(), false)
    }

    fn fits(&self, play: Play, params: &Json) -> Result<()> {
        let s = settings(params)?;
        crate::read::beatable(play, s.beat, s.proved(), false)
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        no_shard(shard)?;
        let s = settings(params)?;
        let words = words(&s, answer)?;
        if let Some((i, j)) = close(&s, &words) {
            let apart = (words[i] ^ words[j]).count_ones();
            return bad(format!(
                "words {} and {} differ in only {apart} places",
                i + 1,
                j + 1
            ));
        }
        Ok(words.len() as u64 - s.beat)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let s = settings(params)?;
        if s.space() > MOST_SPACE || s.neighbours() > MOST_CLOSE {
            return bad(
                "this code is too long to search for here, but answers can still be checked",
            );
        }
        let start = match start {
            Some(answer) => {
                self.check(params, None, answer, None)?;
                words(&s, answer)?
            }
            None => Vec::new(),
        };
        Ok(Box::new(Swaps::new(s, &start, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let s = settings(params)?;
        let list = items(answer, 0..=MOST_WORDS as usize)?;
        let mut cells = Vec::new();
        // Sixty rows fit on a screen.
        for word in list.iter().take(60) {
            let ones = numbers(word, 0..=s.w as usize, u64::from(s.n) - 1)?;
            cells.push(Json::from(
                (0..u64::from(s.n))
                    .map(|i| u64::from(ones.contains(&i)))
                    .collect::<Vec<_>>(),
            ));
        }
        let note = format!(
            "{} words. Each row is a word, and each filled square a one.",
            list.len()
        );
        Ok(object! {"kind" => "grid", "cells" => cells, "note" => note})
    }

    fn example(&self) -> Json {
        object! {"length" => 10_u64, "distance" => 4_u64, "weight" => 4_u64, "beat" => 20_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        // A pass over all words, a thousand times.
        settings(params).map_or(0, |s| {
            1 + s.space().saturating_mul(s.neighbours()) / 1_000_000
        })
    }

    fn piece(&self) -> &'static str {
        "code"
    }

    fn cause(&self) -> &'static str {
        "Fewer errors"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        settings(params).map_or_else(
            |_| self.title().to_owned(),
            |s| {
                format!(
                    "Looking for more than {} words of {} bits with {} ones each, any two differing in {} places or more",
                    s.beat, s.n, s.w, s.d
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "more words"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        settings(params).map_or_else(
            |_| score.to_string(),
            |s| format!("{} words", s.beat + score),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "length",
                "Bits in a word",
                2,
                MOST_LENGTH,
                "Brouwer's table goes up to 28.",
            ),
            field(
                "distance",
                "Places two words differ in, at least",
                2,
                2 * MOST_LENGTH,
                "An even number.",
            ),
            field("weight", "Ones in every word", 1, MOST_LENGTH - 1, ""),
            field(
                "beat",
                "Words in the code to beat",
                1,
                MOST_WORDS,
                "The best known size.",
            ),
        ])
    }
}

/// Number the words of weight w by their ones, in the order of the combinatorial number system.
struct Index {
    n: u32,
    w: u32,
    choose: Vec<Vec<u64>>,
}

impl Index {
    fn new(n: u32, w: u32) -> Self {
        let choose = (0..=u64::from(n))
            .map(|a| (0..=u64::from(w)).map(|b| binomial(a, b)).collect())
            .collect();
        Self { n, w, choose }
    }

    fn rank(&self, mask: u64) -> u32 {
        let ones = bits(mask).into_iter().zip(1..);
        ones.map(|(at, i)| self.choose[usize::from(at)][i])
            .sum::<u64>() as u32
    }

    fn mask(&self, mut rank: u64) -> u64 {
        let mut out = 0;
        for i in (1..=self.w as usize).rev() {
            let at = (0..self.n as usize)
                .rev()
                .find(|at| self.choose[*at][i] <= rank)
                .unwrap_or(0);
            rank -= self.choose[at][i];
            out |= 1 << at;
        }
        out
    }
}

/// The iterated local search of Diogo Andrade, Mauricio Resende and Renato Werneck (Journal of Heuristics 18, 2012)
/// for many words no two of which are too close. A swap takes one word out and puts two in. A shake forces one random
/// word in and takes out what is too close to it. The code after a shake is kept when it is at least as large.
struct Swaps {
    s: Settings,
    index: Index,
    rng: Rng,
    /// How many words of the code are too close to each word.
    tight: Vec<u16>,
    inside: Vec<bool>,
    code: Vec<u32>,
    place: Vec<u32>,
    free: Vec<u32>,
    free_place: Vec<u32>,
    queue: Vec<u32>,
    best: Vec<u32>,
    /// The code before the last shake, to go back to.
    before: Vec<u32>,
    done: u64,
}

const NONE: u32 = u32::MAX;

impl Swaps {
    fn new(s: Settings, start: &[u64], seed: u64) -> Self {
        let index = Index::new(s.n, s.w);
        let size = s.space() as usize;
        let mut out = Self {
            s,
            index,
            rng: Rng::new(seed),
            tight: vec![0; size],
            inside: vec![false; size],
            code: Vec::new(),
            place: vec![NONE; size],
            free: (0..size as u32).collect(),
            free_place: (0..size as u32).collect(),
            queue: Vec::new(),
            best: Vec::new(),
            before: Vec::new(),
            done: 0,
        };
        for word in start {
            let rank = out.index.rank(*word);
            out.add(rank);
        }
        out.fill();
        out.best.clone_from(&out.code);
        out
    }

    /// The words too close to one word: take away i ones and put i in elsewhere, for i below d / 2.
    fn close_to(&self, rank: u32, mut visit: impl FnMut(u32)) -> u64 {
        let mask = self.index.mask(u64::from(rank));
        let full = if self.s.n == 64 {
            u64::MAX
        } else {
            (1 << self.s.n) - 1
        };
        let (ones, zeros) = (bits(mask), bits(!mask & full));
        let mut work = 0;
        for i in 1..(self.s.d / 2) as usize {
            for out in subsets(&ones, i) {
                for into in subsets(&zeros, i) {
                    visit(self.index.rank(mask & !out | into));
                    work += 1;
                }
            }
        }
        work * u64::from(self.s.w)
    }

    fn add(&mut self, v: u32) -> u64 {
        self.unfree(v);
        self.inside[v as usize] = true;
        self.place[v as usize] = self.code.len() as u32;
        self.code.push(v);
        let mut near = Vec::new();
        let work = self.close_to(v, |u| near.push(u));
        for u in near {
            self.tight[u as usize] += 1;
            if self.tight[u as usize] == 1 {
                self.unfree(u);
            }
        }
        work
    }

    fn take(&mut self, v: u32) -> u64 {
        let at = self.place[v as usize] as usize;
        self.code.swap_remove(at);
        if at < self.code.len() {
            self.place[self.code[at] as usize] = at as u32;
        }
        self.place[v as usize] = NONE;
        self.inside[v as usize] = false;
        let mut near = Vec::new();
        let work = self.close_to(v, |u| near.push(u));
        for u in near {
            self.tight[u as usize] -= 1;
            if self.tight[u as usize] == 0 && !self.inside[u as usize] {
                self.refree(u);
            }
        }
        if self.tight[v as usize] == 0 {
            self.refree(v);
        }
        work
    }

    fn unfree(&mut self, v: u32) {
        let at = self.free_place[v as usize];
        if at == NONE {
            return;
        }
        let last = *self.free.last().expect("v is free");
        self.free[at as usize] = last;
        self.free_place[last as usize] = at;
        self.free.pop();
        self.free_place[v as usize] = NONE;
    }

    fn refree(&mut self, v: u32) {
        if self.free_place[v as usize] == NONE {
            self.free_place[v as usize] = self.free.len() as u32;
            self.free.push(v);
        }
    }

    /// Put free words in, in a random order, until none is left.
    fn fill(&mut self) -> u64 {
        let mut work = 0;
        while !self.free.is_empty() {
            let v = self.rng.pick(&self.free);
            work += self.add(v);
        }
        work
    }

    /// Try one swap around a word of the code. Returns the work done.
    fn swap(&mut self, x: u32) -> u64 {
        if !self.inside[x as usize] {
            return 1;
        }
        let mut one = Vec::new();
        let tight = &self.tight;
        let inside = &self.inside;
        let mut work = self.close_to(x, |u| {
            if tight[u as usize] == 1 && !inside[u as usize] {
                one.push(u);
            }
        });
        if one.len() < 2 {
            return work;
        }
        self.rng.shuffle(&mut one);
        let masks: Vec<u64> = one.iter().map(|u| self.index.mask(u64::from(*u))).collect();
        work += (one.len() * one.len()) as u64 / 2;
        for a in 0..one.len() {
            for b in a + 1..one.len() {
                if (masks[a] ^ masks[b]).count_ones() >= self.s.d {
                    work += self.take(x);
                    work += self.add(one[a]) + self.add(one[b]);
                    work += self.fill();
                    self.queue.extend([one[a], one[b]]);
                    return work;
                }
            }
        }
        work
    }

    fn shake(&mut self) -> u64 {
        let v = self.rng.below(self.inside.len()) as u32;
        if self.inside[v as usize] {
            return 1;
        }
        let mut near = Vec::new();
        let mut work = self.close_to(v, |u| near.push(u));
        for u in near {
            if self.inside[u as usize] {
                work += self.take(u);
            }
        }
        work += self.add(v);
        work += self.fill();
        self.queue = self.code.clone();
        work
    }
}

impl Search for Swaps {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work {
            if let Some(x) = self.queue.pop() {
                spent += self.swap(x);
                continue;
            }
            // The swaps are used up: this is a local best.
            if self.code.len() > self.best.len() {
                self.best.clone_from(&self.code);
            }
            if self.code.len() < self.before.len() {
                // The shake made it worse: go back.
                let before = std::mem::take(&mut self.before);
                for v in self.code.clone() {
                    spent += self.take(v);
                }
                for v in before {
                    spent += self.add(v);
                }
            }
            self.before.clone_from(&self.code);
            spent += self.shake();
        }
        self.done += spent;
        let best = (self.best.len() as u64 >= self.s.beat).then(|| Found {
            answer: Json::Array(
                self.best
                    .iter()
                    .map(|v| {
                        Json::from(
                            bits(self.index.mask(u64::from(*v)))
                                .iter()
                                .map(|b| u64::from(*b))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect(),
            ),
            score: self.best.len() as u64 - self.s.beat,
        });
        Progress {
            done: self.done,
            total: 0,
            best,
            over: false,
        }
    }
}

fn bits(mut mask: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while mask != 0 {
        out.push(mask.trailing_zeros() as u8);
        mask &= mask - 1;
    }
    out
}

/// All masks made of `k` of the given bits.
fn subsets(places: &[u8], k: usize) -> Vec<u64> {
    let mut out = Vec::new();
    let mut pick: Vec<usize> = (0..k).collect();
    if k > places.len() {
        return out;
    }
    loop {
        out.push(pick.iter().fold(0, |mask, i| mask | 1 << places[*i]));
        let Some(i) = (0..k).rev().find(|i| pick[*i] < places.len() - k + i) else {
            return out;
        };
        pick[i] += 1;
        for j in i + 1..k {
            pick[j] = pick[j - 1] + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::reach;

    fn params(n: u64, d: u64, w: u64, beat: u64) -> Json {
        object! {"length" => n, "distance" => d, "weight" => w, "beat" => beat}
    }

    #[test]
    fn numbering_words_goes_both_ways() {
        let index = Index::new(12, 4);
        for rank in 0..binomial(12, 4) {
            let mask = index.mask(rank);
            assert_eq!(mask.count_ones(), 4);
            assert_eq!(u64::from(index.rank(mask)), rank);
        }
    }

    #[test]
    fn small_cells_reach_their_known_size() {
        // A(n, 4, 3) from Brouwer's table, and A(9, 4, 4) = 18 and A(10, 6, 4) = 5 from the same table.
        for (n, d, w, size) in [
            (6, 4, 3, 4),
            (7, 4, 3, 7),
            (8, 4, 3, 8),
            (9, 4, 3, 12),
            (9, 4, 4, 18),
            (10, 6, 4, 5),
            (12, 4, 3, 20),
        ] {
            assert!(
                reach(&Codes, &params(n, d, w, 1), size - 1, 20_000_000),
                "A({n},{d},{w})"
            );
        }
    }

    #[test]
    fn nothing_beats_a_small_cell() {
        // Every set of five words of length 6 and weight 3 has two that share two ones.
        let s = settings(&params(6, 4, 3, 5)).unwrap();
        let index = Index::new(6, 3);
        let all: Vec<u64> = (0..20).map(|r| index.mask(r)).collect();
        let mut pick = [0, 1, 2, 3, 4];
        let mut tried = 0;
        loop {
            let words: Vec<u64> = pick.iter().map(|i| all[*i]).collect();
            assert!(close(&s, &words).is_some());
            tried += 1;
            let Some(i) = (0..5).rev().find(|i| pick[*i] < 15 + i) else {
                break;
            };
            pick[i] += 1;
            for j in i + 1..5 {
                pick[j] = pick[j - 1] + 1;
            }
        }
        assert_eq!(tried, 15_504);
    }

    #[test]
    fn a_repeated_word_a_wrong_weight_or_an_unsorted_word_is_refused() {
        let p = params(6, 4, 3, 4);
        let good = popperpad_core::json::loads("[[0,1,2],[0,3,4],[1,3,5],[2,4,5]]").unwrap();
        assert_eq!(Codes.check(&p, None, &good, None).unwrap(), 0);
        for text in [
            "[[0,1,2],[0,3,4],[1,3,5],[0,1,2]]",
            "[[0,1,2],[0,3,4],[1,3,5],[2,4]]",
            "[[0,1,2],[0,3,4],[1,3,5],[4,2,5]]",
            "[[0,1,2],[0,3,4],[1,3,5],[2,4,6]]",
            "[[0,1,2],[0,3,4],[1,3,5]]",
        ] {
            let answer = popperpad_core::json::loads(text).unwrap();
            assert!(Codes.check(&p, None, &answer, None).is_err(), "{text}");
        }
    }
}
