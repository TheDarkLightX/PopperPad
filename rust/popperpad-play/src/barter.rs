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
use popperpad_commons::value::bad;
use popperpad_commons::{object, Entry, Json, Result};
use popperpad_kernels::{read_answer, MAX_ANSWER};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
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
    /// Every line about swaps. The engine sees each line once as it arrives, so none is read from the disk again.
    lines: BTreeMap<Ref, Arc<Entry>>,
    /// Pieces of files that are not kept any more.
    released: BTreeSet<Ref>,
}

impl Books {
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
            books.lines.insert(entry.id, entry.clone());
            books.stale = true;
        }
        books.stale |= entry.kind == "settle" || books.people.contains(&entry.feed);
    }

    /// Everybody's lines about swaps, and when each of them last wrote anything. That date decides what is late.
    fn swap_feeds(&self, lines: &BTreeMap<Ref, Arc<Entry>>) -> Result<BTreeMap<Key, credit::Feed>> {
        let heads = self.store.heads()?;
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
        let feeds = match self.swap_feeds(&books.lines) {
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
        lock(&self.books).released.clear();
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
            books.stale |= books.unread || books.lacking.iter().any(arrived);
        }
        let book = self.book();
        if lock(&self.books).unread {
            self.ring(); // go on at once
        }
        self.fetch_answers(&book, now)?;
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
            Task::Show | Task::Answer => self.show_file(duty),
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
            Task::Stop => {
                let slot = format!("quiet:{}", duty.id);
                if self.store.setting(&slot)?.is_none() {
                    self.store
                        .set_setting(&slot, Some(&self.now().to_string()))?;
                }
                Ok(())
            }
        }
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
            let quiet = self
                .store
                .setting(&format!("quiet:{id}"))?
                .and_then(|since| since.parse::<u64>().ok());
            let left = quiet.is_some_and(|since| now >= since + 2 * keep.every);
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
            self.store.release(&free)?;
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
        self.deliver(&duty.id, Some(answer), duty.window)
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
