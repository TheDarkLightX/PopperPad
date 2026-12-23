//! The time, as text.

use popperpad_core::utc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The current time in UTC to the second, as `2026-01-31T12:00:00Z`.
#[must_use]
pub fn utc_now() -> String {
    utc::text_of(seconds_of(SystemTime::now()))
}

/// The whole seconds from the start of 1970 to a time, negative before it.
fn seconds_of(time: SystemTime) -> i64 {
    let whole = |time: Duration| i64::try_from(time.as_secs()).expect("a time near ours");
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => whole(since),
        Err(error) => {
            let before = error.duration();
            -whole(before) - i64::from(before.subsec_nanos() > 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_before_1970_counts_down_to_the_second_that_it_is_in() {
        let half = Duration::from_millis(500);
        let times = [
            (UNIX_EPOCH + half, 0),
            (UNIX_EPOCH, 0),
            (UNIX_EPOCH - half, -1),
            (UNIX_EPOCH - 2 * half, -1),
            (UNIX_EPOCH - 3 * half, -2),
        ];
        for (time, seconds) in times {
            assert_eq!(seconds_of(time), seconds);
        }
    }
}
