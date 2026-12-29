//! How long do the patches of a frontier take? A host who pays for a patch should know, and so should whoever works on
//! one.
//!
//! ```bash
//! cargo run --release -p popperpad-kernels --example patch_time -- labs-starts \
//!     '{"length":128,"energy":1360,"given":16,"salt":1}' 64 600 4
//! ```
//!
//! The words are: the family, its settings, how many patches, after how many core-seconds to give up on one, and how
//! many cores to use. Patches that were given up count with the time they took, so the average is not too low because of
//! them. The steps of a search do not depend on what else the computer is doing.

// The library never looks at a clock. This program is about time.
#![allow(clippy::disallowed_types)]

use popperpad_core::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [family, params, patches, limit, cores] = &words[..] else {
        eprintln!("patch_time FAMILY SETTINGS PATCHES SECONDS CORES");
        std::process::exit(2);
    };
    let family = popperpad_kernels::get(family).expect("a family of problems");
    let params = json::loads(params).expect("settings");
    family.admit(&params).expect("settings that it takes");
    let number = |word: &String| word.parse::<u64>().expect("a number");
    let (patches, limit) = (number(patches), Duration::from_secs(number(limit)));
    let (next, rows) = (AtomicU64::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..number(cores) {
            scope.spawn(|| loop {
                let patch = next.fetch_add(1, Ordering::Relaxed);
                if patch >= patches {
                    return;
                }
                let mut search = family
                    .find(&params, Some(patch), patch + 1, None)
                    .expect("a search");
                let began = Instant::now();
                let (found, steps) = loop {
                    let step = search.step(100_000);
                    if let Some(best) = step.best.filter(|_| step.over) {
                        let units = family.check(&params, Some(patch), &best.answer, None);
                        assert!(units.is_ok_and(|units| units > 0), "a right answer");
                        break (true, step.done);
                    }
                    if step.over || began.elapsed() > limit {
                        break (false, step.done);
                    }
                };
                let took = began.elapsed().as_secs_f64();
                rows.lock().expect("no panic").push((took, found, steps));
            });
        }
    });
    let mut rows = rows.into_inner().expect("no panic");
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let done = rows.iter().filter(|row| row.1).count();
    let total: f64 = rows.iter().map(|row| row.0).sum();
    let at = |part: usize| rows[(rows.len() - 1) * part / 100].0;
    let steps = rows.iter().map(|row| row.2).sum::<u64>() as f64 / 1e9;
    println!(
        "{done} of {patches} patches finished in {total:.0} core-seconds and {steps:.0} billion steps"
    );
    println!(
        "one patch for every {:.1} core-seconds",
        total / done.max(1) as f64
    );
    println!(
        "a tenth took under {:.1} s, half under {:.1} s, nine tenths under {:.1} s, the longest {:.1} s",
        at(10),
        at(50),
        at(90),
        at(100)
    );
}
