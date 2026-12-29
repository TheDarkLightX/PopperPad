//! What this computer does by itself: read what arrived, publish what is due, and keep the helper busy.
//!
//! Everything it says follows from the lines in the store, so it can stop at any moment and simply go on later. It is
//! the only part that writes game lines, which is why it can never contradict itself.

use crate::barter::Books;
use crate::checks::{question, Checks, Slice, SLICE};
use crate::clock::Clock;
use crate::crew::Crew;
use crate::events::Events;
use crate::second::Second;
use popperpad_commons::bind;
use popperpad_commons::entry::Draft;
use popperpad_commons::host::seat_from;
use popperpad_commons::moves::{self, Desk as HostDesk, Move};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::page;
use popperpad_commons::pages::{lines_named, First, Settle};
use popperpad_commons::replay::{replay, Game, Need, Settlements};
use popperpad_commons::rounds::{gather, part_of_seat, window, Facts, Seal, Step, World};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{self, Reward, Terms};
use popperpad_commons::value::{bad, encode, reference};
use popperpad_commons::{object, plan, Entry, Error, Json, Result};
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_kernels::write_answer;
use popperpad_net::address::Address;
use popperpad_net::Store;
use std::cmp::Reverse;
use std::collections::btree_map::Entry as Place;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, TryLockError};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

/// Seconds a host waits for sleeping witnesses before it deals work, and for announced bytes. A minute covers a slow
/// connection.
const PATIENCE: u64 = 60;
/// A round is long enough for this many seals by one computer.
const PARTS: u64 = 10;
/// Computers that are on exchange their lines every twenty seconds, so within an hour there are 180 chances.
const LONG: u64 = 3_600;
/// Steps of one game in one go. A round needs four at most, so more would mean that something repeats itself.
const MOST_STEPS: usize = 32;
/// Seconds after which a computer that heard nothing counts as offline: a few exchanges in a row have failed.
const RECENT: u64 = 180;
/// Seconds between two turns after which this computer counts as having slept. Turns are a second apart.
const ASLEEP: u64 = 120;
/// Seconds between two looks at what can be forgotten.
const SWEEP: u64 = 3_600;
/// Why the people of a game that the owner only looked at are known.
const GUEST: &str = "guest";
/// The kind of a line in which a host passes on lines of others, and where it notes which ones.
const COPIES: &str = "copies";
/// Lines that are sought for one game: as many as its two longest pages name. And for one that the owner only looks at.
const MOST_SOUGHT: usize = 4_096;
const MOST_LOOKED: usize = 1_024;
/// Games that the owner only looks at for which lines are sought at a time.
const MOST_LOOKED_AT: usize = 2;
/// Bytes of copies in one line.
const MOST_COPIED: usize = popperpad_commons::page::MAX_PAGE;
/// Bytes of copies that are read for one game, and for all together: some ten thousand lines of each.
const COPIES_OF_ONE: usize = 8 << 20;
const MOST_COPIES: usize = 8 * COPIES_OF_ONE;
/// How often in one turn a game is read again because something was found for it.
const MOST_LOOKS: usize = 8;
/// Seconds for which a game stays followed after its owner last looked at it. Dealt work is due within days.
const LOOKED: u64 = 7 * 86_400;

/// A game as this computer sees it.
pub struct View {
    pub facts: Facts,
    pub game: Game,
    /// Some answers still wait for their check, so this is not the whole story.
    pub partly: bool,
}

pub struct Known {
    pub terms: Terms,
    pub announced: u64,
    /// Only games this computer follows are read in full.
    pub view: Option<Arc<View>>,
}

impl View {
    /// Whether everything that the pages of this game rest on is here and checked. Otherwise nobody can say yet who is
    /// owed what.
    #[must_use]
    pub fn whole(&self) -> bool {
        let waits = |round: &popperpad_commons::replay::Round| !round.waiting_for.is_empty();
        !self.partly && self.game.needs.is_empty() && !self.game.rounds.iter().any(waits)
    }

    /// Whether a page of the host, or something that it rests on, has been missing for a long time. Then it is not the next
    /// exchange that is missing: somebody keeps it back, and until it comes nobody can check the page.
    #[must_use]
    pub fn held_back(&self, now: u64) -> bool {
        let last = self.facts.host.values().map(|said| said.mark.at).max();
        let long = last.is_some_and(|at| now >= at.saturating_add(LONG));
        long && !self.partly && !self.whole()
    }
}

/// The best answer this computer has for a game with sealed answers.
#[derive(Debug, Clone, PartialEq)]
pub struct Best {
    pub score: u64,
    /// Typed in by the owner, so the helper never replaces it with a worse one.
    pub by_hand: bool,
    pub answer: Json,
}

/// What the owner wants from one game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Part {
    /// Shards to ask for in every round. For games with sealed answers any number above zero means "search for me".
    pub shards: u64,
    /// Keep time for this game although its host is a stranger.
    pub watch: bool,
    /// When the owner last looked at it.
    pub seen: u64,
    /// Until when something of theirs may be on its way: work that was dealt, or a sealed answer that has to be opened.
    /// Zero if they never took part.
    pub until: u64,
    /// Whether something in it is theirs: a promise for work that counted, or work that is not settled yet. Such a game
    /// is never forgotten, whatever happens to the rest.
    pub mine: bool,
}

impl Part {
    const fn wanted(&self, now: u64) -> bool {
        self.shards > 0
            || self.watch
            || self.mine
            || now < self.until
            || now < self.seen.saturating_add(LOOKED)
    }

    /// Whether the owner has nothing to do with it and only looked.
    const fn idle(&self, now: u64) -> bool {
        self.shards == 0 && !self.watch && !self.mine && now >= self.until
    }
}

/// What `tick` alone uses.
#[derive(Default)]
struct Work {
    row: i64,
    stale: BTreeSet<Ref>,
    /// When to look at a game again although nothing arrived.
    next: BTreeMap<Ref, u64>,
    lacking: BTreeSet<Ref>,
    known_players: BTreeSet<Key>,
    /// Time left for new checks of the game at hand.
    left: Duration,
    /// Games in which some answers still wait for their check.
    unread: BTreeSet<Ref>,
    /// Lines that games rest on beside those that the store brings for them.
    extra: BTreeMap<Ref, Extra>,
    /// As a host: what was passed on for each game.
    passed_on: BTreeMap<Ref, PassedOn>,
    /// How many such lines had been found when they were last looked at.
    spares: u64,
    /// When the memory was last cleared of people whom the disk has forgotten.
    swept: u64,
}

/// Lines of others that a host has passed on for a game, and how much they were.
#[derive(Default)]
struct PassedOn {
    lines: BTreeSet<Ref>,
    bytes: usize,
}

impl PassedOn {
    /// Whether anybody would still read so many bytes more. For one game they read no more than that.
    const fn has_room(&self, more: usize) -> bool {
        self.bytes + more <= COPIES_OF_ONE
    }
}

/// What the pages of one game name and what the store does not bring by itself.
#[derive(Default)]
struct Extra {
    /// Names of lines that are not on the disk. The store keeps those that came in its memory.
    names: BTreeSet<Ref>,
    /// Lines from the disk, and copies that the host passed on.
    lines: BTreeMap<Ref, Arc<Entry>>,
    /// Files with copies that were read, how much they were, and those that have not come yet.
    files: BTreeSet<Ref>,
    bytes: usize,
    waiting: BTreeSet<Ref>,
}

pub struct Engine {
    pub store: Arc<Store>,
    pub clock: Clock,
    pub events: Events,
    pub crew: Crew,
    games: RwLock<BTreeMap<Ref, Arc<Known>>>,
    /// Games the owner looked at, joined or keeps time for.
    parts: RwLock<BTreeMap<Ref, Part>>,
    contacts: RwLock<BTreeSet<Key>>,
    /// Hosts whose frontiers count toward a seat in a running game of the owner.
    honored: RwLock<BTreeSet<Key>>,
    /// An address to tell others as soon as the clock is sure.
    address: Mutex<Option<Address>>,
    work: Mutex<Work>,
    pub(crate) checks: Checks,
    pub(crate) second: Second,
    pub(crate) books: Mutex<Books>,
    bell: (Mutex<u64>, Condvar),
    said: AtomicU64,
    /// Whether the page is closed.
    unseen: AtomicBool,
    /// When the last turn was, when this engine started or woke up, and whether it exchanged lines with others since.
    turned: AtomicU64,
    woken: AtomicU64,
    met: AtomicBool,
    /// Whether the clock of another computer said the same since then, or all of them something else.
    agreed: AtomicBool,
    apart: AtomicU64,
    /// Goes up with every game that was read again.
    changes: AtomicU64,
    /// Held as long as this engine may write. Two engines on one folder would contradict each other.
    claim: Option<File>,
    last_trouble: Mutex<Option<String>>,
}

/// A lock whose holder panicked still protects whole values here, because every change is one assignment.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl World for Engine {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        self.store.blob(name).ok().flatten()
    }

    /// A check that somebody waits for, however long it takes.
    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64> {
        let question = question(&terms.id, shard, answer, seed);
        if let Some(known) = self.checks.known(&question) {
            return known;
        }
        let run = || popperpad_kernels::score(terms, shard, answer, seed);
        self.checks.run(&self.store, question, run).0
    }

    fn gap(&self, line: &Ref) -> Option<Ref> {
        let mut next = *line;
        loop {
            let Ok(Some(entry)) = self.store.line(&next) else {
                return Some(next);
            };
            if self.store.on_first_chain(&next).unwrap_or(false) {
                return None; // and so is everything before it
            }
            next = entry.prev?;
        }
    }
}

impl Engine {
    /// The only engine that acts for this folder, or one that just reads if another program has it open.
    pub fn new(store: Arc<Store>, clock: Clock, crew: Crew) -> Result<Self> {
        let claim = claim(store.folder())?;
        Self::with(store, clock, crew, claim)
    }

    /// An engine that writes nothing, for a look at what is there.
    pub fn reader(store: Arc<Store>, clock: Clock, crew: Crew) -> Result<Self> {
        Self::with(store, clock, crew, None)
    }

    fn with(store: Arc<Store>, clock: Clock, crew: Crew, claim: Option<File>) -> Result<Self> {
        let events = Events::load(&store)?;
        let checks = Checks::load(&store)?;
        let second = Second::load(&store)?;
        let parts = store
            .setting("parts")?
            .map_or_else(BTreeMap::new, |text| read_parts(&text));
        let books = Mutex::new(Books::new(store.me().id));
        Ok(Self {
            store,
            clock,
            events,
            crew,
            games: RwLock::default(),
            parts: RwLock::new(parts),
            contacts: RwLock::default(),
            honored: RwLock::default(),
            address: Mutex::default(),
            work: Mutex::default(),
            checks,
            second,
            books,
            bell: (Mutex::new(1), Condvar::new()),
            said: AtomicU64::new(0),
            unseen: AtomicBool::new(false),
            turned: AtomicU64::new(0),
            woken: AtomicU64::new(0),
            met: AtomicBool::new(false),
            agreed: AtomicBool::new(false),
            apart: AtomicU64::new(0),
            changes: AtomicU64::new(0),
            claim,
            last_trouble: Mutex::default(),
        })
    }

    /// Whether this engine writes. Otherwise another program does it for the same person.
    #[must_use]
    pub const fn acts(&self) -> bool {
        self.claim.is_some()
    }

    #[must_use]
    pub fn me(&self) -> Key {
        self.store.me().id
    }

    #[must_use]
    pub fn now(&self) -> u64 {
        self.clock.now()
    }

    // --- what is known ------------------------------------------------------------------------------------------

    #[must_use]
    pub fn games(&self) -> Vec<Arc<Known>> {
        self.games
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    #[must_use]
    pub fn game(&self, id: &Ref) -> Option<Arc<Known>> {
        self.games
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    fn put(&self, known: Known) {
        let (id, known) = (known.terms.id, Arc::new(known));
        let before = {
            let mut games = self.games.write().unwrap_or_else(PoisonError::into_inner);
            games.insert(id, known.clone())
        };
        self.changes.fetch_add(1, Ordering::SeqCst);
        // What a game owes is part of who owes whom.
        let owes = |known: &Known| {
            let game = &known.view.as_ref()?.game;
            let settled = game.next_round();
            Some((settled, game.halted, game.faults.len()))
        };
        if before.as_deref().and_then(owes) != owes(&known) {
            lock(&self.books).recount();
        }
    }

    /// A number that goes up whenever some game was read again.
    pub(crate) fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn part(&self, id: &Ref) -> Option<Part> {
        self.parts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .copied()
    }

    fn set_part(&self, id: &Ref, edit: impl FnOnce(&mut Part)) -> Result<()> {
        let now = self.now();
        self.edit_part(id, |part| {
            part.seen = now;
            edit(part);
        })
    }

    fn edit_part(&self, id: &Ref, edit: impl FnOnce(&mut Part)) -> Result<()> {
        let text = {
            let mut parts = self.parts.write().unwrap_or_else(PoisonError::into_inner);
            let now = self.now();
            edit(parts.entry(*id).or_default());
            parts.retain(|_, part| part.wanted(now));
            let rows = parts.iter().map(|(id, part)| {
                (
                    id.to_string(),
                    object! {
                        "shards" => part.shards, "watch" => part.watch, "seen" => part.seen, "until" => part.until,
                        "mine" => part.mine,
                    },
                )
            });
            encode(&Json::Object(rows.collect()))?
        };
        if !self.acts() {
            return Ok(()); // the engine that acts keeps this list on the disk
        }
        self.store.set_setting(
            "parts",
            Some(&String::from_utf8(text).expect("JSON is text")),
        )
    }

    /// Whether this computer has a part in a game or its owner asked to see it. Only such games are read in full.
    #[must_use]
    pub fn follows(&self, terms: &Terms) -> bool {
        let now = self.now();
        self.speaks(terms)
            || self.counts(terms)
            || self.part(&terms.id).is_some_and(|part| part.wanted(now))
    }

    /// Whether work in this frontier earns somebody a seat in a game of the owner.
    fn counts(&self, terms: &Terms) -> bool {
        let honored = self.honored.read().unwrap_or_else(PoisonError::into_inner);
        terms.dealt() && honored.contains(&terms.host)
    }

    /// Whether this computer keeps time for a game. Anybody can name it as a witness, so for a stranger it only does
    /// so when its owner agreed. Otherwise anybody could fill other people's feeds.
    #[must_use]
    pub fn speaks(&self, terms: &Terms) -> bool {
        let me = self.me();
        let agreed = || self.part(&terms.id).is_some_and(|part| part.watch);
        terms.host == me
            || (terms.witnesses.contains(&me) && (self.is_contact(&terms.host) || agreed()))
    }

    /// Whether the owner knows somebody: they accepted an invitation or vouched for them.
    #[must_use]
    pub fn is_contact(&self, who: &Key) -> bool {
        let contacts = self.contacts.read().unwrap_or_else(PoisonError::into_inner);
        contacts.contains(who)
    }

    /// Everybody the owner knows.
    pub(crate) fn contacts(&self) -> BTreeSet<Key> {
        let contacts = self.contacts.read().unwrap_or_else(PoisonError::into_inner);
        contacts.clone()
    }

    #[must_use]
    pub fn joined(&self, id: &Ref) -> bool {
        self.shards(id) > 0
    }

    #[must_use]
    pub fn shards(&self, id: &Ref) -> u64 {
        self.part(id).map_or(0, |part| part.shards)
    }

    // --- what the owner asks for --------------------------------------------------------------------------------

    /// Read a game in full from now on, with everything it needs from other computers.
    pub fn follow(&self, id: &Ref) -> Result<()> {
        let Some(known) = self.game(id) else {
            return bad("we do not know this problem yet");
        };
        let recent = self
            .part(id)
            .is_some_and(|part| self.now() < part.seen + LOOKED / 7);
        if !recent {
            self.set_part(id, |_| ())?;
        }
        self.meet(&known.terms)?;
        lock(&self.work).stale.insert(*id);
        self.ring();
        Ok(())
    }

    /// Whether somebody looks at the page.
    pub fn page(&self, open: bool) {
        self.crew.page(open);
        if self.unseen.swap(!open, Ordering::SeqCst) && open {
            self.ring();
        }
    }

    /// Take part from the next round on. A game that is still on its way is joined when it arrives.
    pub fn join(&self, id: &Ref, shards: u64) -> Result<()> {
        let until = self.ends(id);
        self.set_part(id, |part| {
            (part.shards, part.until) = (shards.max(1), until);
        })?;
        if self.game(id).is_some() {
            self.follow(id)
        } else {
            Ok(())
        }
    }

    /// Work that was dealt already still counts, so it is finished.
    pub fn leave(&self, id: &Ref) -> Result<()> {
        let now = self.now();
        let next = self.game(id).map_or(now, |known| {
            let rounds = known.terms.clock.rounds;
            window(
                &known.terms,
                (plan_round(&known.terms, now) + 1).min(rounds - 1),
            )
            .due
        });
        self.set_part(id, |part| {
            (part.shards, part.until) = (0, part.until.min(next));
        })?;
        self.ring();
        Ok(())
    }

    /// When the last answers of a game are due.
    fn ends(&self, id: &Ref) -> u64 {
        self.game(id).map_or(0, |known| {
            window(&known.terms, known.terms.clock.rounds - 1).due
        })
    }

    /// Agree to keep time for a stranger's game, or stop doing so.
    pub fn watch(&self, id: &Ref, yes: bool) -> Result<()> {
        self.set_part(id, |part| part.watch = yes)?;
        if self.game(id).is_some() {
            self.follow(id)
        } else {
            Ok(())
        }
    }

    /// Open a game of my own.
    pub fn host(&self, body: Json) -> Result<Arc<Entry>> {
        let entry = self.say("game", body, &[], &[])?;
        let terms = terms::read(&entry)?;
        self.meet(&terms)?;
        Ok(entry)
    }

    /// People whose lines decide this game keep their place on the disk.
    fn meet(&self, terms: &Terms) -> Result<()> {
        let people: Vec<Key> = terms
            .stampers()
            .into_iter()
            .chain(terms.honors.iter().copied())
            .collect();
        // Looking at a stranger's game must not give the people it names a lasting place among friends.
        let part = self.part(&terms.id).unwrap_or_default();
        let close = part.shards > 0 || part.watch || self.speaks(terms);
        let why = if close { "host" } else { GUEST };
        self.store.know(&people, why, self.now())
    }

    /// Whether the owner only looked at a game, so that its people are remembered no longer than it is followed.
    fn only_looked(&self, terms: &Terms) -> bool {
        let part = self.part(&terms.id).unwrap_or_default();
        part.shards == 0 && !part.watch && !part.mine && part.until == 0 && !self.speaks(terms)
    }

    /// Once an hour: forget the people of games that nobody follows any more, and drop from memory what the disk has
    /// dropped. Strangers can write without end, and none of it may stay for ever.
    fn sweep(&self, work: &mut Work, followed: &[Arc<Known>]) -> Result<()> {
        let now = self.now();
        if now < work.swept.saturating_add(SWEEP) && now >= work.swept {
            return Ok(());
        }
        // After a start it takes a while until it is clear who plays in the games that are followed.
        let unread = |known: &Arc<Known>| {
            known.view.is_none() && popperpad_kernels::admit(&known.terms).is_ok()
        };
        if followed.iter().any(unread) {
            return Ok(());
        }
        work.swept = now;
        let mut still: BTreeSet<Key> = BTreeSet::new();
        for known in followed {
            let terms = &known.terms;
            still.extend(
                terms
                    .stampers()
                    .into_iter()
                    .chain(terms.honors.iter().copied()),
            );
            let view = known.view.as_ref();
            still.extend(
                view.iter()
                    .flat_map(|view| view.facts.lines.values())
                    .map(|mark| mark.by),
            );
        }
        let guests = self.store.known(Some(GUEST))?;
        let gone: Vec<Key> = guests
            .into_iter()
            .filter(|who| !still.contains(who))
            .collect();
        if !gone.is_empty() {
            self.store.forget(&gone, GUEST, now)?;
            gone.iter().for_each(|who| {
                work.known_players.remove(who);
            });
        }
        let here: BTreeSet<Key> = self
            .store
            .heads()?
            .into_iter()
            .map(|head| head.feed)
            .collect();
        self.second.only(&here);
        let mut games = self.games.write().unwrap_or_else(PoisonError::into_inner);
        games.retain(|_, known| here.contains(&known.terms.host) || known.view.is_some());
        Ok(())
    }

    #[must_use]
    pub fn best(&self, id: &Ref) -> Option<Best> {
        let text = self.store.setting(&format!("best:{id}")).ok().flatten()?;
        let value = loads(&text).ok()?;
        Some(Best {
            score: value.get("score")?.as_u64()?,
            by_hand: value.get("hand")?.as_bool()?,
            answer: value.get("answer")?.clone(),
        })
    }

    /// Keep an answer to be sealed shortly before the round closes. Until then a better one can replace it.
    pub fn offer(&self, id: &Ref, best: &Best) -> Result<bool> {
        // Two practice draws are different tests, so their scores say nothing about each other. The latest program counts.
        let drawn = self.game(id).is_some_and(|known| known.terms.drawn());
        if let Some(old) = self.best(id).filter(|_| !drawn) {
            if old.score > best.score || (old.by_hand && !best.by_hand && old.score == best.score) {
                return Ok(false);
            }
        }
        let value = object! {"score" => best.score, "hand" => best.by_hand, "answer" => best.answer.clone()};
        write_answer(&best.answer)?; // an answer that cannot be sent is not worth keeping
        self.store.set_setting(
            &format!("best:{id}"),
            Some(&dumps(&value, Layout::Canonical)?),
        )?;
        if best.by_hand {
            // It has to be opened after the round, however long ago the owner looked at the game by then.
            let until = self.ends(id);
            self.set_part(id, |part| part.until = until)?;
        }
        lock(&self.work).next.remove(id);
        self.ring();
        Ok(true)
    }

    // --- waking up ---------------------------------------------------------------------------------------------------

    /// An exchange with others is over. `apart` is how far the nearest of their clocks was from this one when it began,
    /// and `time` what that clock said. If this clock has been changed since, it says nothing about the new time, and
    /// what came may be older than the change.
    pub fn met(&self, apart: Option<u64>, time: Option<u64>) {
        let before = apart.is_some_and(|apart| apart <= ASLEEP);
        let after = time.is_some_and(|time| time.abs_diff(self.now()) <= ASLEEP);
        if !before || after {
            self.heard(apart);
        }
    }

    /// Lines were exchanged with others just now. `apart` is how far the nearest of their clocks is from this one.
    pub fn heard(&self, apart: Option<u64>) {
        self.met.store(true, Ordering::SeqCst);
        if let Some(apart) = apart {
            self.agreed.store(apart <= ASLEEP, Ordering::SeqCst);
            self.apart.store(apart, Ordering::SeqCst);
        }
        self.ring();
    }

    /// Whether the clock can be trusted enough to write anything by itself. A computer that starts or wakes up with a
    /// wrong clock mostly notices within seconds. What was signed until then would carry the wrong date for good, and
    /// nothing could follow it until the time has caught up. So it waits until another computer says the same, or a
    /// minute. When others say something else, it waits longer, but not for ever, because they may be wrong as well.
    ///
    /// Everything that is written without a person's click asks this first.
    pub(crate) fn steady(&self, now: u64) -> bool {
        // A jump that the last turn has not noticed yet.
        let last = self.turned.load(Ordering::SeqCst);
        if now > last.saturating_add(ASLEEP) || now + ASLEEP < last {
            return false;
        }
        let doubt = self.apart.load(Ordering::SeqCst) > ASLEEP;
        let hold = if doubt { PATIENCE * 5 } else { PATIENCE };
        let since = self.woken.load(Ordering::SeqCst);
        self.agreed.load(Ordering::SeqCst) || now >= since.saturating_add(hold)
    }

    /// Why nothing can be written for now, or why it may go wrong, if the clock is the reason.
    #[must_use]
    pub fn clock_trouble(&self) -> Option<String> {
        let minutes = |seconds: u64| match seconds.div_ceil(60) {
            1 => "a minute".to_owned(),
            n if n < 120 => format!("{n} minutes"),
            n => format!("{} hours", n / 60),
        };
        let last = self.store.head(&self.me()).ok().flatten();
        let ahead = last.map_or(0, |head| head.at.saturating_sub(self.now()));
        if ahead > ASLEEP {
            return Some(format!(
                "The clock of this computer is {} behind what you wrote last. Please set it right. Until then nothing \
                 new can be signed.",
                minutes(ahead)
            ));
        }
        let apart = self.apart.load(Ordering::SeqCst);
        (apart > ASLEEP).then(|| {
            format!(
                "The clock of this computer and those of others are {} apart. Please check the time and the time zone.",
                minutes(apart)
            )
        })
    }

    /// Whether this computer may write the pages of a host. After a start, a standby or a jump of the clock it first has
    /// to hear what it missed, or it would deal rounds without the people who asked in time.
    fn awake(&self, now: u64) -> bool {
        let alone = self.store.peers().is_ok_and(|peers| peers.is_empty());
        let patience = if alone { PATIENCE } else { PATIENCE * 5 };
        self.met.load(Ordering::SeqCst) || now >= self.woken.load(Ordering::SeqCst) + patience
    }

    /// Since when this computer has been on without a break.
    pub(crate) fn here_since(&self) -> u64 {
        self.woken.load(Ordering::SeqCst)
    }

    // --- the second signature ---------------------------------------------------------------------------------------

    /// Sign everything said so far with the second key as well, if it is time. Takes a good part of a second.
    pub fn cover(&self) -> Result<()> {
        let now = self.now();
        let due = self.acts() && self.steady(now) && self.second.due(now);
        if due && self.store.bind(now)?.is_some() {
            self.said.fetch_add(1, Ordering::SeqCst);
            self.ring();
        }
        Ok(())
    }

    /// Believe only what the second signature covers, or trust the first one again.
    pub fn be_strict(&self, strict: bool) -> Result<()> {
        self.second.set(&self.store, strict, self.now())?;
        let followed = self.followed();
        lock(&self.work)
            .stale
            .extend(followed.iter().map(|known| known.terms.id));
        lock(&self.books).recount();
        self.hurry(); // and cover our own lines before the next exchange
        Ok(())
    }

    // --- the bell -----------------------------------------------------------------------------------------------

    /// Exchange with others now instead of at the usual time.
    pub fn hurry(&self) {
        self.said.fetch_add(1, Ordering::SeqCst);
        self.ring();
    }

    /// Something changed: wake the loop and every page that listens.
    pub fn ring(&self) {
        *lock(&self.bell.0) += 1;
        self.bell.1.notify_all();
    }

    /// Waits for a change after `seen`, at most `patience`. Returns the number of the latest change.
    #[must_use]
    pub fn wait(&self, seen: u64, patience: Duration) -> u64 {
        let guard = lock(&self.bell.0);
        let waited = self
            .bell
            .1
            .wait_timeout_while(guard, patience, |now| *now <= seen);
        *waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Sign and publish a line.
    pub fn say(
        &self,
        kind: &str,
        body: Json,
        blobs: &[Vec<u8>],
        private: &[(&str, &str, Vec<u8>)],
    ) -> Result<Arc<Entry>> {
        if !self.acts() {
            return bad("PopperPad is open somewhere else on this computer. Use it there, or close it first");
        }
        let entry = self.store.append(kind, body, self.now(), blobs, private)?;
        self.said.fetch_add(1, Ordering::SeqCst);
        self.note_swap(&entry); // the owner looks at the result before the next turn
        self.ring();
        Ok(entry)
    }

    // --- one turn -----------------------------------------------------------------------------------------------

    /// Do everything that is due. Safe to call at any time and after any crash.
    ///
    /// Trouble with one game stops nothing else. The first error is returned when everything had its turn.
    pub fn tick(&self) -> Result<()> {
        let now = self.now();
        let last = self.turned.swap(now, Ordering::SeqCst);
        if now > last.saturating_add(ASLEEP) || now + ASLEEP < last {
            self.woken.store(now, Ordering::SeqCst);
            self.met.store(false, Ordering::SeqCst);
            self.agreed.store(false, Ordering::SeqCst);
            self.apart.store(0, Ordering::SeqCst); // that was said about the other time
                                                   // What was due next was worked out by the other time.
            let mut work = lock(&self.work);
            work.next.clear();
            work.swept = 0;
        }
        let contacts: BTreeSet<Key> = self.store.known(Some("contact"))?.into_iter().collect();
        if contacts != self.contacts() {
            *self
                .contacts
                .write()
                .unwrap_or_else(PoisonError::into_inner) = contacts;
            lock(&self.books).recount(); // what they wrote before matters now
        }
        *self.honored.write().unwrap_or_else(PoisonError::into_inner) = self.honored_hosts(now);
        let mut done = Ok(());
        let mut keep = |result: Result<()>| {
            if done.is_ok() {
                done = result;
            }
        };
        let mut work = lock(&self.work);
        self.learn(&mut work)?;
        let followed = self.followed();
        let extra = work.extra.len();
        let still: BTreeSet<Ref> = followed.iter().map(|known| known.terms.id).collect();
        work.extra.retain(|id, _| still.contains(id));
        work.passed_on.retain(|id, _| still.contains(id));
        if work.extra.len() < extra {
            self.seek_all(&work);
        }
        work.unread
            .retain(|id| followed.iter().any(|known| known.terms.id == *id));
        let unseen = self.unseen.load(Ordering::SeqCst);
        for known in followed {
            // Checking the answers of a game that the owner only looked at can wait until they look again.
            let part = self.part(&known.terms.id).unwrap_or_default();
            let needed = self.speaks(&known.terms) || self.counts(&known.terms);
            if unseen && part.idle(self.now()) && !needed {
                if work.unread.remove(&known.terms.id) {
                    work.stale.insert(known.terms.id);
                }
                continue;
            }
            // A game that this version cannot check would look like a dishonest one.
            if popperpad_kernels::admit(&known.terms).is_ok() {
                let done = caught(|| self.run(&mut work, &known.terms));
                if done.is_err() {
                    work.stale.insert(known.terms.id); // what was not read is read again
                }
                keep(done);
            }
        }
        let unread = !work.unread.is_empty();
        if self.acts() {
            keep(self.sweep(&mut work, &self.followed()));
        }
        drop(work);
        if self.acts() {
            if self.steady(self.now()) {
                keep(caught(|| self.barter()));
                keep(self.announce());
            }
            keep(caught(|| self.crew.turn(self)));
        }
        if unread {
            self.ring(); // go on at once
        }
        done
    }

    /// Whose frontiers count in the running games of the owner.
    fn honored_hosts(&self, now: u64) -> BTreeSet<Key> {
        let me = self.me();
        let games = self.games.read().unwrap_or_else(PoisonError::into_inner);
        let running = games
            .values()
            .map(|known| &known.terms)
            .filter(|terms| terms.host == me && now < window(terms, terms.clock.rounds - 1).due);
        running.flat_map(|terms| terms.honors.clone()).collect()
    }

    /// Tell others that a relay of ours answers at this address, once it is sure what time it is.
    pub(crate) fn will_announce(&self, address: Address) {
        *lock(&self.address) = Some(address);
    }

    fn announce(&self) -> Result<()> {
        let mut waits = lock(&self.address);
        if let Some(address) = waits.as_ref() {
            popperpad_net::sync::announce(&self.store, Some(address), self.now())?;
            *waits = None;
        }
        Ok(())
    }

    #[must_use]
    pub fn followed(&self) -> Vec<Arc<Known>> {
        let games = self.games.read().unwrap_or_else(PoisonError::into_inner);
        games
            .values()
            .filter(|known| self.follows(&known.terms))
            .cloned()
            .collect()
    }

    /// Take in the lines that arrived and note which games they touch.
    fn learn(&self, work: &mut Work) -> Result<()> {
        loop {
            let (row, fresh) = self.store.since(work.row, 1_000)?;
            if fresh.is_empty() {
                break;
            }
            let followed = self.followed();
            for entry in &fresh {
                self.touch(work, entry, &followed)?;
            }
            // Only now, so that a turn that fails half way looks at the same lines again.
            work.row = row;
        }
        let spares = self.store.spare_count();
        if std::mem::replace(&mut work.spares, spares) != spares {
            let seeks = work
                .extra
                .iter()
                .filter(|(_, extra)| !extra.names.is_empty());
            let seeks: Vec<Ref> = seeks.map(|(id, _)| *id).collect();
            work.stale.extend(seeks);
        }
        let here: Vec<Ref> = work
            .lacking
            .iter()
            .filter(|id| self.has_what_it_lacked(id, work.extra.get(id)))
            .copied()
            .collect();
        for id in here {
            work.lacking.remove(&id);
            work.stale.insert(id);
        }
        Ok(())
    }

    fn touch(&self, work: &mut Work, entry: &Arc<Entry>, followed: &[Arc<Known>]) -> Result<()> {
        self.note_swap(entry);
        if entry.kind == "challenge" {
            self.note_question(entry)?;
        }
        self.second.note(entry, self.me());
        if entry.kind == bind::KIND {
            // What was not believed until now may be covered by it.
            if self.second.strict() {
                work.stale
                    .extend(followed.iter().map(|known| known.terms.id));
                lock(&self.books).recount();
            }
            return Ok(());
        }
        if entry.kind == "game" {
            if let Ok(terms) = terms::read(entry) {
                work.stale.insert(terms.id);
                if self.follows(&terms) {
                    self.meet(&terms)?;
                }
                self.put(Known {
                    terms,
                    announced: entry.at,
                    view: None,
                });
            }
            return Ok(());
        }
        let named = entry
            .body
            .get("game")
            .and_then(Json::as_str)
            .and_then(|text| Ref::parse(text).ok());
        if let Some(id) = named {
            work.stale.insert(id);
        }
        for known in followed {
            let terms = &known.terms;
            // A vouch counts only between people with a line in the game. Everything else names the game it is about.
            let takes_part = || {
                let view = known.view.as_ref();
                view.is_some_and(|view| view.facts.lines.values().any(|mark| mark.by == entry.feed))
            };
            if (entry.kind == "vouch" && takes_part())
                || (entry.kind == "settle" && terms.honors.contains(&entry.feed))
            {
                work.stale.insert(terms.id);
            }
        }
        Ok(())
    }

    /// Whether bytes arrived that a page needs, or copies of missing lines. Other lines name their game, so they make it
    /// stale by themselves.
    fn has_what_it_lacked(&self, id: &Ref, extra: Option<&Extra>) -> bool {
        let Some(view) = self.game(id).and_then(|known| known.view.clone()) else {
            return true;
        };
        let needed = view.game.needs.iter().filter_map(|need| match need {
            Need::Bytes(name) => Some(*name),
            Need::Line(_) => None,
        });
        let waiting = view.game.rounds.iter().flat_map(|round| &round.waiting_for);
        let arrived = |name: Ref| self.store.has_blob(&name).unwrap_or(false);
        needed
            .chain(waiting.filter_map(|line| answer_of(&view.facts, line)))
            .chain(extra.iter().flat_map(|extra| extra.waiting.iter().copied()))
            .any(arrived)
    }

    /// A game read again from its lines, if something about it changed.
    fn view(&self, work: &mut Work, terms: &Terms) -> Result<Arc<View>> {
        let known = self.game(&terms.id);
        if !work.stale.remove(&terms.id) {
            if let Some(view) = known.as_ref().and_then(|known| known.view.clone()) {
                return Ok(view);
            }
        }
        let mut lines = self.store.of_game(terms)?;
        if let Some(extra) = work.extra.get(&terms.id) {
            lines.extend(extra.lines.values().cloned());
            if !extra.names.is_empty() {
                let spares = self.store.spares().into_iter();
                lines.extend(
                    spares
                        .filter(|(name, _)| extra.names.contains(name))
                        .map(|(_, line)| line),
                );
            }
        }
        // For an owner who is strict the store only keeps two stories if both are covered.
        let split = self.store.forked()?.into_iter().collect();
        let believed = lines
            .iter()
            .map(AsRef::as_ref)
            .filter(|line| self.second.believes(&self.store, line));
        let facts = gather(terms.clone(), believed, &split);
        let slice = Slice::new(self, work.left);
        let (game, partly) = slice.read(|world| replay(&facts, world));
        work.left = slice.left();
        if partly {
            work.unread.insert(terms.id);
        } else {
            work.unread.remove(&terms.id);
        }
        if !game.needs.is_empty()
            || game
                .rounds
                .iter()
                .any(|round| !round.waiting_for.is_empty())
        {
            work.lacking.insert(terms.id);
        }
        if self.acts() {
            self.meet_players(work, &facts)?;
            self.hold(terms, &game)?;
        }
        let view = Arc::new(View {
            facts,
            game,
            partly,
        });
        let announced = known.as_ref().map_or(0, |known| known.announced);
        if !partly && self.acts() {
            self.events.compare(self, &view)?; // a program that only looks must not take the news away
        }
        self.put(Known {
            terms: terms.clone(),
            announced,
            view: Some(view.clone()),
        });
        work.next.remove(&terms.id);
        Ok(view)
    }

    /// Players whose requests a stamper has seen leave the strangers' share of the disk.
    fn meet_players(&self, work: &mut Work, facts: &Facts) -> Result<()> {
        let players: Vec<Key> = facts
            .stamps
            .keys()
            .filter_map(|line| facts.lines.get(line))
            .map(|mark| mark.by)
            .filter(|who| work.known_players.insert(*who))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if players.is_empty() {
            return Ok(());
        }
        let why = if self.only_looked(&facts.terms) {
            GUEST
        } else {
            "player"
        };
        self.store.know(&players, why, self.now())
    }

    /// Remember whether something in a game belongs to the owner.
    fn hold(&self, terms: &Terms, game: &Game) -> Result<()> {
        let me = self.me();
        let open = |round: &popperpad_commons::replay::Round| {
            round.settle.is_none()
                && match &round.first {
                    First::Deal(page) => page.dealt.iter().any(|(who, _)| *who == me),
                    First::Lock(page) => page.seals.iter().any(|(who, _)| *who == me),
                }
        };
        let mine = game.owed.contains_key(&me) || (!game.halted && game.rounds.iter().any(open));
        if terms.host == me || self.part(&terms.id).unwrap_or_default().mine == mine {
            return Ok(());
        }
        self.edit_part(&terms.id, |part| part.mine = mine)
    }

    /// Look for lines that the pages of a game rest on and that were not read with it: on the disk, in the copies that
    /// its host passed on, and with others. Nobody can make a game unreadable by filling the space of its people. True
    /// if something was found, so that the game has to be read again.
    fn seek(&self, work: &mut Work, view: &View) -> Result<bool> {
        let (facts, id) = (&view.facts, view.facts.terms.id);
        let needs = view.game.needs.iter();
        let mut wanted: BTreeSet<Ref> = needs
            .filter_map(|need| match need {
                Need::Line(line) => Some(*line),
                Need::Bytes(_) => None,
            })
            .collect();
        if wanted.is_empty() {
            return Ok(false);
        }
        // The pages of the round that cannot be read, and what comes after it.
        let from = view.game.rounds.len().saturating_sub(2) as u64;
        for ((_, n), said) in &facts.host {
            let page = (*n >= from).then(|| self.blob(&said.what)).flatten();
            let page = page.and_then(|raw| page::read(&raw, &said.what).ok());
            wanted.extend(page.iter().flat_map(lines_named).map(|(_, line)| line));
        }
        wanted.retain(|line| {
            !facts.lines.contains_key(line)
                && !facts.vouched.contains_key(line)
                && !facts.outside.contains_key(line)
        });
        // Games that the owner only looks at have a part of their own, so they take no room from the others.
        let looks = |id: &Ref| {
            self.game(id)
                .is_none_or(|known| self.only_looked(&known.terms))
        };
        let looked = looks(&id);
        let alike = work.extra.iter().filter(|(id, _)| looks(id) == looked);
        let copied: usize = alike.map(|(_, extra)| extra.bytes).sum();
        let most = if looked {
            MOST_LOOKED_AT * COPIES_OF_ONE
        } else {
            MOST_COPIES
        };
        let extra = work.extra.entry(id).or_default();
        let before = (extra.lines.len(), extra.names.len());
        for name in &wanted {
            if let Some(line) = self.store.entry(name)? {
                extra.lines.insert(*name, line);
            }
        }
        // A line that comes alone or in a copy is not covered by a second signature, so nobody who asks for that wants it.
        if self.second.strict() {
            return Ok(extra.lines.len() > before.0);
        }
        self.read_copies(extra, facts, most.saturating_sub(copied))?;
        let most = if looked { MOST_LOOKED } else { MOST_SOUGHT };
        let lines = &extra.lines;
        extra.names.retain(|name| !lines.contains_key(name));
        let missing = wanted.into_iter().filter(|name| !lines.contains_key(name));
        let room = most.saturating_sub(extra.names.len());
        extra.names.extend(missing.take(room));
        let found = extra.lines.len() > before.0;
        if found || extra.names.len() != before.1 {
            self.seek_all(work);
        }
        Ok(found)
    }

    /// Tell the store which lines to ask others for.
    fn seek_all(&self, work: &Work) {
        let seen = |id: &Ref| match self.game(id) {
            Some(known) if !self.only_looked(&known.terms) => None,
            _ => Some(self.part(id).unwrap_or_default().seen),
        };
        let lacks = work
            .extra
            .iter()
            .filter(|(_, extra)| !extra.names.is_empty());
        let chosen = who_seeks(lacks.map(|(id, _)| (*id, seen(id))).collect());
        let names = chosen
            .into_iter()
            .map(|id| (id, work.extra[&id].names.clone()));
        self.store.seek(names.collect());
    }

    /// Read what the host passed on. Every line in it has the signature of its author, so it says what it says whoever
    /// brings it. Each file is read once.
    fn read_copies(&self, extra: &mut Extra, facts: &Facts, room: usize) -> Result<()> {
        let id = facts.terms.id;
        let copies = self.store.of_kind_in(COPIES, &id)?;
        let named = copies.iter().filter(|line| line.feed == facts.terms.host);
        let named = named.filter_map(|line| reference(line.body.get("copies")?).ok());
        let names: BTreeSet<Ref> = named.filter(|name| !extra.files.contains(name)).collect();
        extra.waiting.clear();
        let about = Json::from(id);
        let most = extra.bytes + room;
        for name in names {
            let Some(raw) = self.blob(&name) else {
                extra.waiting.insert(name);
                continue;
            };
            if extra.bytes + raw.len() > COPIES_OF_ONE.min(most) {
                break;
            }
            extra.files.insert(name);
            extra.bytes += raw.len();
            for line in popperpad_net::wire::lines(&raw) {
                let Ok(line) = popperpad_commons::entry::read(line) else {
                    continue;
                };
                let outside = ["vouch", "settle", "game"].contains(&line.kind.as_str());
                if outside || line.body.get("game") == Some(&about) {
                    extra.lines.insert(line.id, Arc::new(line));
                }
            }
        }
        Ok(())
    }

    /// As a host, pass on the lines that my pages rest on whose authors contradict themselves. Somebody who fills other
    /// people's space with contradictions could otherwise keep them from reading the game.
    fn copy_split(&self, work: &mut Work, view: &View) -> Result<()> {
        let facts = &view.facts;
        let split: BTreeSet<Key> = self.store.forked()?.into_iter().collect();
        if split.is_empty() {
            return Ok(());
        }
        let id = facts.terms.id;
        let passed = match work.passed_on.entry(id) {
            Place::Occupied(passed) => passed.into_mut(),
            Place::Vacant(place) => place.insert(self.passed_on(&id)?),
        };
        let mut wanted: BTreeSet<Ref> = BTreeSet::new();
        let mut quoted: BTreeMap<Key, u64> = BTreeMap::new();
        for round in &view.game.rounds {
            let settle = round.settle.as_ref();
            let last = settle.map_or(&round.first.basis().upto, Settle::upto);
            for (who, (seq, _)) in last.iter().filter(|(who, _)| split.contains(who)) {
                let quoted = quoted.entry(*who).or_insert(0);
                *quoted = (*quoted).max(*seq);
            }
            let pages = [Some(round.first.json()), settle.map(Settle::json)];
            for (who, line) in pages.iter().flatten().flat_map(lines_named) {
                if passed.lines.contains(&line) {
                    continue;
                }
                let who = match who {
                    Some(who) => Some(who),
                    None => self.store.entry(&line)?.map(|line| line.feed),
                };
                if who.is_some_and(|who| split.contains(&who)) {
                    wanted.insert(line);
                }
            }
        }
        // And whatever such a witness wrote about this game up to the line that a page names, from where the two stories
        // part. Without it nobody could work out what had arrived.
        for (who, last) in quoted {
            let Some(from) = self.store.head(&who)?.and_then(|head| head.split) else {
                continue;
            };
            let theirs = facts.lines.values().filter(|mark| mark.by == who);
            let theirs = theirs.filter(|mark| (from..=last).contains(&mark.seq));
            wanted.extend(theirs.map(|mark| mark.id));
        }
        let mut raws = Vec::new();
        for line in wanted {
            if passed.lines.contains(&line) {
                continue;
            }
            let Some(entry) = self.store.line(&line)? else {
                continue;
            };
            if raws.len() + entry.raw.len() + 1 > MOST_COPIED {
                break; // the rest goes into the next one
            }
            raws.extend_from_slice(&entry.raw);
            passed.lines.insert(line);
        }
        if raws.is_empty() || !passed.has_room(raws.len()) {
            return Ok(());
        }
        passed.bytes += raws.len();
        let body = object! {"game" => id, "copies" => Ref::of(&raws)};
        let said = self.say("copies", body, &[raws], &[]);
        if said.is_err() {
            work.passed_on.remove(&id); // it was not passed on after all
        }
        said.map(|_| ())
    }

    /// What this host has passed on for a game so far, from its own diary.
    fn passed_on(&self, game: &Ref) -> Result<PassedOn> {
        let me = self.me();
        let mut out = PassedOn::default();
        let copies = self.store.of_kind_in(COPIES, game)?;
        for line in copies.iter().filter(|line| line.feed == me) {
            let name = line.body.get("copies").map(reference).transpose()?;
            let Some(raw) = name.and_then(|name| self.blob(&name)) else {
                continue;
            };
            out.bytes += raw.len();
            for line in popperpad_net::wire::lines(&raw) {
                let line = popperpad_commons::entry::read(line);
                out.lines.extend(line.map(|line| line.id));
            }
        }
        Ok(out)
    }

    fn run(&self, work: &mut Work, terms: &Terms) -> Result<()> {
        let (mut last, mut looks) = (String::new(), 0);
        work.left = SLICE;
        if work.unread.contains(&terms.id) {
            work.stale.insert(terms.id);
        }
        for _ in 0..MOST_STEPS {
            let now = self.now();
            if !work.stale.contains(&terms.id)
                && work.next.get(&terms.id).is_some_and(|next| now < *next)
            {
                return Ok(());
            }
            let view = self.view(work, terms)?;
            let moves = if self.acts() && self.steady(now) {
                self.due(work, &view, now)
            } else {
                Vec::new()
            };
            if moves.is_empty() {
                if self.acts() {
                    let found = self.seek(work, &view)?;
                    if found {
                        work.stale.insert(terms.id);
                        looks += 1;
                        if looks < MOST_LOOKS {
                            continue;
                        }
                    }
                    if terms.host == self.me() && self.steady(now) {
                        self.copy_split(work, &view)?;
                    }
                }
                let host = terms.host == self.me();
                let sleepy = !self.steady(now) || (host && !self.awake(now));
                let next = if sleepy {
                    now + 1
                } else {
                    self.next_moment(terms, now)
                };
                work.next.insert(terms.id, next);
                return Ok(());
            }
            last = moves
                .iter()
                .map(|(step, ..)| format!("{} {:?}", step.kind, step.body))
                .collect::<Vec<_>>()
                .join("; ");
            for (step, blobs, private) in moves {
                let private: Vec<_> = private
                    .iter()
                    .map(|(kind, name, value)| (*kind, name.as_str(), value.clone()))
                    .collect();
                self.say(step.kind, step.body, &blobs, &private)?;
            }
            self.learn(work)?;
        }
        bad(format!("{} did not come to rest: {last}", terms.id))
    }

    /// The next time at which something can become due without a new line.
    fn next_moment(&self, terms: &Terms, now: u64) -> u64 {
        let current = plan_round(terms, now);
        let mut next = u64::MAX;
        let slice = (terms.clock.work / PARTS).max(1);
        for n in current.saturating_sub(2)..(current + 2).min(terms.clock.rounds) {
            let span = window(terms, n);
            let patience = PATIENCE.min(terms.clock.ask);
            let moments = [
                span.asks_from,
                span.start,
                seal_from(terms, n),
                now - now % slice + slice,
                span.close,
                span.close + patience,
                span.shown,
                span.drop,
                span.due,
                span.due + PATIENCE,
            ];
            next = moments
                .into_iter()
                .filter(|at| *at > now)
                .fold(next, u64::min);
        }
        next
    }

    // --- what is due --------------------------------------------------------------------------------------------

    fn due(&self, work: &mut Work, view: &View, now: u64) -> Vec<Due> {
        let (facts, me) = (&view.facts, self.me());
        let terms = &facts.terms;
        let mut out: Vec<Due> = Vec::new();
        let mut plain = |step: Move| out.push((step, Vec::new(), Vec::new()));
        if self.speaks(terms) {
            let secret = self.store.me().private(&format!("draw {}", terms.id));
            moves::pledge(facts, me, &secret, now)
                .into_iter()
                .for_each(&mut plain);
            moves::stamps(facts, &view.game, me, now, self)
                .into_iter()
                .for_each(&mut plain);
            moves::drops(facts, &view.game, me, &secret, now)
                .into_iter()
                .for_each(&mut plain);
            moves::check_in(facts, &view.game, me, now)
                .into_iter()
                .for_each(&mut plain);
        }
        if self.joined(&terms.id) {
            plan::ask(facts, &view.game, me, self.shards(&terms.id), now)
                .into_iter()
                .for_each(&mut plain);
        }
        if !out.is_empty() {
            return out; // these change what a host's page is based on, so read again first
        }
        out.extend(self.sealed(view, now));
        if terms.host == me && self.awake(now) {
            out.extend(self.host_page(work, view, now));
        }
        out
    }

    fn host_page(&self, work: &mut Work, view: &View, now: u64) -> Option<Due> {
        let facts = &view.facts;
        let invited = moves::invitations(facts, &view.game.history);
        let settlements = self.settlements(&facts.terms);
        let desk = HostDesk {
            now,
            invited: &invited,
            settlements: &settlements,
            patience: PATIENCE,
        };
        // A host must not write "missing" about an answer that it only has not checked yet, so it waits.
        let slice = Slice::new(self, work.left);
        let page = moves::host_move(facts, &view.game, &desk, &slice);
        work.left = slice.left();
        if slice.unfinished() {
            work.unread.insert(facts.terms.id);
            return None;
        }
        let mut page = page?;
        let blobs = page.page.take().into_iter().collect();
        Some((page, blobs, Vec::new()))
    }

    /// Settled work at other hosts that these terms count toward a seat.
    fn settlements(&self, terms: &Terms) -> Settlements {
        let mut out = Settlements::new();
        for known in self
            .games()
            .iter()
            .filter(|known| terms.honors.contains(&known.terms.host))
        {
            let Some(view) = known.view.as_ref().filter(|view| !view.game.halted) else {
                continue;
            };
            for round in &view.game.rounds {
                let (Some(Settle::Paid(page)), Some(line)) =
                    (&round.settle, view.facts.host.get(&(Step::Settle, round.n)))
                else {
                    continue;
                };
                for who in page
                    .results
                    .iter()
                    .filter(|row| row.3 > 0)
                    .map(|row| row.0)
                    .collect::<BTreeSet<_>>()
                {
                    out.entry(who).or_default().push(line.mark.id);
                }
            }
        }
        out
    }

    /// Whether the owner has done enough checked work in the frontiers that these terms count toward a seat.
    pub(crate) fn earned_elsewhere(&self, terms: &Terms) -> bool {
        let me = self.me();
        let mut rows = Vec::new();
        for known in self.games() {
            let counts = known.terms.dealt() && terms.honors.contains(&known.terms.host);
            let Some(view) = known
                .view
                .as_ref()
                .filter(|view| counts && !view.game.halted)
            else {
                continue;
            };
            // The host has to show each round of work by itself, so that is how it is counted.
            for round in &view.game.rounds {
                let Some(Settle::Paid(page)) = &round.settle else {
                    continue;
                };
                let mine = page.results.iter().filter(|(who, ..)| *who == me);
                let units: u64 = mine.map(|row| row.3).sum();
                rows.push((
                    part_of_seat(units, known.terms.bar),
                    (known.terms.id, round.n),
                ));
            }
        }
        seat_from(0, rows).is_some()
    }

    /// Seal the best answer as soon as there is one, seal again when it got better, and open it when that is safe.
    ///
    /// The first seal goes out at once, because this computer may be switched off before the round closes. After that
    /// a better answer waits for the next tenth of the round, so that a search that improves every second does not
    /// fill everybody's disk.
    fn sealed(&self, view: &View, now: u64) -> Option<Due> {
        let (facts, me) = (&view.facts, self.me());
        let terms = &facts.terms;
        let salt = |round: u64, answer: &Ref| {
            self.store
                .me()
                .private(&format!("salt {} {round} {answer}", terms.id))
        };
        let answer_of = |seal: &Seal| {
            self.store
                .private("sealed", &seal.commit.to_string())
                .ok()
                .flatten()
        };
        let kept = |line: &Ref| {
            let seal = facts.sealed.get(line)?.what;
            let answer = Ref::of(&answer_of(&seal)?);
            Some((answer, salt(seal.round, &answer)))
        };
        if let Some(step) = plan::opening(facts, &view.game, me, now, kept) {
            let mine = facts.sealed.values().filter(|said| said.mark.by == me);
            let blobs = mine
                .filter_map(|said| answer_of(&said.what))
                .filter(|raw| names(&step, raw))
                .take(1)
                .collect();
            return Some((step, blobs, Vec::new()));
        }
        let round = plan::sealing(facts, &view.game, me, now)?;
        let best = self
            .best(&terms.id)
            .filter(|best| best.score > self.record(view))?;
        let raw = write_answer(&best.answer).ok()?;
        let answer = Ref::of(&raw);
        let step = plan::seal(facts, me, round, &answer, &salt(round, &answer));
        let commit = step.body.get("commit")?.as_str()?.to_owned();
        let mine = facts
            .sealed
            .values()
            .filter(|said| said.mark.by == me && said.what.round == round);
        let (mut count, mut last) = (0, 0);
        for said in mine {
            if said.what.commit.to_string() == commit {
                return None; // this very answer is sealed already
            }
            (count, last) = (count + 1, last.max(said.mark.at));
        }
        let span = window(terms, round);
        let soon = now >= seal_from(terms, round) || best.by_hand;
        if count > 0 && !soon && now < last + (span.close - span.start) / PARTS {
            return None;
        }
        // The rules take a limited number of seals from everybody. The last one is kept for the best answer of all.
        if count + 1 >= moves::MOST_TRIES && now < seal_from(terms, round) {
            return None;
        }
        Some((step, Vec::new(), vec![("sealed", commit, raw)]))
    }

    /// The score an answer has to beat. A program in a level field only has to be there.
    #[must_use]
    pub fn record(&self, view: &View) -> u64 {
        match view.facts.terms.reward {
            Reward::Sealed(prices) if !view.facts.terms.drawn() => {
                view.game.history.record.unwrap_or(prices.start)
            }
            _ => 0,
        }
    }
}

/// The right to write for the person of this folder. `None` if another program has it.
/// Whether a program that acts for this folder is running.
pub fn is_open(folder: &Path) -> Result<bool> {
    Ok(claim(folder)?.is_none())
}

fn claim(folder: &Path) -> Result<Option<File>> {
    let failed =
        |error: std::io::Error| Error::new("OSError", format!("the folder of PopperPad: {error}"));
    let file = File::options()
        .create(true)
        .append(true)
        .open(folder.join("engine.lock"))
        .map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(failed(error)),
    }
}

/// Work that ends in an error instead of ending the engine, should some stranger's line make it fail in a way nobody
/// thought of.
fn caught(work: impl FnOnce() -> Result<()>) -> Result<()> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| bad("something went wrong inside PopperPad, and it goes on without it"))
}

fn read_parts(text: &str) -> BTreeMap<Ref, Part> {
    let saved = loads(text).ok();
    let rows = saved
        .as_ref()
        .and_then(Json::as_object)
        .into_iter()
        .flatten();
    rows.filter_map(|(id, part)| {
        let part = Part {
            shards: part.get("shards")?.as_u64()?,
            watch: part.get("watch")?.as_bool()?,
            seen: part.get("seen")?.as_u64()?,
            until: part.get("until")?.as_u64()?,
            mine: part.get("mine").and_then(Json::as_bool).unwrap_or(false),
        };
        Some((Ref::parse(id).ok()?, part))
    })
    .collect()
}

/// A move, the bytes it names, and the secrets behind it.
type Due = (Move, Vec<Vec<u8>>, Vec<(&'static str, String, Vec<u8>)>);

fn names(step: &Move, raw: &[u8]) -> bool {
    step.body.get("answer").and_then(Json::as_str) == Some(Ref::of(raw).to_string().as_str())
}

/// For which games lines are sought, if each comes with the time at which the owner last looked at it, or `None` if they
/// do more than that. The store has room for the lines of eight games at least. Games that are only looked at get two of
/// these places, so they never take the room of the others.
fn who_seeks(mut games: Vec<(Ref, Option<u64>)>) -> Vec<Ref> {
    games.sort_by_key(|(_, seen)| Reverse(*seen));
    let mine = games.iter().filter(|(_, seen)| seen.is_none());
    let looks = games.iter().filter(|(_, seen)| seen.is_some());
    let chosen = mine.chain(looks.take(MOST_LOOKED_AT));
    chosen.map(|(id, _)| *id).collect()
}

fn plan_round(terms: &Terms, now: u64) -> u64 {
    popperpad_commons::rounds::round_at(terms, now).unwrap_or(if now < terms.clock.opens {
        0
    } else {
        terms.clock.rounds
    })
}

/// From here on the best answer is sealed whatever it is. The last tenth of the working time is kept for the way to the
/// witnesses, but never more than ten minutes.
#[must_use]
pub fn seal_from(terms: &Terms, n: u64) -> u64 {
    let span = window(terms, n);
    span.close - (terms.clock.work / 10).clamp(1, 600).min(terms.clock.work)
}

/// The best opened answer so far: (who, score, name of the answer).
#[must_use]
pub fn best_answer(view: &View) -> Option<(Key, u64, Ref)> {
    let scored = view
        .game
        .rounds
        .iter()
        .filter_map(|round| match &round.settle {
            Some(Settle::Scored(page)) => Some(page),
            _ => None,
        });
    let best = scored
        .flat_map(|page| &page.scores)
        .max_by(|a, b| a.2.cmp(&b.2).then(b.3.cmp(&a.3)))?;
    Some((best.0, best.2, answer_of(&view.facts, &best.3)?))
}

/// The name of the answer that a line hands in or opens.
#[must_use]
pub fn answer_of(facts: &Facts, line: &Ref) -> Option<Ref> {
    let results = facts.results.values().flat_map(BTreeMap::values).flatten();
    let opened = facts.opened.values().flat_map(BTreeMap::values).flatten();
    let found = results
        .filter(|said| said.mark.id == *line)
        .map(|said| said.what)
        .next();
    found.or_else(|| {
        opened
            .filter(|said| said.mark.id == *line)
            .map(|said| said.what.answer)
            .next()
    })
}

/// The shards of one person in a round that is not settled.
#[must_use]
pub fn dealt_to(view: &View, who: Key) -> BTreeSet<u64> {
    let open = view
        .game
        .rounds
        .iter()
        .filter(|round| round.settle.is_none());
    open.filter_map(|round| match &round.first {
        First::Deal(page) => Some(page),
        First::Lock(_) => None,
    })
    .flat_map(|page| &page.dealt)
    .filter(|(key, _)| *key == who)
    .flat_map(|(_, shards)| shards.iter().copied())
    .collect()
}

impl Engine {
    /// How many lines this computer has written since it started. The exchange looks at it to send news at once.
    #[must_use]
    pub fn said(&self) -> u64 {
        self.said.load(Ordering::SeqCst)
    }

    /// The score at which nothing is left to win.
    #[must_use]
    pub fn goal(&self, terms: &Terms) -> u64 {
        match terms.reward {
            Reward::Sealed(prices) => prices.target,
            Reward::Dealt { .. } => 0,
        }
    }

    /// Whether somebody was reached lately.
    #[must_use]
    pub fn online(&self) -> bool {
        let last = self
            .store
            .setting("last-sync")
            .ok()
            .flatten()
            .and_then(|text| text.parse::<u64>().ok());
        last.is_some_and(|last| self.now() <= last + RECENT)
    }

    /// Read a game body the way every other computer will, without writing anything.
    pub fn rehearse(&self, body: &Json) -> Result<Terms> {
        let draft = Draft {
            keys: self.store.me().keys,
            seq: 0,
            prev: None,
            at: self.now(),
            kind: "game",
            body: body.clone(),
        };
        terms::read(&popperpad_commons::entry::write(draft, |message| {
            self.store.me().sign(message)
        })?)
    }

    /// Read any line the way every other computer will, without writing anything.
    pub fn read_back(&self, kind: &str, body: &Json) -> Result<()> {
        let draft = Draft {
            keys: self.store.me().keys,
            seq: 0,
            prev: None,
            at: self.now(),
            kind,
            body: body.clone(),
        };
        let line = popperpad_commons::entry::write(draft, |message| self.store.me().sign(message))?;
        crate::barter::valid(&line)
    }

    /// Something failed that will be tried again. The owner sees it once, not once a second.
    pub fn trouble(&self, error: &Error) {
        let mut last = lock(&self.last_trouble);
        if last.as_ref() != Some(&error.message) {
            eprintln!("popperpad: {error}");
            *last = Some(error.message.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A witness who fills their diary makes a host pass on only as much as others read.
    #[test]
    fn a_host_passes_on_no_more_than_others_read() {
        let mut passed = PassedOn::default();
        let mut lines = 0;
        while passed.has_room(MOST_COPIED) {
            passed.bytes += MOST_COPIED;
            lines += 1;
        }
        assert_eq!(lines, COPIES_OF_ONE / MOST_COPIED);
        assert!(passed.bytes <= COPIES_OF_ONE);
    }

    /// A stranger can announce any number of games. Looking at many of them leaves the owner's own games their room.
    #[test]
    fn games_that_are_only_looked_at_take_two_places() {
        let game = |n: u8| Ref([n; 32]);
        let looked = (0..20).map(|n| (game(n), Some(100 + u64::from(n))));
        let mine = (30..35).map(|n| (game(n), None));
        let chosen = who_seeks(looked.clone().chain(mine).collect());
        let chosen: BTreeSet<Ref> = chosen.into_iter().collect();
        let wanted: Vec<Ref> = [18, 19].into_iter().chain(30..35).map(game).collect();
        assert_eq!(chosen, wanted.into_iter().collect());
        assert_eq!(who_seeks(looked.collect()), [game(19), game(18)]);
    }
}
