//! Reading settings and answers from strangers. Sizes are bounded before any work that grows with them.

use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, list, uint};
use popperpad_core::{Json, Result};
use std::ops::RangeInclusive;

/// A list with an allowed length.
pub fn items(value: &Json, count: RangeInclusive<usize>) -> Result<&[Json]> {
    let items = list(value)?;
    if !count.contains(&items.len()) {
        let (has, least, most) = (items.len(), count.start(), count.end());
        return bad(if least == most {
            format!("a list has {has} entries, and it needs {least}")
        } else {
            format!("a list has {has} entries, and {least} to {most} are allowed")
        });
    }
    Ok(items)
}

/// Whole numbers from 0 to `most`.
pub fn numbers(value: &Json, count: RangeInclusive<usize>, most: u64) -> Result<Vec<u64>> {
    items(value, count)?
        .iter()
        .map(|item| uint(item, most))
        .collect()
}

/// Small numbers, such as places, levels and colours.
pub fn small(value: &Json, count: RangeInclusive<usize>, most: u8) -> Result<Vec<u8>> {
    Ok(numbers(value, count, u64::from(most))?
        .into_iter()
        .map(|number| number as u8)
        .collect())
}

pub fn no_shard(shard: Option<u64>) -> Result<()> {
    if shard.is_some() {
        return bad("this problem is one piece");
    }
    Ok(())
}

/// How far a size is below the one to beat. An equal size is worth nothing, a larger one is no answer.
pub fn fewer(beat: u64, size: u64, what: &str) -> Result<u64> {
    beat.checked_sub(size).map_or_else(
        || {
            bad(format!(
                "this is a valid one with {size} {what}, but the one to beat has {beat}"
            ))
        },
        Ok,
    )
}

pub fn rows<T: Copy + Into<u64>>(rows: &[Vec<T>]) -> Json {
    let row = |row: &Vec<T>| Json::from(row.iter().map(|x| (*x).into()).collect::<Vec<u64>>());
    Json::Array(rows.iter().map(row).collect())
}

/// Whether a valid answer can exist, given the proved best. `fewer` says whether a smaller value is better.
pub fn possible(beat: u64, proved: Option<u64>, fewer: bool) -> Result<()> {
    match proved {
        Some(best) if (fewer && beat < best) || (!fewer && beat > best) => bad(format!(
            "{best} is proved to be the best possible, so nothing can reach {beat}"
        )),
        _ => Ok(()),
    }
}

/// Whether an answer can score above 0 in a record run or a duel, given the proved best.
pub fn beatable(play: Play, beat: u64, proved: Option<u64>, fewer: bool) -> Result<()> {
    let contest = matches!(play, Play::Relay | Play::Duel);
    match proved {
        Some(best) if contest && beat == best => bad(format!(
            "{best} is proved to be the best possible, so nothing can do better than {beat}"
        )),
        _ => possible(beat, proved, fewer),
    }
}
