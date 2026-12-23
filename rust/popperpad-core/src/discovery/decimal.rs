//! Exact decimals: the few operations of Python's `decimal` module that the adapters use.

use crate::error::{Error, Result};
use crate::pytext::{digit, strip};
use num_bigint::BigInt;
use num_traits::Signed;

/// The exponents that Python's `Decimal(text)` can hold.
const MAX_ADJUSTED_EXPONENT: i64 = 999_999_999_999_999_999;
const MIN_EXPONENT: i64 = -1_999_999_999_999_999_997;
/// Python's arithmetic keeps 28 digits, and none below this place.
const PRECISION: i64 = 28;
const LOWEST_PLACE: i64 = -1_000_026;

/// What Python's `Decimal(text)` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Number {
    Finite(Decimal),
    /// An infinity, or not a number.
    NotFinite,
}

/// `digits * 10**exponent`. The digits have no leading zeros; zero is `0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    digits: String,
    exponent: i64,
}

impl Number {
    /// `None` where Python raises `InvalidOperation`.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let ascii: String = strip(text)
            .chars()
            .filter(|character| *character != '_')
            .map(|character| digit(character).or(character.is_ascii().then_some(character)))
            .collect::<Option<_>>()?;
        let (negative, unsigned) = split_sign(&ascii);
        if is_special(unsigned) {
            return Some(Self::NotFinite);
        }
        let (number, exponent) = match unsigned.split_once(['e', 'E']) {
            Some((number, exponent)) => (number, read_exponent(exponent)?),
            None => (unsigned, 0),
        };
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let digits = [whole, fraction].concat();
        if !is_digits(&digits) {
            return None;
        }
        let exponent = exponent - length(fraction);
        Decimal::new(negative, &digits, exponent).map(Self::Finite)
    }
}

fn split_sign(text: &str) -> (bool, &str) {
    match text.strip_prefix('-') {
        Some(unsigned) => (true, unsigned),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `inf`, `infinity`, `nan` and `snan` in any case. The last two may carry digits.
fn is_special(unsigned: &str) -> bool {
    let lower = unsigned.to_ascii_lowercase();
    let not_a_number = lower.strip_prefix('s').unwrap_or(&lower);
    matches!(lower.as_str(), "inf" | "infinity")
        || not_a_number
            .strip_prefix("nan")
            .is_some_and(|digits| digits.is_empty() || is_digits(digits))
}

fn read_exponent(text: &str) -> Option<i64> {
    let (negative, digits) = split_sign(text);
    if !is_digits(digits) {
        return None;
    }
    // More digits than an i64 has are out of range, whatever the fraction takes off.
    let size = digits.parse().unwrap_or(i64::MAX / 2);
    Some(if negative { -size } else { size })
}

fn length(digits: &str) -> i64 {
    i64::try_from(digits.len()).expect("a text is shorter than i64::MAX")
}

impl Decimal {
    fn new(negative: bool, digits: &str, exponent: i64) -> Option<Self> {
        let digits = match digits.trim_start_matches('0') {
            "" => "0",
            digits => digits,
        };
        let decimal = Self {
            negative,
            digits: digits.to_owned(),
            exponent,
        };
        (decimal.adjusted_exponent() <= MAX_ADJUSTED_EXPONENT && exponent >= MIN_EXPONENT)
            .then_some(decimal)
    }

    #[must_use]
    pub const fn exponent(&self) -> i64 {
        self.exponent
    }

    /// The place of the first digit: 0 for the ones, 1 for the tens.
    fn adjusted_exponent(&self) -> i64 {
        self.exponent + length(&self.digits) - 1
    }

    fn is_zero(&self) -> bool {
        self.digits == "0"
    }

    /// Python's `format(number, "f")`. Large exponents ask for more memory than there may be.
    pub fn to_fixed(&self) -> Result<String> {
        let digits = self.digits.as_str();
        let places = usize::try_from(self.exponent.unsigned_abs()).unwrap_or(usize::MAX);
        let zeros = match self.exponent {
            0.. if self.is_zero() => 0,
            0.. => places,
            _ => places.saturating_add(1).saturating_sub(digits.len()),
        };
        let mut text = String::new();
        text.try_reserve(zeros.saturating_add(digits.len() + 2))
            .map_err(|_| Error::new("MemoryError", ""))?;
        if self.negative {
            text.push('-');
        }
        let zeros = std::iter::repeat_n('0', zeros);
        if self.exponent >= 0 {
            text.push_str(digits);
            text.extend(zeros);
        } else {
            text.extend(zeros);
            text.push_str(digits);
            text.insert(text.len() - places, '.');
        }
        Ok(text)
    }

    #[must_use]
    pub fn is_between_0_and_10(&self) -> bool {
        self.is_zero()
            || !self.negative
                && match self.adjusted_exponent() {
                    ..=0 => true,
                    1 => self.digits.trim_end_matches('0') == "1",
                    _ => false,
                }
    }

    /// A number between 0 and 10 in thousandths, or `None` when that is not a whole number. Python multiplies with
    /// 28 digits, so what lies below them is rounded away first.
    #[must_use]
    pub fn to_milli(&self) -> Option<u64> {
        let exponent = self.exponent + 3;
        let place = (exponent + length(&self.digits) - PRECISION).max(LOWEST_PLACE);
        let dropped = usize::try_from(place - exponent).unwrap_or(0);
        let digits = round_half_even(&self.digits, dropped);
        if digits == 0 {
            return Some(0);
        }
        let scale = 10_u128.checked_pow(u32::try_from(exponent.max(place).abs()).ok()?)?;
        let milli = if exponent.max(place) >= 0 {
            digits.checked_mul(scale)
        } else {
            (digits % scale == 0).then_some(digits / scale)
        };
        milli.and_then(|milli| u64::try_from(milli).ok())
    }
}

/// The digits without the last `dropped` ones. At most 28 are left.
fn round_half_even(digits: &str, dropped: usize) -> u128 {
    let (kept, rest) = digits.split_at(digits.len().saturating_sub(dropped));
    let kept = kept.parse().unwrap_or(0);
    let is_far_below = dropped > digits.len();
    let round_up = match rest.split_at_checked(1) {
        None => false,
        _ if is_far_below => false,
        Some(("5", tail)) if tail.bytes().all(|digit| digit == b'0') => kept % 2 == 1,
        Some((first, _)) => first >= "5",
    };
    kept + u128::from(round_up)
}

impl From<&BigInt> for Decimal {
    fn from(value: &BigInt) -> Self {
        Self {
            negative: value.is_negative(),
            digits: value.magnitude().to_string(),
            exponent: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Number;

    /// More digits than a recorded case can hold.
    #[test]
    fn a_long_number_is_rounded_by_its_first_dropped_digits() {
        let milli = |text: String| match Number::read(&text) {
            Some(Number::Finite(number)) => number.to_milli(),
            other => panic!("not a finite number: {other:?}"),
        };
        assert_eq!(milli(format!("1.{}", "0".repeat(70_000))), Some(1_000));
        assert_eq!(milli(format!("9.{}", "9".repeat(70_000))), Some(10_000));
        assert_eq!(milli(format!("0.00000{}", "5".repeat(70_000))), None);
    }
}
