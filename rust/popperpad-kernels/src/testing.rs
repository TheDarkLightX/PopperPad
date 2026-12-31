//! What the tests of every family share.

use crate::{Family, Found};
use popperpad_core::Json;

/// Search for a fixed amount of work. What is found has to pass its own check with the score it claims.
pub fn run(family: &dyn Family, params: &Json, seed: u64, work: u64) -> Option<Found> {
    let mut search = family.find(params, None, seed, None).unwrap();
    let mut last = search.step(work / 100);
    for _ in 0..99 {
        if last.over {
            break;
        }
        last = search.step(work / 100);
    }
    last.best.inspect(|found| {
        let score = family.check(params, None, &found.answer, None);
        assert_eq!(score.unwrap(), found.score, "{}", family.name());
    })
}

/// Search until there is nothing more to do.
pub fn finish(family: &dyn Family, params: &Json, shard: Option<u64>) -> Option<Found> {
    let mut search = family.find(params, shard, 1, None).unwrap();
    // More than any of the small problems in the tests needs.
    for _ in 0..10_000 {
        let last = search.step(1_000_000);
        if last.over {
            return last.best;
        }
    }
    panic!("{} did not finish", family.name());
}

/// Search until the score reaches `score`, for at most `work` steps. Every answer on the way has to pass its check.
pub fn reach(family: &dyn Family, params: &Json, score: u64, work: u64) -> bool {
    let mut search = family.find(params, None, 1, None).unwrap();
    // Small steps, so that a fast success is seen at once.
    for _ in 0..1_000 {
        let last = search.step(work / 1_000);
        if let Some(found) = last.best {
            assert_eq!(
                family.check(params, None, &found.answer, None).unwrap(),
                found.score
            );
            if found.score >= score {
                return true;
            }
        }
        if last.over {
            return false;
        }
    }
    false
}
