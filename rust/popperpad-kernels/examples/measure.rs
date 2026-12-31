//! How far a search gets in a given time, and what its check costs.
//!
//! `cargo run --release -p popperpad-kernels --example measure -- FAMILY SETTINGS [SECONDS] [SEED] [SHARD]`

// The library never looks at a clock. This program is about time.
#![allow(clippy::disallowed_types)]

use popperpad_core::json::{dumps, loads, Layout};
use std::time::{Duration, Instant};

fn main() -> popperpad_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u64| args.get(i).and_then(|text| text.parse().ok()).unwrap_or(or);
    let Some(family) = args.first().and_then(|name| popperpad_kernels::get(name)) else {
        for family in popperpad_kernels::all() {
            let example = dumps(&family.example(), Layout::Canonical)?;
            println!("{}  {}\n    {example}", family.name(), family.title());
        }
        return Ok(());
    };
    let params = args
        .get(1)
        .map_or_else(|| Ok(family.example()), |text| loads(text))?;
    let (time, shard) = (
        Duration::from_secs(number(2, 30)),
        args.get(4).map(|_| number(4, 0)),
    );
    family.admit(&params)?;
    let mut search = family.find(&params, shard, number(3, 1), None)?;
    let (begin, mut best, mut last) = (Instant::now(), None, None);
    while begin.elapsed() < time {
        let progress = search.step(1_000_000);
        let score = progress.best.as_ref().map(|found| found.score);
        if score != best {
            best = score;
            let words = family.words(&params, score.unwrap_or(0));
            println!("{:8.2} s  {words}", begin.elapsed().as_secs_f64());
        }
        last = progress.best.or(last);
        if progress.over {
            println!("{:8.2} s  finished", begin.elapsed().as_secs_f64());
            break;
        }
        if args.get(5).is_some() {
            println!("{:8.2} s  {}", begin.elapsed().as_secs_f64(), progress.done);
        }
    }
    let Some(found) = last else {
        println!("nothing found");
        return Ok(());
    };
    let raw = popperpad_kernels::write_answer(&found.answer)?;
    let begin = Instant::now();
    let value = popperpad_kernels::read_answer(&raw)?;
    let read = begin.elapsed();
    let score = family.check(&params, shard, &value, None)?;
    println!(
        "score {score} ({}), {} bytes, read in {read:.1?}, checked in {:.1?}",
        family.words(&params, score),
        raw.len(),
        begin.elapsed() - read
    );
    Ok(())
}
