//! Python's `re` for the patterns of recipes: whether a pattern is one, and whether a text has a match for it.
//!
//! It takes Python's dialect for text, with the error texts of Python 3.12. A match is looked for as Python does, by
//! trying one way after the other, so a pattern that takes Python forever takes this forever too.

mod characters;
mod parse;
mod program;

use program::Program;

/// Why a text is no pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Python's `re.error`, `OverflowError` or `RecursionError`.
    Invalid(String),
    /// A `ValueError`, which callers that expect the others do not catch.
    Raised(String),
}

/// A pattern that is ready to be used, as from Python's `re.compile(pattern)`.
#[derive(Debug)]
pub struct Pattern(Program);

impl Pattern {
    pub fn new(pattern: &str) -> Result<Self, Refused> {
        let (sequence, flags) = parse::parse(pattern)?;
        Program::new(&sequence, flags).map(Self)
    }

    /// Whether `re.search(pattern, text)` finds something.
    #[must_use]
    pub fn is_in(&self, text: &str) -> bool {
        self.0.is_in(&text.chars().collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_in(pattern: &str, text: &str) -> bool {
        Pattern::new(pattern).expect(pattern).is_in(text)
    }

    /// Longer than the stack is deep, were each step of a match a call.
    #[test]
    fn a_long_text_needs_no_deep_stack() {
        let text = "ab".repeat(200_000);
        assert!(is_in("^(?:a|b)*$", &text));
        assert!(is_in("^(?:(a)|(b))*?$", &text));
        assert!(!is_in("^(?:a|b)*c", &text));
    }

    #[test]
    fn a_step_that_takes_nothing_ends_a_loop() {
        for pattern in ["(?:a*)*b", "(?:a*)*?b", "(?:a*)*+b", "(?:)*b", "(?:|a)+b"] {
            assert!(is_in(pattern, "aab"), "{pattern}");
            assert!(!is_in(pattern, "aac"), "{pattern}");
        }
    }

    /// What a group held before a way that failed counts again after it.
    #[test]
    fn a_way_that_fails_leaves_no_trace() {
        assert!(is_in(r"^(?:(a)|b)*?(?:(a)c|a)\1$", "baaa"));
        assert!(!is_in(r"^(?:(a)c|ab)\1$", "aba"));
        assert!(is_in(r"^(?:(a)(?!\1)|a)+$", "aa"));
        assert!(!is_in(r"^(?!(a)b)a\1", "aa"));
    }

    #[test]
    fn a_possessive_step_gives_nothing_back() {
        assert!(!is_in("a*+a", "aaa"));
        assert!(!is_in("^(?:a|ab)++c", "abc"));
        assert!(is_in("^(?:a|ab)+c", "abc"));
        assert!(!is_in("^(?>a|ab)c", "abc"));
    }

    #[test]
    fn groups_nest_only_so_deep() {
        let nested = |levels: usize| "(".repeat(levels) + &")".repeat(levels);
        // The stack of a test's own thread is too small for a debug build.
        let deep = std::thread::Builder::new().stack_size(1 << 24);
        let checked = deep.spawn(move || {
            assert!(Pattern::new(&nested(parse::MAX_NESTED_GROUPS)).is_ok());
            let refused = Pattern::new(&nested(200_000)).expect_err("too deep");
            let text = "maximum recursion depth exceeded".to_owned();
            assert_eq!(refused, Refused::Invalid(text));
        });
        checked.expect("a thread").join().expect("both hold");
    }
}
