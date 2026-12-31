//! What a person is told about one answer: the rule, written down before the code.
//!
//! [`rules`] says for every outcome exactly when it applies. [`problem`] turns that into a finite problem for the
//! synthesiser of ZenoFCIS: find a program that agrees with every line on all 128 inputs. The program it found is
//! [`found::transition`], unchanged, and `popperpad_commons::verdicts::decide` is the same thing written by hand.

use popperpad_commons::verdicts::{Known, Outcome};
use popperpad_commons::{object, Json};
use std::collections::BTreeMap;
use std::ops::{BitAnd, BitOr, Not};

/// Written by `zeno-fcis synth run` from [`problem`], which `export` saves as `verdict.json`. Never edited.
#[path = "../made/verdict.rs"]
#[allow(clippy::all, clippy::pedantic)]
pub mod found;

/// The fields of [`Known`], in this order.
pub const INPUTS: [&str; 7] = [
    "page", "matches", "closed", "named", "arrived", "here", "holds",
];

/// The seven inputs of row 0 to 127. The first one changes slowest.
#[must_use]
pub fn row(number: usize) -> [bool; 7] {
    std::array::from_fn(|at| number >> (INPUTS.len() - 1 - at) & 1 == 1)
}

#[must_use]
pub fn known(row: [bool; 7]) -> Known {
    let [page, matches, closed, named, arrived, here, holds] = row;
    Known {
        page,
        matches,
        closed,
        named,
        arrived,
        here,
        holds,
    }
}

// --- the rule ------------------------------------------------------------------------------------------------------

/// A statement about the inputs.
#[derive(Debug, Clone)]
pub enum When {
    Is(usize),
    No(Box<When>),
    Both(Box<When>, Box<When>),
}

impl Not for When {
    type Output = Self;

    fn not(self) -> Self {
        Self::No(Box::new(self))
    }
}

impl BitAnd for When {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self::Both(Box::new(self), Box::new(other))
    }
}

/// The synthesiser has no "or".
impl BitOr for When {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        !(!self & !other)
    }
}

impl When {
    #[must_use]
    pub fn holds(&self, row: &[bool; 7]) -> bool {
        match self {
            Self::Is(at) => row[*at],
            Self::No(what) => !what.holds(row),
            Self::Both(one, other) => one.holds(row) && other.holds(row),
        }
    }

    /// The same statement with its `which`-th input turned round, counted from the left.
    fn turned(&self, which: &mut usize) -> Self {
        match self {
            Self::Is(_) => {
                let here = *which == 0;
                *which = which.wrapping_sub(1);
                if here {
                    !self.clone()
                } else {
                    self.clone()
                }
            }
            Self::No(what) => !what.turned(which),
            Self::Both(one, other) => {
                let one = one.turned(which);
                one & other.turned(which)
            }
        }
    }

    fn words(&self) -> usize {
        match self {
            Self::Is(_) => 1,
            Self::No(what) => what.words(),
            Self::Both(one, other) => one.words() + other.words(),
        }
    }
}

/// When each outcome applies. The order gives the number of each outcome.
#[must_use]
pub fn rules() -> Vec<(Outcome, When)> {
    let [page, matches, closed, named, arrived, here, holds] =
        std::array::from_fn(When::Is).map(|input| move || input.clone());
    // The host's page, or the clock alone, has ended the round.
    let settled = || page() & matches();
    let over = || !page() & closed();
    let ended = || settled() | over();
    vec![
        (Outcome::Waiting, !page() & !closed() & arrived()),
        (
            Outcome::Unconfirmed,
            !page() & !arrived() & (!closed() | named()),
        ),
        (
            Outcome::NeedsBytes,
            !here() & (page() & !matches() | over() & named() & arrived()),
        ),
        (
            Outcome::Owed,
            over() & named() & arrived() & here() & holds(),
        ),
        (
            Outcome::Paid,
            settled() & named() & arrived() & here() & holds(),
        ),
        (Outcome::Unasked, !named() & ended()),
        (Outcome::Late, settled() & named() & !arrived()),
        (
            Outcome::Wrong,
            named() & arrived() & here() & !holds() & ended(),
        ),
        (Outcome::Missing, settled() & named() & arrived() & !here()),
        (Outcome::HostAtFault, page() & !matches() & here()),
    ]
}

/// Every rule that differs from this one in a single place: one input of one line turned round.
#[must_use]
pub fn changed() -> Vec<Vec<(Outcome, When)>> {
    let rules = rules();
    let mut out = Vec::new();
    for (line, (_, when)) in rules.iter().enumerate() {
        for word in 0..when.words() {
            let mut other = rules.clone();
            other[line].1 = when.turned(&mut { word });
            out.push(other);
        }
    }
    out
}

// --- the problem for the synthesiser -------------------------------------------------------------------------------

/// Nodes that only point backwards. Equal nodes are shared.
struct Graph(Vec<Json>);

impl Graph {
    fn new(inputs: usize) -> Self {
        Self((0..inputs).map(|at| node("input", &[at])).collect())
    }

    fn add(&mut self, name: &str, args: &[usize]) -> usize {
        let new = node(name, args);
        self.0
            .iter()
            .position(|old| *old == new)
            .unwrap_or_else(|| {
                self.0.push(new);
                self.0.len() - 1
            })
    }

    fn when(&mut self, what: &When) -> usize {
        match what {
            When::Is(at) => *at,
            When::No(what) => {
                let what = self.when(what);
                self.add("not", &[what])
            }
            When::Both(one, other) => {
                let (one, other) = (self.when(one), self.when(other));
                self.add("and", &[one, other])
            }
        }
    }

    /// A place the search has to fill in.
    fn hole(&mut self, number: u64, from: impl IntoIterator<Item = Json>) -> usize {
        let from: Vec<Json> = from.into_iter().collect();
        self.0
            .push(object! {"hole" => number, "alternatives" => from});
        self.0.len() - 1
    }

    fn json(self, root: usize) -> Json {
        object! {"nodes" => self.0, "roots" => vec![root as u64]}
    }
}

fn node(name: &str, args: &[usize]) -> Json {
    let args = args.iter().map(|at| Json::from(*at as u64));
    Json::Array(std::iter::once(name.into()).chain(args).collect())
}

/// True when the answer is k exactly where line k says so, for every k.
fn contract(rules: &[(Outcome, When)]) -> Json {
    let mut graph = Graph::new(INPUTS.len() + 1);
    let mut root = None;
    for (number, (_, when)) in rules.iter().enumerate() {
        let number = graph.add("int", &[number]);
        let said = graph.add("eq", &[INPUTS.len(), number]);
        let when = graph.when(when);
        let line = graph.add("eq", &[said, when]);
        root = Some(root.map_or(line, |before| graph.add("and", &[before, line])));
    }
    graph.json(root.expect("a rule has lines"))
}

/// The shape of the program. Three outcomes and one test are left for the search to find.
fn sketch() -> Json {
    let mut graph = Graph::new(INPUTS.len());
    let [page, matches, closed, named, arrived, here, holds] = std::array::from_fn(|at| at);
    let all = rules().len();
    let say: BTreeMap<Outcome, usize> = rules()
        .iter()
        .enumerate()
        .map(|(number, (outcome, _))| (*outcome, graph.add("int", &[number])))
        .collect();
    let any = || (0..all).map(|number| node("int", &[number]));
    let [paid, owed, blame] = [1, 2, 3].map(|number| graph.hole(number, any()));
    let tests = [holds, here, arrived, named].map(|at| node("input", &[at]));
    let last = graph.hole(4, tests);
    let mut pick = |test, yes, no| graph.add("select", &[test, yes, no]);
    let mut good = |best, without_bytes, late| {
        let checked = pick(last, best, say[&Outcome::Wrong]);
        let held = pick(here, checked, without_bytes);
        let came = pick(arrived, held, late);
        pick(named, came, say[&Outcome::Unasked])
    };
    let settled = good(paid, say[&Outcome::Missing], say[&Outcome::Late]);
    let over = good(owed, say[&Outcome::NeedsBytes], say[&Outcome::Unconfirmed]);
    let differs = pick(here, blame, say[&Outcome::NeedsBytes]);
    let waits = pick(arrived, say[&Outcome::Waiting], say[&Outcome::Unconfirmed]);
    let published = pick(matches, settled, differs);
    let silent = pick(closed, over, waits);
    let root = pick(page, published, silent);
    graph.json(root)
}

/// Schema `zeno-fcis/synthesis-problem/1`.
#[must_use]
pub fn problem(rules: &[(Outcome, When)]) -> Json {
    let inputs = INPUTS.map(|name| object! {"name" => name, "type" => object! {"kind" => "bool"}});
    let kind = object! {"kind" => "int", "min" => 0_u64, "max" => rules.len() as u64 - 1};
    object! {
        "schema" => "zeno-fcis/synthesis-problem/1", "profile" => "zeno-fcis/finite-i128/1",
        "inputs" => inputs.to_vec(), "outputs" => vec![object! {"name" => "outcome", "type" => kind}],
        "contract" => contract(rules), "sketch" => sketch(),
    }
}

// --- the order of the questions ------------------------------------------------------------------------------------

/// Tests in the smallest program that asks in this order, and the questions it asks over all inputs.
#[must_use]
pub fn costs(order: &[usize; 7], answers: &[Outcome; 128]) -> (usize, usize) {
    // Start with the full table in this order and fold the last question away again and again. A test whose two sides
    // are equal is not needed, and equal tests are shared.
    let place = |number: usize| -> usize {
        let bit = |(at, input): (usize, &usize)| (number >> (6 - at) & 1) << (6 - input);
        order.iter().enumerate().map(bit).sum()
    };
    let mut level: Vec<usize> = (0..128).map(|at| answers[place(at)] as usize).collect();
    let (mut tests, mut asked, mut below) = (BTreeMap::new(), 0, 1);
    while level.len() > 1 {
        let depth = level.len();
        below *= 2;
        let fold = |pair: &[usize]| {
            if pair[0] == pair[1] {
                return pair[0];
            }
            asked += below;
            let next = Outcome::ALL.len() + tests.len();
            *tests.entry((depth, pair[0], pair[1])).or_insert(next)
        };
        level = level.chunks(2).map(fold).collect();
    }
    (tests.len(), asked)
}

/// Every order of the seven questions.
#[must_use]
pub fn orders() -> Vec<[usize; 7]> {
    let mut out = vec![Vec::new()];
    for _ in 0..INPUTS.len() {
        let longer = |start: Vec<usize>| {
            let left = (0..INPUTS.len()).filter(|input| !start.contains(input));
            let add = |input| [start.as_slice(), &[input]].concat();
            left.map(add).collect::<Vec<_>>()
        };
        out = out.into_iter().flat_map(longer).collect();
    }
    let whole = |order: Vec<usize>| order.try_into().expect("seven questions");
    out.into_iter().map(whole).collect()
}
