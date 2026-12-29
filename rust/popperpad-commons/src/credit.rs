//! Who has promised computer time to whom, read from everybody's feeds.
//!
//! A promise is always one named person's: "I will do a unit of work for whoever holds this". It comes into being when
//! its issuer pays with it, moves when a holder passes it on, and is gone when the issuer has done the work.
//!
//! Nobody has the full picture, so the rules are built to survive a partial one. What somebody spends counts in the
//! order of their own feed and only while what is known to have come in covers it. The first item that is not covered
//! holds back everything after it. Whatever one reader accepts, every reader who has learned more accepts too. Skipping
//! the uncovered item and taking the next one would break that: news of a payment could turn an accepted item into a
//! refused one. The only exceptions are proofs that somebody broke a rule: the feed of a key that told two stories ends
//! at the last line both stories share, and a game stops where its host did (`replay`).
//!
//! There is no clock in here. A deadline has passed for somebody once their own feed has reached it, because time never
//! runs backwards in a feed.
//!
//! What no rule here can do is make somebody pay. A person can stop writing, or name an answer and never send its
//! bytes. The promises set aside for such an order stay set aside, because nobody else can tell who is at fault. And
//! whoever tells two stories loses every reader's trust, but what they paid after that point is gone as well. So say
//! yes only to requests that fit [`Ledger::room_for`].

use crate::entry::{follows, told_two_stories, Entry};
use crate::name::{bytes32, Key, Ref};
use crate::replay::Game;
use crate::rounds::World;
use crate::seed::Bytes;
use crate::shelf::{self, Keep, MAX_TIMES};
use crate::terms::Terms;
use crate::value::{bad, key, reference, row, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;

/// Percent of the checked work somebody did for you that you may lose if they never pay, until you say otherwise. A
/// tenth is little enough to shrug off, and enough that a regular helper can ask first.
pub const SHARE: u64 = 10;
/// Answers by one person to one question: enough to correct slips, and it bounds the checking.
pub const MAX_TRIES: usize = 8;
/// A bigger circle would wait for ever for its last sleeping member.
pub const MAX_EDGES: usize = 32;
/// The same as the description of a game.
const MAX_TEXT: usize = 2_000;
/// The unit of a game that pays with its host's own promises.
pub const CREDITS: &str = "credits";

/// What a reader of swaps has besides the lines.
pub trait Judge: World {
    /// Checked units of an answer to an order, or an error for a wrong one. `None` means that this reader cannot tell,
    /// because the answer is not checked yet or the problem is one it does not know. Then the answer waits and nobody
    /// is blamed. New keys cost nothing, so a request to anybody can draw a flood of answers: check a few at a time.
    /// Never asked about kept files.
    fn check(&self, order: &Order, answer: &[u8]) -> Option<Result<u64>>;
}

/// The result of each check, by question and answer. Neither the answer nor the rules ever change, so it stays valid.
pub type Memo = BTreeMap<(Ref, Ref), Option<u64>>;

// --- feeds ---------------------------------------------------------------------------------------------------------

/// The part of one person's feed that counts for this reader.
#[derive(Debug, Clone, Default)]
pub struct Feed {
    pub lines: Vec<Arc<Entry>>,
    /// The date of the last line that counts, whether or not it is about swaps.
    pub at: u64,
    /// Nothing can follow any more, because the key broke its own chain.
    pub ended: bool,
    /// What it signed from that point on. It pays nobody, but it shows for what others worked.
    pub cut: Vec<Arc<Entry>>,
    pub proof: Option<[Arc<Entry>; 2]>,
}

impl Feed {
    /// Nothing dated before the deadline can still turn up in this feed.
    #[must_use]
    pub fn past(&self, deadline: u64) -> bool {
        self.ended || self.at >= deadline
    }
}

/// The feeds of a store that takes lines in only when they follow the one before.
///
/// `lines` can leave out everything that is not about swaps ([`KINDS`]), in any order. `heads` has the date of the last
/// line of every feed that never told two stories. Read those that did in full, with [`feeds`].
#[must_use]
pub fn checked(
    lines: impl IntoIterator<Item = Arc<Entry>>,
    heads: impl IntoIterator<Item = (Key, u64)>,
) -> BTreeMap<Key, Feed> {
    let feed = |at| Feed {
        at,
        ..Feed::default()
    };
    let mut out: BTreeMap<Key, Feed> = heads.into_iter().map(|(who, at)| (who, feed(at))).collect();
    for line in lines {
        if let Some(feed) = out.get_mut(&line.feed) {
            // It may have come in after the heads were read.
            feed.at = feed.at.max(line.at);
            feed.lines.push(line);
        }
    }
    for feed in out.values_mut() {
        feed.lines.sort_unstable_by_key(|line| line.seq);
    }
    out
}

/// The unbroken start of every feed, from all lines a reader has. Order and repeats do not matter, but a line that is
/// left out ends its feed right there: nobody can tell what it said.
#[must_use]
pub fn feeds(lines: impl IntoIterator<Item = Arc<Entry>>) -> BTreeMap<Key, Feed> {
    let mut table: BTreeMap<Key, Vec<Arc<Entry>>> = BTreeMap::new();
    for line in lines {
        table.entry(line.feed).or_default().push(line);
    }
    table
        .into_iter()
        .map(|(who, rows)| (who, unbroken(rows)))
        .collect()
}

fn unbroken(mut rows: Vec<Arc<Entry>>) -> Feed {
    rows.sort_unstable_by_key(|line| (line.seq, line.id));
    rows.dedup_by_key(|line| line.id);
    let mut out = Feed {
        proof: two_stories(&rows),
        ..Feed::default()
    };
    // What both stories share ends before the first number that is told twice.
    let split = out.proof.as_ref().map(|[first, _]| first.seq);
    for line in &rows {
        let next = out.lines.len() as u64;
        if Some(next) == split {
            out.ended = true;
        }
        if out.ended || line.seq != next {
            break;
        }
        let last = out.lines.last();
        if !follows(last.map(|last| &**last), line) {
            // Signed with a date before the one it follows.
            out.proof = last.map(|last| [last.clone(), line.clone()]);
            out.ended = true;
            break;
        }
        out.at = line.at;
        out.lines.push(line.clone());
    }
    if out.ended {
        out.cut = rows.split_off(out.lines.len());
    }
    out
}

/// The first number with two stories, and the pair of lines that shows it. `rows` are sorted by number.
fn two_stories(rows: &[Arc<Entry>]) -> Option<[Arc<Entry>; 2]> {
    rows.iter().enumerate().find_map(|(at, first)| {
        let near = rows[at + 1..]
            .iter()
            .take_while(|line| line.seq <= first.seq + 1);
        near.clone()
            .find(|line| told_two_stories(first, line))
            .map(|line| [first.clone(), line.clone()])
    })
}

// --- what people write ---------------------------------------------------------------------------------------------

/// "I can lend four hours a week." Advice for people. Nothing is computed from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub what: String,
    pub text: String,
    pub units: u64,
    pub until: u64,
}

impl Offer {
    pub fn read(line: &Entry) -> Result<Self> {
        let body = said(line, "offer", &["what", "text", "units", "until"])?;
        Ok(Self {
            what: body.text("what", 1, 80)?,
            text: body.text("text", 0, MAX_TEXT)?,
            units: body.uint("units")?,
            until: body.uint("until")?,
        })
    }
}

/// A request for work.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub id: Ref,
    pub author: Key,
    pub at: u64,
    /// `None`: anybody may help, as a gift.
    pub to: Option<Key>,
    pub family: String,
    pub params: Json,
    pub shard: Option<u64>,
    /// For a kept file: for each window.
    pub price: u64,
    /// Whose promises pay. `None` if the price is zero.
    pub issuer: Option<Key>,
    /// The answer has to be dated before this.
    pub due: u64,
    pub text: String,
    pub keep: Option<Keep>,
}

impl Order {
    pub fn read(line: &Entry) -> Result<Self> {
        let names = ["to", "task", "price", "issuer", "due", "text"];
        let body = said(line, "order", &names)?;
        let task = Fields::of(body.at("task"), &["family", "params", "shard"], "task")?;
        let (to, issuer) = (maybe(body.at("to"), key)?, maybe(body.at("issuer"), key)?);
        let (price, due) = (body.uint("price")?, body.uint("due")?);
        if task.at("params").as_object().is_none() {
            return bad("the settings of a task have names");
        }
        if to == Some(line.feed) || due <= line.at {
            return bad("a request goes to somebody else and leaves them time");
        }
        if price > 0 && (to.is_none() || issuer.is_none()) {
            return bad("only a named person can be paid, in somebody's promises");
        }
        let family = task.text("family", 1, 40)?;
        let keep = (family == "keep")
            .then(|| Keep::read(task.at("params")))
            .transpose()?;
        if keep.is_some() && to.is_none() {
            return bad("a file is kept by a named person");
        }
        let order = Self {
            id: line.id,
            author: line.feed,
            at: line.at,
            to,
            family,
            params: task.at("params").clone(),
            shard: maybe(task.at("shard"), |shard| uint(shard, MAX_INT))?,
            price,
            issuer: issuer.filter(|_| price > 0),
            due,
            text: body.text("text", 0, MAX_TEXT)?,
            keep,
        };
        if u128::from(price) * u128::from(order.times()) > u128::from(MAX_INT) {
            return bad("this request could cost more than a number can hold");
        }
        Ok(order)
    }

    /// How many times the price can fall due.
    #[must_use]
    pub fn times(&self) -> u64 {
        self.keep.as_ref().map_or(1, |keep| keep.times)
    }

    /// What it costs if everything goes well.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.price * self.times()
    }

    /// Paid with promises that were already made. The author's own are made by paying with them.
    #[must_use]
    pub fn spends(&self) -> Option<Key> {
        self.issuer.filter(|issuer| *issuer != self.author)
    }
}

/// Promises passed on, or given out of nothing by their issuer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Give {
    pub id: Ref,
    pub author: Key,
    pub at: u64,
    pub to: Key,
    pub issuer: Key,
    pub amount: u64,
    pub text: String,
}

impl Give {
    pub fn read(line: &Entry) -> Result<Self> {
        let body = said(line, "give", &["to", "issuer", "amount", "text"])?;
        let give = Self {
            id: line.id,
            author: line.feed,
            at: line.at,
            to: body.key("to")?,
            issuer: body.key("issuer")?,
            amount: body.between("amount", 1, MAX_INT)?,
            text: body.text("text", 0, MAX_TEXT)?,
        };
        if give.to == give.author {
            return bad("a gift goes to somebody else");
        }
        Ok(give)
    }
}

/// How many of somebody's promises a person is willing to hold: at most `limit`, and at most `share` percent of what
/// that somebody has done for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trust {
    pub to: Key,
    pub limit: u64,
    pub share: u64,
}

impl Trust {
    pub fn read(line: &Entry) -> Result<Self> {
        let body = said(line, "trust", &["to", "limit", "share"])?;
        Ok(Self {
            to: body.key("to")?,
            limit: body.uint("limit")?,
            share: body.between("share", 0, 100)?,
        })
    }
}

/// `debtor` has promised `amount` to `creditor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Debt {
    pub debtor: Key,
    pub creditor: Key,
    pub amount: u64,
}

/// A proposal to cancel debts that run in a circle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Circle {
    pub id: Ref,
    pub author: Key,
    pub debts: Vec<Debt>,
    pub closer: Key,
    pub until: u64,
}

impl Circle {
    /// Everybody in it has to give up exactly as much as they are freed from.
    pub fn read(line: &Entry) -> Result<Self> {
        let body = said(line, "circle", &["edges", "closer", "until"])?;
        let rows = body.list("edges")?;
        if !(2..=MAX_EDGES).contains(&rows.len()) {
            return bad("a circle has at least two debts and not too many");
        }
        let (mut debts, mut net, mut seen) = (Vec::new(), BTreeMap::new(), BTreeSet::new());
        for item in rows {
            let [debtor, creditor, issuer, amount] = row(item)?;
            let debt = Debt {
                debtor: key(debtor)?,
                creditor: key(creditor)?,
                amount: uint(amount, MAX_INT)?,
            };
            // A debt is a promise by the debtor.
            let twice = !seen.insert((debt.debtor, debt.creditor));
            if key(issuer)? != debt.debtor
                || debt.debtor == debt.creditor
                || debt.amount == 0
                || twice
            {
                return bad("this is not a debt");
            }
            *net.entry(debt.debtor).or_insert(0) += i128::from(debt.amount);
            *net.entry(debt.creditor).or_insert(0) -= i128::from(debt.amount);
            debts.push(debt);
        }
        if net.values().any(|sum| *sum != 0) {
            return bad("somebody would win or lose in this circle");
        }
        let circle = Self {
            id: line.id,
            author: line.feed,
            debts,
            closer: body.key("closer")?,
            until: body.uint("until")?,
        };
        if circle.until <= line.at {
            return bad("this circle is already over");
        }
        Ok(circle)
    }

    #[must_use]
    pub fn people(&self) -> BTreeSet<Key> {
        // Nobody loses or wins, so everybody owes somebody.
        self.debts.iter().map(|debt| debt.debtor).collect()
    }
}

/// Both lines must come from [`crate::entry::read`]. Proof that a closer said yes and no to the same circle, even if
/// both lines stand in one unbroken feed.
#[must_use]
pub fn closed_both_ways(a: &Entry, b: &Entry) -> bool {
    match (Swap::read(a), Swap::read(b)) {
        (Ok(Some(Swap::Close(one, yes))), Ok(Some(Swap::Close(other, no)))) => {
            a.feed == b.feed && one == other && yes != no
        }
        _ => false,
    }
}

/// The kinds of lines that something is computed from here.
pub const KINDS: [&str; 7] = [
    "order",
    "deliver",
    "challenge",
    "give",
    "trust",
    "circle",
    "thanks",
];

/// What one of them can say.
enum Swap {
    Order(Box<Order>),
    Give(Give),
    Trust(Trust),
    Deliver {
        order: Ref,
        window: Option<u64>,
        /// `None`: "no, thank you".
        answer: Option<Ref>,
    },
    Ask {
        order: Ref,
        window: u64,
        nonce: Bytes,
    },
    /// The answer that helped, in the words of the person who had asked anybody: the order and the line with the answer.
    Thank(Ref, Ref),
    Propose(Circle),
    Agree(Ref),
    Close(Ref, bool),
}

impl Swap {
    fn read(line: &Entry) -> Result<Option<Self>> {
        Ok(Some(match line.kind.as_str() {
            "order" => Self::Order(Box::new(Order::read(line)?)),
            "give" => Self::Give(Give::read(line)?),
            "trust" => Self::Trust(Trust::read(line)?),
            "deliver" => {
                let body = said(line, "deliver", &["order", "answer", "window"])?;
                Self::Deliver {
                    order: body.reference("order")?,
                    window: maybe(body.at("window"), |window| uint(window, MAX_TIMES))?,
                    answer: maybe(body.at("answer"), reference)?,
                }
            }
            "challenge" => {
                let body = said(line, "challenge", &["order", "window", "nonce"])?;
                Self::Ask {
                    order: body.reference("order")?,
                    window: body.between("window", 0, MAX_TIMES)?,
                    nonce: bytes32(body.at("nonce").as_str().unwrap_or_default())?,
                }
            }
            "thanks" => {
                // The name of the answer makes the thankful one keep its bytes.
                let body = said(line, "thanks", &["order", "line", "answer"])?;
                body.reference("answer")?;
                Self::Thank(body.reference("order")?, body.reference("line")?)
            }
            "circle" if line.body.get("edges").is_some() => Self::Propose(Circle::read(line)?),
            "circle" if line.body.get("agree").is_some() => {
                Self::Agree(said(line, "circle", &["agree"])?.reference("agree")?)
            }
            "circle" => {
                let body = said(line, "circle", &["close", "done"])?;
                Self::Close(body.reference("close")?, body.flag("done")?)
            }
            _ => return Ok(None),
        }))
    }
}

fn said<'a>(line: &'a Entry, kind: &str, names: &[&str]) -> Result<Fields<'a>> {
    if line.kind != kind {
        return bad(format!("this line is not of the kind {kind}"));
    }
    Fields::of(&line.body, names, kind)
}

fn maybe<T>(value: &Json, read: impl Fn(&Json) -> Result<T>) -> Result<Option<T>> {
    (!value.is_null()).then(|| read(value)).transpose()
}

// --- the ledger ----------------------------------------------------------------------------------------------------

/// What became of an order, or of one question about a kept file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum State {
    #[default]
    Open,
    /// An answer is named, but this reader does not have its bytes or has not checked it.
    Waiting,
    /// Kept files: shown for the first time, and not over yet.
    Running,
    Done,
    /// The person said no.
    Refused,
    /// The person's own feed went past the deadline without a good answer.
    Missed,
}

/// One answer that held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Help {
    pub by: Key,
    pub line: Ref,
    pub at: u64,
    pub units: u64,
}

/// What the owner of a kept file asked in one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question {
    pub line: Ref,
    pub at: u64,
    pub nonce: Bytes,
}

/// An order and what came of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Deal {
    pub order: Arc<Order>,
    pub state: State,
    pub helps: Vec<Help>,
    /// (who, the line with an answer that failed the check)
    pub wrong: Vec<(Key, Ref)>,
    /// Kept file: window -> the owner's question.
    pub asked: BTreeMap<u64, Question>,
    /// Kept file: window that was asked about -> what came of it.
    pub windows: BTreeMap<u64, State>,
    /// A request to anybody: the first line with an answer that its author thanked for. An answer is public as soon as it
    /// is there, and everybody can hand in a copy of it. So only this one says whose work it was.
    pub thanked: Option<Ref>,
    /// Kept file: missed windows whose question got a right answer within one more window. Then the file was not lost.
    pub late: BTreeSet<u64>,
    /// Kept file: windows that count because the owner did not ask.
    pub silent: u64,
    /// Kept file: windows without a question that do not count, because the keeper had failed the question before.
    pub void: u64,
    /// The promises it pays with are known to be there, or were while it was open.
    pub covered: bool,
}

impl Deal {
    fn new(order: Order) -> Self {
        Self {
            covered: order.spends().is_none(),
            order: order.into(),
            state: State::Open,
            helps: Vec::new(),
            wrong: Vec::new(),
            asked: BTreeMap::new(),
            windows: BTreeMap::new(),
            thanked: None,
            late: BTreeSet::new(),
            silent: 0,
            void: 0,
        }
    }

    fn windows_that(&self, came_to: impl Fn(State) -> bool) -> u64 {
        self.windows
            .values()
            .filter(|state| came_to(**state))
            .count() as u64
    }

    /// How many times the price is due.
    #[must_use]
    pub fn paid(&self) -> u64 {
        match (&self.order.keep, self.state) {
            (None, State::Done) => 1,
            (None, _) => 0,
            (Some(_), _) => self.silent + self.windows_that(|state| state == State::Done),
        }
    }

    /// How many times it can never fall due again, so the author has it back.
    #[must_use]
    pub fn lost(&self) -> u64 {
        let over = |state| matches!(state, State::Refused | State::Missed);
        if over(self.state) {
            self.order.times()
        } else {
            self.void + self.windows_that(over)
        }
    }

    /// (what the work that was done costs, what the rest will cost)
    fn price(&self) -> (u128, u128) {
        let times = |n: u64| u128::from(self.order.price) * u128::from(n);
        let (paid, lost) = (self.paid(), self.lost());
        (times(paid), times(self.order.times() - paid - lost))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    Open,
    Done,
    /// The closer said no, or somebody whose yes is missing let the time pass.
    Off,
}

/// A circle and how far it has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ring {
    pub circle: Circle,
    /// person -> the line with their yes
    pub agreed: BTreeMap<Key, Ref>,
    /// What the closer said, and where.
    pub closed: Option<(bool, Ref)>,
    pub state: Closing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Broke {
    TwoStories,
    /// A line is dated before the one it follows.
    WrongDate,
    /// Said yes and no to the same circle.
    ClosedBothWays,
}

/// `lines` is everything needed to check it again.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fault {
    pub who: Key,
    pub what: Broke,
    pub lines: Vec<Ref>,
}

/// Why promises came or went. The order is the one in which [`Ledger::explain`] lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    Game,
    Work,
    Gift,
    FromWork,
    FromGift,
    ToWork,
    ToGift,
    Done,
    Back,
    Circle,
}

impl Why {
    #[must_use]
    pub const fn adds(self) -> bool {
        matches!(
            self,
            Self::Game | Self::Work | Self::Gift | Self::FromWork | Self::FromGift
        )
    }
}

/// One reason why a balance is what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub why: Why,
    /// The other person.
    pub who: Key,
    pub amount: u64,
    pub line: Ref,
}

/// One holder's promises by one issuer. Sums of numbers from strangers do not fit into 64 bits.
#[derive(Debug, Clone, Default)]
struct Pot {
    came: u128,
    gone: u128,
    /// Set aside for orders and circles that are still open.
    held: u128,
    /// Spending that is not covered yet.
    short: u128,
    /// New promises in open orders.
    coming: u128,
    items: Vec<Item>,
}

/// (holder, issuer)
type Pair = (Key, Key);

#[derive(Debug, Clone, Default)]
pub struct Ledger {
    pub feeds: BTreeMap<Key, Feed>,
    pub deals: BTreeMap<Ref, Deal>,
    pub gives: BTreeMap<Ref, Give>,
    pub circles: BTreeMap<Ref, Ring>,
    /// (reader, other person) -> latest word
    pub trusts: BTreeMap<(Key, Key), Trust>,
    pub faults: Vec<Fault>,
    /// Requests that were answered although their authors have since told two stories. Nobody pays for them any more.
    pub cut: BTreeMap<Ref, Deal>,
    /// Whom requests were made to -> the requests, also those above.
    jobs: BTreeMap<Key, Vec<Ref>>,
    pots: BTreeMap<Pair, Pot>,
    /// (for whom, by whom) -> price of checked work
    worked: BTreeMap<(Key, Key), u128>,
    /// (yes to a circle, issuer) where the promises behind the yes are there
    covered: BTreeSet<(Ref, Key)>,
    issued: BTreeMap<Key, u128>,
    redeemed: BTreeMap<Key, u128>,
}

/// How much of my work hangs on one person's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stake {
    /// Units of work they owe me. Presents are in here too.
    pub owes: u64,
    /// Work of mine for which I would have nothing if they broke their word now.
    pub at_risk: u64,
    /// The most that should be.
    pub line: u64,
}

impl Stake {
    #[must_use]
    pub fn room(&self) -> u64 {
        self.line.saturating_sub(self.at_risk)
    }
}

/// Every number that leaves this module fits into JSON. Only a feed full of absurd amounts comes near the limit.
fn small(sum: u128) -> u64 {
    u64::try_from(sum).map_or(MAX_INT, |sum| sum.min(MAX_INT))
}

impl Ledger {
    fn pot(&self, holder: Key, issuer: Key) -> Option<&Pot> {
        self.pots.get(&(holder, issuer))
    }

    fn sum(&self, holder: Key, issuer: Key, of: impl Fn(&Pot) -> u128) -> u64 {
        self.pot(holder, issuer).map_or(0, |pot| small(of(pot)))
    }

    /// Units of work `issuer` still owes `holder`, counting what the holder has set aside.
    #[must_use]
    pub fn owes(&self, issuer: Key, holder: Key) -> u64 {
        self.sum(holder, issuer, |pot| pot.came - pot.gone)
    }

    /// (issuer, holder, units), without the zeros.
    pub fn balances(&self) -> impl Iterator<Item = (Key, Key, u64)> + '_ {
        self.pots
            .iter()
            .map(|((holder, issuer), pot)| (*issuer, *holder, small(pot.came - pot.gone)))
            .filter(|(_, _, units)| *units > 0)
    }

    /// What a holder has set aside for orders and circles that are still open.
    #[must_use]
    pub fn reserved(&self, holder: Key, issuer: Key) -> u64 {
        self.sum(holder, issuer, |pot| pot.held)
    }

    /// How much more must come in before everything the holder gave away is covered.
    #[must_use]
    pub fn short(&self, holder: Key, issuer: Key) -> u64 {
        self.sum(holder, issuer, |pot| {
            pot.short.saturating_sub(pot.came - pot.gone - pot.held)
        })
    }

    /// What a new line in the holder's feed could spend. Nothing, while an earlier one waits to be covered.
    #[must_use]
    pub fn spendable(&self, holder: Key, issuer: Key) -> u64 {
        self.sum(holder, issuer, |pot| match pot.short {
            0 => pot.came - pot.gone - pot.held,
            _ => 0,
        })
    }

    /// New promises that `issuer` has offered `holder` for work that is still open.
    #[must_use]
    pub fn coming(&self, issuer: Key, holder: Key) -> u64 {
        self.sum(holder, issuer, |pot| pot.coming)
    }

    /// Every promise `issuer` ever made.
    #[must_use]
    pub fn issued(&self, issuer: Key) -> u64 {
        self.issued.get(&issuer).map_or(0, |sum| small(*sum))
    }

    /// Promises that are gone, because `issuer` did the work, got them back or cancelled them in a circle.
    #[must_use]
    pub fn redeemed(&self, issuer: Key) -> u64 {
        self.redeemed.get(&issuer).map_or(0, |sum| small(*sum))
    }

    /// What a person is owed less what they owe.
    #[must_use]
    pub fn position(&self, person: Key) -> i128 {
        self.balances()
            .map(|(issuer, holder, units)| {
                let sign = i128::from(holder == person) - i128::from(issuer == person);
                sign * i128::from(units)
            })
            .sum()
    }

    /// The agreed price of checked work this person did for me.
    #[must_use]
    pub fn worked(&self, me: Key, person: Key) -> u64 {
        self.worked.get(&(me, person)).map_or(0, |sum| small(*sum))
    }

    /// The most of my work that should ever hang on this person's word: a share of what they have already done for me.
    /// Somebody who never worked for me starts at zero and goes first.
    #[must_use]
    pub fn line(&self, me: Key, person: Key) -> u64 {
        let mine = self.trusts.get(&(me, person));
        let (limit, share) = mine.map_or((MAX_INT, SHARE), |mine| (mine.limit, mine.share));
        limit.min(small(
            u128::from(self.worked(me, person)) * u128::from(share) / 100,
        ))
    }

    /// What hangs on this person's word, for those open requests to me that `open` picks.
    ///
    /// As the one who made the promises: those I hold, and all work whose payment is not there, because it never was or
    /// because somebody told two stories later. That work stays counted, or a crowd of new keys could pay with the same
    /// promises again and again. As the one who pays with promises of others: the same for their requests, because a
    /// second story takes a payment back.
    #[must_use]
    pub fn stake(&self, me: Key, person: Key, open: impl Fn(&Deal) -> bool) -> Stake {
        let mut at_risk = u128::from(self.owes(person, me));
        let mut paid_by: BTreeMap<Key, u128> = BTreeMap::new();
        for id in self.jobs.get(&me).into_iter().flatten() {
            let live = self.deals.get(id);
            let deal = live.unwrap_or_else(|| &self.cut[id]);
            let Some(issuer) = deal.order.issuer.filter(|issuer| *issuer != me) else {
                continue;
            };
            if issuer != person && deal.order.author != person {
                continue;
            }
            let (done, rest) = deal.price();
            if !deal.covered {
                at_risk += done;
            } else if issuer != person {
                *paid_by.entry(issuer).or_default() += done;
            }
            // Nobody goes on with a request that is cut off.
            let going = matches!(deal.state, State::Waiting | State::Running) || open(deal);
            if live.is_some() && rest > 0 && going {
                at_risk += rest;
            }
        }
        // What I have passed on already was worth its work, whoever paid it.
        for (issuer, paid) in paid_by {
            at_risk += paid.min(self.owes(issuer, me).into());
        }
        Stake {
            owes: self.owes(person, me),
            at_risk: small(at_risk),
            line: self.line(me, person),
        }
    }

    /// How much more may hang on this person's word, if I say yes to everything that is open.
    #[must_use]
    pub fn room(&self, me: Key, person: Key) -> u64 {
        self.stake(me, person, |deal| deal.covered).room()
    }

    /// How much one request to me may cost, beside those I have `taken`. Whoever says yes only to what fits has never
    /// worked for more than a tenth of what others did for them without getting anything back, however many keys the
    /// others use.
    ///
    /// Both have to be good for it: whoever made the promises, and whoever pays with them.
    #[must_use]
    pub fn room_for(&self, me: Key, order: &Order, taken: impl Fn(&Ref) -> bool) -> u64 {
        let Some(issuer) = order.issuer.filter(|issuer| *issuer != me) else {
            return MAX_INT; // for thanks, or to keep a promise of my own
        };
        if self.line(me, issuer).min(self.line(me, order.author)) == 0 {
            return 0; // strangers can send many requests, so they get a quick answer
        }
        let beside = |deal: &Deal| deal.order.id != order.id && taken(&deal.order.id);
        let room = |person| self.stake(me, person, beside).room();
        room(issuer).min(room(order.author))
    }

    /// Everybody said yes and holds what they give up. Only then should the closer say done: a yes that comes too early
    /// leaves everybody's share set aside until the missing part is covered.
    #[must_use]
    pub fn ready(&self, ring: &Ring) -> bool {
        ring.circle.debts.iter().all(|debt| {
            ring.agreed
                .get(&debt.creditor)
                .is_some_and(|line| self.covered.contains(&(*line, debt.debtor)))
        })
    }

    #[must_use]
    pub fn items(&self, holder: Key, issuer: Key) -> &[Item] {
        self.pot(holder, issuer).map_or(&[], |pot| &pot.items)
    }

    fn put(&mut self, pair: Pair, why: Why, who: Key, amount: u64, line: Ref) {
        self.pots.entry(pair).or_default().items.push(Item {
            why,
            who,
            amount,
            line,
        });
    }
}

// --- reading -------------------------------------------------------------------------------------------------------

struct Try {
    by: Key,
    window: Option<u64>,
    line: Ref,
    at: u64,
    answer: Option<Ref>,
}

/// Lines that refer to others, kept until every line has been seen.
#[derive(Default)]
struct Later {
    /// Order -> answers, by person and then in the order of their feed.
    tries: BTreeMap<Ref, Vec<Try>>,
    /// (owner, order, window, question)
    questions: Vec<(Key, Ref, u64, Question)>,
    /// (author, order, the line that helped)
    thanks: Vec<(Key, Ref, Ref)>,
    /// (who, circle, line, date, what the closer says or `None` for a yes)
    says: Vec<(Key, Ref, Ref, u64, Option<bool>)>,
    /// Lines that may spend promises, in the order of each feed.
    spends: Vec<(Key, Ref)>,
}

/// Compute every balance from all lines a reader has, in any order. See [`fold_feeds`].
pub fn fold<'a>(
    lines: impl IntoIterator<Item = Arc<Entry>>,
    games: impl IntoIterator<Item = (&'a Terms, &'a Game)>,
    judge: &dyn Judge,
    memo: &mut Memo,
) -> Ledger {
    fold_feeds(feeds(lines), games, judge, memo)
}

/// Compute every balance from what counts of everybody's feeds: [`feeds`] or [`checked`].
///
/// `games` are what `replay` made of games. Those that pay in [`CREDITS`] make promises of their hosts. `check` is
/// asked at most [`MAX_TRIES`] times for each person and question, and never again for what `memo` holds.
pub fn fold_feeds<'a>(
    feeds: BTreeMap<Key, Feed>,
    games: impl IntoIterator<Item = (&'a Terms, &'a Game)>,
    judge: &dyn Judge,
    memo: &mut Memo,
) -> Ledger {
    let (mut book, mut later) = (Ledger::default(), Later::default());
    for (who, feed) in &feeds {
        book.read(*who, feed, &mut later);
    }
    for (owner, order, window, question) in later.questions {
        book.question(owner, &order, window, question);
    }
    for (author, order, line) in later.thanks {
        let deal = book.deals.get_mut(&order);
        let deal = deal.filter(|deal| deal.order.author == author && deal.order.to.is_none());
        if let Some(deal) = deal {
            deal.thanked.get_or_insert(line);
        }
    }
    let mut desk = Desk {
        feeds: &feeds,
        judge,
        memo,
    };
    let tries = |id| later.tries.get(id).map_or(&[][..], Vec::as_slice);
    for (id, deal) in &mut book.deals {
        desk.settle(deal, tries(id));
    }
    for line in feeds.values().flat_map(|feed| &feed.cut) {
        if tries(&line.id).is_empty() {
            continue;
        }
        if let Ok(order) = Order::read(line) {
            let mut deal = Deal::new(order);
            deal.covered = false;
            desk.settle(&mut deal, tries(&line.id));
            book.cut.insert(line.id, deal);
        }
    }
    for (id, deal) in book.deals.iter().chain(&book.cut) {
        if let Some(to) = deal.order.to {
            book.jobs.entry(to).or_default().push(*id);
        }
    }
    book.feeds = feeds;
    book.rings(later.says);
    book.balance(&later.spends, games);
    book.faults.sort_unstable();
    book
}

impl Ledger {
    fn read(&mut self, who: Key, feed: &Feed, later: &mut Later) {
        if let Some([first, second]) = &feed.proof {
            let what = if told_two_stories(first, second) {
                Broke::TwoStories
            } else {
                Broke::WrongDate
            };
            self.faults.push(Fault {
                who,
                what,
                lines: vec![first.id, second.id],
            });
        }
        for line in &feed.lines {
            // A line that breaks the form says nothing, as if it had not been written.
            if let Ok(Some(swap)) = Swap::read(line) {
                self.take(line, swap, later);
            }
        }
    }

    fn take(&mut self, line: &Entry, swap: Swap, later: &mut Later) {
        let (who, id, at) = (line.feed, line.id, line.at);
        match swap {
            Swap::Order(order) => {
                later.spends.push((who, id));
                self.deals.insert(id, Deal::new(*order));
            }
            Swap::Give(give) => {
                later.spends.push((who, id));
                self.gives.insert(id, give);
            }
            Swap::Trust(trust) => {
                self.trusts.insert((who, trust.to), trust);
            }
            Swap::Deliver {
                order,
                window,
                answer,
            } => later.tries.entry(order).or_default().push(Try {
                by: who,
                window,
                line: id,
                at,
                answer,
            }),
            Swap::Ask {
                order,
                window,
                nonce,
            } => {
                let question = Question {
                    line: id,
                    at,
                    nonce,
                };
                later.questions.push((who, order, window, question));
            }
            Swap::Thank(order, line) => later.thanks.push((who, order, line)),
            Swap::Propose(circle) => {
                later.spends.push((who, id));
                // A proposal is its author's own yes.
                let mine = circle
                    .people()
                    .contains(&who)
                    .then_some((who, id))
                    .into_iter()
                    .collect();
                let ring = Ring {
                    circle,
                    agreed: mine,
                    closed: None,
                    state: Closing::Open,
                };
                self.circles.insert(id, ring);
            }
            Swap::Agree(circle) => {
                later.spends.push((who, id));
                later.says.push((who, circle, id, at, None));
            }
            Swap::Close(circle, done) => later.says.push((who, circle, id, at, Some(done))),
        }
    }

    /// The owner's first question in a window counts, if it was asked in that window.
    fn question(&mut self, owner: Key, order: &Ref, window: u64, question: Question) {
        let Some(deal) = self.deals.get_mut(order) else {
            return;
        };
        let now = |keep: &Keep| keep.window_at(deal.order.due, question.at);
        if deal.order.author == owner && deal.order.keep.as_ref().and_then(now) == Some(window) {
            deal.asked.entry(window).or_insert(question);
        }
    }
}

// --- what became of an order ---------------------------------------------------------------------------------------

struct Desk<'a> {
    feeds: &'a BTreeMap<Key, Feed>,
    judge: &'a dyn Judge,
    memo: &'a mut Memo,
}

/// How an answer to one question is checked.
#[derive(Clone, Copy)]
enum Check<'a> {
    Work(&'a Order),
    Shown(&'a Keep, Bytes, u64),
}

/// What came of one person's answers to one question.
struct Ruling {
    state: State,
    help: Option<Help>,
    wrong: Vec<(Key, Ref)>,
}

impl Desk<'_> {
    fn settle(&mut self, deal: &mut Deal, tries: &[Try]) {
        let order = deal.order.clone();
        let Some(to) = order.to else {
            // Anybody may help, and everybody whose answer holds has helped.
            let mut waiting = false;
            for mine in tries.chunk_by(|a, b| a.by == b.by) {
                let by = mine[0].by;
                if by != order.author {
                    let mine: Vec<&Try> =
                        mine.iter().filter(|mine| mine.window.is_none()).collect();
                    let check = Check::Work(&order);
                    let state = self.rule(by, &mine, order.due, order.id, check).note(deal);
                    waiting |= state == State::Waiting;
                }
            }
            deal.state = match (deal.helps.is_empty(), waiting) {
                (false, _) => State::Done,
                (true, true) => State::Waiting,
                (true, false) => State::Open,
            };
            return;
        };
        let mut by_window: BTreeMap<Option<u64>, Vec<&Try>> = BTreeMap::new();
        for mine in tries.iter().filter(|mine| mine.by == to) {
            by_window.entry(mine.window).or_default().push(mine);
        }
        let mine = |window| by_window.get(&window).map_or(&[][..], Vec::as_slice);
        let first = match &order.keep {
            None => Check::Work(&order),
            Some(keep) => Check::Shown(keep, shelf::opening(&order.id), 0),
        };
        deal.state = self
            .rule(to, mine(None), order.due, order.id, first)
            .note(deal);
        let Some(keep) = order.keep.as_ref().filter(|_| deal.state == State::Done) else {
            return;
        };
        for (window, asked) in deal.asked.clone() {
            let (before, check) = (
                keep.answer_before(asked.at),
                Check::Shown(keep, asked.nonce, window),
            );
            let state = self
                .rule(to, mine(Some(window)), before, asked.line, check)
                .note(deal);
            deal.windows.insert(window, state);
            if state == State::Missed {
                // One more window, as long as `Task::Late` asks for it. Whoever fetches the file again months later had lost it.
                let last = before.saturating_add(keep.every);
                let after = mine(Some(window)).iter();
                let after = after.filter(|mine| (before..last).contains(&mine.at));
                let mut after = after.filter_map(|mine| mine.answer).take(MAX_TRIES);
                let right =
                    |answer| matches!(self.checked(asked.line, answer, check), Some(Some(_)));
                if after.any(right) {
                    deal.late.insert(window);
                }
            }
        }
        // A question for a window that is over would already be in the owner's feed. Windows without one count from the
        // first time the file was shown until a question fails, and again from the next one that is answered.
        let over = keep.ended(order.due, self.feeds[&order.author].at);
        let (mut from, mut last) = (0, State::Done);
        let asked = deal.windows.range(..over);
        for (window, state) in asked.map(|(n, state)| (*n, *state)).chain([(over, last)]) {
            match last {
                State::Done => deal.silent += window - from,
                State::Missed | State::Refused => deal.void += window - from,
                _ => {} // not decided yet
            }
            (from, last) = (window + 1, state);
        }
        if deal.paid() + deal.lost() < keep.times {
            deal.state = State::Running;
        }
    }

    /// The first answer that holds decides. Bytes that have not arrived are never held against anybody.
    fn rule(
        &mut self,
        who: Key,
        tries: &[&Try],
        before: u64,
        question: Ref,
        check: Check<'_>,
    ) -> Ruling {
        let mut out = Ruling {
            state: State::Open,
            help: None,
            wrong: Vec::new(),
        };
        let mut waiting = false;
        for mine in tries.iter().take(MAX_TRIES) {
            if mine.at >= before {
                break;
            }
            let Some(answer) = mine.answer else {
                // A no ends it, unless an answer from before it might still hold.
                out.state = if waiting {
                    State::Waiting
                } else {
                    State::Refused
                };
                return out;
            };
            match self.checked(question, answer, check) {
                None => waiting = true,
                Some(None) => out.wrong.push((who, mine.line)),
                Some(Some(units)) => {
                    out.state = State::Done;
                    out.help = Some(Help {
                        by: who,
                        line: mine.line,
                        at: mine.at,
                        units,
                    });
                    return out;
                }
            }
        }
        if waiting {
            out.state = State::Waiting;
        } else if self.feeds.get(&who).is_some_and(|feed| feed.past(before)) {
            out.state = State::Missed;
        }
        out
    }

    /// Checked units, or `Some(None)` for a wrong answer, or `None` if this reader cannot tell yet.
    fn checked(&mut self, question: Ref, answer: Ref, check: Check<'_>) -> Option<Option<u64>> {
        if let Some(known) = self.memo.get(&(question, answer)) {
            return Some(*known);
        }
        let raw = self.judge.blob(&answer)?;
        let units = match check {
            Check::Work(order) => self.judge.check(order, &raw)?,
            Check::Shown(keep, nonce, window) => shelf::verify(keep, &nonce, window, &raw),
        };
        let units = units.ok().filter(|units| *units <= MAX_INT);
        self.memo.insert((question, answer), units);
        Some(units)
    }
}

impl Ruling {
    fn note(self, deal: &mut Deal) -> State {
        deal.helps.extend(self.help);
        deal.wrong.extend(self.wrong);
        self.state
    }
}

// --- circles -------------------------------------------------------------------------------------------------------

impl Ledger {
    fn rings(&mut self, says: Vec<(Key, Ref, Ref, u64, Option<bool>)>) {
        for (who, circle, line, at, closes) in says {
            let Some(ring) = self.circles.get_mut(&circle) else {
                continue;
            };
            if at >= ring.circle.until {
                continue;
            }
            match closes {
                None => {
                    if ring.circle.people().contains(&who) {
                        ring.agreed.entry(who).or_insert(line);
                    }
                }
                Some(done) if who == ring.circle.closer => match ring.closed {
                    None => ring.closed = Some((done, line)),
                    Some((first, before)) if first != done => self.faults.push(Fault {
                        who,
                        what: Broke::ClosedBothWays,
                        lines: vec![before, line],
                    }),
                    Some(_) => {}
                },
                Some(_) => {}
            }
        }
        for ring in self.circles.values_mut() {
            let late = |who: &Key| {
                let feed = self.feeds.get(who);
                feed.is_some_and(|feed| feed.past(ring.circle.until))
            };
            let over = match ring.closed {
                Some((done, _)) => !done,
                None => late(&ring.circle.closer),
            };
            let people = ring.circle.people();
            let mut silent = people.iter().filter(|who| !ring.agreed.contains_key(who));
            if over || silent.any(late) {
                ring.state = Closing::Off;
            }
        }
    }
}

// --- balances ------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Work,
    Gift,
    /// The circle.
    Circle(Ref),
}

/// Something a holder gives away: `hold` is set aside from the start, `moves` of it has gone to `to`.
struct Out {
    line: Ref,
    way: Way,
    to: Key,
    hold: u64,
    moves: u64,
    covered: bool,
}

impl Ledger {
    fn balance<'a>(
        &mut self,
        spends: &[(Key, Ref)],
        games: impl IntoIterator<Item = (&'a Terms, &'a Game)>,
    ) {
        self.new_promises(games);
        let mut outs = self.outs(spends);
        self.cover(&mut outs);
        let done: Vec<Ref> = self
            .circles
            .values()
            .filter(|ring| ring.state == Closing::Open)
            .filter(|ring| matches!(ring.closed, Some((true, _))) && self.ready(ring))
            .map(|ring| ring.circle.id)
            .collect();
        for id in done {
            self.circles
                .get_mut(&id)
                .expect("a circle from this table")
                .state = Closing::Done;
        }
        for (pair, row) in outs {
            let came = self.pots.get(&pair).map_or(0, |pot| pot.came);
            let mut used = 0;
            for out in row {
                self.spend(pair, &out);
                if let Some(deal) = self.deals.get_mut(&out.line) {
                    // An order that is over without pay holds nothing back any more, which takes no promises at all.
                    let needs = match out.hold {
                        0 => deal.order.total(),
                        hold => hold,
                    };
                    deal.covered = out.covered && used + u128::from(needs) <= came;
                }
                used += u128::from(out.hold);
            }
        }
    }

    /// Everything that people pay with promises of their own. Paying yourself makes nothing.
    fn new_promises<'a>(&mut self, games: impl IntoIterator<Item = (&'a Terms, &'a Game)>) {
        let games: BTreeMap<Ref, _> = games
            .into_iter()
            .filter(|(terms, _)| terms.unit == CREDITS)
            .map(|(terms, game)| (terms.id, (terms.host, game)))
            .collect();
        for (id, (host, game)) in games {
            for (who, amount) in &game.owed {
                if *who != host {
                    self.issue(host, *who, *amount, Why::Game, id);
                    *self.worked.entry((host, *who)).or_default() += u128::from(*amount);
                }
            }
        }
        let mut made = Vec::new();
        for deal in self.deals.values() {
            let order = &deal.order;
            let (Some(to), Some(issuer)) = (order.to, order.issuer) else {
                continue;
            };
            // Work that was done stays done, whatever became of the payment.
            *self.worked.entry((order.author, to)).or_default() += deal.price().0;
            if issuer == order.author {
                let paid = order.price * deal.paid();
                let open = order.total() - paid - order.price * deal.lost();
                made.push((issuer, to, paid, open, order.id));
            }
        }
        for (issuer, to, paid, open, id) in made {
            self.pots.entry((to, issuer)).or_default().coming += u128::from(open);
            self.issue(issuer, to, paid, Why::Work, id);
        }
        let gifts: Vec<_> = self
            .gives
            .values()
            .filter(|give| give.issuer == give.author)
            .map(|give| (give.issuer, give.to, give.amount, give.id))
            .collect();
        for (issuer, to, amount, id) in gifts {
            self.issue(issuer, to, amount, Why::Gift, id);
        }
    }

    fn issue(&mut self, issuer: Key, to: Key, amount: u64, why: Why, line: Ref) {
        if amount > 0 {
            self.pots.entry((to, issuer)).or_default().came += u128::from(amount);
            *self.issued.entry(issuer).or_default() += u128::from(amount);
            self.put((to, issuer), why, issuer, amount, line);
        }
    }

    /// What each holder spends of each issuer's promises, in the order of the holder's own feed.
    fn outs(&self, spends: &[(Key, Ref)]) -> BTreeMap<Pair, Vec<Out>> {
        let yes: BTreeMap<Ref, &Ring> = self
            .circles
            .values()
            .flat_map(|ring| ring.agreed.values().map(move |line| (*line, ring)))
            .collect();
        let mut outs: BTreeMap<Pair, Vec<Out>> = BTreeMap::new();
        let mut add = |holder: Key, issuer: Key, line: Ref, way, to, hold, moves| {
            outs.entry((holder, issuer)).or_default().push(Out {
                line,
                way,
                to,
                hold,
                moves,
                covered: false,
            });
        };
        for (who, line) in spends {
            if let Some(deal) = self.deals.get(line) {
                if let (Some(issuer), Some(to)) = (deal.order.spends(), deal.order.to) {
                    let hold = deal.order.total() - deal.order.price * deal.lost();
                    let moves = deal.order.price * deal.paid();
                    add(*who, issuer, *line, Way::Work, to, hold, moves);
                }
            } else if let Some(give) = self.gives.get(line) {
                if give.issuer != *who {
                    let amount = give.amount;
                    add(*who, give.issuer, *line, Way::Gift, give.to, amount, amount);
                }
            } else if let Some(ring) = yes.get(line) {
                let mine = ring
                    .circle
                    .debts
                    .iter()
                    .filter(|debt| debt.creditor == *who);
                for debt in mine {
                    let hold = if ring.state == Closing::Off {
                        0
                    } else {
                        debt.amount
                    };
                    let way = Way::Circle(ring.circle.id);
                    add(*who, debt.debtor, *line, way, debt.debtor, hold, 0);
                }
            }
        }
        outs
    }

    /// The smallest set of accepted spending that is closed under the rule. Every item is accepted at most once.
    ///
    /// What a payment brings in counts only when the payer's side is covered, so a ring of people who pay each other
    /// with promises none of them was ever given stays uncovered.
    fn cover(&mut self, outs: &mut BTreeMap<Pair, Vec<Out>>) {
        let mut todo: Vec<Pair> = outs.keys().copied().collect();
        // How far each holder's list is accepted, and what that takes.
        let mut upto: BTreeMap<Pair, (usize, u128)> = BTreeMap::new();
        while let Some(pair) = todo.pop() {
            let (at, spent) = upto.entry(pair).or_default();
            let Some(row) = outs.get_mut(&pair) else {
                continue;
            };
            while let Some(out) = row.get_mut(*at) {
                let have = self.pots.get(&pair).map_or(0, |pot| pot.came);
                if *spent + u128::from(out.hold) > have {
                    break;
                }
                *spent += u128::from(out.hold);
                *at += 1;
                out.covered = true;
                if matches!(out.way, Way::Circle(_)) {
                    self.covered.insert((out.line, pair.1));
                }
                if out.moves > 0 && out.to != pair.1 {
                    let gets = (out.to, pair.1);
                    self.pots.entry(gets).or_default().came += u128::from(out.moves);
                    todo.push(gets);
                }
            }
        }
    }

    /// Book one item of a holder's spending.
    fn spend(&mut self, pair: Pair, out: &Out) {
        let (holder, issuer) = pair;
        let gone = match out.way {
            Way::Circle(id) if self.circles[&id].state == Closing::Done => out.hold,
            _ => out.moves,
        };
        let pot = self.pots.entry(pair).or_default();
        if !out.covered {
            pot.short += u128::from(out.hold);
            return;
        }
        pot.held += u128::from(out.hold - gone);
        pot.gone += u128::from(gone);
        if gone == 0 {
            return;
        }
        let (leaves, comes) = match out.way {
            Way::Work => (Why::ToWork, Why::FromWork),
            Way::Gift => (Why::ToGift, Why::FromGift),
            Way::Circle(_) => (Why::Circle, Why::Circle),
        };
        if out.to != issuer {
            self.put(pair, leaves, out.to, gone, out.line);
            self.put((out.to, issuer), comes, holder, gone, out.line);
            return;
        }
        *self.redeemed.entry(issuer).or_default() += u128::from(gone);
        let (why, line) = match out.way {
            Way::Work => (Why::Done, out.line),
            Way::Gift => (Why::Back, out.line),
            Way::Circle(id) => (Why::Circle, id),
        };
        self.put(pair, why, issuer, gone, line);
    }
}

// --- suggestions ---------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Task {
    /// Do the work and publish `deliver`.
    Work,
    /// Show a kept file for the first time: publish `deliver` with no window.
    Show,
    /// Answer the owner's question in a window: publish `deliver`.
    Answer,
    /// The time to answer is over. Publish the same `deliver` all the same: whoever can still answer has not lost the file,
    /// and maybe the question was sent too late.
    Late,
    /// Ask about a file somebody keeps for me: publish `challenge` with 32 fresh random bytes.
    Ask,
    /// Everybody agreed: publish `circle` with `close`.
    Close,
    /// Do no more for this file, because its owner has fallen silent ([`Ledger::quiet`]). After one more whole window of
    /// silence its space can be used for something else, and nobody will hold that against the keeper.
    Stop,
}

/// Something one person should do. Asking twice gives the same list, so a restart loses nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Duty {
    pub before: u64,
    /// The order or the circle.
    pub id: Ref,
    pub task: Task,
    pub window: Option<u64>,
    /// The question to answer.
    pub nonce: Option<Bytes>,
}

impl Ledger {
    /// Kept file: the first window that is over at `now` although its owner neither asked in it nor wrote anything
    /// since.
    ///
    /// Such a window is not paid yet, and the owner can still put a question with an old date into it, which nobody can
    /// answer in time any more. A keeper who stops here loses the pay of this one window at most. One who goes on loses
    /// another with every window. Once the owner writes again, it is settled what was asked, and keeping can go on.
    ///
    /// No line can show that a question was dated in time and sent too late. That costs a keeper one window as well, and
    /// only the keeper's own computer can tell, so whoever was awake and still missed one should stop too.
    #[must_use]
    pub fn quiet(&self, order: &Ref, now: u64) -> Option<u64> {
        let deal = self.deals.get(order)?;
        let keep = deal.order.keep.as_ref()?;
        let last = self.feeds.get(&deal.order.author)?.at;
        let (heard, over) = (
            keep.ended(deal.order.due, last),
            keep.ended(deal.order.due, now),
        );
        (heard..over).find(|window| !deal.asked.contains_key(window))
    }
}

/// What `me` should do at `now`, soonest first. Work that is not covered is left out: it might never be paid.
#[must_use]
pub fn duties(book: &Ledger, me: Key, now: u64) -> Vec<Duty> {
    let mut out = Vec::new();
    for (id, deal) in &book.deals {
        let (order, mine) = (&deal.order, deal.order.to == Some(me) && deal.covered);
        let mut add = |task, before, window, nonce| {
            if now < before {
                out.push(Duty {
                    before,
                    id: *id,
                    task,
                    window,
                    nonce,
                });
            }
        };
        let try_again = deal.state == State::Open && deal.wrong.len() < MAX_TRIES;
        let Some(keep) = &order.keep else {
            if mine && try_again {
                add(Task::Work, order.due, None, None);
            }
            continue;
        };
        if mine && try_again {
            add(Task::Show, order.due, None, Some(shelf::opening(id)));
        }
        // No question can be open then: it would be from an earlier window, and its time is over.
        let quiet = mine.then(|| book.quiet(id, now)).flatten();
        if let Some(window) = quiet {
            if deal.state == State::Running {
                let end = order.due + keep.times * keep.every;
                add(Task::Stop, end, Some(window), None);
            }
            continue;
        }
        for (window, asked) in deal.asked.iter().filter(|_| mine) {
            if deal.windows.get(window) == Some(&State::Open) {
                let before = keep.answer_before(asked.at);
                add(Task::Answer, before, Some(*window), Some(asked.nonce));
            }
            let open = matches!(deal.windows.get(window), Some(State::Open | State::Missed));
            let over = keep.answer_before(asked.at);
            if open && now >= over && !deal.late.contains(window) {
                add(
                    Task::Late,
                    over + keep.every,
                    Some(*window),
                    Some(asked.nonce),
                );
            }
        }
        // Ask in every window, heard from or not: a keeper who was silent can still add a line with an old date.
        let over = matches!(deal.state, State::Refused | State::Missed);
        if let Some(window) = keep.window_at(order.due, now).filter(|_| !over) {
            if order.author == me && !deal.asked.contains_key(&window) {
                let (_, before) = keep.span(order.due, window).expect("a window of this file");
                add(Task::Ask, before, Some(window), None);
            }
        }
    }
    for (id, ring) in &book.circles {
        let open = ring.state == Closing::Open && ring.closed.is_none();
        if ring.circle.closer == me && open && now < ring.circle.until && book.ready(ring) {
            out.push(Duty {
                before: ring.circle.until,
                id: *id,
                task: Task::Close,
                window: None,
                nonce: None,
            });
        }
    }
    out.sort_unstable();
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub debts: Vec<Debt>,
    pub closer: Key,
}

impl Proposal {
    /// The body of the `circle` line that proposes it.
    #[must_use]
    pub fn json(&self, until: u64) -> Json {
        // A debt is a promise by the debtor, so the debtor stands in the row twice.
        let row = |debt: &Debt| {
            let who = [debt.debtor, debt.creditor, debt.debtor].map(Json::from);
            Json::Array([&who[..], &[debt.amount.into()]].concat())
        };
        let edges: Vec<Json> = self.debts.iter().map(row).collect();
        object! {"edges" => edges, "closer" => self.closer, "until" => until}
    }
}

/// Debts looked at in one search: a fraction of a second.
const MAX_STEPS: usize = 1_000_000;

/// Debts that can cancel out, the largest total first.
///
/// `seen` says when each person was last there. Nobody who was last seen before `since` is proposed, because a circle
/// needs everybody's yes. A good `longest` is 4: every extra person is one more who may be asleep. With `me`, only
/// circles that include that person. The search is greedy, so a cleverer one may clear more. The ledger checks each
/// circle itself and does not care who found it.
#[must_use]
pub fn find_circles(
    book: &Ledger,
    seen: &BTreeMap<Key, u64>,
    since: u64,
    longest: usize,
    me: Option<Key>,
) -> Vec<Proposal> {
    let awake: Vec<Key> = seen
        .iter()
        .filter(|(_, at)| **at >= since)
        .map(|(who, _)| *who)
        .collect();
    let place = |who: &Key| awake.binary_search(who).ok();
    let (mut left, mut owed_by) = (BTreeMap::new(), vec![Vec::new(); awake.len()]);
    for (issuer, holder, _) in book.balances() {
        let free = book.spendable(holder, issuer);
        if let (Some(from), Some(to), 1..) = (place(&issuer), place(&holder), free) {
            left.insert((from, to), free);
            owed_by[from].push(to);
        }
    }
    let starts = match me {
        Some(me) => place(&me).into_iter().collect(),
        None => (0..awake.len()).collect::<Vec<_>>(),
    };
    let longest = longest.clamp(2, MAX_EDGES);
    let size = |left: &BTreeMap<_, u64>, ring: &[usize]| {
        let least = around(ring).map(|debt| left[&debt]).min();
        least.expect("a ring has debts") * ring.len() as u64
    };
    let mut heap: BinaryHeap<_> = rings(&owed_by, &starts, longest, me.is_some())
        .into_iter()
        .map(|ring| (size(&left, &ring), Reverse(ring)))
        .collect();
    let mut out = Vec::new();
    while let Some((worth, Reverse(ring))) = heap.pop() {
        // A ring only gets smaller, so a stale one goes back in.
        let now = size(&left, &ring);
        if now < worth {
            if now > 0 {
                heap.push((now, Reverse(ring)));
            }
            continue;
        }
        let amount = now / ring.len() as u64;
        let debts = around(&ring).map(|debt| {
            *left.get_mut(&debt).expect("a debt of this ring") -= amount;
            Debt {
                debtor: awake[debt.0],
                creditor: awake[debt.1],
                amount,
            }
        });
        let debts = debts.collect();
        // Whoever was seen last is the likeliest to be there to close it.
        let closer = ring
            .iter()
            .map(|who| awake[*who])
            .max_by_key(|who| (seen[who], Reverse(*who)))
            .expect("a ring has people");
        out.push(Proposal { debts, closer });
    }
    out
}

fn around(ring: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

/// Every ring once, starting at its smallest member, or every ring through the one start.
fn rings(
    owed_by: &[Vec<usize>],
    starts: &[usize],
    longest: usize,
    through: bool,
) -> Vec<Vec<usize>> {
    let (mut out, mut steps) = (Vec::new(), 0);
    for start in starts {
        let mut paths = vec![vec![*start]];
        while let Some(path) = paths.pop() {
            for next in owed_by[path[path.len() - 1]].iter().rev() {
                steps += 1;
                if steps > MAX_STEPS {
                    return out;
                }
                if next == start {
                    out.push(path.clone());
                } else if path.len() < longest && !path.contains(next) && (through || next > start)
                {
                    paths.push([&path[..], &[*next]].concat());
                }
            }
        }
    }
    out
}

// --- in words ------------------------------------------------------------------------------------------------------

impl Ledger {
    /// Why this balance is what it is, in sentences whose numbers add up. `name` gives people their names, and `me` is
    /// called "you".
    #[must_use]
    pub fn explain(
        &self,
        holder: Key,
        issuer: Key,
        me: Option<Key>,
        name: impl Fn(&Key) -> String,
    ) -> Vec<String> {
        let name = |who: Key| {
            if Some(who) == me {
                "you".to_owned()
            } else {
                name(&who)
            }
        };
        let (h, i) = (name(holder), name(issuer));
        let (owed, held) = (self.owes(issuer, holder), self.reserved(holder, issuer));
        let units = match owed {
            0 => "nothing".to_owned(),
            1 => "1 unit of computer time".to_owned(),
            n => format!("{n} units of computer time"),
        };
        let owe = if Some(issuer) == me { "owe" } else { "owes" };
        let mut out = vec![format!("{i} {owe} {h} {units}.")];
        let mut sums: BTreeMap<(Why, Key), u128> = BTreeMap::new();
        for item in self.items(holder, issuer) {
            *sums.entry((item.why, item.who)).or_default() += u128::from(item.amount);
        }
        for ((why, who), n) in sums {
            let (other, were) = (name(who), if n == 1 { "was" } else { "were" });
            out.push(match why {
                Why::Game => format!("{n} came from games {i} hosted."),
                Why::Work => format!("{n} came from work {h} did for {i}."),
                Why::Gift => format!("{n} came from {i} as a gift."),
                Why::FromWork => format!("{n} came from {other}, for work {h} did."),
                Why::FromGift => format!("{n} came from {other} as a gift."),
                Why::ToWork => format!("{n} went to {other}, for work {h} asked for."),
                Why::ToGift => format!("{n} went to {other} as a gift."),
                Why::Done => format!("{n} {were} used: {i} did that much work."),
                Why::Back => format!("{n} {were} given back to {i}."),
                Why::Circle => format!("{n} cancelled out in a circle of debts."),
            });
        }
        if held > 0 {
            let are = if held == 1 { "is" } else { "are" };
            out.push(format!(
                "{held} {are} set aside for requests that are still open."
            ));
        }
        match self.short(holder, issuer) {
            0 if held > 0 => {
                out.push(format!("{h} can use {} now.", self.spendable(holder, issuer)));
            }
            0 => {}
            short => out.push(format!(
                "{h} promised others {short} more than we can see here. That has to be covered first."
            )),
        }
        for (who, what) in [(holder, &h), (issuer, &i)] {
            if self.feeds.get(&who).is_some_and(|feed| feed.ended) {
                out.push(format!(
                    "The record of {what} contradicts itself at one point. Nothing after that point counts."
                ));
            }
        }
        out.iter().map(|line| capital(line)).collect()
    }
}

fn capital(line: &str) -> String {
    let mut chars = line.chars();
    let first = chars.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(chars).collect()
}
