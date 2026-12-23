//! UTC times as a log writes them: `2026-01-31T12:00:00Z`.

const SECONDS_PER_DAY: i64 = 86_400;
/// Days are counted from 0000-03-01 here, so that a leap day is the last day of its year.
const DAYS_BEFORE_1970: i64 = 719_468;
const DAYS_OF_400_YEARS: u64 = 146_097;

/// The time that many seconds after the start of 1970, or before it if the number is negative.
///
/// # Panics
///
/// For a time before March of the year 0.
#[must_use]
pub fn text_of(seconds: i64) -> String {
    let days = DAYS_BEFORE_1970 + seconds.div_euclid(SECONDS_PER_DAY);
    let (year, month, day) = date(days.try_into().expect("a time after the year 0"));
    let time = seconds.rem_euclid(SECONDS_PER_DAY);
    let (hour, minute, second) = (time / 3_600, time / 60 % 60, time % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The seconds from the start of 1970 to the time, negative before it. Nothing for a text that names no time from the
/// years 1 to 9999.
///
/// As in Python's `strptime`, a field may have one digit instead of two, and the letters may be small.
#[must_use]
pub fn seconds_of(text: &str) -> Option<i64> {
    let (date, time) = text.split_once(['T', 't'])?;
    let [year, month, day] = fields(date, '-')?;
    let [hour, minute, second] = fields(time.strip_suffix(['Z', 'z'])?, ':')?;
    let year = number(year, 4, 1, 9_999).filter(|_| year.len() == 4)?;
    let month = number(month, 2, 1, 12)?;
    // A space may stand for the first digit of the day.
    let day = day
        .strip_prefix(' ')
        .filter(|digit| digit.len() == 1)
        .unwrap_or(day);
    let days = days_before(year, month, number(day, 2, 1, 31)?)?;
    let time = number(hour, 2, 0, 23)? * 3_600
        + number(minute, 2, 0, 59)? * 60
        + number(second, 2, 0, 59)?;
    let days = i64::try_from(days).ok()? - DAYS_BEFORE_1970;
    Some(days * SECONDS_PER_DAY + i64::try_from(time).ok()?)
}

fn fields(text: &str, separator: char) -> Option<[&str; 3]> {
    text.split(separator).collect::<Vec<_>>().try_into().ok()
}

fn number(digits: &str, most_digits: usize, least: u64, most: u64) -> Option<u64> {
    let is_number = digits.len() <= most_digits && digits.bytes().all(|byte| byte.is_ascii_digit());
    let number = digits.parse().ok().filter(|_| is_number)?;
    (least..=most).contains(&number).then_some(number)
}

/// The Gregorian date that many days after 0000-03-01.
fn date(days: u64) -> (u64, u64, u64) {
    // 400 years, an era, always have the same number of days.
    let (era, day_of_era) = (days / DAYS_OF_400_YEARS, days % DAYS_OF_400_YEARS);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // From March on, the lengths 31, 30, 31, 30 and 31 of five months repeat.
    let months_since_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * months_since_march + 2) / 5 + 1;
    let month = (months_since_march + 2) % 12 + 1;
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    (year, month, day)
}

/// The days from 0000-03-01 to a date, if the calendar has it.
fn days_before(year: u64, month: u64, day: u64) -> Option<u64> {
    let year_from_march = year - u64::from(month <= 2);
    let leap_days = year_from_march / 4 - year_from_march / 100 + year_from_march / 400;
    let months_since_march = (month + 9) % 12;
    let days = 365 * year_from_march + leap_days + (153 * months_since_march + 2) / 5 + day - 1;
    (date(days) == (year, month, day)).then_some(days)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts the days of every year that Python's dates have.
    #[test]
    fn every_day_follows_the_day_before() {
        // From 0000-03-01 to 0001-01-01.
        let mut days = 306;
        for year in 1..=9_999 {
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let february = 28 + u64::from(is_leap);
            let lengths = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (month, length) in (1..).zip(lengths) {
                for day in 1..=length {
                    assert_eq!(date(days), (year, month, day));
                    assert_eq!(days_before(year, month, day), Some(days));
                    days += 1;
                }
                assert!((length + 1..=31).all(|day| days_before(year, month, day).is_none()));
            }
        }
    }

    #[test]
    fn a_time_has_its_date_and_every_field_has_two_digits() {
        let times = [
            (-62_135_596_800, "0001-01-01T00:00:00Z"),
            (-1, "1969-12-31T23:59:59Z"),
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400 + 3_661, "2000-02-29T01:01:01Z"),
            (951_782_400 + 86_399, "2000-02-29T23:59:59Z"),
            (253_402_300_799, "9999-12-31T23:59:59Z"),
        ];
        for (seconds, text) in times {
            assert_eq!(text_of(seconds), text);
            assert_eq!(seconds_of(text), Some(seconds));
        }
    }
}
