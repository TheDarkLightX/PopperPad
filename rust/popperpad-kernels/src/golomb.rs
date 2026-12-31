//! Golomb rulers: marks at whole numbers, no distance between two marks twice, as short as possible.
//!
//! Settings `{"marks": m, "beat": length}`. An answer is the list of marks, from 0 up.

use crate::read::{fewer, no_shard, numbers};
use crate::rng::Rng;
use crate::{field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// The shortest lengths are proved up to here, so a longer list of marks would not be practice.
const MOST_MARKS: u64 = 28;
/// The shortest length for 1, 2, 3 ... marks. <https://oeis.org/A003022>
pub const SHORTEST: [u16; 28] = [
    0, 1, 3, 6, 11, 17, 25, 34, 44, 55, 72, 85, 106, 127, 151, 177, 199, 216, 246, 283, 333, 356,
    372, 425, 480, 492, 553, 585,
];

pub struct Golomb;

struct Settings {
    marks: usize,
    beat: u64,
}

fn settings(params: &Json) -> Result<Settings> {
    let fields = Fields::of(params, &["marks", "beat"], "ruler problem")?;
    let marks = fields.between("marks", 2, MOST_MARKS)?;
    // A ruler shorter than m * m is known for every allowed m, so a longer one is no challenge.
    let beat = fields.between("beat", 1, marks * marks)?;
    Ok(Settings {
        marks: marks as usize,
        beat,
    })
}

/// The length to beat, and the shortest length, which is proved for every allowed number of marks.
fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let s = settings(params)?;
    Ok((s.beat, Some(u64::from(SHORTEST[s.marks - 1]))))
}

/// The first distance that turns up twice.
pub fn repeated(marks: &[u64]) -> Option<u64> {
    let mut gaps: Vec<u64> = marks
        .iter()
        .enumerate()
        .flat_map(|(i, a)| marks[i + 1..].iter().map(move |b| b.abs_diff(*a)))
        .collect();
    gaps.sort_unstable();
    gaps.windows(2)
        .find(|pair| pair[0] == pair[1])
        .map(|pair| pair[0])
}

impl Family for Golomb {
    fn name(&self) -> &'static str {
        "golomb"
    }

    fn title(&self) -> &'static str {
        "Rulers with different gaps"
    }

    fn about(&self) -> &'static str {
        "Marks on a ruler so that no distance turns up twice. Such rulers place radio telescopes. Practice: the shortest \
         ones are proved for up to 28 marks."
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
        let Settings { marks, beat } = settings(params)?;
        let ruler = numbers(answer, marks..=marks, MOST_MARKS * MOST_MARKS)?;
        if ruler[0] != 0 || !ruler.windows(2).all(|pair| pair[0] < pair[1]) {
            return bad("the marks begin at 0 and go up");
        }
        if let Some(gap) = repeated(&ruler) {
            return bad(format!("the distance {gap} turns up twice"));
        }
        fewer(beat, ruler[marks - 1], "steps from end to end")
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let Settings { marks, beat } = settings(params)?;
        let best = match start {
            Some(answer) => {
                self.check(params, None, answer, None)?;
                Some(numbers(answer, marks..=marks, beat)?)
            }
            None => None,
        };
        Ok(Box::new(Shorten::new(marks, beat, best, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let Settings { marks, beat } = settings(params)?;
        let ruler = numbers(answer, 1..=marks, MOST_MARKS * MOST_MARKS)?;
        Ok(object! {"kind" => "path", "marks" => ruler, "length" => beat})
    }

    fn example(&self) -> Json {
        object! {"marks" => 7_u64, "beat" => 27_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        // Measured here: 10 marks take under a second to finish, and each further mark about ten times as long.
        settings(params).map_or(0, |s| {
            10_u64.saturating_pow(s.marks.saturating_sub(10) as u32)
        })
    }

    fn piece(&self) -> &'static str {
        "ruler"
    }

    fn cause(&self) -> &'static str {
        "Practice"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        settings(params).map_or_else(
            |_| self.title().to_owned(),
            |s| {
                format!(
                    "Looking for a ruler with {} marks, every gap different, shorter than {} steps",
                    s.marks, s.beat
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "steps shorter"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        settings(params).map_or_else(
            |_| score.to_string(),
            |s| format!("{} steps long", s.beat.saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "marks",
                "Marks",
                2,
                MOST_MARKS,
                "Ten marks take a moment, fourteen take days.",
            ),
            field(
                "beat",
                "Length to beat",
                1,
                MOST_MARKS * MOST_MARKS,
                "The shortest is known, so this is practice.",
            ),
        ])
    }
}

/// 832 bits, enough for 28 * 28 steps. Bit `i` stands for the distance `i + 1`.
const WORDS: usize = 13;
type Bits = [u64; WORDS];

#[derive(Clone, Copy)]
struct Level {
    at: u16,
    /// The last gap tried from here.
    gap: u16,
    /// Distances from this mark back to the earlier ones.
    back: Bits,
    /// Every distance used so far.
    used: Bits,
    /// Gaps that would repeat a distance.
    barred: Bits,
}

/// First the rulers that number theory gives, then every ruler shorter than the best, so a finished search is a proof.
struct Shorten {
    marks: usize,
    beat: u64,
    best: Option<Vec<u64>>,
    /// Modulus, multiplier and residues of the constructions still to be tried.
    ready: Vec<Residues>,
    factor: u64,
    /// The longest ruler still wanted.
    limit: u16,
    levels: Vec<Level>,
    done: u64,
}

impl Shorten {
    fn new(marks: usize, beat: u64, best: Option<Vec<u64>>, seed: u64) -> Self {
        let length = best.as_ref().map_or(beat, |ruler| ruler[marks - 1] - 1);
        let mut ready = constructions(marks as u64);
        Rng::new(seed).shuffle(&mut ready);
        let first = Level {
            at: 0,
            gap: 0,
            back: [0; WORDS],
            used: [0; WORDS],
            barred: [0; WORDS],
        };
        Self {
            marks,
            beat,
            best,
            ready,
            factor: 1,
            limit: length as u16,
            levels: vec![first],
            done: 0,
        }
    }

    fn keep(&mut self, ruler: Vec<u64>) {
        let length = ruler[self.marks - 1];
        if length <= u64::from(self.limit) {
            self.limit = length as u16 - 1;
            self.best = Some(ruler);
        }
    }

    /// One multiple of one construction, cut open at every place.
    fn cut(&mut self) -> u64 {
        let Some((modulus, residues)) = self.ready.last() else {
            return 0;
        };
        let (modulus, factor, count) = (*modulus, self.factor, residues.len());
        let mut round: Vec<u64> = residues.iter().map(|r| r * factor % modulus).collect();
        round.sort_unstable();
        round.extend_from_within(..);
        let mut found = Vec::new();
        for i in 0..count {
            let from = round[i];
            let there = |j: usize| round[i + j] + if i + j >= count { modulus } else { 0 } - from;
            if there(self.marks - 1) <= u64::from(self.limit) {
                found.push((0..self.marks).map(there).collect::<Vec<_>>());
            }
        }
        for ruler in found {
            self.keep(ruler);
        }
        self.factor += 1;
        while self.factor < modulus && common(self.factor, modulus) > 1 {
            self.factor += 1;
        }
        // Counting down from the modulus gives only mirror images.
        if self.factor > modulus / 2 {
            self.ready.pop();
            self.factor = 1;
        }
        4 * count as u64
    }

    /// Place, move or take away one mark.
    fn walk(&mut self) {
        let placed = self.levels.len();
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        let left = self.marks - placed;
        // The rest is itself such a ruler, so it cannot be shorter than the shortest one.
        let mut most = self.limit.checked_sub(SHORTEST[left - 1]);
        if placed == (self.marks - 1) / 2 {
            // A ruler or its mirror image has its middle mark in the first half.
            most = most.min(self.limit.checked_sub(1).map(|l| l / 2));
        }
        let gap = next_free(&level.barred, level.gap);
        let at = level.at + gap;
        if most.is_none_or(|most| at > most) {
            self.levels.pop();
            return;
        }
        level.gap = gap;
        if left == 1 {
            let mut ruler: Vec<u64> = self.levels.iter().map(|l| u64::from(l.at)).collect();
            ruler.push(u64::from(at));
            self.keep(ruler);
            return;
        }
        let mut next = *level;
        shift_up(&mut next.back, gap);
        next.back[usize::from(gap - 1) / 64] |= 1 << ((gap - 1) % 64);
        shift_down(&mut next.barred, gap);
        for i in 0..WORDS {
            next.used[i] |= next.back[i];
            next.barred[i] |= next.used[i];
        }
        next.at = at;
        next.gap = 0;
        self.levels.push(next);
    }
}

impl Search for Shorten {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work && !(self.ready.is_empty() && self.levels.is_empty()) {
            if self.ready.is_empty() {
                self.walk();
                spent += 2 * WORDS as u64;
            } else {
                spent += self.cut();
            }
        }
        self.done += spent;
        let best = self.best.as_ref().map(|ruler| Found {
            answer: Json::from(ruler.clone()),
            score: self.beat - ruler[self.marks - 1],
        });
        Progress {
            done: self.done,
            total: 0,
            best,
            over: self.ready.is_empty() && self.levels.is_empty(),
        }
    }
}

/// The next distance after `gap` that is not barred. Past the end nothing is barred.
fn next_free(barred: &Bits, gap: u16) -> u16 {
    let (mut word, bit) = (usize::from(gap) / 64, gap % 64);
    if word >= WORDS {
        return gap + 1;
    }
    let mut free = !barred[word] & (!0 << bit);
    while free == 0 {
        word += 1;
        if word == WORDS {
            return 64 * WORDS as u16 + 1;
        }
        free = !barred[word];
    }
    64 * word as u16 + free.trailing_zeros() as u16 + 1
}

fn shift_up(bits: &mut Bits, by: u16) {
    let (words, by) = (usize::from(by) / 64, u32::from(by) % 64);
    for i in (0..WORDS).rev() {
        let low = |j: Option<usize>| j.map_or(0, |j| bits[j]);
        let (here, below) = (low(i.checked_sub(words)), low(i.checked_sub(words + 1)));
        bits[i] = if by == 0 {
            here
        } else {
            here << by | below >> (64 - by)
        };
    }
}

fn shift_down(bits: &mut Bits, by: u16) {
    let (words, by) = (usize::from(by) / 64, u32::from(by) % 64);
    for i in 0..WORDS {
        let at = |j: usize| bits.get(j).copied().unwrap_or(0);
        let (here, above) = (at(i + words), at(i + words + 1));
        bits[i] = if by == 0 {
            here
        } else {
            here >> by | above << (64 - by)
        };
    }
}

pub fn common(mut a: u64, mut b: u64) -> u64 {
    while b > 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Sets of residues whose differences are all different, for the first few primes that give enough marks: Ruzsa's with
/// `p - 1` marks modulo `p * (p - 1)`, Bose's with `p` marks modulo `p * p - 1`, and Singer's with `p + 1` marks modulo
/// `p * p + p + 1`.
fn constructions(marks: u64) -> Vec<Residues> {
    let prime = |n: &u64| (2..*n).take_while(|d| d * d <= *n).all(|d| n % d > 0);
    let mut out = Vec::new();
    for p in (marks.max(4) - 1..).filter(prime).take(4) {
        if p > marks {
            out.extend(ruzsa(p));
        }
        if p >= marks {
            out.extend(bose(p));
        }
        out.extend(singer(p));
    }
    out
}

type Residues = (u64, Vec<u64>);

fn ruzsa(p: u64) -> Option<Residues> {
    let powers = |root: u64| powers(1, |x| x * root % p, |x| *x == 1);
    let powers = (2..p).map(powers).find(|all| all.len() as u64 == p - 1)?;
    let residue = |(i, power): (usize, u64)| (p * i as u64 + (p - 1) * power) % (p * (p - 1));
    let set = powers.into_iter().enumerate().map(residue).collect();
    Some((p * (p - 1), set))
}

/// Pairs (a, b) stand for a + bt with t² = c + dt. The powers of t that have b = 1.
fn bose(p: u64) -> Option<Residues> {
    let modulus = p * p - 1;
    (0..p * p).find_map(|n| {
        let (c, d) = (n / p, n % p);
        let times = |(a, b)| (b * c % p, (a + b * d) % p);
        let all = powers((1, 0), times, |x| *x == (1, 0));
        let set = all.iter().zip(0..).filter(|((_, b), _)| *b == 1);
        (all.len() as u64 == modulus).then(|| (modulus, set.map(|(_, i)| i).collect()))
    })
}

/// Triples (a, b, c) stand for a + bt + ct² with t³ = d + et + ft². Up to a common factor, the powers of t are the
/// points of a plane, and those with c = 0 are a line in it.
fn singer(p: u64) -> Option<Residues> {
    let modulus = p * p + p + 1;
    (p * p..p * p * p).find_map(|n| {
        let (d, e, f) = (n / (p * p), n / p % p, n % p);
        let times = |(a, b, c)| (c * d % p, (a + c * e) % p, (b + c * f) % p);
        let all = powers((1, 0, 0), times, |(_, b, c)| *b == 0 && *c == 0);
        let set = all.iter().zip(0..).filter(|((_, _, c), _)| *c == 0);
        (all.len() as u64 == modulus).then(|| (modulus, set.map(|(_, i)| i).collect()))
    })
}

/// The values from `one` on, until they are back at the start.
fn powers<T: Copy>(one: T, times: impl Fn(T) -> T, back: impl Fn(&T) -> bool) -> Vec<T> {
    let mut all = vec![one];
    let mut at = times(one);
    // 41 is the largest prime used here, and 41 * 41 + 41 + 1 is 1,723.
    while !back(&at) && all.len() < 2_000 {
        all.push(at);
        at = times(at);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{finish, run};

    #[test]
    fn a_finished_search_finds_the_shortest_ruler() {
        for (marks, shortest) in (2..=9).zip(&SHORTEST[1..]) {
            let params = object! {"marks" => marks as u64, "beat" => (marks * marks) as u64};
            let found = finish(&Golomb, &params, None).unwrap();
            assert_eq!(found.score, (marks * marks) as u64 - u64::from(*shortest));
        }
    }

    #[test]
    fn the_constructions_never_repeat_a_difference() {
        for marks in 2..=28 {
            let all = constructions(marks);
            assert!(all.len() >= 8, "{marks}: {}", all.len());
            for (modulus, set) in all {
                assert!(set.len() as u64 >= marks);
                let mut gaps: Vec<u64> = set
                    .iter()
                    .flat_map(|a| set.iter().map(move |b| (a + modulus - b) % modulus))
                    .filter(|gap| *gap > 0)
                    .collect();
                gaps.sort_unstable();
                assert_eq!(gaps.len(), set.len() * (set.len() - 1));
                assert!(gaps.windows(2).all(|pair| pair[0] < pair[1]), "{modulus}");
            }
        }
    }

    #[test]
    fn number_theory_gives_good_rulers_with_many_marks_at_once() {
        for marks in [16_u64, 20, 24, 27] {
            let params = object! {"marks" => marks, "beat" => marks * marks};
            let length = marks * marks - run(&Golomb, &params, 1, 3_000_000).unwrap().score;
            let shortest = u64::from(SHORTEST[marks as usize - 1]);
            assert!(
                length * 100 <= shortest * 103,
                "{marks} marks: {length}, shortest {shortest}"
            );
        }
    }

    #[test]
    fn nothing_is_found_below_the_shortest() {
        let search = finish(&Golomb, &object! {"marks" => 7_u64, "beat" => 24_u64}, None);
        assert!(search.is_none());
    }

    #[test]
    fn a_ruler_that_is_moved_or_repeats_a_gap_is_refused() {
        let params = Golomb.example();
        let check = |marks: &[u64]| Golomb.check(&params, None, &Json::from(marks.to_vec()), None);
        assert_eq!(check(&[0, 1, 4, 10, 18, 23, 25]).unwrap(), 2);
        assert!(check(&[1, 2, 5, 11, 19, 24, 26]).is_err());
        assert!(check(&[0, 1, 4, 10, 18, 23, 24]).is_err());
        assert!(check(&[0, 4, 1, 10, 18, 23, 25]).is_err());
        assert!(check(&[0, 1, 4, 10, 18, 23]).is_err());
    }
}
