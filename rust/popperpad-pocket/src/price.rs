//! What every step costs, in fuel. One unit takes a computer with 2 GHz one to three nanoseconds in most programs, and
//! up to 16 in the slowest we know that have 32,768 cells of memory. With more memory, waiting for it takes longer: 60
//! to 200 nanoseconds with a million cells. `tests/worst.rs` measures this.
//!
//! Prices are part of the language: two people who run the same program must count the same fuel. Changing one changes
//! results that others have published, so `tests/vectors.json` notices.
//!
//! An operation works out its operands, pays its fixed price, looks at what it was given, pays for the size of the
//! work, and only then does it. Statements, turns of a loop and everything that may skip a part (`and`, `or`, `not`,
//! `x if y else z`, `if` in a list) pay when they are reached.

use crate::tree::{Builtin, Math};

/// Every statement, and every look for the next turn of a loop, the last one that finds nothing included.
pub const STEP: u32 = 1;
/// `+ - *`, bits, comparisons, reading or writing one item, `and`, `or`, `not`, a choice.
pub const OPERATION: u32 = 1;
/// `//` and `%`: a processor needs several times as long for a division.
pub const DIVISION: u32 = 3;
/// `**`: at most six squarings and as many multiplications.
pub const POWER: u32 = 8;
/// A call of one of the program's own functions, plus [`VARIABLE`] for each name in it.
pub const CALL: u32 = 5;
/// Each name of a function has to be emptied when it starts.
pub const VARIABLE: u32 = 1;
/// A new list, plus 1 for each item. Clearing it away later is included.
pub const LIST: u32 = 16;
/// Every list that is opened while values are compared, sorted, read or given back, plus 1 for each item in it. It is
/// often not in the fast part of the computer's memory.
pub const OPEN: u32 = 4;
/// `gcd`: up to 126 rounds of a shift and a difference for the worst pair, about 45 on average.
pub const GCD: u32 = 60;
/// `isqrt`: three divisions and some steps around them.
pub const ROOT: u32 = 20;
/// `mix`.
pub const MIX: u32 = 3;
/// `mulmod`: a division of 128 bits.
pub const MULMOD: u32 = 8;
/// `insert` and `pop(i)` pay 1 for this many items they have to move.
pub const MOVED: u64 = 4;

/// The fixed price of a built-in function that is given so many values. What depends on the size of a list comes on
/// top: 1 for each item looked at or made.
pub(crate) fn fixed(builtin: Builtin, given: usize) -> u32 {
    use Builtin as B;
    match builtin {
        B::Min | B::Max => OPERATION * u32::try_from(given.saturating_sub(1).max(1)).unwrap_or(1),
        B::Divmod => DIVISION + LIST + 2,
        B::Gcd => GCD,
        B::Isqrt => ROOT,
        B::Mix => MIX,
        B::Mulmod | B::Pow => MULMOD,
        B::Enumerate | B::List | B::Range | B::Reversed | B::Set | B::Sorted | B::Zip => LIST,
        _ => OPERATION,
    }
}

pub(crate) fn of(math: Math) -> u32 {
    match math {
        Math::Div | Math::Mod => DIVISION,
        Math::Pow => POWER,
        _ => OPERATION,
    }
}

/// How often a sort goes over its list: the binary digits of its length.
#[must_use]
pub fn passes(length: u64) -> u64 {
    u64::from(u64::BITS - length.leading_zeros())
}

/// `pow(a, b, m)`: a squaring and at most one multiplication for each binary digit of `b`.
#[must_use]
pub fn power(exponent: i64) -> u64 {
    2 * u64::from(MULMOD) * passes(exponent.unsigned_abs())
}
