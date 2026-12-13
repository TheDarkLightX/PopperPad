//! Bind the Rust types to the complete finite ZenoFCIS relation in policy/next.json.

use serde::Serialize;

mod generated {
    include!("../../policy/next/transition.rs");
}

use crate::check::Mode;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Unknown,
    Supported,
    Falsified,
    Disputed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Closed,
    Review,
    Absent,
    Invalid,
    Inspect,
    OverBudget,
    Candidate,
}

#[derive(Clone, Copy)]
pub(super) enum Group {
    Absent = 0,
    Invalid = 1,
    Valid = 2,
}

pub(super) fn classify(
    support: bool,
    refutation: bool,
    challenge: bool,
    mode: Mode,
    group: Group,
    previous: bool,
    fits: bool,
) -> (State, Disposition) {
    let [state, reason] = generated::transition(&[
        support.into(),
        refutation.into(),
        challenge.into(),
        (mode == Mode::Prove).into(),
        group as i128,
        previous.into(),
        fits.into(),
    ])
    .expect("typed inputs are in the finite policy domain");

    let state = [
        State::Unknown,
        State::Supported,
        State::Falsified,
        State::Disputed,
    ][state as usize];
    let reason = [
        Disposition::Closed,
        Disposition::Review,
        Disposition::Absent,
        Disposition::Invalid,
        Disposition::Inspect,
        Disposition::OverBudget,
        Disposition::Candidate,
    ][reason as usize];
    (state, reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entire_relation_agrees_with_the_decision_rules() {
        use Disposition::*;
        use State::*;
        for (support, refutation, expected) in [
            (false, false, Unknown),
            (true, false, Supported),
            (false, true, Falsified),
            (true, true, Disputed),
        ] {
            for mode in [Mode::Refute, Mode::Prove] {
                for group in [Group::Absent, Group::Invalid, Group::Valid] {
                    for bits in 0..8 {
                        let challenge = bits & 1 != 0;
                        let prior = bits & 2 != 0;
                        let fits = bits & 4 != 0;
                        let reason = match expected {
                            Disputed => Review,
                            Falsified => Closed,
                            Supported if !challenge || mode == Mode::Prove => Closed,
                            _ => match group {
                                Group::Absent => Absent,
                                Group::Invalid => Invalid,
                                Group::Valid if prior => Inspect,
                                Group::Valid if fits => Candidate,
                                Group::Valid => OverBudget,
                            },
                        };
                        assert_eq!(
                            classify(support, refutation, challenge, mode, group, prior, fits),
                            (expected, reason)
                        );
                    }
                }
            }
        }
        assert_eq!(generated::transition(&[0, 0, 0, 0, 3, 0, 0]), None);
        assert_eq!(generated::transition(&[0; 6]), None);
    }
}
