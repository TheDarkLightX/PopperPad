//! Small finite games between one honest person and everybody else.
//!
//! A game is a start and a rule that says who moves and where each move leads. [`reach`] lists every state that can
//! occur. Written as JSON it is what the arena tool of ZenoFCIS solves and certifies. [`Arena::holds`] answers the same
//! question in another way and needs nothing but this file.

use popperpad_commons::{object, Json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

/// Half of what the arena tool admits, so a game that grew by accident is noticed here.
const MOST_STATES: usize = 5_000;
/// Short enough for the arena tool, long enough for every state and move here.
const MOST_LETTERS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The person we protect.
    Honest,
    /// Everybody who may be working against them, together.
    Others,
}

pub trait Game {
    type State: Clone + Ord + Debug;
    type Move: Clone + Debug;

    fn start(&self) -> Self::State;
    /// Who moves, and where each move leads. No moves means that the game is over.
    fn moves(&self, state: &Self::State) -> (Side, Steps<Self>);
}

pub type Steps<G> = Vec<(<G as Game>::Move, <G as Game>::State)>;

/// What the honest side wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goal {
    /// Never to enter one of these states.
    Never(BTreeSet<usize>),
    /// The largest number among the states that keep coming back is even. Each state has 0, 1 or 2.
    Again(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub side: Side,
    pub label: String,
    pub edges: Vec<(String, usize)>,
}

/// A whole game, written out. It starts at node 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arena {
    pub nodes: Vec<Node>,
    pub goal: Goal,
}

/// Every state that can occur, the start first, and the moves between them.
#[must_use]
pub fn reach<G: Game>(game: &G) -> (Vec<G::State>, Vec<Node>) {
    let mut states = vec![game.start()];
    let mut place = BTreeMap::from([(game.start(), 0)]);
    let mut nodes = Vec::new();
    while let Some(state) = states.get(nodes.len()).cloned() {
        let (side, moves) = game.moves(&state);
        let mut edges: Vec<_> = moves
            .into_iter()
            .map(|(step, target)| {
                let at = *place.entry(target.clone()).or_insert_with(|| {
                    states.push(target);
                    states.len() - 1
                });
                (short(&step), at)
            })
            .collect();
        if edges.is_empty() {
            // The arena tool wants a move everywhere.
            edges.push(("rest".to_owned(), nodes.len()));
        }
        assert!(states.len() <= MOST_STATES, "this game has too many states");
        nodes.push(Node {
            side,
            label: short(&state),
            edges,
        });
    }
    (states, nodes)
}

fn short(what: &impl Debug) -> String {
    format!("{what:?}").chars().take(MOST_LETTERS).collect()
}

impl Arena {
    /// `bad` names the states that the honest side must never enter.
    pub fn never<G: Game>(game: &G, bad: impl Fn(&G::State) -> bool) -> Self {
        let (states, nodes) = reach(game);
        let bad = (0..states.len()).filter(|at| bad(&states[*at])).collect();
        Self {
            nodes,
            goal: Goal::Never(bad),
        }
    }

    /// `rank` is 2 where something good happens, 1 where a chance for it went by, and 0 where nothing was decided.
    pub fn again<G: Game>(game: &G, rank: impl Fn(&G::State) -> u8) -> Self {
        let (states, nodes) = reach(game);
        Self {
            nodes,
            goal: Goal::Again(states.iter().map(rank).collect()),
        }
    }

    /// The input of the arena tool, schema `zeno-fcis/arena/1`.
    #[must_use]
    pub fn json(&self) -> Json {
        let goal = match &self.goal {
            Goal::Never(bad) => {
                let bad: Vec<u64> = bad.iter().map(|at| *at as u64).collect();
                object! {"kind" => "safety", "states" => bad}
            }
            Goal::Again(ranks) => {
                let ranks: Vec<u64> = ranks.iter().map(|rank| u64::from(*rank)).collect();
                object! {"kind" => "parity", "priorities" => ranks}
            }
        };
        let nodes = self.nodes.iter().map(|node| {
            let edges = node.edges.iter();
            let edges = edges.map(|(step, at)| vec![step.clone().into(), (*at as u64).into()]);
            object! {
                "owner" => u64::from(node.side == Side::Others), "observation" => node.label.clone(),
                "edges" => edges.map(Json::Array).collect::<Vec<_>>(),
            }
        });
        object! {
            "schema" => "zeno-fcis/arena/1", "observation" => "perfect", "roots" => vec![0_u64], "objective" => goal,
            "nodes" => nodes.collect::<Vec<_>>(),
        }
    }

    /// Whether the honest side reaches its goal from the start, whatever the others do.
    #[must_use]
    pub fn holds(&self) -> bool {
        let every: Set = (0..self.nodes.len()).collect();
        let won = match &self.goal {
            Goal::Never(bad) => settle(&every - bad, |safe| safe & &self.leads_to(safe)),
            Goal::Again(ranks) => {
                assert!(ranks.iter().all(|rank| *rank <= 2), "a rank is 0, 1 or 2");
                let of = |rank: u8| -> Set {
                    (0..ranks.len()).filter(|at| ranks[*at] == rank).collect()
                };
                let (nothing, missed, good) = (of(0), of(1), of(2));
                settle(every.clone(), |top| {
                    let good = &good & &self.leads_to(top);
                    settle(Set::new(), |mid| {
                        let fixed = &good | &(&missed & &self.leads_to(mid));
                        settle(every.clone(), |low| {
                            &fixed | &(&nothing & &self.leads_to(low))
                        })
                    })
                })
            }
        };
        won.contains(&0)
    }

    /// The states from which the next one is in `goal` whatever the others do.
    fn leads_to(&self, goal: &Set) -> Set {
        let inside = |at: &usize| {
            let node = &self.nodes[*at];
            let mut next = node.edges.iter().map(|(_, to)| goal.contains(to));
            match node.side {
                Side::Honest => next.any(|good| good),
                Side::Others => next.all(|good| good),
            }
        };
        (0..self.nodes.len()).filter(inside).collect()
    }
}

type Set = BTreeSet<usize>;

fn settle(mut value: Set, change: impl Fn(&Set) -> Set) -> Set {
    loop {
        let after = change(&value);
        if after == value {
            return value;
        }
        value = after;
    }
}

/// Every way to play a game to its end, or for `most` moves where it can go on for ever. Moves that change nothing are
/// left out.
pub fn paths<G: Game>(game: &G, most: usize, mut visit: impl FnMut(&[G::Move], &G::State)) {
    let mut stack = vec![(Vec::new(), game.start())];
    while let Some((path, state)) = stack.pop() {
        let (_, moves) = game.moves(&state);
        if moves.is_empty() || path.len() == most {
            visit(&path, &state);
            continue;
        }
        for (step, target) in moves.into_iter().rev().filter(|(_, to)| *to != state) {
            let mut path = path.clone();
            path.push(step);
            stack.push((path, target));
        }
    }
}

// --- cases ---------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// What the code does, and it holds.
    Rule,
    /// What the code does, and it does not hold: a weakness to tell people about.
    Limit,
    /// It would hold, but the code does not do it.
    Wanted,
    /// A broken variant that has to lose. Without one, a question might be impossible to fail.
    Defect,
}

impl Kind {
    #[must_use]
    pub const fn holds(self) -> bool {
        matches!(self, Self::Rule | Self::Wanted)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Limit => "limit",
            Self::Wanted => "wanted",
            Self::Defect => "defect",
        }
    }
}

/// One question about one game, with the answer that the solvers have to confirm.
#[derive(Debug, Clone)]
pub struct Case {
    pub name: &'static str,
    pub asks: &'static str,
    pub kind: Kind,
    pub arena: Arena,
}

#[cfg(test)]
mod tests {
    use super::Side::{Honest, Others};
    use super::*;

    fn arena(goal: Goal, nodes: &[(Side, &[usize])]) -> Arena {
        let node = |(side, to): &(Side, &[usize])| Node {
            side: *side,
            label: String::new(),
            edges: to.iter().map(|at| (at.to_string(), *at)).collect(),
        };
        Arena {
            nodes: nodes.iter().map(node).collect(),
            goal,
        }
    }

    #[test]
    fn games_solved_by_hand() {
        let never =
            |side| arena(Goal::Never([1].into()), &[(side, &[0, 1]), (Honest, &[1])]).holds();
        assert!(never(Honest) && !never(Others));
        let again = |side, ranks: [u8; 2]| {
            let goal = Goal::Again(ranks.to_vec());
            arena(goal, &[(side, &[0, 1]), (Honest, &[0])]).holds()
        };
        // The others may stay at the first state for ever, or go round.
        assert!(again(Others, [0, 2]));
        assert!(!again(Others, [1, 2]));
        assert!(!again(Others, [0, 1]));
        assert!(again(Honest, [1, 2]));
    }
}
