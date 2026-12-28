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
use popperpad_commons::moves::{self, Desk as HostDesk, Move};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::page;
use popperpad_commons::pages::{lines_named, First, Settle};
use popperpad_commons::replay::{replay, Game, Need, Settlements};
use popperpad_commons::rounds::{gather, window, Facts, Seal, Step, World};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{self, Reward, Terms};
use popperpad_commons::value::{bad, encode, reference};
use popperpad_commons::{object, plan, Entry, Error, Json, Result};
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_kernels::write_answer;
use popperpad_net::Store;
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
/// Lines that are sought for one game: as many as its two longest pages name. For few of them the page does not say who
/// wrote them, and those are looked for with everybody.
const MOST_SOUGHT: usize = 4_096;
const MOST_UNSIGNED: usize = 64;
/// Bytes of copies in one line.
const MOST_COPIED: usize = popperpad_commons::page::MAX_PAGE;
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
}

impl Part {
    const fn wanted(&self, now: u64) -> bool {
        self.shards > 0 || self.watch || now < self.until || now < self.seen.saturating_add(LOOKED)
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
    /// What the pages of each game name and is not here.
    sought: BTreeMap<Ref, Vec<(Option<Key>, Ref)>>,
    /// When the memory was last cleared of people whom the disk has forgotten.
    swept: u64,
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
        Ok(Self {
            store,
            clock,
            events,
            crew,
            games: RwLock::default(),
            parts: RwLock::new(parts),
            contacts: RwLock::default(),
            work: Mutex::default(),
            checks,
            second,
            books: Mutex::default(),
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
        let mut games = self.games.write().unwrap_or_else(PoisonError::into_inner);
        games.insert(known.terms.id, Arc::new(known));
        self.changes.fetch_add(1, Ordering::SeqCst);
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
        let text = {
            let mut parts = self.parts.write().unwrap_or_else(PoisonError::into_inner);
            let now = self.now();
            let part = parts.entry(*id).or_default();
            part.seen = now;
            edit(part);
            parts.retain(|_, part| part.wanted(now));
            let rows = parts.iter().map(|(id, part)| {
                (
                    id.to_string(),
                    object! {"shards" => part.shards, "watch" => part.watch, "seen" => part.seen, "until" => part.until},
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
        self.speaks(terms) || self.part(&terms.id).is_some_and(|part| part.wanted(now))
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
        part.shards == 0 && !part.watch && part.until == 0 && !self.speaks(terms)
    }

    /// Once an hour: forget the people of games that nobody follows any more, and drop from memory what the disk has
    /// dropped. Strangers can write without end, and none of it may stay for ever.
    fn sweep(&self, work: &mut Work, followed: &[Arc<Known>]) -> Result<()> {
        let now = self.now();
        if now < work.swept.saturating_add(SWEEP) && now >= work.swept {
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
    fn steady(&self, now: u64) -> bool {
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
        if self.acts() && self.second.due(self.now()) && self.store.bind(self.now())?.is_some() {
            self.said.fetch_add(1, Ordering::SeqCst);
            self.ring();
        }
        Ok(())
    }

    /// Believe only what the second signature covers, or trust the first one again.
    pub fn be_strict(&self, strict: bool) -> Result<()> {
        self.second.set(&self.store, strict)?;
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
            // What was due next was worked out by the other time.
            let mut work = lock(&self.work);
            work.next.clear();
            work.swept = 0;
        }
        let contacts = self.store.known(Some("contact"))?.into_iter().collect();
        *self
            .contacts
            .write()
            .unwrap_or_else(PoisonError::into_inner) = contacts;
        let mut done = Ok(());
        let mut keep = |result: Result<()>| {
            if done.is_ok() {
                done = result;
            }
        };
        let mut work = lock(&self.work);
        self.learn(&mut work)?;
        let followed = self.followed();
        if self.acts() {
            keep(self.sweep(&mut work, &followed));
        }
        work.unread
            .retain(|id| followed.iter().any(|known| known.terms.id == *id));
        let unseen = self.unseen.load(Ordering::SeqCst);
        for known in followed {
            // Checking the answers of a game that the owner only looked at can wait until they look again.
            let part = self.part(&known.terms.id).unwrap_or_default();
            let idle = part.shards == 0 && !part.watch && self.now() >= part.until;
            if unseen && idle && !self.speaks(&known.terms) {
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
        drop(work);
        if self.acts() {
            keep(caught(|| self.barter()));
            keep(caught(|| self.crew.turn(self)));
        }
        if unread {
            self.ring(); // go on at once
        }
        done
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
        let here: Vec<Ref> = work
            .lacking
            .iter()
            .filter(|id| self.has_what_it_lacked(id))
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

    /// Whether bytes arrived that a page needs. Missing lines name their game, so they make it stale by themselves.
    fn has_what_it_lacked(&self, id: &Ref) -> bool {
        let Some(view) = self.game(id).and_then(|known| known.view.clone()) else {
            return true;
        };
        let needed = view.game.needs.iter().filter_map(|need| match need {
            Need::Bytes(name) => Some(*name),
            Need::Line(_) | Need::Vouch(..) => None,
        });
        let waiting = view.game.rounds.iter().flat_map(|round| &round.waiting_for);
        let arrived = |name: Ref| self.store.has_blob(&name).unwrap_or(false);
        needed
            .chain(waiting.filter_map(|line| answer_of(&view.facts, line)))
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
        let lines = self.store.of_game(terms)?;
        let strict = self.second.strict();
        // Whoever broke the first signature can make anybody look as if they told two stories, so then it proves nothing.
        let split = match strict {
            true => BTreeSet::new(),
            false => self.store.forked()?.into_iter().collect(),
        };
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

    /// Lines that the pages of a game name and that are not here. They find room even if somebody has filled the space
    /// for their author, and hosts pass on copies of lines whose author contradicts themselves.
    fn seek(&self, work: &mut Work, view: &View) -> Result<()> {
        let (facts, id) = (&view.facts, view.facts.terms.id);
        let lacks = |need: &Need| matches!(need, Need::Line(_));
        let mut wanted = Vec::new();
        if view.game.needs.iter().any(lacks) {
            // The pages of the round that cannot be read, and what comes after it.
            let from = view.game.rounds.len().saturating_sub(2) as u64;
            for ((_, n), said) in &facts.host {
                let page = (*n >= from).then(|| self.blob(&said.what)).flatten();
                let page = page.and_then(|raw| page::read(&raw, &said.what).ok());
                wanted.extend(page.iter().flat_map(lines_named));
            }
            wanted.retain(|(_, line)| !facts.lines.contains_key(line));
            let mut unsigned = 0;
            wanted.retain(|(who, _)| {
                unsigned += usize::from(who.is_none());
                who.is_some() || unsigned <= MOST_UNSIGNED
            });
            wanted.truncate(MOST_SOUGHT);
        }
        let changed = if wanted.is_empty() {
            work.sought.remove(&id).is_some()
        } else {
            work.sought.insert(id, wanted.clone()).as_ref() != Some(&wanted)
        };
        if changed {
            self.store.seek(work.sought.values().flatten().copied());
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let copies = self.store.of_kind_in(COPIES, &id)?;
        for line in copies.iter().filter(|line| line.feed == facts.terms.host) {
            let name = line
                .body
                .get("copies")
                .and_then(|name| reference(name).ok());
            if let Some(raw) = name.and_then(|name| self.blob(&name)) {
                self.store
                    .take(popperpad_net::wire::lines(&raw), self.now())?;
            }
        }
        Ok(())
    }

    /// As a host, pass on the lines that my pages name whose authors contradict themselves. Somebody who fills other
    /// people's space with contradictions could otherwise keep them from reading the game.
    fn copy_split(&self, view: &View) -> Result<()> {
        let facts = &view.facts;
        let split: BTreeSet<Key> = self.store.forked()?.into_iter().collect();
        if split.is_empty() || !facts.lines.values().any(|mark| split.contains(&mark.by)) {
            return Ok(());
        }
        let slot = facts.terms.id.to_string();
        let before = self.store.private(COPIES, &slot)?.unwrap_or_default();
        let mut done: BTreeSet<Ref> = before.as_chunks().0.iter().map(|name| Ref(*name)).collect();
        let mut raws = Vec::new();
        for round in &view.game.rounds {
            let settle = round.settle.as_ref().map(Settle::json);
            for page in [Some(round.first.json()), settle].into_iter().flatten() {
                for (who, line) in lines_named(&page) {
                    if !who.is_some_and(|who| split.contains(&who)) || done.contains(&line) {
                        continue;
                    }
                    let Some(entry) = self.store.entry(&line)? else {
                        continue;
                    };
                    if raws.len() + entry.raw.len() + 1 > MOST_COPIED {
                        break; // the rest goes into the next one
                    }
                    raws.extend_from_slice(&entry.raw);
                    done.insert(line);
                }
            }
        }
        if raws.is_empty() {
            return Ok(());
        }
        let body = object! {"game" => facts.terms.id, "copies" => Ref::of(&raws)};
        let done: Vec<u8> = done.iter().flat_map(|line| line.0).collect();
        self.say("copies", body, &[raws], &[(COPIES, &slot, done)])?;
        Ok(())
    }

    fn run(&self, work: &mut Work, terms: &Terms) -> Result<()> {
        let mut last = String::new();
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
                    self.seek(work, &view)?;
                    if terms.host == self.me() && self.steady(now) {
                        self.copy_split(&view)?;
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
