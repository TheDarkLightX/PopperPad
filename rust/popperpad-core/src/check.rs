//! Pure check semantics. The runner supplies categories and owns all effects.

use serde::{Deserialize, Serialize};

mod generated {
    include!("../policy/check/transition.rs");
}

/// The variant order also determines tie breaking in the next-check planner.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Refute,
    Prove,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Refute,
    Support,
    Neutral,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Inconclusive,
    Pass,
    Fail,
}

impl Mode {
    #[must_use]
    pub fn accepts(self, verdict_on_pass: Verdict) -> bool {
        matches!(
            (self, verdict_on_pass),
            (Self::Refute, Verdict::Refute) | (Self::Prove, Verdict::Support)
        )
    }

    /// The reference aggregation uses only the presence of each category.
    /// An empty slice produces three zeroes and yields Inconclusive.
    #[must_use]
    pub fn summarize(self, observations: &[Outcome]) -> Outcome {
        use Outcome::*;
        let [result] = generated::transition(&[
            (self == Self::Prove).into(),
            observations.contains(&Pass).into(),
            observations.contains(&Fail).into(),
            observations.contains(&Inconclusive).into(),
        ])
        .expect("four booleans are in the finite domain");
        [Inconclusive, Pass, Fail][result as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_categories_including_empty_repetitions_and_permutations() {
        use Outcome::*;
        for mode in [Mode::Prove, Mode::Refute] {
            assert!(!mode.accepts(Verdict::Neutral));
            assert_eq!(mode.accepts(Verdict::Support), mode == Mode::Prove);
            assert_eq!(mode.accepts(Verdict::Refute), mode == Mode::Refute);
            for len in 0..=5 {
                for mut code in 0..3usize.pow(len) {
                    let mut inputs = Vec::new();
                    for _ in 0..len {
                        inputs.push([Fail, Inconclusive, Pass][code % 3]);
                        code /= 3;
                    }
                    let precedence = match mode {
                        Mode::Prove => [Fail, Pass, Inconclusive],
                        Mode::Refute => [Pass, Inconclusive, Fail],
                    };
                    let expected = precedence
                        .into_iter()
                        .find(|x| inputs.contains(x))
                        .unwrap_or(Inconclusive);
                    assert_eq!(mode.summarize(&inputs), expected);
                }
            }
        }
    }
}
