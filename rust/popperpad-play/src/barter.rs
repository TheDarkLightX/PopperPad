//! Help between two people: requests, promises, kept files and circles, as far as they happen by themselves.
//!
//! The owner decides what to say yes to. From then on the engine does the work, answers for kept files, asks about its
//! own, and closes circles that everybody agreed to.

use crate::checks::{question, Slice, SLICE};
use crate::engine::{lock, Engine};
use popperpad_commons::credit::{
    self, duties, Circle, Duty, Give, Judge, Ledger, Memo, Offer, Order, State, Task, Trust,
};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::rounds::World;
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::{self, Keep, LEAF, PIECE};
use popperpad_commons::terms::Terms;
use popperpad_commons::value::{bad, reference};
use popperpad_commons::{object, Entry, Json, Result};
use popperpad_kernels::{read_answer, MAX_ANSWER};
use popperpad_net::store::Head;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Answers of strangers that are fetched at a time.
const FETCHED: usize = 16;
/// Why the lines and files of somebody I swap with are kept. It gives them no say over what this computer does.
const PARTNER: &str = "player";
/// One yes at a time: two at once could each fit and be too much together.
static ONE_YES: Mutex<()> = Mutex::new(());
/// A search somebody asked for: (due, order, family, settings, shard).
pub type Choice = (u64, Ref, String, Json, Option<u64>);

#[derive(Default)]
pub struct Books {
    book: Option<Arc<Ledger>>,
    memo: Memo,
    stale: bool,
    /// Whether answers still wait for their check. The next turn goes on with them.
    unread: bool,
    /// Bytes that were asked for and not here. The book is read again when one of them arrives.
    lacking: BTreeSet<Ref>,
    /// Answers of strangers that are being fetched.
    wanted: BTreeSet<Ref>,
    /// Everybody with a part in a request.
    people: BTreeSet<Key>,
    /// Requests that the owner said yes to.
    taken: Option<BTreeSet<Ref>>,
    /// Every line about swaps, so that none is read from the disk again. Of what strangers write only some stays.
    lines: Lines,
    /// Pieces of files that are not kept any more.
    released: BTreeSet<Ref>,
}

/// How much a line has to do with the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Near {
    /// Strangers among themselves.
    Not,
    /// A stranger writes to or about somebody the owner has to do with, or about a request or circle of theirs.
    Named,
    /// By the owner, somebody they know, or somebody they have something open with.
    Own,
}

/// Lines about swaps in memory. What strangers write has a limit there. Whatever had to go is read from the disk again when
/// it turns out to matter, so a crowd that writes a lot changes nothing in what the owner sees, apart from a delay.
#[derive(Default)]
struct Lines {
    all: BTreeMap<Ref, Arc<Entry>>,
    /// Lines that are `Not` near and `Named`, oldest first, and how much memory they take.
    queues: [(VecDeque<Ref>, usize); 2],
    /// Everybody the owner knows, and who has something open with them, owes them, or is owed by them.
    known: BTreeSet<Key>,
    partners: BTreeSet<Key>,
    /// Strangers behind the latest requests to the owner, who should see whether the payment is there.
    asking: BTreeSet<Key>,
    /// Whether anything had to go.
    dropped: bool,
    /// People for whom everything on the disk was read since then.
    whole: BTreeSet<Key>,
    /// Requests and circles to read again.
    lost: BTreeSet<Ref>,
    /// When the disk was searched the last few times, and whether there is more to look for.
    looked: [u64; LOOKS],
    waits: bool,
}

/// Memory for what strangers write among themselves, and for what they write to or about people of the owner: some ten
/// thousand requests, and twice as many.
const MOST_STRANGE: [usize; 2] = [32 << 20, 64 << 20];
/// People and requests that are looked for in one search. It reads every line about swaps on the disk: a second when that
/// is full.
const MOST_NAMES: usize = 16;
/// Requests and circles that wait for that.
const MOST_LOST: usize = 1_000;
/// So many of them in so many seconds, so that nobody can keep the disk busy.
const LOOKS: usize = 3;
const LOOK: u64 = 60;
/// The latest requests of strangers whose payment is looked up.
const MOST_ASKING: usize = 50;

/// What a line takes up in memory: its bytes, and about twice as much again for its parts.
fn weight(line: &Entry) -> usize {
    3 * line.raw.len() + 500
}

/// Whether a line names one of some people, anywhere in it.
fn names_any(value: &Json, near: &dyn Fn(&Key) -> bool) -> bool {
    match value {
        Json::Str(text) => text.len() == 64 && Key::parse(text).is_ok_and(|who| near(&who)),
        Json::Array(items) => items.iter().any(|item| names_any(item, near)),
        Json::Object(map) => map.values().any(|item| names_any(item, near)),
        _ => false,
    }
}

/// The request or circle that a line belongs to, if it is not the first line about it.
fn about(line: &Entry) -> Option<Ref> {
    let names = ["order", "agree", "close"].into_iter();
    let mut found = names.filter_map(|name| reference(line.body.get(name)?).ok());
    found.next()
}

impl Lines {
    fn near(&self, line: &Entry) -> Near {
        let known = |who: &Key| self.known.contains(who) || self.partners.contains(who);
        let near = |who: &Key| known(who) || self.asking.contains(who);
        if known(&line.feed) {
            return Near::Own;
        }
        let first = about(line).and_then(|first| self.all.get(&first));
        let mut lines = [Some(line), first.map(AsRef::as_ref)].into_iter().flatten();
        if lines.any(|line| near(&line.feed) || names_any(&line.body, &near)) {
            Near::Named
        } else {
            Near::Not
        }
    }

    /// Keep a line, and drop the oldest ones of strangers when there are too many.
    fn keep(&mut self, line: &Arc<Entry>) {
        if self.all.insert(line.id, line.clone()).is_some() {
            return;
        }
        let near = self.near(line);
        let opens = ["order", "circle"].contains(&line.kind.as_str());
        if near != Near::Not && self.dropped && opens && self.lost.len() < MOST_LOST {
            // Something about it may have come and gone before.
            self.lost.insert(about(line).unwrap_or(line.id));
        }
        if near != Near::Own {
            self.queue(near, line);
        }
    }

    fn queue(&mut self, near: Near, line: &Arc<Entry>) {
        let queue = &mut self.queues[near as usize];
        queue.0.push_back(line.id);
        queue.1 += weight(line);
        while self.queues[near as usize].1 > MOST_STRANGE[near as usize] {
            let Some(oldest) = self.queues[near as usize].0.pop_front() else {
                break;
            };
            let Some(line) = self.all.get(&oldest).cloned() else {
                continue;
            };
            self.queues[near as usize].1 -= weight(&line);
            // It may matter more than it did when it came.
            match self.near(&line) {
                Near::Own => {}
                Near::Named if near == Near::Not => self.queue(Near::Named, &line),
                _ => self.drop(&line),
            }
        }
    }

    fn drop(&mut self, line: &Entry) {
        self.all.remove(&line.id);
        self.dropped = true;
        self.whole.remove(&line.feed);
        let named = RefCell::new(BTreeSet::new());
        names_any(&line.body, &|who| {
            named.borrow_mut().insert(*who);
            false
        });
        for who in named.into_inner() {
            self.whole.remove(&who);
        }
        if let Some(first) = about(line).filter(|first| self.all.contains_key(first)) {
            self.lost.insert(first);
        }
    }

    /// Forget what was written by people whom the disk has forgotten.
    fn only(&mut self, here: &BTreeSet<Key>) {
        let gone = |line: &Arc<Entry>| !here.contains(&line.feed);
        if !self.all.values().any(gone) {
            return;
        }
        self.all.retain(|_, line| here.contains(&line.feed));
        let all = &self.all;
        for (queue, bytes) in &mut self.queues {
            queue.retain(|id| all.contains_key(id));
            let left = queue.iter().filter_map(|id| all.get(id));
            *bytes = left.map(|line| weight(line)).sum();
        }
    }

    fn may_look(&self, now: u64) -> bool {
        now >= self.looked[0].saturating_add(LOOK) || now < self.looked[0]
    }

    /// What to look for on the disk: people first, those who matter most in front, and then single requests and circles.
    fn missing(&self) -> (Vec<Key>, Vec<Ref>) {
        if !self.dropped {
            return (Vec::new(), Vec::new());
        }
        let mut seen = BTreeSet::new();
        let people = self.partners.iter().chain(&self.known).chain(&self.asking);
        let people = people.filter(|who| !self.whole.contains(who) && seen.insert(**who));
        let people = people.copied().collect();
        let own = |id: &Ref| {
            let line = self.all.get(id);
            line.is_some_and(|line| self.near(line) == Near::Own)
        };
        let mut lost: Vec<Ref> = self.lost.iter().copied().collect();
        lost.sort_by_cached_key(|id| !own(id));
        lost.truncate(MOST_NAMES);
        (people, lost)
    }
}

impl Books {
    /// The same, and without waiting for the next search on the disk: somebody else matters now, so nothing about them may
    /// be missing.
    pub(crate) fn look_again(&mut self) {
        (self.lines.looked, self.stale) = ([0; LOOKS], true);
    }

    /// Work everything out again at the next look.
    pub(crate) fn recount(&mut self) {
        self.stale = true;
    }
}

struct Reader<'a> {
    engine: &'a Engine,
    slice: Slice<'a>,
    lacking: RefCell<BTreeSet<Ref>>,
}

impl World for Reader<'_> {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        let found = self.engine.blob(name);
        if found.is_none() {
            self.lacking.borrow_mut().insert(*name);
        }
        found
    }

    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64> {
        self.engine.score(terms, shard, answer, seed)
    }

    fn gap(&self, line: &Ref) -> Option<Ref> {
        self.engine.gap(line)
    }
}

impl Judge for Reader<'_> {
    fn check(&self, order: &Order, answer: &[u8]) -> Option<Result<u64>> {
        // Two strangers can settle between themselves whether an answer holds. Checking it here would let anybody make
        // everybody's computer work.
        if !self.engine.concerns(order) {
            return None;
        }
        let question = question(&order.id, order.shard, answer, None);
        let found = self
            .slice
            .check(question, answer, || judge(order, answer))?;
        // What this version cannot check is nobody's mistake. Reading the settings again is only needed then.
        let family = popperpad_kernels::get(&order.family)?;
        if found.is_err() && family.admit(&order.params).is_err() {
            return None;
        }
        Some(found)
    }
}

/// Check an answer to a request on its own.
pub fn judge(order: &Order, answer: &[u8]) -> Result<u64> {
    let Some(family) = popperpad_kernels::get(&order.family) else {
        return bad("we can't check this kind of problem");
    };
    family.admit(&order.params)?;
    match family.check(&order.params, order.shard, &read_answer(answer)?, None)? {
        0 => bad("this answer settles nothing"),
        units => Ok(units),
    }
}

/// Read a line about swaps strictly. Other kinds say nothing here.
pub fn valid(line: &Entry) -> Result<()> {
    match line.kind.as_str() {
        "order" => Order::read(line).map(|_| ()),
        "give" => Give::read(line).map(|_| ()),
        "trust" => Trust::read(line).map(|_| ()),
        "offer" => Offer::read(line).map(|_| ()),
        "circle" if line.body.get("edges").is_some() => Circle::read(line).map(|_| ()),
        _ => Ok(()),
    }
}

impl Engine {
    /// Note a line that can change who owes whom. Any line of somebody with an open request does: its date shows that
    /// they were awake, and so what they missed.
    pub(crate) fn note_swap(&self, entry: &Arc<Entry>) {
        let mut books = lock(&self.books);
        if credit::KINDS.contains(&entry.kind.as_str()) {
            if books.lines.known.is_empty() {
                books.lines.known = self.known_people();
            }
            books.lines.keep(entry);
            books.stale = true;
        }
        books.stale |= entry.kind == "settle" || books.people.contains(&entry.feed);
    }

    fn known_people(&self) -> BTreeSet<Key> {
        let mut known = self.contacts();
        known.insert(self.me());
        known
    }

    /// Read again what had to go and matters now.
    fn read_back_dropped(&self, lines: &mut Lines) -> Result<()> {
        let (mut people, lost) = lines.missing();
        let now = self.now();
        lines.waits = false;
        if people.is_empty() && lost.is_empty() {
            return Ok(());
        }
        if !lines.may_look(now) {
            lines.waits = true; // the next turn after that goes on
            return Ok(());
        }
        lines.looked.rotate_left(1);
        lines.looked[LOOKS - 1] = now;
        lines.waits = people.len() > MOST_NAMES || lines.lost.len() > lost.len();
        people.truncate(MOST_NAMES);
        let mut found: Vec<Arc<Entry>> = Vec::new();
        for who in &people {
            let own = self.store.feed(who, 0, usize::MAX >> 1)?.into_iter();
            found.extend(own.filter(|line| credit::KINDS.contains(&line.kind.as_str())));
        }
        let names: Vec<String> = people.iter().map(Key::to_string).collect();
        self.store
            .naming(&credit::KINDS, &names, &mut |line| found.push(line))?;
        // What answers a request or agrees to a circle names only that.
        let first = |line: &Arc<Entry>| ["order", "circle"].contains(&line.kind.as_str());
        let mut firsts: BTreeSet<Ref> = lost.iter().copied().collect();
        firsts.extend(found.iter().filter(|line| first(line)).map(|line| line.id));
        for id in &firsts {
            found.extend(self.store.of_order(id)?);
        }
        let rings = |line: &&Arc<Entry>| line.kind == "circle" && line.body.get("edges").is_some();
        let mut circles: Vec<String> = found
            .iter()
            .filter(rings)
            .map(|line| line.id.to_string())
            .collect();
        circles.extend(lost.iter().map(Ref::to_string));
        circles.truncate(4 * MOST_NAMES);
        self.store
            .naming(&["circle"], &circles, &mut |line| found.push(line))?;
        for id in &lost {
            found.extend(self.store.entry(id)?);
        }
        // Those that open something go first, so that it is known what the others belong to.
        found.sort_by_key(|line| (about(line).is_some(), line.at, line.id));
        found.iter().for_each(|line| lines.keep(line));
        lines.whole.extend(people);
        lines.lost.retain(|id| !firsts.contains(id));
        Ok(())
    }

    /// Everybody's lines about swaps, and when each of them last wrote anything. That date decides what is late.
    fn swap_feeds(
        &self,
        lines: &BTreeMap<Ref, Arc<Entry>>,
        heads: &[Head],
    ) -> Result<BTreeMap<Key, credit::Feed>> {
        if self.second.strict() {
            // Two stories prove nothing now, and nobody wrote anything after the last line that is covered.
            let seen = heads.iter().filter_map(|head| {
                let mine = (head.feed == self.me()).then_some(head.at);
                let covered = || Some(self.second.covered(&self.store, &head.feed)?.at);
                Some((head.feed, mine.or_else(covered)?))
            });
            let believed = lines.values().cloned();
            let believed = believed.filter(|line| self.second.believes(&self.store, line));
            return Ok(credit::checked(believed, seen));
        }
        let whole = heads
            .iter()
            .filter(|head| head.split.is_none())
            .map(|head| (head.feed, head.at));
        let mut feeds = credit::checked(lines.values().cloned(), whole);
        // Somebody who told two stories is read up to the point where they part, for which every line is needed.
        for head in heads.iter().filter(|head| head.split.is_some()) {
            feeds.extend(credit::feeds(self.store.feed(
                &head.feed,
                0,
                usize::MAX >> 1,
            )?));
        }
        Ok(feeds)
    }

    /// Who owes whom, computed again when something about it arrived.
    #[must_use]
    pub fn book(&self) -> Arc<Ledger> {
        let mut books = lock(&self.books);
        if let Some(book) = books.book.as_ref().filter(|_| !books.stale) {
            return book.clone();
        }
        let feeds = self.store.heads().and_then(|heads| {
            books.lines.known = self.known_people();
            books
                .lines
                .only(&heads.iter().map(|head| head.feed).collect());
            self.read_back_dropped(&mut books.lines)?;
            self.swap_feeds(&books.lines.all, &heads)
        });
        let feeds = match feeds {
            Ok(feeds) => feeds,
            Err(error) => {
                // An empty book would look as if nobody owed anybody anything, so the last good one stays.
                self.trouble(&error);
                return books.book.clone().unwrap_or_default();
            }
        };
        let games = self.games();
        let read: Vec<_> = games
            .iter()
            .filter_map(|known| Some((&known.terms, known.view.as_deref()?)))
            .collect();
        let games = read
            .iter()
            .filter(|(_, view)| !view.game.rounds.is_empty())
            .map(|(terms, view)| (*terms, &view.game));
        let reader = Reader {
            engine: self,
            slice: Slice::new(self, SLICE),
            lacking: RefCell::default(),
        };
        let book = Arc::new(credit::fold_feeds(feeds, games, &reader, &mut books.memo));
        // Whatever was left unchecked is looked at in the next turn.
        books.stale = false;
        books.unread = reader.slice.unfinished();
        books.lacking = reader.lacking.into_inner();
        books.people = book
            .deals
            .values()
            .flat_map(|deal| [Some(deal.order.author), deal.order.to])
            .flatten()
            .collect();
        for ring in book.circles.values().map(|ring| &ring.circle) {
            books.people.insert(ring.closer);
            books
                .people
                .extend(ring.debts.iter().map(|debt| debt.debtor)); // everybody in it owes somebody
        }
        let me = self.me();
        let taken = self.taken(&mut books);
        let mut partners = BTreeSet::new();
        let mut asking: Vec<&credit::Deal> = Vec::new();
        for (id, deal) in &book.deals {
            let order = &deal.order;
            let mine = order.author == me || taken.contains(id);
            if !mine {
                let waits = order.to == Some(me) && deal.state == State::Open;
                asking.extend(waits.then_some(deal));
                continue;
            }
            let named = [Some(order.author), order.to, order.issuer];
            partners.extend(named.into_iter().flatten());
            partners.extend(deal.helps.iter().map(|help| help.by));
        }
        partners.extend(book.balances().filter_map(|(issuer, holder, _)| {
            [issuer, holder]
                .contains(&me)
                .then_some(if issuer == me { holder } else { issuer })
        }));
        asking.sort_by_key(|deal| Reverse((deal.order.at, deal.order.id)));
        asking.truncate(MOST_ASKING);
        let asking = asking
            .iter()
            .flat_map(|deal| [Some(deal.order.author), deal.order.issuer])
            .flatten();
        (books.lines.partners, books.lines.asking) = (partners, asking.collect());
        // Something of them may have had to go before. Then the book is worked out once more.
        let (people, lost) = books.lines.missing();
        let more = !people.is_empty() || !lost.is_empty();
        books.stale |= more && books.lines.may_look(self.now());
        books.lines.waits |= more;
        books.book = Some(book.clone());
        book
    }

    /// Ask somebody for help, or anybody. Their answers are fetched even if they were strangers until now.
    pub fn ask(&self, body: Json, files: &[Vec<u8>]) -> Result<Ref> {
        self.read_back("order", &body)?;
        if let Some(who) = body.get("to").and_then(Json::as_str) {
            self.store.know(&[Key::parse(who)?], PARTNER, self.now())?;
        }
        Ok(self.say("order", body, files, &[])?.id)
    }

    /// Fetch what strangers answered to requests that I made to anybody, a few at a time. Which ones changes every
    /// minute, so that made-up answers without bytes cannot stand in the way of a real one.
    fn fetch_answers(&self, book: &Ledger, now: u64) -> Result<()> {
        let me = self.me();
        let mut names = BTreeSet::new();
        for (id, deal) in &book.deals {
            if deal.order.author == me && deal.order.to.is_none() && deal.state == State::Waiting {
                for line in self
                    .store
                    .of_order(id)?
                    .iter()
                    .filter(|line| line.kind == "deliver")
                {
                    let name = line
                        .body
                        .get("answer")
                        .and_then(Json::as_str)
                        .and_then(|text| Ref::parse(text).ok());
                    names.extend(
                        name.filter(|name| self.store.has_blob(name).is_ok_and(|here| !here)),
                    );
                }
            }
        }
        let skip = usize::try_from(now / 60).unwrap_or(0) * FETCHED % names.len().max(1);
        let chosen: BTreeSet<Ref> = names
            .iter()
            .cycle()
            .skip(skip)
            .take(FETCHED.min(names.len()))
            .copied()
            .collect();
        let old = std::mem::replace(&mut lock(&self.books).wanted, chosen.clone());
        if old != chosen {
            self.store
                .release(&old.difference(&chosen).copied().collect::<Vec<_>>())?;
            self.store.want(
                &chosen
                    .into_iter()
                    .map(|name| (name, MAX_ANSWER))
                    .collect::<Vec<_>>(),
            )?;
        }
        Ok(())
    }

    /// Say whose answer helped with a request that I made to anybody. That is the first one that came and holds. From then on
    /// it is kept, also when its author is dropped with other strangers.
    fn give_thanks(&self, book: &Ledger) -> Result<()> {
        let me = self.me();
        let open = |deal: &&credit::Deal| {
            let order = &deal.order;
            order.author == me && order.to.is_none() && deal.thanked.is_none()
        };
        for deal in book.deals.values().filter(open) {
            // The one that came first, whatever date is on it: whoever copies an answer can write an older one.
            let came = self.store.of_order(&deal.order.id)?;
            let first = came
                .iter()
                .find_map(|line| deal.helps.iter().find(|help| help.line == line.id));
            let Some(help) = first else {
                continue;
            };
            let line = self.store.entry(&help.line)?;
            let Some(answer) = line.as_ref().and_then(|line| line.body.get("answer")) else {
                continue;
            };
            self.store.know(&[help.by], PARTNER, self.now())?;
            let body =
                object! {"order" => deal.order.id, "line" => help.line, "answer" => answer.clone()};
            self.say("thanks", body, &[], &[])?;
        }
        Ok(())
    }

    // --- saying yes -------------------------------------------------------------------------------------------------

    /// How much a request to me may cost before I would be going first.
    #[must_use]
    pub fn room_for(&self, order: &Order) -> u64 {
        self.book().room_for(self.me(), order, |id| self.took(id))
    }

    /// Whether a request to me stays within what others have done for me.
    #[must_use]
    pub fn fits(&self, order: &Order) -> bool {
        order.total() <= self.room_for(order)
    }

    /// Do the work of a request with this computer's helper, or keep the file it names. Refuses what does not fit.
    pub fn take_order(&self, id: &Ref) -> Result<()> {
        let _one = lock(&ONE_YES);
        match self.book().deals.get(id) {
            Some(deal) if !self.fits(&deal.order) => {
                bad("this is more than they did for you allows, so you would be going first")
            }
            _ => self.say_yes(id),
        }
    }

    /// The owner read the warning and wants to work first all the same. Nothing but a person's own yes may call this.
    pub fn go_first(&self, id: &Ref) -> Result<()> {
        let _one = lock(&ONE_YES);
        self.say_yes(id)
    }

    fn say_yes(&self, id: &Ref) -> Result<()> {
        let book = self.book();
        let Some(deal) = book.deals.get(id) else {
            return bad("we don't know this request yet");
        };
        if let Some(keep) = &deal.order.keep {
            let sizes = keep.blobs.iter().map(|name| (*name, PIECE));
            self.store.want(&sizes.collect::<Vec<_>>())?;
        }
        self.store.know(&[deal.order.author], PARTNER, self.now())?;
        self.store.set_setting(&format!("yes:{id}"), Some("1"))?;
        let mut books = lock(&self.books);
        books.released.clear();
        books.taken = None;
        books.look_again(); // the people behind it matter from now on
        drop(books);
        self.ring();
        Ok(())
    }

    /// Whether an order is about the owner or people they know, or is paid in their promises.
    fn concerns(&self, order: &Order) -> bool {
        let known = |who: &Key| *who == self.me() || self.is_contact(who);
        let named = [Some(order.author), order.to, order.issuer];
        named.iter().flatten().any(known)
    }

    #[must_use]
    pub fn took(&self, id: &Ref) -> bool {
        matches!(self.store.setting(&format!("yes:{id}")), Ok(Some(_)))
    }

    /// Every request that the owner said yes to.
    fn taken(&self, books: &mut Books) -> BTreeSet<Ref> {
        let read = || {
            let names = self.store.settings("yes:").unwrap_or_default();
            let names = names.iter().filter_map(|name| Ref::parse(name).ok());
            names.collect()
        };
        books.taken.get_or_insert_with(read).clone()
    }

    /// Whether the helper should go on with a request.
    #[must_use]
    pub fn wants_order(&self, id: &Ref) -> bool {
        self.took(id)
            && self
                .order_choices(self.now())
                .iter()
                .any(|choice| choice.1 == *id)
    }

    /// Requests that were accepted and need a search, with their deadlines.
    #[must_use]
    pub fn order_choices(&self, now: u64) -> Vec<Choice> {
        let (book, me) = (self.book(), self.me());
        let mine = duties(&book, me, now)
            .into_iter()
            .filter(|duty| duty.task == Task::Work)
            .map(|duty| duty.id);
        // A request to anybody gives nobody a duty. Whoever said yes to it may work on it.
        let anybody = book.deals.iter().filter(|(_, deal)| {
            let order = &deal.order;
            order.to.is_none()
                && order.author != me
                && now < order.due
                && deal.helps.iter().all(|help| help.by != me)
        });
        let ids: BTreeSet<Ref> = mine
            .chain(anybody.map(|(id, _)| *id))
            .filter(|id| self.took(id))
            .collect();
        let order = |id: Ref| {
            let order = &book.deals[&id].order;
            (
                order.due,
                id,
                order.family.clone(),
                order.params.clone(),
                order.shard,
            )
        };
        ids.into_iter().map(order).collect()
    }

    pub fn check_order(&self, id: &Ref, answer: &[u8]) -> Result<u64> {
        match self.book().deals.get(id) {
            Some(deal) => judge(&deal.order, answer),
            None => bad("we don't know this request yet"),
        }
    }

    /// Hand in an answer, or say no with `None`.
    pub fn deliver(&self, id: &Ref, answer: Option<Vec<u8>>, window: Option<u64>) -> Result<()> {
        let body = object! {"order" => *id, "answer" => answer.as_deref().map(Ref::of), "window" => window};
        self.say(
            "deliver",
            body,
            &answer.into_iter().collect::<Vec<_>>(),
            &[],
        )?;
        Ok(())
    }

    // --- what happens by itself -------------------------------------------------------------------------------------

    pub(crate) fn barter(&self) -> Result<()> {
        let (now, me) = (self.now(), self.me());
        let arrived = |name: &Ref| self.store.has_blob(name).unwrap_or(false);
        {
            let mut books = lock(&self.books);
            let look = books.lines.waits && books.lines.may_look(now);
            books.stale |= look || books.unread || books.lacking.iter().any(arrived);
        }
        let book = self.book();
        if lock(&self.books).unread {
            self.ring(); // go on at once
        }
        self.fetch_answers(&book, now)?;
        self.give_thanks(&book)?;
        self.clear_shelf(&book, now)?;
        // Trouble with one request stops no other.
        let mut done = Ok(());
        for duty in duties(&book, me, now) {
            let result = self.do_duty(&duty);
            if done.is_ok() {
                done = result;
            }
        }
        done
    }

    fn do_duty(&self, duty: &Duty) -> Result<()> {
        match duty.task {
            Task::Work => Ok(()), // the crew does it
            Task::Show | Task::Answer | Task::Late => self.show_file(duty),
            Task::Ask => {
                let mut nonce = [0; 32];
                getrandom::fill(&mut nonce)
                    .map_err(|error| popperpad_commons::Error::new("OSError", error.to_string()))?;
                let body = object! {"order" => duty.id, "window" => duty.window, "nonce" => hex::encode(nonce)};
                self.say("challenge", body, &[], &[]).map(|_| ())
            }
            Task::Close => {
                // Strangers can name anybody as the closer. Only a circle that is ours is closed without asking.
                let book = self.book();
                let ours = book.circles.get(&duty.id).is_some_and(|ring| {
                    let me = self.me();
                    ring.circle.people().contains(&me) || ring.agreed.contains_key(&me)
                });
                if !ours {
                    return Ok(());
                }
                let body = object! {"close" => duty.id, "done" => true};
                self.say("circle", body, &[], &[]).map(|_| ())
            }
            // The owner of a kept file has gone quiet. It stays for one more whole window, in case they come back.
            Task::Stop => self.owner_is_quiet(&duty.id),
        }
    }

    /// A question about a file that this computer keeps has just come in. If its time was over while this computer was
    /// here all along, its owner sent it too late. Nobody else can tell, and it costs the pay of that window. So the
    /// file is only kept a little longer, unless a question comes in time again.
    pub(crate) fn note_question(&self, line: &Entry) -> Result<()> {
        let Some(id) = line.body.get("order").and_then(|id| reference(id).ok()) else {
            return Ok(());
        };
        if !self.took(&id) {
            return Ok(());
        }
        let book = self.book();
        let Some(deal) = book.deals.get(&id) else {
            return Ok(());
        };
        let Some(keep) = deal
            .order
            .keep
            .as_ref()
            .filter(|_| deal.order.author == line.feed)
        else {
            return Ok(());
        };
        let (now, over) = (self.now(), keep.answer_before(line.at));
        if self.steady(now) && now >= over && self.here_since() < over {
            self.owner_is_quiet(&id)?;
        }
        Ok(())
    }

    fn owner_is_quiet(&self, id: &Ref) -> Result<()> {
        let slot = format!("quiet:{id}");
        if self.store.setting(&slot)?.is_none() {
            let now = self.now().to_string();
            self.store.set_setting(&slot, Some(&now))?;
        }
        Ok(())
    }

    /// Whether the owner of a kept file has been quiet for so long that it need not be kept any more.
    pub fn gave_up(&self, id: &Ref, keep: &Keep, now: u64) -> Result<bool> {
        let quiet = self.store.setting(&format!("quiet:{id}"))?;
        let since = quiet.and_then(|since| since.parse::<u64>().ok());
        Ok(since.is_some_and(|since| now >= since + 2 * keep.every))
    }

    /// Give the space of files back whose time is over, or whose owner stayed away.
    fn clear_shelf(&self, book: &Ledger, now: u64) -> Result<()> {
        let me = self.me();
        let (mut needed, mut over) = (BTreeSet::new(), BTreeSet::new());
        for (id, deal) in book
            .deals
            .iter()
            .filter(|(id, deal)| deal.order.to == Some(me) && self.took(id))
        {
            let Some(keep) = &deal.order.keep else {
                continue;
            };
            let end = deal.order.due + (keep.times + 1) * keep.every;
            let left = self.gave_up(id, keep, now)?;
            let lost = matches!(deal.state, State::Refused | State::Missed);
            if now >= end || left || lost {
                &mut over
            } else {
                &mut needed
            }
            .extend(keep.blobs.iter().copied());
        }
        let mut books = lock(&self.books);
        let free: Vec<Ref> = over
            .difference(&needed)
            .filter(|name| !books.released.contains(*name))
            .copied()
            .collect();
        if !free.is_empty() {
            self.store.let_go(&free)?;
            books.released.extend(free);
        }
        Ok(())
    }

    /// Answer a question about a file this computer keeps, once all of it has arrived.
    fn show_file(&self, duty: &Duty) -> Result<()> {
        if !self.took(&duty.id) {
            return Ok(());
        }
        let book = self.book();
        let (Some(keep), Some(nonce)) = (
            book.deals
                .get(&duty.id)
                .and_then(|deal| deal.order.keep.as_ref()),
            duty.nonce,
        ) else {
            return Ok(());
        };
        // A small file is still here then, because one of our own answers was all of it.
        if self.gave_up(&duty.id, keep, self.now())? {
            return Ok(());
        }
        let Some(data) = self.kept_file(keep) else {
            return Ok(());
        };
        let tree = shelf::Tree::of(&data)?;
        if tree.root() != keep.root {
            // The owner named pieces that do not make up the promised file. Nobody could ever answer for it.
            return self.deliver(&duty.id, None, None);
        }
        let leaf = |i: u64| -> Result<Vec<u8>> {
            let start = usize::try_from(i).expect("a leaf of a file in memory") * LEAF;
            Ok(data[start..start + shelf::leaf_size(keep.size, i)].to_vec())
        };
        let answer = shelf::answer(&tree, &nonce, duty.window.unwrap_or(0), leaf)?;
        self.deliver(&duty.id, Some(answer), duty.window)?;
        // A question that came in time says that the owner is back.
        let slot = format!("quiet:{}", duty.id);
        if duty.task != Task::Late && self.store.setting(&slot)?.is_some() {
            self.store.set_setting(&slot, None)?;
        }
        Ok(())
    }

    /// The bytes of a kept file, if every piece is here.
    #[must_use]
    pub fn kept_file(&self, keep: &Keep) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for name in &keep.blobs {
            out.extend_from_slice(&self.blob(name)?);
        }
        (out.len() as u64 == keep.size).then_some(out)
    }

    /// When each person last wrote something.
    #[must_use]
    pub fn last_seen(&self) -> BTreeMap<Key, u64> {
        self.store
            .heads()
            .unwrap_or_default()
            .into_iter()
            .map(|head| (head.feed, head.at))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::entry::{write, Draft};
    use popperpad_net::Me;

    /// What strangers write takes a limited part of the memory, and what they write among themselves pushes out nothing
    /// that names somebody the owner knows.
    #[test]
    fn strangers_have_a_limit_in_memory() {
        let (friend, stranger) = (Me::for_tests([1; 16]), Me::for_tests([2; 16]));
        let line = |n: u64, to: Key| {
            let text = format!("{n}{}", "x".repeat(15_000));
            let draft = Draft {
                keys: stranger.keys,
                seq: 0,
                prev: None,
                at: 1_790_000_000 + n,
                kind: "offer",
                body: object! {"to" => to, "text" => text},
            };
            Arc::new(write(draft, |message| stranger.sign(message)).expect("a line"))
        };
        let mut lines = Lines::default();
        lines.known.insert(friend.id);
        let about_friend = line(0, friend.id);
        lines.keep(&about_friend);
        let mut last = about_friend.id;
        for n in 1..=1_000 {
            let next = line(n, stranger.id);
            last = next.id;
            lines.keep(&next);
        }
        let held = |lines: &Lines| -> usize { lines.all.values().map(|line| weight(line)).sum() };
        let [(_, among), (_, named)] = lines.queues;
        assert_eq!(held(&lines), among + named);
        assert_eq!(named, weight(&about_friend));
        assert!(among <= MOST_STRANGE[0] && among > MOST_STRANGE[0] / 2);
        assert!(lines.all.contains_key(&about_friend.id) && lines.all.contains_key(&last));
        assert!(lines.dropped);
        // Whoever writes to a friend of the owner has more room, and that ends as well.
        for n in 1..=3_000 {
            lines.keep(&line(10_000 + n, friend.id));
        }
        let [(_, among), (_, named)] = lines.queues;
        assert_eq!(held(&lines), among + named);
        assert!(named <= MOST_STRANGE[1] && named > MOST_STRANGE[1] / 2);
        // Once the disk has forgotten them, so does the memory.
        lines.only(&BTreeSet::from([friend.id]));
        assert_eq!(
            (lines.all.len(), lines.queues[0].1, lines.queues[1].1),
            (0, 0, 0)
        );
    }
}
