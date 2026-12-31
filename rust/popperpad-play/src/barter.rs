//! Help between two people: requests, promises, kept files and circles, as far as they happen by themselves.
//!
//! The owner decides what to say yes to. From then on the engine does the work, answers for kept files, asks about its
//! own, and closes circles that everybody agreed to.

use crate::checks::{question, Slice, SLICE};
use crate::diaries::{about, Diaries};
use crate::engine::{lock, Engine};
use crate::hands::{hands, Room, ROOM};
use popperpad_commons::credit::{
    self, duties, Circle, Deal, Duty, Give, Judge, Ledger, Memo, Offer, Order, State, Task, Trust,
    Why,
};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::rounds::World;
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::{self, Keep, LEAF, PIECE};
use popperpad_commons::standing::LATE_IN_A_ROW;
use popperpad_commons::terms::Terms;
use popperpad_commons::value::{bad, reference};
use popperpad_commons::{object, Entry, Json, Result};
use popperpad_kernels::{read_answer, MAX_ANSWER};
use popperpad_net::store::{Head, Lane};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// Answers of strangers that are fetched at a time.
const FETCHED: usize = 16;
/// Why the lines and files of somebody I swap with are kept. It gives them no say over what this computer does.
const PARTNER: &str = "player";
/// The same for somebody through whose hands promises went that matter here.
const HOLDER: &str = "holder";
/// The disk keeps whole diaries of holders in one part in so many of the space for people one swaps with. They may have
/// written a lot about other things, and a friend can bring any number of them.
const KEPT: u64 = 8;
/// One yes at a time: two at once could each fit and be too much together.
static ONE_YES: Mutex<()> = Mutex::new(());
/// A search somebody asked for: (due, order, family, settings, shard).
pub type Choice = (u64, Ref, String, Json, Option<u64>);

pub struct Books {
    book: Option<Arc<Ledger>>,
    memo: Memo,
    stale: bool,
    /// Whether answers still wait for their check, or diaries to be read. The next turn goes on with them.
    unread: bool,
    /// Bytes that were asked for and not here. The book is read again when one of them arrives.
    lacking: BTreeSet<Ref>,
    /// Answers of strangers that are being fetched.
    wanted: BTreeSet<Ref>,
    /// Everybody with a part in a request.
    people: BTreeSet<Key>,
    /// Requests that the owner said yes to.
    taken: Option<BTreeSet<Ref>>,
    diaries: Diaries,
    near: Near,
    /// Who wrote the lines that the owner's own lines name.
    authors: BTreeMap<Ref, Key>,
    /// Answers to the owner's requests to anybody that were looked at and help with nothing.
    useless: BTreeSet<Ref>,
    /// How much people wrote about swaps, and where their diary stood then.
    sizes: BTreeMap<Key, ((Ref, u64), u64)>,
    /// Diaries of people near the owner who told two stories, and where they stood when they were read.
    told: BTreeMap<Key, ((Ref, u64), credit::Feed)>,
    /// Those for whom the disk was told to keep what they write: partners and holders.
    kept: Option<[BTreeSet<Key>; 2]>,
    /// Pieces of files that are not kept any more.
    released: BTreeSet<Ref>,
}

/// On whom the owner's own swaps rest. All of them are always read.
#[derive(Default)]
struct Near {
    /// The owner, people they know, and everybody who is named by a line of the owner or by a line that it names.
    named: BTreeSet<Key>,
    /// Others whose promises the owner was given, and everybody through whose hands promises went that the owner made,
    /// holds or was paid with. Whether a promise is there to be spent depends on all of them.
    hands: Vec<Key>,
    /// Those of them whose diaries the disk keeps, as far as there is room for that.
    keep: BTreeSet<Key>,
    /// Strangers who matter for the moment: those with an answer to the owner's request to anybody, and those behind
    /// the payment of a request to the owner.
    guests: BTreeSet<Key>,
}

/// Every look at the book can show more people who matter. After so many the rest waits for the next turn.
const LOOKS: usize = 8;
/// The latest requests of strangers whose payment is looked up.
const MOST_ASKING: usize = 50;

impl Near {
    fn all(&self) -> BTreeSet<Key> {
        let all = self.named.iter().chain(&self.hands).chain(&self.guests);
        all.copied().collect()
    }
}

impl Books {
    pub(crate) fn new(me: Key) -> Self {
        Self {
            book: None,
            memo: Memo::new(),
            stale: true,
            unread: false,
            lacking: BTreeSet::new(),
            wanted: BTreeSet::new(),
            people: BTreeSet::new(),
            taken: None,
            diaries: Diaries::new(me),
            near: Near::default(),
            authors: BTreeMap::new(),
            useless: BTreeSet::new(),
            sizes: BTreeMap::new(),
            told: BTreeMap::new(),
            kept: None,
            released: BTreeSet::new(),
        }
    }

    /// Work everything out again at the next look.
    pub(crate) fn recount(&mut self) {
        self.stale = true;
        self.told.clear();
        self.useless.clear();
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

/// Whether an answer to a request that nobody has helped with so far has had its chance. Somebody's diary has to be read
/// for that. If nobody asked for a check although there was time for all, no rule looks at the answer. And while others
/// still wait for theirs, whoever has been checked does not have to wait with them.
const fn says_nothing(read: bool, judged: bool, unfinished: bool) -> bool {
    read && (judged || !unfinished)
}

/// A request to anybody by the owner that nobody has helped with so far.
fn waits_for_anybody(deal: &Deal, me: Key) -> bool {
    let order = &deal.order;
    order.author == me && order.to.is_none() && deal.thanked.is_none() && deal.helps.is_empty()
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
            if books.diaries.near().is_empty() {
                books.diaries.stay_near(self.known_people());
                // Who writes to the owner shows only next to what the owner wrote.
                let me = self.me();
                match self.store.swaps_of(&me) {
                    Ok(lines) => books.diaries.load(me, lines),
                    Err(error) => self.trouble(&error), // it is read again with the book
                }
            }
            books.stale |= books.diaries.note(entry);
        }
        books.stale |= entry.kind == "settle" || books.people.contains(&entry.feed);
        // Any line can be the one that shows that somebody told two stories.
        if !books.stale && books.diaries.near().contains(&entry.feed) {
            let head = self.store.head(&entry.feed).ok().flatten();
            let split = head.is_some_and(|head| head.split.is_some());
            books.stale = split && !books.told.contains_key(&entry.feed);
        }
    }

    fn known_people(&self) -> BTreeSet<Key> {
        let mut known = self.contacts();
        known.insert(self.me());
        known
    }

    /// The diaries that are read, and when each of these people last wrote anything. That date decides what is late.
    fn swap_feeds(
        &self,
        books: &mut Books,
        heads: &BTreeMap<Key, Head>,
    ) -> Result<BTreeMap<Key, credit::Feed>> {
        let strict = self.second.strict();
        let believed = |line: &Arc<Entry>| !strict || self.second.believes(&self.store, line);
        let split = |who: &Key| heads.get(who).is_some_and(|head| head.split.is_some());
        let near = books.diaries.near();
        // Nobody wrote anything after the last line that is covered, if the owner asks for the second signature.
        let seen = |head: &Head| {
            let covered = || Some(self.second.covered(&self.store, &head.feed)?.at);
            let at = if strict && head.feed != self.me() {
                covered()?
            } else {
                head.at
            };
            Some((head.feed, at))
        };
        let read: BTreeSet<&Key> = books
            .diaries
            .read()
            .map(|(who, _)| who)
            .chain(near)
            .collect();
        let whole = heads
            .values()
            .filter(|head| head.split.is_none() && read.contains(&head.feed));
        let lines = books.diaries.read().filter(|(who, _)| !split(who));
        let lines = lines
            .flat_map(|(_, lines)| lines.values())
            .filter(|line| believed(line));
        let mut feeds = credit::checked(lines.cloned(), whole.filter_map(seen));
        // Somebody who told two stories is read up to the point where they part, for which every line is needed. That is
        // only worth it for people who matter.
        books.told.retain(|who, _| near.contains(who));
        for who in near.iter().filter(|who| split(who)) {
            let now = (heads[who].id, heads[who].bytes);
            if books.told.get(who).is_none_or(|(then, _)| *then != now) {
                let mut lines = self.store.feed(who, 0, usize::MAX >> 1)?;
                lines.retain(&believed);
                let feed = credit::feeds(lines).remove(who).unwrap_or_default();
                books.told.insert(*who, (now, feed));
            }
            feeds.insert(*who, books.told[who].1.clone());
        }
        Ok(feeds)
    }

    /// Who wrote a line that one of the owner's lines names.
    fn author_of(&self, authors: &mut BTreeMap<Ref, Key>, id: &Ref) -> Result<Option<Key>> {
        if let Some(who) = authors.get(id) {
            return Ok(Some(*who));
        }
        let who = self.store.entry(id)?.map(|line| line.feed);
        authors.extend(who.map(|who| (*id, who)));
        Ok(who)
    }

    /// On whom the owner's own swaps rest, as far as the book shows it by now. `lacking` are the bytes that were not here
    /// for it, and `unfinished` says whether there was no time to check every answer.
    fn near(
        &self,
        books: &mut Books,
        book: &Ledger,
        heads: &BTreeMap<Key, Head>,
        lacking: &BTreeSet<Ref>,
        unfinished: bool,
    ) -> Result<Near> {
        let me = self.me();
        // Those whose promises matter.
        let (mut named, mut issuers) = (self.known_people(), BTreeSet::from([me]));
        let mut ours = self.taken(books);
        for line in books.diaries.of(&me) {
            ours.insert(line.id);
            ours.extend(about(line));
        }
        for id in &ours {
            if let Some(Deal { order, .. }) = book.deals.get(id) {
                named.extend(
                    [Some(order.author), order.to, order.issuer]
                        .iter()
                        .flatten(),
                );
                issuers.extend(order.issuer);
            } else if let Some(circle) = book.circles.get(id).map(|ring| &ring.circle) {
                named.extend([circle.author, circle.closer]);
                named.extend(circle.people());
                issuers.extend(circle.people());
            } else if let Some(who) = self.author_of(&mut books.authors, id)? {
                named.insert(who);
            }
        }
        named.extend(
            book.trusts
                .keys()
                .filter(|(by, _)| *by == me)
                .map(|(_, to)| *to),
        );
        for give in book.gives.values() {
            if give.author == me {
                named.extend([give.to, give.issuer]);
                issuers.insert(give.issuer);
            } else if give.to == me && named.contains(&give.author) {
                // Anybody can give anything away. A present from a stranger ties the owner to nobody. One from somebody
                // they know may name any number of made-up people, so those have to share the room.
                issuers.insert(give.issuer);
            }
        }
        let gift = |why| matches!(why, Why::Gift | Why::FromGift);
        for came in book.came().filter(|came| came.to == me && !gift(came.why)) {
            named.insert(came.issuer);
            issuers.insert(came.issuer);
        }
        let sizes = RefCell::new(std::mem::take(&mut books.sizes));
        let size = |who: &Key| self.size_of(&mut sizes.borrow_mut(), heads.get(who)?);
        let room = || Room {
            left: ROOM,
            size: &size,
        };
        let hands = hands(book, &issuers, &named, &mut room());
        let mut left = self.store.limits().lane(Lane::Player) / KEPT;
        let fits = |who: &&Key| {
            let rest = heads.get(who).and_then(|head| left.checked_sub(head.bytes));
            rest.inspect(|rest| left = *rest).is_some()
        };
        let mut near = Near {
            keep: hands.iter().filter(fits).copied().collect(),
            hands,
            named,
            guests: BTreeSet::new(),
        };

        // Whether the payment of the latest requests is there.
        let asks = |deal: &&Deal| deal.order.to == Some(me) && deal.state == State::Open;
        let mut asking: Vec<&Deal> = book.deals.values().filter(asks).collect();
        asking.retain(|deal| !ours.contains(&deal.order.id));
        asking.sort_by_key(|deal| Reverse((deal.order.at, deal.order.id)));
        let paid = asking.iter().take(MOST_ASKING).filter_map(|deal| {
            let issuer = deal.order.issuer?;
            (issuer != deal.order.author && !issuers.contains(&issuer)).then_some(issuer)
        });
        let paid = crate::hands::hands(book, &paid.collect(), &near.all(), &mut room());
        near.guests.extend(paid);

        // Whoever has an answer to a request to anybody, in the order in which the answers came. Somebody whose diary was
        // read has either helped, or an answer of theirs waits for its check. If neither is so, it helps with nothing,
        // whatever the reason is, and they make room for the next.
        let known = near.all();
        let mut room = room();
        for deal in book
            .deals
            .values()
            .filter(|deal| waits_for_anybody(deal, me))
        {
            for line in self.store.answers_with_files(&deal.order.id)? {
                let answer = line
                    .body
                    .get("answer")
                    .and_then(|name| reference(name).ok());
                let Some(answer) = answer.filter(|_| line.at < deal.order.due) else {
                    continue;
                };
                let settled = known.contains(&line.feed) || books.useless.contains(&line.id);
                if settled || !credit::counts(&line) || !self.second.believes(&self.store, &line) {
                    continue;
                }
                // Of strangers who told two stories nothing is read before they are guests.
                let whole =
                    |head: &Head| head.split.is_none() || books.diaries.near().contains(&line.feed);
                let read = books.diaries.has(&line) && heads.get(&line.feed).is_some_and(whole);
                let read = read && !lacking.contains(&answer);
                let judged = books.memo.contains_key(&(deal.order.id, answer));
                if says_nothing(read, judged, unfinished) {
                    books.useless.insert(line.id);
                    continue;
                }
                let new = !near.guests.contains(&line.feed);
                if new && self.store.has_blob(&answer)? && room.take(&line.feed).is_some() {
                    near.guests.insert(line.feed);
                }
            }
        }
        books.sizes = sizes.into_inner();
        Ok(near)
    }

    /// How much somebody wrote about swaps.
    fn size_of(&self, sizes: &mut BTreeMap<Key, ((Ref, u64), u64)>, head: &Head) -> Option<u64> {
        let now = (head.id, head.bytes);
        if let Some((_, size)) = sizes.get(&head.feed).filter(|(then, _)| *then == now) {
            return Some(*size);
        }
        match self.store.size_of_swaps(&head.feed) {
            Ok(size) => {
                sizes.insert(head.feed, (now, size));
                Some(size)
            }
            Err(error) => {
                self.trouble(&error);
                None
            }
        }
    }

    /// Who owes whom, computed again when something about it arrived.
    #[must_use]
    pub fn book(&self) -> Arc<Ledger> {
        let mut books = lock(&self.books);
        if let Some(book) = books.book.as_ref().filter(|_| !books.stale) {
            return book.clone();
        }
        let book = match self.read_book(&mut books) {
            Ok(book) => Arc::new(book),
            Err(error) => {
                // An empty book would look as if nobody owed anybody anything, so the last good one stays.
                self.trouble(&error);
                return books.book.clone().unwrap_or_default();
            }
        };
        books.stale = false;
        let asked = book.deals.values().map(|deal| &deal.order);
        let asked = asked.flat_map(|order| [Some(order.author), order.to]);
        books.people = asked.flatten().collect();
        for ring in book.circles.values().map(|ring| &ring.circle) {
            books.people.insert(ring.closer);
            books.people.extend(ring.people());
        }
        books.book = Some(book.clone());
        book
    }

    /// Read the diaries of everybody who matters, and of strangers as far as there is room. Who matters shows in the book
    /// itself, so it is worked out again until it names nobody new.
    fn read_book(&self, books: &mut Books) -> Result<Ledger> {
        let heads = self.store.heads()?.into_iter();
        let heads: BTreeMap<Key, Head> = heads.map(|head| (head.feed, head)).collect();
        books.diaries.only(|who| heads.contains_key(who));
        books.sizes.retain(|who, _| heads.contains_key(who));
        let games = self.games();
        let read: Vec<_> = games
            .iter()
            .filter_map(|known| Some((&known.terms, known.view.as_deref()?)))
            .filter(|(_, view)| !view.game.rounds.is_empty())
            .map(|(terms, view)| (terms, &view.game))
            .collect();
        let reader = Reader {
            engine: self,
            slice: Slice::new(self, SLICE),
            lacking: RefCell::default(),
        };
        let mut near = books.near.all();
        near.extend(self.known_people());
        let mut looks = 0;
        loop {
            looks += 1;
            books.diaries.stay_near(near.clone());
            for who in books.diaries.absent() {
                // Of somebody who has written nothing so far, everything is here.
                let lines = match heads.contains_key(&who) {
                    true => self.store.swaps_of(&who)?,
                    false => Vec::new(),
                };
                books.diaries.load(who, lines);
            }
            reader.lacking.borrow_mut().clear();
            let feeds = self.swap_feeds(books, &heads)?;
            let book = credit::fold_feeds(feeds, read.iter().copied(), &reader, &mut books.memo);
            let unfinished = reader.slice.unfinished();
            books.near = self.near(books, &book, &heads, &reader.lacking.borrow(), unfinished)?;
            let found = books.near.all();
            let more = !found.is_subset(&near);
            if more && looks < LOOKS {
                near.extend(found);
                continue;
            }
            // Whoever does not matter any more is a stranger again. What was left unchecked has its turn next.
            books.diaries.stay_near(found);
            books.unread = more || reader.slice.unfinished();
            books.lacking = reader.lacking.into_inner();
            return Ok(book);
        }
    }

    /// Have the disk keep what those write on whom the owner's swaps rest. Otherwise a crowd that fills the space for
    /// strangers could push them out.
    fn keep_near(&self) -> Result<()> {
        let mut books = lock(&self.books);
        let Books {
            near, kept, unread, ..
        } = &mut *books;
        if kept.is_none() {
            let known = |why| -> Result<BTreeSet<Key>> {
                Ok(self.store.known(Some(why))?.into_iter().collect())
            };
            *kept = Some([known(PARTNER)?, known(HOLDER)?]);
        }
        let [partners, holders] = kept.as_mut().expect("just read");
        let known = self.known_people();
        let new = near
            .named
            .iter()
            .filter(|who| !known.contains(who) && !partners.contains(who));
        let new: Vec<Key> = new.copied().collect();
        if !new.is_empty() {
            self.store.know(&new, PARTNER, self.now())?;
            partners.extend(new);
        }
        let new: Vec<Key> = near.keep.difference(holders).copied().collect();
        if !new.is_empty() {
            self.store.know(&new, HOLDER, self.now())?;
            holders.extend(new);
        }
        let gone: Vec<Key> = holders.difference(&near.keep).copied().collect();
        if !gone.is_empty() && !*unread {
            self.store.forget(&gone, HOLDER, self.now())?;
            holders.retain(|who| !gone.contains(who));
        }
        Ok(())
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
        for deal in book
            .deals
            .values()
            .filter(|deal| waits_for_anybody(deal, me))
        {
            let lines = self.store.of_order(&deal.order.id)?;
            let lines = lines
                .iter()
                .filter(|line| line.kind == "deliver" && line.at < deal.order.due);
            let answers = lines.filter_map(|line| reference(line.body.get("answer")?).ok());
            names.extend(answers.filter(|name| self.store.has_blob(name).is_ok_and(|here| !here)));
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
        let open = |deal: &&Deal| {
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
        books.recount(); // the people behind it matter from now on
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
            let mut lacking = books.lacking.iter().chain(&books.wanted);
            books.stale |= books.unread || lacking.any(arrived);
        }
        let book = self.book();
        self.keep_near()?;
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
        }
    }

    /// A question about a file that this computer keeps has just come in. If its time was over while this computer was
    /// here all along, its owner sent it too late, and nobody else can tell. Remember that.
    pub(crate) fn note_question(&self, line: &Entry) -> Result<()> {
        let Some(id) = line.body.get("order").and_then(|id| reference(id).ok()) else {
            return Ok(());
        };
        if !self.took(&id) {
            return Ok(());
        }
        let book = self.book();
        let deal = book
            .deals
            .get(&id)
            .filter(|deal| deal.order.author == line.feed);
        let window = line.body.get("window").and_then(Json::as_u64);
        let (Some(keep), Some(window)) = (deal.and_then(|deal| deal.order.keep.as_ref()), window)
        else {
            return Ok(());
        };
        let (now, over) = (self.now(), keep.answer_before(line.at));
        if self.steady(now) && now >= over && self.here_since() < over {
            let mut late = self.came_late(&id)?;
            late.insert(window);
            let late: Vec<String> = late.iter().map(u64::to_string).collect();
            self.store
                .set_setting(&format!("late:{id}"), Some(&late.join(" ")))?;
        }
        Ok(())
    }

    /// The questions about a kept file that came too late.
    fn came_late(&self, id: &Ref) -> Result<BTreeSet<u64>> {
        let late = self
            .store
            .setting(&format!("late:{id}"))?
            .unwrap_or_default();
        Ok(late
            .split(' ')
            .filter_map(|window| window.parse().ok())
            .collect())
    }

    /// Whether this computer keeps a file no longer, because its owner asks too late again and again. That is not paid,
    /// and everybody can see that the last answers were right.
    fn gave_up(&self, deal: &Deal) -> Result<bool> {
        let id = &deal.order.id;
        let slot = format!("stopped:{id}");
        if self.store.setting(&slot)?.is_some() {
            return Ok(true);
        }
        let late = self.came_late(id)?;
        let last = deal.windows.keys().rev().take(LATE_IN_A_ROW as usize);
        let last: Vec<&u64> = last
            .filter(|n| late.contains(*n) && deal.late.contains(*n))
            .collect();
        if (last.len() as u64) < LATE_IN_A_ROW {
            return Ok(false);
        }
        if self.acts() {
            self.store.set_setting(&slot, Some("1"))?;
        }
        Ok(true)
    }

    /// Whether a file is not kept any more: its time is over, its owner always asks too late, or it was not there when it
    /// had to be shown for the first time.
    pub fn is_gone(&self, deal: &Deal, keep: &Keep, now: u64) -> Result<bool> {
        let over = now >= deal.order.due + (keep.times + 1) * keep.every;
        let lost = matches!(deal.state, State::Refused | State::Missed);
        Ok(over || lost || self.gave_up(deal)?)
    }

    /// Give the space of files back that are not kept any more.
    fn clear_shelf(&self, book: &Ledger, now: u64) -> Result<()> {
        let me = self.me();
        let (mut needed, mut over) = (BTreeSet::new(), BTreeSet::new());
        let mine = |deal: &&Deal| deal.order.to == Some(me) && self.took(&deal.order.id);
        for deal in book.deals.values().filter(mine) {
            let Some(keep) = &deal.order.keep else {
                continue;
            };
            if self.is_gone(deal, keep, now)? {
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
        let Some(deal) = book.deals.get(&duty.id) else {
            return Ok(());
        };
        let (Some(keep), Some(nonce)) = (&deal.order.keep, duty.nonce) else {
            return Ok(());
        };
        // A small file is still here then, because one of our own answers was all of it.
        if self.gave_up(deal)? {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A crowd whose answers take long to check keeps nobody in place who has been checked, and pushes nobody out who has
    /// not.
    #[test]
    fn whoever_was_checked_makes_room_at_once() {
        assert!(says_nothing(true, true, true));
        assert!(says_nothing(true, false, false));
        assert!(!says_nothing(true, false, true));
        assert!(!says_nothing(false, true, false));
    }
}
