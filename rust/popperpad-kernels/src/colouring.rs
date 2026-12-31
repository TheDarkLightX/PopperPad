//! Graph colouring: colour the points so that no line joins two of one colour, with few colours.
//!
//! Settings `{"graph": "queens", "size": n, "beat": k}` for the n by n board where two squares are joined when a queen
//! moves from one to the other, or `{"graph": "lines", "points": n, "lines": [[a, b], ...], "beat": k}`. An answer has
//! one colour from 0 up for each point, row by row on a board. The score is how many colours fewer than `beat` it uses.

use crate::read::{items, no_shard, numbers};
use crate::rng::Rng;
use crate::{field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// 40 by 40 is 1,600 squares and about 85,000 lines, and the first open board is 27 by 27.
const MOST_BOARD: u64 = 40;
/// A list of lines travels in a game line of 16 KiB.
const MOST_POINTS: u64 = 1_000;
const MOST_LINES: usize = 1_500;

/// The fewest colours of the n by n queen graph for n = 1 to 26. <https://oeis.org/A088202>, read 2026-12-28. The
/// same page says that 27 is the first open case.
pub const QUEENS: [u8; 26] = [
    1, 4, 5, 5, 5, 7, 7, 9, 10, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
];

pub struct Colouring;

struct Graph {
    near: Vec<Vec<u32>>,
    beat: u64,
    board: Option<usize>,
}

/// The number to beat, the points, and the side of a board, without building the lines of a board.
fn header(params: &Json) -> Result<(u64, usize, Option<usize>)> {
    if params.get("graph").and_then(Json::as_str) == Some("queens") {
        let fields = Fields::of(params, &["graph", "size", "beat"], "board")?;
        let n = fields.between("size", 1, MOST_BOARD)? as usize;
        let beat = fields.between("beat", 1, (n * n) as u64)?;
        return Ok((beat, n * n, Some(n)));
    }
    // A list of lines is short, so reading it whole costs little.
    let graph = graph(params)?;
    Ok((graph.beat, graph.near.len(), None))
}

fn graph(params: &Json) -> Result<Graph> {
    match params.get("graph").and_then(Json::as_str) {
        Some("queens") => {
            let (beat, _, board) = header(params)?;
            let n = board.expect("a board has a side");
            let attack = |a: usize, b: usize| {
                let (r, c, s, d) = (a / n, a % n, b / n, b % n);
                r == s || c == d || r.abs_diff(s) == c.abs_diff(d)
            };
            let near = (0..n * n)
                .map(|a| {
                    (0..n * n)
                        .filter(|b| *b != a && attack(a, *b))
                        .map(|b| b as u32)
                        .collect()
                })
                .collect();
            Ok(Graph {
                near,
                beat,
                board: Some(n),
            })
        }
        Some("lines") => {
            let fields = Fields::of(params, &["graph", "points", "lines", "beat"], "graph")?;
            let points = fields.between("points", 1, MOST_POINTS)? as usize;
            let beat = fields.between("beat", 1, points as u64)?;
            let mut near: Vec<Vec<u32>> = vec![Vec::new(); points];
            let mut pairs = Vec::new();
            for line in items(fields.at("lines"), 0..=MOST_LINES)? {
                let pair = numbers(line, 2..=2, points as u64 - 1)?;
                if pair[0] >= pair[1] {
                    return bad("a line joins two different points, the smaller first");
                }
                pairs.push((pair[0], pair[1]));
                near[pair[0] as usize].push(pair[1] as u32);
                near[pair[1] as usize].push(pair[0] as u32);
            }
            pairs.sort_unstable();
            if pairs.windows(2).any(|w| w[0] == w[1]) {
                return bad("a line is listed twice");
            }
            Ok(Graph {
                near,
                beat,
                board: None,
            })
        }
        _ => bad("graph is \"queens\" or \"lines\""),
    }
}

fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let (beat, _, board) = header(params)?;
    let proved = board.and_then(|n| QUEENS.get(n - 1)).map(|f| u64::from(*f));
    Ok((beat, proved))
}

fn colours(graph: &Graph, answer: &Json) -> Result<Vec<u32>> {
    let points = graph.near.len();
    let colours = numbers(answer, points..=points, points as u64 - 1)?;
    Ok(colours.into_iter().map(|c| c as u32).collect())
}

fn used(colours: &[u32]) -> u64 {
    let mut seen = vec![false; colours.len()];
    colours.iter().for_each(|c| seen[*c as usize] = true);
    seen.iter().filter(|s| **s).count() as u64
}

impl Family for Colouring {
    fn name(&self) -> &'static str {
        "colouring"
    }

    fn title(&self) -> &'static str {
        "Colour a map with few colours"
    }

    fn about(&self) -> &'static str {
        "Colour the points so that no line joins two of one colour. Timetables and the registers of a processor are \
         coloured like this. On the board where queens attack, the fewest colours are known up to 26 by 26. For 27 by \
         27 nobody knows whether 27 colours are enough."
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
        let graph = graph(params)?;
        let colours = colours(&graph, answer)?;
        for (a, near) in graph.near.iter().enumerate() {
            if let Some(b) = near.iter().find(|b| colours[**b as usize] == colours[a]) {
                return bad(format!(
                    "points {} and {} are joined and have the same colour",
                    a + 1,
                    b + 1
                ));
            }
        }
        crate::read::fewer(graph.beat, used(&colours), "colours")
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let graph = graph(params)?;
        let start = match start {
            Some(answer) => {
                self.check(params, None, answer, None)?;
                Some(colours(&graph, answer)?)
            }
            None => None,
        };
        Ok(Box::new(Tabu::new(graph, start, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let graph = graph(params)?;
        let colours = colours(&graph, answer)?;
        let note = format!("{} colours", used(&colours));
        Ok(match graph.board {
            Some(n) => {
                let rows: Vec<Json> = colours
                    .chunks(n)
                    .map(|row| Json::from(row.iter().map(|c| u64::from(*c)).collect::<Vec<_>>()))
                    .collect();
                object! {"kind" => "grid", "cells" => rows, "note" => note}
            }
            None => {
                let edges: Vec<Json> = graph
                    .near
                    .iter()
                    .enumerate()
                    .flat_map(|(a, near)| {
                        near.iter()
                            .filter(move |b| **b as usize > a)
                            .map(move |b| Json::from(vec![a as u64, u64::from(*b)]))
                    })
                    .collect();
                let tones: Vec<u64> = colours.iter().map(|c| u64::from(*c)).collect();
                object! {"kind" => "graph", "n" => colours.len() as u64, "edges" => edges, "colours" => tones, "note" => note}
            }
        })
    }

    fn example(&self) -> Json {
        object! {"graph" => "queens", "size" => 7_u64, "beat" => 9_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        header(params).map_or(0, |(_, points, _)| 1 + points as u64 / 50)
    }

    fn piece(&self) -> &'static str {
        "colouring"
    }

    fn cause(&self) -> &'static str {
        "Better timetables"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        match header(params) {
            Ok((beat, _, Some(n))) => {
                format!("Colouring the {n} by {n} queen board with fewer than {beat} colours")
            }
            Ok((beat, points, None)) => {
                format!("Colouring {points} points with fewer than {beat} colours")
            }
            Err(_) => self.title().to_owned(),
        }
    }

    fn measure(&self) -> &'static str {
        "colours saved"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        header(params).map_or_else(
            |_| score.to_string(),
            |(beat, _, _)| format!("{} colours", beat.saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "size",
                "Squares on a side of the board",
                1,
                MOST_BOARD,
                "27 is the first board nobody has settled.",
            ),
            field(
                "beat",
                "Colours to beat",
                1,
                MOST_BOARD * MOST_BOARD,
                "The fewest you know of.",
            ),
        ])
    }
}

/// Tabucol (Alain Hertz and Dominique de Werra, 1987, with the tenure of Philippe Galinier and Jin-Kao Hao): with a
/// fixed number of colours, recolour one point of a clash at a time, the change that removes the most clashes and was
/// not undone just before. When nothing clashes, keep it and try with one colour less.
struct Tabu {
    graph: Graph,
    rng: Rng,
    k: usize,
    colour: Vec<u32>,
    /// For each point and colour: how many neighbours have it.
    near_with: Vec<u32>,
    clashes: u64,
    /// For each point and colour: the turn until which taking it is barred.
    barred: Vec<u64>,
    turn: u64,
    best: Option<Vec<u32>>,
    done: u64,
}

impl Tabu {
    fn new(graph: Graph, start: Option<Vec<u32>>, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let first = start.unwrap_or_else(|| greedy(&graph, &mut rng));
        let mut tabu = Self {
            k: 0,
            colour: Vec::new(),
            near_with: Vec::new(),
            clashes: 0,
            barred: Vec::new(),
            turn: 0,
            best: None,
            done: 0,
            rng,
            graph,
        };
        let k = used(&first) as usize;
        if k as u64 <= tabu.graph.beat {
            tabu.best = Some(first.clone());
        }
        tabu.start(k.saturating_sub(1).max(1), first);
        tabu
    }

    /// Try with `k` colours, from a colouring whose larger colours are spread at random.
    fn start(&mut self, k: usize, mut colour: Vec<u32>) {
        let points = self.graph.near.len();
        for c in &mut colour {
            if *c as usize >= k {
                *c = self.rng.below(k) as u32;
            }
        }
        self.k = k;
        self.near_with = vec![0; points * k];
        for (a, near) in self.graph.near.iter().enumerate() {
            for b in near {
                self.near_with[a * k + colour[*b as usize] as usize] += 1;
            }
        }
        self.clashes = (0..points)
            .map(|a| u64::from(self.near_with[a * k + colour[a] as usize]))
            .sum::<u64>()
            / 2;
        self.barred = vec![0; points * k];
        self.colour = colour;
    }

    /// One recolouring. Returns the work done.
    fn move_one(&mut self) -> u64 {
        let (k, points) = (self.k, self.graph.near.len());
        self.turn += 1;
        let mut choice: Option<(i64, u64, usize, usize)> = None;
        for a in 0..points {
            let mine = self.near_with[a * k + self.colour[a] as usize];
            if mine == 0 {
                continue;
            }
            for c in 0..k {
                if c == self.colour[a] as usize {
                    continue;
                }
                let change = i64::from(self.near_with[a * k + c]) - i64::from(mine);
                // A barred move is allowed when it gives fewer clashes than ever before at this k.
                let allowed =
                    self.barred[a * k + c] <= self.turn || (self.clashes as i64 + change) == 0;
                if !allowed {
                    continue;
                }
                let luck = self.rng.word();
                if choice.is_none_or(|(best, l, ..)| (change, luck) < (best, l)) {
                    choice = Some((change, luck, a, c));
                }
            }
        }
        let work = (points * k) as u64;
        let Some((change, _, a, c)) = choice else {
            return work;
        };
        let old = self.colour[a] as usize;
        for b in &self.graph.near[a] {
            let b = *b as usize;
            self.near_with[b * k + old] -= 1;
            self.near_with[b * k + c] += 1;
        }
        self.colour[a] = c as u32;
        self.clashes = (self.clashes as i64 + change) as u64;
        // Galinier and Hao: a tenure of 0.6 times the clashes plus a random part up to 10.
        self.barred[a * k + old] =
            self.turn + 1 + self.rng.below(10) as u64 + self.clashes * 6 / 10;
        work + self.graph.near[a].len() as u64
    }
}

impl Tabu {
    fn reached(&self) -> bool {
        let fewest = self
            .graph
            .board
            .and_then(|n| QUEENS.get(n - 1))
            .map(|f| u64::from(*f));
        self.best
            .as_ref()
            .is_some_and(|best| Some(used(best)) == fewest)
    }
}

/// Each point in turn takes the smallest colour its neighbours leave, in a random order.
fn greedy(graph: &Graph, rng: &mut Rng) -> Vec<u32> {
    let points = graph.near.len();
    let mut order: Vec<usize> = (0..points).collect();
    rng.shuffle(&mut order);
    let mut colour = vec![u32::MAX; points];
    for a in order {
        let taken: Vec<u32> = graph.near[a].iter().map(|b| colour[*b as usize]).collect();
        colour[a] = (0..).find(|c| !taken.contains(c)).unwrap_or(0);
    }
    colour
}

impl Search for Tabu {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work && self.k >= 1 && !self.reached() {
            if self.clashes == 0 {
                if self.k as u64 <= self.graph.beat
                    && self
                        .best
                        .as_ref()
                        .is_none_or(|b| used(b) > used(&self.colour))
                {
                    self.best = Some(self.colour.clone());
                }
                if self.k == 1 {
                    break;
                }
                let colour = self.colour.clone();
                self.start(self.k - 1, colour);
                spent += self.graph.near.len() as u64;
                continue;
            }
            spent += self.move_one();
        }
        self.done += spent;
        // On a board whose fewest colours are known, reaching them is the end.
        let over = self.reached() || (self.k == 1 && self.clashes == 0);
        let best = self.best.as_ref().map(|colour| Found {
            answer: Json::from(colour.iter().map(|c| u64::from(*c)).collect::<Vec<_>>()),
            score: self.graph.beat - used(colour),
        });
        Progress {
            done: self.done,
            total: 0,
            best,
            over,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::reach;

    fn board(n: u64, beat: u64) -> Json {
        object! {"graph" => "queens", "size" => n, "beat" => beat}
    }

    #[test]
    fn small_boards_reach_their_fewest_colours() {
        for n in [4_u64, 5, 6, 7, 8] {
            let fewest = u64::from(QUEENS[n as usize - 1]);
            assert!(
                reach(&Colouring, &board(n, n * n), n * n - fewest, 50_000_000),
                "{n}"
            );
        }
    }

    #[test]
    fn no_colouring_of_the_four_board_has_four_colours() {
        // Every colouring of the 4 by 4 board with 4 colours has a clash: 4^16 is too many to list, but each row of a
        // board needs 4 different colours, so it is enough to try the 24^4 boards whose rows are orders of 0 to 3.
        let orders: Vec<[u32; 4]> = (0..256_u32)
            .map(|n| [n & 3, n >> 2 & 3, n >> 4 & 3, n >> 6 & 3])
            .filter(|row| (0..4).all(|i| (i + 1..4).all(|j| row[i] != row[j])))
            .collect();
        assert_eq!(orders.len(), 24);
        let p = board(4, 16);
        for a in &orders {
            for b in &orders {
                for c in &orders {
                    for d in &orders {
                        let colours: Vec<u64> = [a, b, c, d]
                            .iter()
                            .flat_map(|row| row.iter().map(|x| u64::from(*x)))
                            .collect();
                        assert!(Colouring
                            .check(&p, None, &Json::from(colours), None)
                            .is_err());
                    }
                }
            }
        }
    }

    #[test]
    fn a_clash_or_a_list_of_lines_with_repeats_is_refused() {
        let p = object! {"graph" => "lines", "points" => 3_u64, "lines" => vec![vec![0_u64, 1], vec![1, 2]], "beat" => 3_u64};
        assert_eq!(
            Colouring
                .check(&p, None, &Json::from(vec![0_u64, 1, 0]), None)
                .unwrap(),
            1
        );
        assert!(Colouring
            .check(&p, None, &Json::from(vec![0_u64, 0, 1]), None)
            .is_err());
        let twice = object! {"graph" => "lines", "points" => 3_u64, "lines" => vec![vec![0_u64, 1], vec![0, 1]], "beat" => 3_u64};
        assert!(Colouring.admit(&twice).is_err());
        let backwards = object! {"graph" => "lines", "points" => 3_u64, "lines" => vec![vec![1_u64, 0]], "beat" => 3_u64};
        assert!(Colouring.admit(&backwards).is_err());
    }
}
