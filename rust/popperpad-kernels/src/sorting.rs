//! Sorting networks: a fixed list of comparators, each of which puts the smaller of two wires on top, that sorts every
//! input.
//!
//! Settings `{"wires": n, "beat": comparators}`. An answer is the list of comparators `[i, j]` with i < j. By the 0-1
//! principle (Knuth, TAOCP 5.3.4) a network sorts everything when it sorts every row of zeros and ones, so the check
//! keeps one bit for each of the 2^n rows on every wire.

use crate::read::{fewer, items, no_shard, small};
use crate::rng::Rng;
use crate::{field, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// 2^20 rows are 16,384 words for each wire, so a check of 200 comparators is a few million steps.
const MOST_WIRES: u64 = 20;
/// The search keeps the rows that are still possible as a list. Up to 2^16 of them it tries many networks a second.
const MOST_SEARCH: u64 = 16;

/// The fewest comparators known for 2 to 16 wires, proved for up to 12: Bert Dobbelaere's list,
/// <https://bertdobbelaere.github.io/sorting_networks.html>, read 2026-12-28.
pub const FEWEST: [u16; 15] = [1, 3, 5, 9, 12, 16, 19, 25, 29, 35, 39, 45, 51, 56, 60];

pub struct Sorting;

fn settings(params: &Json) -> Result<(usize, u64)> {
    let fields = Fields::of(params, &["wires", "beat"], "sorting problem")?;
    let wires = fields.between("wires", 2, MOST_WIRES)?;
    // Insertion sort needs n(n − 1)/2, so there is nothing to beat above that.
    let beat = fields.between("beat", 1, wires * (wires - 1) / 2)?;
    Ok((wires as usize, beat))
}

fn network(wires: usize, beat: u64, answer: &Json) -> Result<Vec<(usize, usize)>> {
    let list = items(answer, 0..=beat as usize)?;
    list.iter()
        .map(|pair| {
            let pair = small(pair, 2..=2, (wires - 1) as u8)?;
            if pair[0] >= pair[1] {
                return bad("a comparator joins two wires, the upper one first");
            }
            Ok((usize::from(pair[0]), usize::from(pair[1])))
        })
        .collect()
}

/// Proved for up to 12 wires.
const PROVED_UP_TO: usize = 12;

fn best(params: &Json) -> Result<(u64, Option<u64>)> {
    let (wires, beat) = settings(params)?;
    let proved = (wires <= PROVED_UP_TO).then(|| u64::from(FEWEST[wires - 2]));
    Ok((beat, proved))
}

/// Whether the network sorts every row of zeros and ones.
pub fn sorts(wires: usize, network: &[(usize, usize)]) -> bool {
    let words = (1_usize << wires).div_ceil(64);
    // Bit r of wire w is bit w of the row number r.
    let mut lines: Vec<Vec<u64>> = (0..wires)
        .map(|w| {
            (0..words)
                .map(|word| {
                    (0..64.min(1 << wires)).fold(0_u64, |bits, b| {
                        bits | (((word * 64 + b) >> w & 1) as u64) << b
                    })
                })
                .collect()
        })
        .collect();
    for (i, j) in network {
        for word in 0..words {
            let (a, b) = (lines[*i][word], lines[*j][word]);
            lines[*i][word] = a & b;
            lines[*j][word] = a | b;
        }
    }
    (0..wires - 1).all(|w| (0..words).all(|word| lines[w][word] & !lines[w + 1][word] == 0))
}

impl Family for Sorting {
    fn name(&self) -> &'static str {
        "sorting-network"
    }

    fn title(&self) -> &'static str {
        "Sorting with fewer comparisons"
    }

    fn about(&self) -> &'static str {
        "A fixed list of compare-and-swap steps that sorts any input. Chips and fast libraries use such networks for \
         small sorts. The fewest steps are proved for up to 12 inputs, and for 13 and 16 a proof was reported in 2026 that \
         the list used here does not show yet. Up to 12, this is practice."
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
        let (wires, beat) = settings(params)?;
        let network = network(wires, beat, answer)?;
        if !sorts(wires, &network) {
            return bad("some input comes out unsorted");
        }
        fewer(beat, network.len() as u64, "comparators")
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        let (wires, beat) = settings(params)?;
        if wires as u64 > MOST_SEARCH {
            return bad("the search here goes up to 16 wires, but answers can still be checked");
        }
        let best = match start {
            Some(answer) => {
                self.check(params, None, answer, None)?;
                Some(network(wires, beat, answer)?)
            }
            None => None,
        };
        Ok(Box::new(Greedy {
            wires,
            beat,
            rng: Rng::new(seed),
            best,
            done: 0,
        }))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let (wires, beat) = settings(params)?;
        let network = network(wires, beat, answer)?;
        let lines: Vec<String> = network
            .iter()
            .map(|(i, j)| format!("compare wires {} and {}", i + 1, j + 1))
            .collect();
        let note = format!("{} comparators for {wires} wires", network.len());
        Ok(
            object! {"kind" => "text", "lines" => lines.into_iter().take(60).collect::<Vec<_>>(), "note" => note},
        )
    }

    fn example(&self) -> Json {
        object! {"wires" => 6_u64, "beat" => 15_u64}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        settings(params).map_or(0, |(wires, _)| 1 << wires.saturating_sub(8))
    }

    fn piece(&self) -> &'static str {
        "network"
    }

    fn cause(&self) -> &'static str {
        "Faster computing"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        settings(params).map_or_else(
            |_| self.title().to_owned(),
            |(wires, beat)| {
                format!(
                    "Looking for a way to sort {wires} values with fewer than {beat} comparisons"
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "comparisons saved"
    }

    fn words(&self, params: &Json, score: u64) -> String {
        settings(params).map_or_else(
            |_| score.to_string(),
            |(_, beat)| format!("{} comparators", beat.saturating_sub(score)),
        )
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            field(
                "wires",
                "Values to sort",
                2,
                MOST_WIRES,
                "The fewest comparisons are proved up to 12.",
            ),
            field(
                "beat",
                "Comparisons to beat",
                1,
                MOST_WIRES * (MOST_WIRES - 1) / 2,
                "The fewest you know of.",
            ),
        ])
    }
}

/// Builds networks one comparator at a time: take a row that is not sorted yet, pick one of its out-of-order pairs,
/// and compare it. The rows still possible after each step are kept, so the network is done when only sorted ones are
/// left. Then comparators that are not needed are dropped. Many random networks, the shortest is kept.
struct Greedy {
    wires: usize,
    beat: u64,
    rng: Rng,
    best: Option<Vec<(usize, usize)>>,
    done: u64,
}

/// Zeros on the top wires, ones below.
fn sorted(row: u32, wires: usize) -> bool {
    let ones = row.count_ones() as usize;
    row == ((1_u32 << wires) - 1) & !((1_u32 << (wires - ones)) - 1)
}

impl Greedy {
    /// One network, and the work done.
    fn build(&mut self) -> (Vec<(usize, usize)>, u64) {
        let n = self.wires;
        let mut rows: Vec<u32> = (0..1_u32 << n).collect();
        let mut seen = vec![false; 1 << n];
        let mut network = Vec::new();
        let mut work = 0;
        let mut apply = |rows: &mut Vec<u32>, (i, j): (usize, usize), work: &mut u64| {
            let mut next = Vec::with_capacity(rows.len());
            for row in rows.iter() {
                let mut row = *row;
                if row >> i & 1 == 1 && row >> j & 1 == 0 {
                    row ^= 1 << i | 1 << j;
                }
                if !seen[row as usize] {
                    seen[row as usize] = true;
                    next.push(row);
                }
            }
            next.iter().for_each(|row| seen[*row as usize] = false);
            *work += rows.len() as u64;
            *rows = next;
        };
        // The best known networks often begin by comparing wire i with wire n − 1 − i.
        for i in 0..n / 2 {
            network.push((i, n - 1 - i));
            apply(&mut rows, (i, n - 1 - i), &mut work);
        }
        loop {
            let unsorted: Vec<u32> = rows
                .iter()
                .copied()
                .filter(|row| !sorted(*row, n))
                .collect();
            if unsorted.is_empty() {
                break;
            }
            let row = self.rng.pick(&unsorted);
            // A one above a zero is out of order.
            let pairs: Vec<(usize, usize)> = (0..n)
                .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
                .filter(|(i, j)| row >> i & 1 == 1 && row >> j & 1 == 0)
                .collect();
            let pair = self.rng.pick(&pairs);
            network.push(pair);
            apply(&mut rows, pair, &mut work);
        }
        // Drop what is not needed.
        let mut order: Vec<usize> = (0..network.len()).collect();
        self.rng.shuffle(&mut order);
        order.sort_unstable_by(|a, b| b.cmp(a));
        for at in order {
            let mut fewer = network.clone();
            fewer.remove(at);
            work += ((1_u64 << n) / 64 + 1) * fewer.len() as u64;
            if sorts(n, &fewer) {
                network = fewer;
            }
        }
        (network, work)
    }
}

impl Search for Greedy {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        let fewest = FEWEST.get(self.wires - 2).map(|f| u64::from(*f));
        let over = |best: &Option<Vec<(usize, usize)>>| {
            best.as_ref()
                .is_some_and(|b| Some(b.len() as u64) == fewest)
        };
        while spent < work && !over(&self.best) {
            let (network, used) = self.build();
            spent += used;
            let shorter = self
                .best
                .as_ref()
                .is_none_or(|best| network.len() < best.len());
            if shorter && network.len() as u64 <= self.beat {
                self.best = Some(network);
            }
        }
        self.done += spent;
        let best = self.best.as_ref().map(|network| Found {
            answer: Json::Array(
                network
                    .iter()
                    .map(|(i, j)| Json::from(vec![*i as u64, *j as u64]))
                    .collect(),
            ),
            score: self.beat - network.len() as u64,
        });
        Progress {
            done: self.done,
            total: 0,
            over: over(&self.best),
            best,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::reach;

    #[test]
    fn the_check_agrees_with_sorting_every_row() {
        let mut rng = Rng::new(4);
        let mut seen = [0, 0];
        for _ in 0..2_000 {
            let n = 2 + rng.below(6);
            let network: Vec<(usize, usize)> = (0..rng.below(20))
                .map(|_| {
                    let i = rng.below(n - 1);
                    (i, i + 1 + rng.below(n - 1 - i))
                })
                .collect();
            let by_hand = (0_u32..1 << n).all(|mut row| {
                for (i, j) in &network {
                    if row >> i & 1 == 1 && row >> j & 1 == 0 {
                        row ^= 1 << i | 1 << j;
                    }
                }
                sorted(row, n)
            });
            assert_eq!(sorts(n, &network), by_hand);
            seen[usize::from(by_hand)] += 1;
        }
        assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
    }

    #[test]
    fn small_networks_reach_the_fewest_comparators() {
        for wires in 2..=6_u64 {
            let fewest = u64::from(FEWEST[wires as usize - 2]);
            let params = object! {"wires" => wires, "beat" => wires * (wires - 1) / 2};
            assert!(
                reach(
                    &Sorting,
                    &params,
                    wires * (wires - 1) / 2 - fewest,
                    20_000_000
                ),
                "{wires}"
            );
        }
    }

    #[test]
    fn a_network_that_misses_one_row_is_refused() {
        // Knuth's network for 4 wires, and every one with a comparator left out.
        let good = [(0, 1), (2, 3), (0, 2), (1, 3), (1, 2)];
        let params = object! {"wires" => 4_u64, "beat" => 6_u64};
        let answer = |network: &[(usize, usize)]| {
            Json::Array(
                network
                    .iter()
                    .map(|(i, j)| Json::from(vec![*i as u64, *j as u64]))
                    .collect(),
            )
        };
        assert_eq!(
            Sorting.check(&params, None, &answer(&good), None).unwrap(),
            1
        );
        for at in 0..good.len() {
            let mut fewer = good.to_vec();
            fewer.remove(at);
            assert!(Sorting.check(&params, None, &answer(&fewer), None).is_err());
        }
        let backwards = popperpad_core::json::loads("[[1,0],[2,3],[0,2],[1,3],[1,2]]").unwrap();
        assert!(Sorting.check(&params, None, &backwards, None).is_err());
    }
}
