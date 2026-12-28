//! The search behind [`crate::labs`]: tabu search over rows of +1 and −1, with every flip priced in a few additions.
//!
//! With `C_k = Σ_i s_i·s_(i+k)` the energy is `Σ_k C_k²`. Flipping sign j adds `−2·s_j·u_k` to C_k, where
//! `u_k = s_(j−k) + s_(j+k)` (signs outside the row count as 0). So the energy changes by
//!
//! `−4·s_j·G_j + 4·Σ_k u_k²`, with `G_j = Σ_k C_k·u_k` and `Σ_k u_k² = (shifts that reach a sign) + 2·P_j`,
//! `P_j = Σ_k s_(j−k)·s_(j+k)`.
//!
//! A board keeps G and P for every sign. A flip changes each P_j by one product, and each G_j by one sum of L small
//! products, which a processor does eight at a time.

use crate::rng::Rng;

/// A sum of products. Both lists are as long as the shorter one.
fn dot(a: &[i16], b: &[i16]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| i32::from(*x) * i32::from(*y))
        .sum()
}

/// The same where the whole sum fits into 16 bits, which lets a processor do eight products at a time. After one move
/// it does: an echo changes by at most 8, and at most 2,048 signs are added up.
fn small_dot(a: &[i16], b: &[i16]) -> i32 {
    let sum = a
        .iter()
        .zip(b)
        .fold(0_i16, |sum, (x, y)| sum.wrapping_add(x.wrapping_mul(*y)));
    i32::from(sum)
}

/// Lists are filled up with zeros to a multiple of this, so that no sum ends in single steps.
const LANES: usize = 16;

/// What the search needs from a row: the price of every move, and a way to make one.
pub trait Board {
    /// Take over a row. A board with a mirror reads only the first half.
    fn set(&mut self, row: &[i8]);
    /// Signs in the row.
    fn length(&self) -> usize;
    /// How many moves there are.
    fn moves(&self) -> usize;
    /// How much each move would change the energy.
    fn prices(&self, out: &mut [i32]);
    fn make(&mut self, which: usize);
    fn energy(&self) -> u64;
    fn row(&self) -> Vec<i8>;
    /// What one move costs, in steps of about a nanosecond.
    fn work(&self) -> u64;
}

/// Signs, and for each the sum G and the products P of the shifts that go into it.
struct Line {
    signs: Vec<i16>,
    /// The signs in the other order.
    back: Vec<i16>,
    g: Vec<i32>,
    p: Vec<i32>,
    count: usize,
}

impl Line {
    fn new(count: usize) -> Self {
        let full = count.next_multiple_of(LANES);
        Self {
            signs: vec![0; full],
            back: vec![0; full],
            g: vec![0; count],
            p: vec![0; count],
            count,
        }
    }

    /// Shifts that reach a sign on at least one side of j, counted twice when they reach one on both.
    fn reach(&self, j: usize) -> i32 {
        (self.count - 1) as i32 + 2 * self.p[j]
    }

    /// Turn sign t round and bring the products up to date.
    fn turn(&mut self, t: usize) {
        let new = -self.signs[t];
        let n = self.count;
        self.signs[t] = new;
        self.back[n - 1 - t] = new;
        // Sign t meets sign 2j − t across j.
        for j in t.div_ceil(2)..=(t + n - 1) / 2 {
            if j != t {
                self.p[j] += i32::from(2 * new * self.signs[2 * j - t]);
            }
        }
    }

    /// Compute the products from nothing.
    fn fresh(&mut self) {
        let n = self.count;
        for (at, sign) in self.back[..n].iter_mut().rev().zip(&self.signs) {
            *at = *sign;
        }
        for j in 0..n {
            self.p[j] = dot(&self.signs[j + 1..n], &self.back[n - j..n]);
        }
    }
}

/// A list of echoes laid out on both sides of its middle, so that the echo between j and every i is one slice.
struct Both {
    list: Vec<i16>,
    middle: usize,
}

impl Both {
    fn new(shifts: usize) -> Self {
        Self {
            list: vec![0; 2 * shifts + 1 + LANES],
            middle: shifts,
        }
    }

    fn fill(&mut self, echoes: &[i16]) {
        let middle = self.middle;
        self.list[middle..=2 * middle].copy_from_slice(echoes);
        for (to, echo) in self.list[..middle].iter_mut().rev().zip(&echoes[1..]) {
            *to = *echo;
        }
    }

    /// The echoes at the shifts from place j to places 0, 1, 2 and so on.
    fn from(&self, j: usize) -> &[i16] {
        &self.list[self.middle - j..]
    }
}

/// Any row, with its first signs held if somebody asked for them.
pub struct Free {
    held: usize,
    line: Line,
    c: Vec<i16>,
    change: Vec<i16>,
    both: Both,
    energy: i64,
}

impl Free {
    pub fn new(length: usize, held: usize) -> Self {
        Self {
            held,
            line: Line::new(length),
            c: vec![0; length],
            change: vec![0; length],
            both: Both::new(length - 1),
            energy: 0,
        }
    }

    fn price(&self, j: usize) -> i32 {
        4 * (self.line.reach(j) - i32::from(self.line.signs[j]) * self.line.g[j])
    }
}

impl Board for Free {
    fn set(&mut self, row: &[i8]) {
        let n = self.line.count;
        for (sign, new) in self.line.signs.iter_mut().zip(row) {
            *sign = i16::from(*new);
        }
        self.line.fresh();
        for k in 1..n {
            self.c[k] = dot(&self.line.signs[..n - k], &self.line.signs[k..n]) as i16;
        }
        self.energy = self.c.iter().map(|c| i64::from(*c).pow(2)).sum();
        self.both.fill(&self.c);
        for j in self.held..n {
            self.line.g[j] = dot(&self.line.signs, self.both.from(j));
        }
    }

    fn length(&self) -> usize {
        self.line.count
    }

    fn moves(&self) -> usize {
        self.line.count - self.held
    }

    fn prices(&self, out: &mut [i32]) {
        for (j, price) in (self.held..).zip(out) {
            *price = self.price(j);
        }
    }

    fn make(&mut self, which: usize) {
        let (t, n) = (self.held + which, self.line.count);
        self.energy += i64::from(self.price(t));
        let twice = -2 * self.line.signs[t];
        self.change.fill(0);
        for (change, sign) in self.change[1..].iter_mut().zip(&self.line.signs[t + 1..n]) {
            *change = twice * sign;
        }
        for (change, sign) in self.change[1..].iter_mut().zip(&self.line.back[n - t..n]) {
            *change += twice * sign;
        }
        // First the old echoes with the new sign, then the change of the echoes with all signs.
        for (j, g) in self.line.g.iter_mut().enumerate() {
            *g += i32::from(twice * self.c[j.abs_diff(t)]);
        }
        for (c, change) in self.c.iter_mut().zip(&self.change) {
            *c += change;
        }
        self.line.turn(t);
        self.both.fill(&self.change);
        for (j, g) in self.line.g.iter_mut().enumerate().skip(self.held) {
            *g += small_dot(&self.line.signs, self.both.from(j));
        }
    }

    fn energy(&self) -> u64 {
        self.energy as u64
    }

    fn row(&self) -> Vec<i8> {
        self.line.signs[..self.line.count]
            .iter()
            .map(|s| *s as i8)
            .collect()
    }

    fn work(&self) -> u64 {
        // Measured: one step for eight products, with all that goes with them.
        (self.moves() * self.line.count / 8 + 1) as u64
    }
}

/// Rows of odd length whose second half mirrors the first, with every other sign turned round. Marcel Golay noticed in
/// 1977 that all their odd echoes are 0. There are far fewer of them, and many of the best rows known are among them.
///
/// With the middle m, `s_(m+i) = (−1)^i·s_(m−i)`. A move turns signs m − i and m + i together, which changes every even
/// echo by twice what one of them does, except the echo at shift 2i, where the two meet. Only signs an even way apart
/// meet, so the row is kept as two lines, one for the even and one for the odd places.
pub struct Mirror {
    middle: usize,
    lines: [Line; 2],
    /// Echo at shift 2q.
    c: Vec<i16>,
    change: Vec<i16>,
    both: Both,
    energy: i64,
}

impl Mirror {
    pub fn new(length: usize) -> Self {
        let middle = length / 2;
        Self {
            middle,
            lines: [Line::new(middle + 1), Line::new(middle)],
            c: vec![0; middle + 1],
            change: vec![0; middle + 1],
            both: Both::new(middle),
            energy: 0,
        }
    }

    fn sign(&self, place: usize) -> i16 {
        self.lines[place % 2].signs[place / 2]
    }

    /// Four times the product of the two signs that a move turns together.
    fn meeting(&self, place: usize) -> i16 {
        if (self.middle - place) % 2 == 0 {
            4
        } else {
            -4
        }
    }

    fn price(&self, place: usize) -> i32 {
        let (line, j) = (&self.lines[place % 2], place / 2);
        let (sign, g) = (line.signs[j], line.g[j]);
        let alone = line.reach(j) - i32::from(sign) * g;
        if place == self.middle {
            return 4 * alone;
        }
        let (shift, z) = (self.middle - place, self.meeting(place));
        let beyond = if j >= shift { line.signs[j - shift] } else { 0 };
        let single = -2 * sign * (line.signs[j + shift] + beyond);
        8 * alone
            + 8 * line.reach(j)
            + i32::from(2 * z) * i32::from(self.c[shift] + 2 * single)
            + 16
    }
}

impl Board for Mirror {
    fn set(&mut self, row: &[i8]) {
        let m = self.middle;
        for (place, sign) in row[..=m].iter().enumerate() {
            let sign = i16::from(*sign);
            self.lines[place % 2].signs[place / 2] = sign;
            let other = 2 * m - place;
            self.lines[other % 2].signs[other / 2] = sign * self.meeting(place).signum();
        }
        self.c.fill(0);
        for line in &mut self.lines {
            line.fresh();
            let n = line.count;
            for k in 1..n {
                self.c[k] += dot(&line.signs[..n - k], &line.signs[k..n]) as i16;
            }
        }
        self.energy = self.c.iter().map(|c| i64::from(*c).pow(2)).sum();
        self.both.fill(&self.c);
        for line in &mut self.lines {
            for j in 0..line.count {
                line.g[j] = dot(&line.signs, self.both.from(j));
            }
        }
    }

    fn length(&self) -> usize {
        2 * self.middle + 1
    }

    fn moves(&self) -> usize {
        self.middle + 1
    }

    fn prices(&self, out: &mut [i32]) {
        for (place, price) in out.iter_mut().enumerate() {
            *price = self.price(place);
        }
    }

    fn make(&mut self, place: usize) {
        self.energy += i64::from(self.price(place));
        let (t, shift, z) = (place / 2, self.middle - place, self.meeting(place));
        let line = &mut self.lines[place % 2];
        let n = line.count;
        let twice = -2 * line.signs[t];
        self.change.fill(0);
        for (change, sign) in self.change[1..].iter_mut().zip(&line.signs[t + 1..n]) {
            *change = twice * sign;
        }
        for (change, sign) in self.change[1..].iter_mut().zip(&line.back[n - t..n]) {
            *change += twice * sign;
        }
        for (j, g) in line.g.iter_mut().enumerate() {
            *g += i32::from(twice * self.c[j.abs_diff(t)]);
        }
        if shift > 0 {
            let other = t + shift;
            let twice = -2 * line.signs[other];
            for change in &mut self.change {
                *change *= 2;
            }
            self.change[shift] += z;
            for (j, g) in line.g.iter_mut().enumerate() {
                *g += i32::from(twice * self.c[j.abs_diff(other)]);
            }
            line.turn(other);
        }
        line.turn(t);
        for (c, change) in self.c.iter_mut().zip(&self.change) {
            *c += change;
        }
        self.both.fill(&self.change);
        for line in &mut self.lines {
            // Moves are the places up to the middle, so only their sums are used.
            let used = line.count.div_ceil(2);
            for (j, g) in line.g[..used].iter_mut().enumerate() {
                *g += small_dot(&line.signs, self.both.from(j));
            }
        }
    }

    fn energy(&self) -> u64 {
        self.energy as u64
    }

    fn row(&self) -> Vec<i8> {
        (0..=2 * self.middle).map(|i| self.sign(i) as i8).collect()
    }

    fn work(&self) -> u64 {
        // Measured: the sums are short here, so the rest counts for more.
        (self.moves() * self.middle / 3 + 1) as u64
    }
}

/// Tabu search after José Gallardo, Carlos Cotta and Antonio Fernández, "Finding low autocorrelation binary sequences
/// with memetic algorithms" (Applied Soft Computing 9, 2009): always make the best move, even if it is a bad one, but
/// leave a sign alone for some moves after it was turned. After a short run start again from a random row.
pub struct Tabu<B> {
    pub board: B,
    prices: Vec<i32>,
    /// The turn from which a move may be made again.
    free: Vec<u32>,
    turn: u32,
    last: u32,
    low: u64,
    pub best: Option<(u64, Vec<i8>)>,
}

impl<B: Board> Tabu<B> {
    pub fn new(board: B) -> Self {
        let moves = board.moves();
        Self {
            board,
            prices: vec![0; moves],
            free: vec![0; moves],
            turn: 0,
            last: 0,
            low: u64::MAX,
            best: None,
        }
    }

    pub fn begin(&mut self, row: &[i8], rng: &mut Rng) {
        self.board.set(row);
        self.free.fill(0);
        self.turn = 0;
        let moves = self.prices.len();
        self.last = (moves * RUN.0 + rng.below(moves * RUN.1 + 1)) as u32 / 2 + 1;
        self.low = self.board.energy();
        self.keep();
    }

    fn keep(&mut self) {
        let energy = self.board.energy();
        if self.best.as_ref().is_none_or(|(e, _)| energy < *e) {
            self.best = Some((energy, self.board.row()));
        }
    }

    /// One move, after a fresh start with these first signs if the last run is over. Returns the work done.
    pub fn go_on(&mut self, first: &[i8], rng: &mut Rng) -> u64 {
        if self.turn >= self.last {
            let mut row = first.to_vec();
            row.resize_with(
                self.board.length(),
                || if rng.below(2) == 0 { 1 } else { -1 },
            );
            self.begin(&row, rng);
        }
        self.go(rng)
    }

    fn go(&mut self, rng: &mut Rng) -> u64 {
        self.board.prices(&mut self.prices);
        // A move that was made lately is still fine if it gives the lowest energy of this run.
        let wanted = self.low as i64 - self.board.energy() as i64;
        let (mut choice, mut least, mut ties) = (None, i32::MAX, 0);
        for (i, (price, free)) in self.prices.iter().zip(&self.free).enumerate() {
            if *price > least || (*free > self.turn && i64::from(*price) >= wanted) {
                continue;
            }
            if *price < least {
                (least, ties) = (*price, 0);
            }
            // Among equal moves every one has the same chance.
            ties += 1;
            if ties == 1 || rng.below(ties) == 0 {
                choice = Some(i);
            }
        }
        self.turn += 1;
        if let Some(i) = choice {
            self.board.make(i);
            let moves = self.prices.len();
            self.free[i] = self.turn + (moves / REST.0 + rng.below(moves / REST.1 + 1)) as u32 + 1;
            if self.board.energy() < self.low {
                self.low = self.board.energy();
                self.keep();
            }
        }
        self.board.work()
    }
}

const RUN: (usize, usize) = (2, 4);
const REST: (usize, usize) = (32, 16);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labs::energy;

    /// Every price of every move against the energy counted from nothing, along a random path.
    fn follow(mut board: impl Board, held: usize, mirrored: bool) {
        let (length, mut rng) = (board.length(), Rng::new(5));
        let mut prices = vec![0; board.moves()];
        let row: Vec<i8> = (0..length)
            .map(|_| if rng.below(2) == 0 { 1 } else { -1 })
            .collect();
        board.set(&row);
        for _ in 0..40 {
            let row = board.row();
            assert_eq!(energy(&row), board.energy());
            board.prices(&mut prices);
            for (which, price) in prices.iter().enumerate() {
                let (mut other, place) = (row.clone(), held + which);
                other[place] = -other[place];
                if mirrored && place != length / 2 {
                    other[length - 1 - place] = -other[length - 1 - place];
                }
                assert_eq!(
                    energy(&other) as i64 - energy(&row) as i64,
                    i64::from(*price),
                    "{length} signs, move {which}"
                );
            }
            board.make(rng.below(prices.len()));
        }
    }

    #[test]
    fn every_move_changes_the_energy_by_its_price() {
        // Shorter and longer than one group of lanes, and right at its border.
        for length in [3, 4, 5, 8, 15, 16, 17, 32, 33, 47] {
            follow(Free::new(length, 0), 0, false);
            follow(Free::new(length, length / 3), length / 3, false);
            if length % 2 == 1 {
                follow(Mirror::new(length), 0, true);
            }
        }
    }

    #[test]
    fn a_change_of_all_echoes_fits_into_sixteen_bits_for_the_longest_row() {
        // All pluses give the largest sums there are.
        let length = 2_047;
        let mut boards: [Box<dyn Board>; 2] = [
            Box::new(Free::new(length, 0)),
            Box::new(Mirror::new(length)),
        ];
        for board in &mut boards {
            board.set(&vec![1; length]);
            for which in [0, 1, 511, 1_022, 1_023, 7] {
                board.make(which);
                assert_eq!(board.energy(), energy(&board.row()));
            }
            let mut prices = vec![0; board.moves()];
            board.prices(&mut prices);
            let before = board.energy() as i64;
            board.make(300);
            assert_eq!(board.energy() as i64 - before, i64::from(prices[300]));
            assert_eq!(board.energy(), energy(&board.row()));
        }
    }
}
