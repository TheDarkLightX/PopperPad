//! Covering arrays: a short list of tests in which every few settings meet in every combination.
//!
//! One list: `{"strength": t, "settings": k, "positions": v, "beat": rows}`. Any `t` of the `k` settings have to show
//! all `v^t` combinations of their positions somewhere in the list. An answer is the list of tests, each with one
//! position from 0 for every setting.
//!
//! A [`Library`] of lists is dealt out one by one: `{"cells": [[t, k, v, rows], ...]}`. One shard is one cell, and its
//! answer is a list with at most that many rows, so every unit has its own complete certificate, the list itself. What
//! cannot be dealt out is "how short can it get", because no short certificate shows that nothing shorter exists.

use crate::read::{fewer, items, no_shard, rows, small};
use crate::rng::Rng;
use crate::{field, written, Cut, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, uint, Fields};
use popperpad_core::{object, Json, Result};

/// Published tables stop at 6 settings meeting, and faults that need more are hardly ever seen.
const MOST_STRENGTH: u64 = 6;
const MOST_SETTINGS: u64 = 64;
const MOST_POSITIONS: u64 = 16;
/// Groups of settings times rows. A check looks at each once, in well under a tenth of a second, and a search keeps six
/// bytes for each combination of a group, of which there are at most as many as rows.
const MOST_LOOKS: u64 = 10_000_000;
/// Positions in one answer. The size of an answer is checked as well, see [`Cell::new`].
const MOST_PLACES: u64 = 120_000;
/// The settings of a game travel in one short line.
const MOST_CELLS: usize = 256;

/// One list, as short as possible.
pub struct Covering;
/// Many lists, each at most as long as asked.
pub struct Library;

/// t, k, v and the number of rows to beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub strength: usize,
    pub settings: usize,
    pub positions: u8,
    pub beat: usize,
}

impl Cell {
    pub(crate) fn new([strength, settings, positions, beat]: [u64; 4]) -> Result<Self> {
        if !(2..=MOST_STRENGTH).contains(&strength)
            || !(strength..=MOST_SETTINGS).contains(&settings)
            || !(2..=MOST_POSITIONS).contains(&positions)
        {
            return bad("these numbers of settings and positions are outside what is allowed");
        }
        let every = positions.pow(strength as u32);
        if beat < every {
            return bad(format!("no list can be shorter than {every} tests"));
        }
        if beat > MOST_LOOKS / groups(settings, strength) || beat * settings > MOST_PLACES {
            return bad("this list would be too long to check quickly");
        }
        // Each row is written with brackets, and a position may take two digits and a comma.
        let digits = if positions > 10 { 3 } else { 2 };
        if beat * (settings * digits + 2) + 2 > crate::MAX_ANSWER as u64 {
            return bad("a list this long could not be sent");
        }
        let cell = Self {
            strength: strength as usize,
            settings: settings as usize,
            positions: positions as u8,
            beat: beat as usize,
        };
        crate::read::possible(beat, cell.proved(), true)?;
        Ok(cell)
    }

    /// The fewest tests, where that is proved: K. A. Bush (1952) when the positions are a prime power q, at most q
    /// settings meet and there are at most q + 1 settings; Daniel Kleitman and Joel Spencer (1973) for two switches at a
    /// time; and the computer searches of Kokkala and others (2019) and of Hiess and Kampel (2025).
    pub(crate) fn proved(&self) -> Option<u64> {
        let (t, k, v) = (
            self.strength as u64,
            self.settings as u64,
            u64::from(self.positions),
        );
        let prime_power = [2, 3, 4, 5, 7, 8, 9, 11, 13, 16].contains(&v);
        if prime_power && t <= v && k <= v + 1 {
            return Some(v.pow(t as u32));
        }
        match (t, v) {
            (2, 2) => (2..).find(|n: &u64| binomial(n - 1, n.div_ceil(2)) >= k),
            (2, 3) if k == 10 => Some(14),
            (2, 3) if (11..=20).contains(&k) => Some(15),
            (3, 2) if (17..=20).contains(&k) => Some(18),
            (4, 2) if k == 18 => Some(36),
            _ => None,
        }
    }

    /// Combinations of positions in one group.
    fn every(&self) -> usize {
        usize::from(self.positions).pow(self.strength as u32)
    }
}

/// `n` choose `k`, for the small numbers here.
fn binomial(n: u64, k: u64) -> u64 {
    if k > n {
        return 0;
    }
    (1..=k.min(n - k)).fold(1_u64, |out, i| out.saturating_mul(n - k.min(n - k) + i) / i)
}

/// `n` choose `k`, which is small here.
fn groups(n: u64, k: u64) -> u64 {
    (1..=k).fold(1, |out, i| out * (n - k + i) / i)
}

fn one(params: &Json) -> Result<Cell> {
    let names = ["strength", "settings", "positions", "beat"];
    let fields = Fields::of(params, &names, "test list problem")?;
    let mut numbers = [0; 4];
    for (number, name) in numbers.iter_mut().zip(names) {
        *number = fields.uint(name)?;
    }
    Cell::new(numbers)
}

fn cells(params: &Json) -> Result<Vec<Cell>> {
    let fields = Fields::of(params, &["cells"], "library of test lists")?;
    let cells = items(fields.at("cells"), 1..=MOST_CELLS)?
        .iter()
        .map(|cell| {
            let row = items(cell, 4..=4)?;
            let mut numbers = [0; 4];
            for (number, value) in numbers.iter_mut().zip(row) {
                *number = uint(value, MOST_PLACES)?;
            }
            Cell::new(numbers)
        })
        .collect::<Result<Vec<_>>>()?;
    // A list for at least as many settings, at least as many meeting, answers a smaller cell as well once columns are
    // dropped, if it is short enough. No list is shorter than v^t, so a wider cell that could be that short makes one
    // list pay twice. The same cell twice is caught too.
    for (i, a) in cells.iter().enumerate() {
        let implied = |b: &Cell| {
            b.positions == a.positions
                && b.strength >= a.strength
                && b.settings >= a.settings
                && b.every() <= a.beat
        };
        if cells.iter().enumerate().any(|(j, b)| j != i && implied(b)) {
            return bad("one cell of this library follows from another one");
        }
    }
    Ok(cells)
}

fn cell(params: &Json, shard: Option<u64>) -> Result<Cell> {
    let cells = cells(params)?;
    let at = usize::try_from(shard.unwrap_or(0)).unwrap_or(usize::MAX);
    cells
        .get(at)
        .map_or_else(|| bad("there is no such piece"), |cell| Ok(*cell))
}

fn read(cell: &Cell, answer: &Json) -> Result<Vec<Vec<u8>>> {
    let rows = items(answer, 0..=MOST_PLACES as usize / cell.settings)?;
    fewer(cell.beat as u64, rows.len() as u64, "tests")?;
    rows.iter()
        .map(|row| small(row, cell.settings..=cell.settings, cell.positions - 1))
        .collect()
}

/// The first group of settings that misses a combination.
pub fn gap(cell: &Cell, rows: &[Vec<u8>]) -> Option<Vec<usize>> {
    let columns: Vec<Vec<u8>> = (0..cell.settings)
        .map(|c| rows.iter().map(|row| row[c]).collect())
        .collect();
    let start = vec![0_u32; rows.len()];
    let mut seen = vec![0_u64; cell.every().div_ceil(64)];
    let mut group = Vec::with_capacity(cell.strength);
    misses(cell, &columns, &start, &mut group, &mut seen).then_some(group)
}

/// `codes` has the combination each row shows in `group`, written as a number in base v.
fn misses(
    cell: &Cell,
    columns: &[Vec<u8>],
    codes: &[u32],
    group: &mut Vec<usize>,
    seen: &mut [u64],
) -> bool {
    let from = group.last().map_or(0, |last| last + 1);
    let left = cell.strength - group.len();
    for c in from..=cell.settings - left {
        group.push(c);
        let next = codes
            .iter()
            .zip(&columns[c])
            .map(|(code, level)| code * u32::from(cell.positions) + u32::from(*level));
        if left > 1 {
            if misses(cell, columns, &next.collect::<Vec<_>>(), group, seen) {
                return true;
            }
        } else {
            seen.fill(0);
            for code in next {
                seen[code as usize / 64] |= 1 << (code % 64);
            }
            if seen.iter().map(|word| word.count_ones()).sum::<u32>() != cell.every() as u32 {
                return true;
            }
        }
        group.pop();
    }
    false
}

/// The rows of a list that covers everything.
fn checked(cell: &Cell, answer: &Json) -> Result<Vec<Vec<u8>>> {
    let rows = read(cell, answer)?;
    if let Some(group) = gap(cell, &rows) {
        let names: Vec<String> = group.iter().map(|c| (c + 1).to_string()).collect();
        return bad(format!(
            "settings {} never meet in one of their combinations",
            names.join(" and ")
        ));
    }
    Ok(rows)
}

fn drawn(cell: &Cell, answer: &Json) -> Result<Json> {
    // A screen shows about sixty rows. The rest is in the answer.
    let list = items(answer, 0..=MOST_PLACES as usize)?;
    let shown = list
        .iter()
        .take(60)
        .map(|row| small(row, 0..=cell.settings, u8::MAX))
        .collect::<Result<Vec<_>>>()?;
    let note = format!(
        "{} tests. Each row is one test, each column one setting.",
        list.len()
    );
    Ok(object! {"kind" => "grid", "cells" => rows(&shown), "note" => note})
}

/// One pass over all combinations a hundred times, at ten million looks a second.
fn seconds(cell: &Cell) -> u64 {
    1 + groups(cell.settings as u64, cell.strength as u64) * cell.beat as u64 / 100_000
}

impl Family for Covering {
    fn name(&self) -> &'static str {
        "covering-array"
    }

    fn title(&self) -> &'static str {
        "Short test lists"
    }

    fn about(&self) -> &'static str {
        "A list of tests in which any two, or any three, settings meet in every combination. Most faults in software and \
         devices need only a few settings to meet, so such a list finds them with a tiny part of all tests. For most sizes \
         nobody knows how short it can be."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Relay), Use::Game(Play::Duel), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        one(params).map(|_| ())
    }

    fn fits(&self, play: Play, params: &Json) -> Result<()> {
        let cell = one(params)?;
        crate::read::beatable(play, cell.beat as u64, cell.proved(), true)
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        no_shard(shard)?;
        let cell = one(params)?;
        Ok((cell.beat - checked(&cell, answer)?.len()) as u64)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let cell = one(params)?;
        let start = start.map(|answer| checked(&cell, answer)).transpose()?;
        Ok(Box::new(Shrink::new(cell, start, false, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        drawn(&one(params)?, answer)
    }

    fn example(&self) -> Json {
        object! {"strength" => 2_u64, "settings" => 6_u64, "positions" => 3_u64, "beat" => 15_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        one(params).map_or(0, |cell| seconds(&cell))
    }

    fn piece(&self) -> &'static str {
        "list"
    }

    fn cause(&self) -> &'static str {
        "Safer devices"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        one(params).map_or_else(
            |_| self.title().to_owned(),
            |cell| {
                format!(
                    "Looking for fewer than {} tests that cover every {} of {} settings with {} positions",
                    cell.beat, cell.strength, cell.settings, cell.positions
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "tests saved"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        one(params).map_or_else(
            |_| score.to_string(),
            |cell| format!("{} tests", (cell.beat as u64).saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "strength",
                "Settings that have to meet",
                2,
                MOST_STRENGTH,
                "2 finds most faults, 3 nearly all.",
            ),
            field(
                "settings",
                "Settings",
                2,
                MOST_SETTINGS,
                "How many things can be set.",
            ),
            field(
                "positions",
                "Positions of each setting",
                2,
                MOST_POSITIONS,
                "Two for a switch.",
            ),
            field(
                "beat",
                "Tests in the list to beat",
                4,
                MOST_LOOKS,
                "The shortest list you know of.",
            ),
        ])
    }
}

impl Family for Library {
    fn name(&self) -> &'static str {
        "covering-library"
    }

    fn title(&self) -> &'static str {
        "A library of test lists"
    }

    fn about(&self) -> &'static str {
        "Test lists for many sizes, each at most as long as asked. The best tables in public give the lengths and often not \
         the lists. A library of checked lists is something people can use. It does not show that shorter ones cannot \
         exist."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Sweep), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        cells(params).map(|_| ())
    }

    fn cut(&self, params: &Json) -> Result<Cut> {
        Ok(Cut {
            size: 1,
            count: cells(params)?.len() as u64,
        })
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        checked(&cell(params, shard)?, answer).map(|_| 1)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        let cell = cell(params, shard)?;
        let start = start.map(|answer| checked(&cell, answer)).transpose()?;
        Ok(Box::new(Shrink::new(cell, start, true, seed)))
    }

    fn picture(&self, params: &Json, shard: Option<u64>, answer: &Json) -> Result<Json> {
        drawn(&cell(params, shard)?, answer)
    }

    fn example(&self) -> Json {
        object! {"cells" => vec![vec![2_u64, 5, 3, 13], vec![3, 5, 2, 11], vec![2, 8, 2, 6]]}
    }

    fn estimate(&self, params: &Json, shard: Option<u64>) -> u64 {
        cell(params, shard).map_or(0, |cell| seconds(&cell))
    }

    fn piece(&self) -> &'static str {
        "list"
    }

    fn cause(&self) -> &'static str {
        "Safer devices"
    }

    fn describe(&self, params: &Json, shard: Option<u64>) -> String {
        cell(params, shard).map_or_else(
            |_| self.title().to_owned(),
            |cell| {
                format!(
                    "Looking for at most {} tests that cover every {} of {} settings with {} positions",
                    cell.beat, cell.strength, cell.settings, cell.positions
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "lists"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        format!("{score} lists")
    }

    fn fields(&self) -> Json {
        Json::Array(vec![written(
            "cells",
            "Lists wanted",
            "json",
            "One row for each list: how many settings meet, settings, positions, and the most tests.",
        )])
    }
}

/// One group of settings that contains a given setting.
struct Group {
    /// Where its combinations begin in the big table.
    base: u32,
    /// The value of a step in the given setting.
    weight: u32,
    /// The other settings and the value of a step in each.
    others: Vec<(u8, u32)>,
}

/// Start from a list that covers everything, take a row away, and repair the rest by changing one position at a time.
///
/// The repair is Kari Nurmela's tabu search (Discrete Applied Mathematics 138, 2004): pick a missing combination, look
/// at the rows that are one change away from it, and take the best change that was not made just before.
struct Shrink {
    cell: Cell,
    /// Stop at the first good list, for a cell of a library.
    enough: bool,
    groups: Vec<Vec<u8>>,
    through: Vec<Vec<Group>>,
    rng: Rng,
    best: Option<Vec<Vec<u8>>>,
    rows: Vec<Vec<u8>>,
    /// How many rows show each combination of each group.
    shown: Vec<u16>,
    /// The combinations no row shows, and where each one is in that list.
    missing: Vec<u32>,
    place: Vec<u32>,
    /// The turn until which a position of a row stays as it is.
    fixed: Vec<u64>,
    turn: u64,
    /// The fewest missing since the last fresh start, and when that was.
    low: usize,
    low_turn: u64,
    done: u64,
    over: bool,
}

const NOWHERE: u32 = u32::MAX;

impl Shrink {
    fn new(cell: Cell, start: Option<Vec<Vec<u8>>>, enough: bool, seed: u64) -> Self {
        let mut groups = Vec::new();
        let mut group: Vec<u8> = (0..cell.strength as u8).collect();
        loop {
            groups.push(group.clone());
            let k = cell.settings;
            let Some(i) = (0..cell.strength)
                .rev()
                .find(|i| usize::from(group[*i]) < k - cell.strength + i)
            else {
                break;
            };
            group[i] += 1;
            for j in i + 1..cell.strength {
                group[j] = group[j - 1] + 1;
            }
        }
        let weight = |i: usize| u32::from(cell.positions).pow((cell.strength - 1 - i) as u32);
        let mut through: Vec<Vec<Group>> = (0..cell.settings).map(|_| Vec::new()).collect();
        for (index, group) in groups.iter().enumerate() {
            for (i, c) in group.iter().enumerate() {
                let others = (0..cell.strength).filter(|j| *j != i);
                through[usize::from(*c)].push(Group {
                    base: (index * cell.every()) as u32,
                    weight: weight(i),
                    others: others.map(|j| (group[j], weight(j))).collect(),
                });
            }
        }
        let table = groups.len() * cell.every();
        let mut out = Self {
            cell,
            enough,
            groups,
            through,
            rng: Rng::new(seed),
            best: None,
            rows: Vec::new(),
            shown: vec![0; table],
            missing: Vec::new(),
            place: vec![NOWHERE; table],
            fixed: Vec::new(),
            turn: 0,
            low: usize::MAX,
            low_turn: 0,
            done: 0,
            over: false,
        };
        let first = start.or_else(|| polynomials(&cell));
        match first {
            Some(rows) => {
                out.load(rows);
                out.covered();
            }
            None => out.load(Vec::new()),
        }
        out
    }

    fn load(&mut self, rows: Vec<Vec<u8>>) {
        self.shown.fill(0);
        for row in &rows {
            for (index, group) in self.groups.iter().enumerate() {
                self.shown[index * self.cell.every() + code(&self.cell, group, row)] += 1;
            }
        }
        self.missing.clear();
        self.place.fill(NOWHERE);
        for at in 0..self.shown.len() as u32 {
            if self.shown[at as usize] == 0 {
                self.add_missing(at);
            }
        }
        self.fixed = vec![0; rows.len() * self.cell.settings];
        self.rows = rows;
        self.low = self.missing.len();
        self.low_turn = self.turn;
    }

    fn add_missing(&mut self, at: u32) {
        self.place[at as usize] = self.missing.len() as u32;
        self.missing.push(at);
    }

    fn drop_missing(&mut self, at: u32) {
        let i = self.place[at as usize] as usize;
        self.place[at as usize] = NOWHERE;
        let last = self.missing.pop().expect("this one is missing");
        if last != at {
            self.missing[i] = last;
            self.place[last as usize] = i as u32;
        }
    }

    /// How many more combinations are missing after a change.
    fn change(&self, row: usize, c: usize, to: u8) -> i32 {
        let (row, mut more) = (&self.rows[row], 0);
        let from = u32::from(row[c]);
        for group in &self.through[c] {
            let rest = group.others.iter().fold(group.base, |sum, (c, weight)| {
                sum + u32::from(row[usize::from(*c)]) * weight
            });
            let old = self.shown[(rest + from * group.weight) as usize];
            let new = self.shown[(rest + u32::from(to) * group.weight) as usize];
            more += i32::from(old == 1) - i32::from(new == 0);
        }
        more
    }

    fn set(&mut self, row: usize, c: usize, to: u8) {
        let from = u32::from(self.rows[row][c]);
        for i in 0..self.through[c].len() {
            let group = &self.through[c][i];
            let rest = group.others.iter().fold(group.base, |sum, (c, weight)| {
                sum + u32::from(self.rows[row][usize::from(*c)]) * weight
            });
            let (old, new) = (
                rest + from * group.weight,
                rest + u32::from(to) * group.weight,
            );
            self.shown[old as usize] -= 1;
            if self.shown[old as usize] == 0 {
                self.add_missing(old);
            }
            if self.shown[new as usize] == 0 {
                self.drop_missing(new);
            }
            self.shown[new as usize] += 1;
        }
        self.rows[row][c] = to;
    }

    fn any_missing(&mut self) -> Vec<(usize, u8)> {
        let at = self.rng.pick(&self.missing);
        self.unpack(at)
    }

    /// The settings and positions of a combination.
    fn unpack(&self, at: u32) -> Vec<(usize, u8)> {
        let every = self.cell.every();
        let (group, mut code) = (&self.groups[at as usize / every], at as usize % every);
        let base = usize::from(self.cell.positions);
        let mut out: Vec<(usize, u8)> = group
            .iter()
            .rev()
            .map(|c| {
                let level = code % base;
                code /= base;
                (usize::from(*c), level as u8)
            })
            .collect();
        out.reverse();
        out
    }

    /// Add one row, chosen to show as much as possible that is missing. Returns the work done.
    fn grow(&mut self) -> u64 {
        // More tries make better rows, and the repair does the rest.
        const TRIES: usize = 8;
        let (k, v) = (self.cell.settings, self.cell.positions);
        let mut best: Option<(i32, Vec<u8>)> = None;
        self.fixed.extend(std::iter::repeat_n(0, k));
        self.rows.push(vec![0; k]);
        let row = self.rows.len() - 1;
        for _ in 0..TRIES {
            let want = self.any_missing();
            self.rows[row] = (0..k).map(|_| self.rng.below(v.into()) as u8).collect();
            for (c, level) in &want {
                self.rows[row][*c] = *level;
            }
            let mut order: Vec<usize> = (0..k)
                .filter(|c| want.iter().all(|(taken, _)| taken != c))
                .collect();
            self.rng.shuffle(&mut order);
            for c in order {
                let gains = (0..v).map(|level| (self.gain(row, c, level), self.rng.word(), level));
                self.rows[row][c] = gains
                    .collect::<Vec<_>>()
                    .into_iter()
                    .max()
                    .map_or(0, |g| g.2);
            }
            let gain = self.gain_of(row);
            if best.as_ref().is_none_or(|(most, _)| gain > *most) {
                best = Some((gain, self.rows[row].clone()));
            }
        }
        let (_, chosen) = best.expect("at least one try");
        for (index, group) in self.groups.iter().enumerate() {
            let at = index * self.cell.every() + code(&self.cell, group, &chosen);
            self.shown[at] += 1;
        }
        self.rows[row] = chosen;
        for index in 0..self.groups.len() {
            let at =
                index * self.cell.every() + code(&self.cell, &self.groups[index], &self.rows[row]);
            if self.shown[at] == 1 {
                self.drop_missing(at as u32);
            }
        }
        (TRIES * self.groups.len() * self.cell.strength * usize::from(v)) as u64
    }

    fn gain(&self, row: usize, c: usize, level: u8) -> i32 {
        let row = &self.rows[row];
        let shows = |group: &&Group| {
            let rest = group.others.iter().fold(group.base, |sum, (c, weight)| {
                sum + u32::from(row[usize::from(*c)]) * weight
            });
            self.shown[(rest + u32::from(level) * group.weight) as usize] == 0
        };
        self.through[c].iter().filter(shows).count() as i32
    }

    fn gain_of(&self, row: usize) -> i32 {
        let every = self.cell.every();
        let new = |(i, group): &(usize, &Vec<u8>)| {
            self.shown[i * every + code(&self.cell, group, &self.rows[row])] == 0
        };
        self.groups.iter().enumerate().filter(new).count() as i32
    }

    /// Everything is covered: keep the list if it is good enough, and go on with one row less.
    fn covered(&mut self) {
        let shorter = self
            .best
            .as_ref()
            .is_none_or(|best| self.rows.len() < best.len());
        if shorter && self.rows.len() <= self.cell.beat {
            self.best = Some(self.rows.clone());
        }
        let target = self
            .best
            .as_ref()
            .map_or(self.cell.beat, |best| best.len() - 1);
        self.over = target < self.cell.every() || (self.enough && self.best.is_some());
        if !self.over {
            self.cut_to(target);
        }
    }

    /// Take away the rows that show the least that no other row shows.
    fn cut_to(&mut self, target: usize) {
        let mut rows = std::mem::take(&mut self.rows);
        while rows.len() > target {
            let alone = |row: &Vec<u8>| {
                let only = |(i, group): &(usize, &Vec<u8>)| {
                    self.shown[i * self.cell.every() + code(&self.cell, group, row)] == 1
                };
                self.groups.iter().enumerate().filter(only).count()
            };
            let least = (0..rows.len())
                .min_by_key(|i| (alone(&rows[*i]), *i))
                .expect("there are rows left");
            let row = rows.swap_remove(least);
            for (i, group) in self.groups.iter().enumerate() {
                self.shown[i * self.cell.every() + code(&self.cell, group, &row)] -= 1;
            }
        }
        self.load(rows);
    }

    /// One change toward a missing combination. Returns the work done.
    fn repair(&mut self) -> u64 {
        self.turn += 1;
        let want = self.any_missing();
        let mut choice: Option<(i32, u64, usize, usize, u8)> = None;
        let mut looked = 0;
        for row in 0..self.rows.len() {
            let mut off = want
                .iter()
                .filter(|(c, level)| self.rows[row][*c] != *level);
            let (Some((c, level)), None) = (off.next(), off.next()) else {
                continue;
            };
            looked += 1;
            let more = self.change(row, *c, *level);
            let fixed = self.fixed[row * self.cell.settings + c] > self.turn;
            if fixed && self.missing.len() as i32 + more >= self.low as i32 {
                continue;
            }
            let luck = self.rng.word();
            if choice.is_none_or(|(least, other, ..)| (more, luck) < (least, other)) {
                choice = Some((more, luck, row, *c, *level));
            }
        }
        if let Some((_, _, row, c, level)) = choice {
            self.set(row, c, level);
            // Nurmela found lengths from 1 to 10 to work best.
            self.fixed[row * self.cell.settings + c] = self.turn + 1 + self.rng.below(10) as u64;
        } else {
            let row = self.rng.below(self.rows.len());
            for (c, level) in want {
                if self.rows[row][c] != level {
                    self.set(row, c, level);
                }
            }
        }
        if self.missing.len() < self.low {
            (self.low, self.low_turn) = (self.missing.len(), self.turn);
        }
        let size = self.through[0].len() * self.cell.strength;
        (self.rows.len() * 2 + (looked + 2) * size) as u64
    }

    /// Nothing better for a long time: replace a few rows and try again from there.
    fn shake(&mut self) {
        for _ in 0..1 + self.rows.len() / 10 {
            let row = self.rng.below(self.rows.len());
            for c in 0..self.cell.settings {
                let level = self.rng.below(self.cell.positions.into()) as u8;
                if self.rows[row][c] != level {
                    self.set(row, c, level);
                }
            }
        }
        (self.low, self.low_turn) = (self.missing.len(), self.turn);
    }

    /// Turns without progress before a shake. Long enough to try every position of every row a few dozen times.
    fn patience(&self) -> u64 {
        40 * (self.rows.len() * self.cell.settings) as u64 + 20_000
    }
}

impl Search for Shrink {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work && !self.over {
            // Grow until the list to beat is reached, then repair.
            let full = self.best.is_some() || self.rows.len() >= self.cell.beat;
            if self.missing.is_empty() {
                self.covered();
                spent += (self.rows.len() * self.groups.len()) as u64;
            } else if !full {
                spent += self.grow();
            } else {
                spent += self.repair();
                if self.turn - self.low_turn > self.patience() {
                    self.shake();
                }
            }
        }
        self.done += spent;
        let score = |rows: &Vec<Vec<u8>>| {
            if self.enough {
                1
            } else {
                (self.cell.beat - rows.len()) as u64
            }
        };
        Progress {
            done: self.done,
            total: 0,
            best: self.best.as_ref().map(|list| Found {
                answer: rows(list),
                score: score(list),
            }),
            over: self.over,
        }
    }
}

fn code(cell: &Cell, group: &[u8], row: &[u8]) -> usize {
    group.iter().fold(0, |code, c| {
        code * usize::from(cell.positions) + usize::from(row[usize::from(*c)])
    })
}

/// For a prime number of positions and up to one setting more than that, polynomials give a perfect list (K. A. Bush,
/// 1952): a row for each polynomial of degree below t, with its value at every point and its leading coefficient.
pub(crate) fn polynomials(cell: &Cell) -> Option<Vec<Vec<u8>>> {
    let v = usize::from(cell.positions);
    let prime = (2..v).all(|d| v % d > 0);
    if !prime || cell.settings > v + 1 || cell.strength > v {
        return None;
    }
    let row = |mut n: usize| {
        let factors: Vec<usize> = (0..cell.strength)
            .map(|_| {
                let factor = n % v;
                n /= v;
                factor
            })
            .collect();
        let value = |x: usize| factors.iter().rev().fold(0, |sum, f| (sum * x + f) % v);
        (0..cell.settings)
            .map(|c| {
                if c < v {
                    value(c)
                } else {
                    factors[cell.strength - 1]
                }
            })
            .map(|level| level as u8)
            .collect()
    };
    Some((0..cell.every()).map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{finish, reach};
    use std::collections::BTreeSet;

    fn params(t: u64, k: u64, v: u64, beat: u64) -> Json {
        object! {"strength" => t, "settings" => k, "positions" => v, "beat" => beat}
    }

    /// Straight from the definition.
    fn covers(cell: &Cell, rows: &[Vec<u8>]) -> bool {
        let k = cell.settings as u32;
        (0_u32..1 << k)
            .filter(|set| set.count_ones() as usize == cell.strength)
            .all(|set| {
                let shown: BTreeSet<Vec<u8>> = rows
                    .iter()
                    .map(|row| {
                        (0..k)
                            .filter(|c| set >> c & 1 == 1)
                            .map(|c| row[c as usize])
                            .collect()
                    })
                    .collect();
                shown.len() == cell.every()
            })
    }

    #[test]
    fn the_check_agrees_with_the_definition() {
        let mut rng = Rng::new(5);
        let mut seen = [0, 0];
        for _ in 0..4_000 {
            let cell =
                Cell::new([2 + rng.below(2) as u64, 4 + rng.below(3) as u64, 2, 30]).unwrap();
            let rows: Vec<Vec<u8>> = (0..5 + rng.below(20))
                .map(|_| (0..cell.settings).map(|_| rng.below(2) as u8).collect())
                .collect();
            let good = covers(&cell, &rows);
            assert_eq!(gap(&cell, &rows).is_none(), good);
            seen[usize::from(good)] += 1;
        }
        assert!(seen.iter().all(|count| *count > 200), "{seen:?}");
    }

    #[test]
    fn small_cells_reach_their_proved_size_and_no_answer_goes_below() {
        // Exact values: K. A. Bush 1952 for the first two, Kleitman and Spencer 1973 for two positions.
        for (t, k, v, size) in [
            (2, 4, 3, 9),
            (3, 4, 3, 27),
            (2, 4, 2, 5),
            (2, 10, 2, 6),
            (2, 5, 3, 11),
        ] {
            let beat = size + 4;
            assert!(
                reach(&Covering, &params(t, k, v, beat), 4, 60_000_000),
                "{t} {k} {v}"
            );
        }
        // Every list of 5 tests for 5 switches, up to the order of its rows and the names of the positions: none works,
        // which is why `Cell::new` refuses to ask for one.
        assert!(Cell::new([2, 5, 2, 5]).is_err());
        let cell = Cell {
            strength: 2,
            settings: 5,
            positions: 2,
            beat: 5,
        };
        let mut pick = [0_u32; 4];
        let mut tried = 0;
        loop {
            let rows: Vec<Vec<u8>> = std::iter::once(0)
                .chain(pick)
                .map(|n| (0..5).map(|c| (n >> c & 1) as u8).collect())
                .collect();
            assert!(gap(&cell, &rows).is_some());
            tried += 1;
            let Some(i) = (0..4).rev().find(|i| pick[*i] < 31) else {
                break;
            };
            let next = pick[i] + 1;
            pick[i..].fill(next);
        }
        assert_eq!(tried, 52_360);
    }

    #[test]
    fn a_library_is_dealt_cell_by_cell() {
        let library = object! {"cells" => vec![vec![2_u64, 5, 3, 13], vec![3, 5, 2, 11]]};
        assert_eq!(Library.cut(&library).unwrap(), Cut { size: 1, count: 2 });
        for shard in 0..2 {
            let mut search = Library.find(&library, Some(shard), 1, None).unwrap();
            let last = (0..1_000)
                .map(|_| search.step(100_000))
                .find(|p| p.over)
                .unwrap();
            let found = last.best.unwrap();
            assert_eq!(
                Library
                    .check(&library, Some(shard), &found.answer, None)
                    .unwrap(),
                1
            );
            assert!(Library
                .check(&library, Some(1 - shard), &found.answer, None)
                .is_err());
        }
        assert!(Library
            .check(&library, Some(2), &Json::Array(vec![]), None)
            .is_err());
        assert!(Covering.cut(&library).is_err());
        // A cell that a wider one answers, or a repeated one, is refused.
        for cells in [
            vec![vec![2_u64, 5, 3, 13], vec![2, 6, 3, 13]],
            vec![vec![2, 5, 3, 13], vec![2, 5, 3, 13]],
            vec![vec![2, 5, 2, 8], vec![3, 5, 2, 8]],
            // A list for 7 settings may have 12 tests, short enough for 5 settings.
            vec![vec![2, 5, 3, 12], vec![2, 7, 3, 13]],
        ] {
            assert!(Library.admit(&object! {"cells" => cells}).is_err());
        }
        // Lists for switches, three of which meet, have at least 8 tests: too many to answer a cell of 6.
        let apart = object! {"cells" => vec![vec![2_u64, 10, 2, 6], vec![3, 11, 2, 16]]};
        assert!(Library.admit(&apart).is_ok());
        assert!(Covering.admit(&params(4, 4, 13, 28_561)).is_err());
    }

    #[test]
    fn every_row_of_a_shortest_list_is_needed() {
        let settings = params(2, 4, 3, 9);
        let found = finish(&Covering, &settings, None).unwrap();
        let Json::Array(rows) = found.answer else {
            unreachable!()
        };
        for i in 0..rows.len() {
            let mut fewer = rows.clone();
            fewer.remove(i);
            assert!(Covering
                .check(&settings, None, &Json::Array(fewer), None)
                .is_err());
            let mut repeated = rows.clone();
            repeated[i] = rows[(i + 1) % rows.len()].clone();
            assert!(Covering
                .check(&settings, None, &Json::Array(repeated), None)
                .is_err());
        }
    }
}
