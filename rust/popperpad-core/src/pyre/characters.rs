//! Sets of characters, and how Python folds case.

use regex_syntax::hir::{Class, HirKind};

const LAST: u32 = 0x10_ffff;

/// How the letters of a text are changed before they are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    None,
    /// Only the letters of ASCII become small.
    Ascii,
    Unicode,
}

/// Python's lowercase of one character: the first one if there are several.
pub fn lower(code: u32, fold: Fold) -> u32 {
    match (fold, char::from_u32(code)) {
        (Fold::Ascii, Some(one)) => one.to_ascii_lowercase().into(),
        (Fold::Unicode, Some(one)) => one.to_lowercase().next().map_or(code, u32::from),
        _ => code,
    }
}

pub fn is_cased(code: u32, fold: Fold) -> bool {
    match (fold, char::from_u32(code)) {
        (Fold::Ascii, Some(one)) => one.is_ascii_alphabetic(),
        (Fold::Unicode, Some(one)) => {
            let same = |mapped: Option<char>| mapped == Some(one);
            !same(one.to_lowercase().next()) || !same(one.to_uppercase().next())
        }
        _ => false,
    }
}

/// Small letters that share a capital letter. Python takes them for the same when it ignores case.
const SAME_CAPITAL: [&[u32]; 24] = [
    &[0x69, 0x131],
    &[0x73, 0x17f],
    &[0xb5, 0x3bc],
    &[0x345, 0x3b9, 0x1fbe],
    &[0x390, 0x1fd3],
    &[0x3b0, 0x1fe3],
    &[0x3b2, 0x3d0],
    &[0x3b5, 0x3f5],
    &[0x3b8, 0x3d1],
    &[0x3ba, 0x3f0],
    &[0x3c0, 0x3d6],
    &[0x3c1, 0x3f1],
    &[0x3c2, 0x3c3],
    &[0x3c6, 0x3d5],
    &[0x432, 0x1c80],
    &[0x434, 0x1c81],
    &[0x43e, 0x1c82],
    &[0x441, 0x1c83],
    &[0x442, 0x1c84, 0x1c85],
    &[0x44a, 0x1c86],
    &[0x463, 0x1c87],
    &[0x1c88, 0xa64b],
    &[0x1e61, 0x1e9b],
    &[0xfb05, 0xfb06],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Digit,
    Space,
    Word,
}

const ASCII_SPACE: [(u32, u32); 2] = [(9, 13), (32, 32)];
const SPACE: [(u32, u32); 10] = [
    (9, 13),
    (0x1c, 0x20),
    (0x85, 0x85),
    (0xa0, 0xa0),
    (0x1680, 0x1680),
    (0x2000, 0x200a),
    (0x2028, 0x2029),
    (0x202f, 0x202f),
    (0x205f, 0x205f),
    (0x3000, 0x3000),
];

impl Category {
    fn ranges(self, ascii: bool) -> Vec<(u32, u32)> {
        match (self, ascii) {
            (Self::Digit, true) => vec![(48, 57)],
            (Self::Digit, false) => ranges_of(r"\p{Nd}"),
            (Self::Space, true) => ASCII_SPACE.to_vec(),
            (Self::Space, false) => SPACE.to_vec(),
            (Self::Word, true) => vec![(48, 57), (65, 90), (95, 95), (97, 122)],
            (Self::Word, false) => ranges_of(r"[\p{L}\p{N}_]"),
        }
    }
}

fn ranges_of(class: &str) -> Vec<(u32, u32)> {
    let parsed = regex_syntax::parse(class).expect("a class of this file");
    let HirKind::Class(Class::Unicode(class)) = parsed.into_kind() else {
        return Vec::new();
    };
    let ranges = class.ranges().iter();
    ranges
        .map(|range| (range.start().into(), range.end().into()))
        .collect()
}

/// Python's `text.isalpha()` for one character.
pub fn is_letter(one: char) -> bool {
    Set::from_ranges(ranges_of(r"\p{L}")).has(one)
}

/// Python's `text.isidentifier()`.
pub fn is_identifier(text: &str) -> bool {
    let mut characters = text.chars();
    let start = Set::from_ranges(ranges_of(r"[\p{XID_Start}_]"));
    let more = Set::from_ranges(ranges_of(r"\p{XID_Continue}"));
    characters.next().is_some_and(|one| start.has(one)) && characters.all(|one| more.has(one))
}

/// One part of a set in brackets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Range(u32, u32),
    Category { kind: Category, negate: bool },
}

/// A set of characters.
#[derive(Debug, Clone)]
pub struct Set {
    /// What happens to a character before it is looked up.
    fold: Fold,
    /// Sorted, with a gap between any two.
    ranges: Vec<(u32, u32)>,
    /// One bit for each character of ASCII, already folded.
    ascii: u128,
}

impl Set {
    fn from_ranges(ranges: Vec<(u32, u32)>) -> Self {
        Self::folded(ranges, Fold::None)
    }

    fn folded(ranges: Vec<(u32, u32)>, fold: Fold) -> Self {
        let mut set = Self {
            fold,
            ranges: joined(ranges),
            ascii: 0,
        };
        let known = (0..128).filter(|code| set.holds(lower(*code, fold)));
        set.ascii = known.fold(0, |bits, code| bits | 1 << code);
        set
    }

    pub fn all() -> Self {
        Self::from_ranges(vec![(0, LAST)])
    }

    pub fn all_but(one: char) -> Self {
        let one = u32::from(one);
        Self::from_ranges(outside(&[(one, one)]))
    }

    /// The characters of a word, for `\b`.
    pub fn word(ascii: bool) -> Self {
        Self::from_ranges(Category::Word.ranges(ascii))
    }

    /// What a set in brackets holds, or what it does not hold.
    pub fn new(items: &[Item], negate: bool, fold: Fold, ascii: bool) -> Self {
        let mut ranges = Vec::new();
        let mut has_cased = false;
        for item in items {
            match *item {
                Item::Range(first, last) if fold == Fold::None => ranges.push((first, last)),
                Item::Range(first, last) => {
                    ranges.push((first, last));
                    for code in (first..=last).filter(|code| is_cased(*code, fold)) {
                        has_cased = true;
                        let small = lower(code, fold);
                        ranges.push((small, small));
                        if fold == Fold::Unicode {
                            let same = SAME_CAPITAL.iter().filter(|some| some.contains(&small));
                            ranges.extend(same.copied().flatten().map(|&code| (code, code)));
                        }
                    }
                }
                Item::Category { kind, negate } => {
                    let found = joined(kind.ranges(ascii));
                    ranges.extend(if negate { outside(&found) } else { found });
                }
            }
        }
        let mut ranges = joined(ranges);
        if negate {
            ranges = outside(&ranges);
        }
        // Python looks at the characters themselves unless the set has a letter with two forms.
        Self::folded(ranges, if has_cased { fold } else { Fold::None })
    }

    fn holds(&self, code: u32) -> bool {
        let after = self.ranges.partition_point(|(first, _)| *first <= code);
        after > 0 && code <= self.ranges[after - 1].1
    }

    pub fn has(&self, one: char) -> bool {
        let code = u32::from(one);
        if code < 128 {
            self.ascii >> code & 1 == 1
        } else {
            self.holds(lower(code, self.fold))
        }
    }
}

/// The same characters in as few ranges as possible.
fn joined(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut joined: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        match joined.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = last.max(*end),
            _ => joined.push((first, last)),
        }
    }
    joined
}

/// All other characters.
fn outside(ranges: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut free = 0;
    let mut others = Vec::new();
    for &(first, last) in ranges {
        if first > free {
            others.push((free, first - 1));
        }
        free = last + 1;
    }
    if free <= LAST {
        others.push((free, LAST));
    }
    others
}
