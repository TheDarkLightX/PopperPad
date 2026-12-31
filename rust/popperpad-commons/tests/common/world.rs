//! A whole network in memory: people with feeds, one clock, shared bytes. None of the rules is imitated here.

use ed25519_dalek::{Signer, SigningKey};
use popperpad_commons::entry::{self, Draft, Entry};
use popperpad_commons::moves::{self, Desk, Move};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::replay::{replay, Game, Settlements};
use popperpad_commons::rounds::{self, gather, Facts, Invited, Step};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{self, Clock, Play, Terms};
use popperpad_commons::value::{bad, decode, encode, uint, Bounds, MAX_INT};
use popperpad_commons::{object, page, Json, Key, Keys, Ref, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Seconds a host in these tests waits for a silent witness.
pub const PATIENCE: u64 = 5;

pub struct Person {
    pub id: Key,
    keys: Keys,
    pub feed: Vec<Entry>,
    pub secret: Bytes,
    signer: SigningKey,
}

impl Person {
    fn new(name: &str) -> Self {
        let signer = SigningKey::from_bytes(&Sha256::digest(name).into());
        // Nobody holds the second private key of these people. The rules never ask for it.
        let keys = Keys {
            line: signer.verifying_key().to_bytes(),
            bind: Sha256::digest(format!("second {name}")).into(),
        };
        Self {
            id: keys.name(),
            keys,
            feed: Vec::new(),
            secret: Sha256::digest(format!("secret {name}")).into(),
            signer,
        }
    }

    pub fn last(&self) -> &Entry {
        self.feed.last().expect("somebody who said something")
    }

    fn say(&mut self, kind: &str, body: Json, at: u64) -> Ref {
        let last = self.feed.last();
        let draft = Draft {
            keys: self.keys,
            seq: self.feed.len() as u64,
            prev: last.map(|line| line.id),
            at,
            kind,
            body,
        };
        let line = entry::write(draft, |text| self.signer.sign(text).to_bytes()).expect("a line");
        assert!(
            entry::follows(last, &line),
            "the test ran the clock backwards"
        );
        assert_eq!(entry::read(&line.raw).expect("our own line"), line);
        self.feed.push(line);
        self.last().id
    }
}

/// How a test sets up a game.
#[derive(Debug, Clone)]
pub struct Setup {
    pub play: Play,
    pub reward: Json,
    pub clock: Clock,
    pub size: u64,
    pub count: u64,
    pub lobby: u64,
    pub bar: u64,
    pub honors: Vec<Key>,
    pub witnesses: Vec<&'static str>,
}

pub struct World {
    pub now: u64,
    pub people: BTreeMap<String, Person>,
    pub blobs: BTreeMap<Ref, Arc<[u8]>>,
    pub invited: Invited,
    pub settlements: Settlements,
    /// Lines of keys that are nobody here.
    pub crowd: Vec<Entry>,
    /// Keys that this reader knows to have told two stories.
    pub split: BTreeSet<Key>,
    /// Lines of witnesses, and the first one before them that this reader does not have.
    pub gaps: BTreeMap<Ref, Ref>,
}

/// A good answer names its own shard and how much of it holds. In sealed games it is simply a score.
impl rounds::World for World {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        self.blobs.get(name).cloned()
    }

    fn score(
        &self,
        _: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        _: Option<&Bytes>,
    ) -> Result<u64> {
        let bounds = Bounds {
            bytes: 1_000,
            depth: 2,
            nodes: 10,
        };
        let value = decode(answer, bounds)?;
        let own = value.get("shard").and_then(Json::as_u64) == shard;
        if !own || value.get("bad").is_some() {
            return bad("wrong answer");
        }
        uint(value.get("score").unwrap_or(&Json::Null), MAX_INT)
    }

    fn gap(&self, line: &Ref) -> Option<Ref> {
        self.gaps.get(line).copied()
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            now: 1_000,
            people: BTreeMap::new(),
            blobs: BTreeMap::new(),
            invited: Invited::new(),
            settlements: Settlements::new(),
            crowd: Vec::new(),
            split: BTreeSet::new(),
            gaps: BTreeMap::new(),
        }
    }

    pub fn person(&mut self, name: &str) -> &mut Person {
        self.people
            .entry(name.to_owned())
            .or_insert_with(|| Person::new(name))
    }

    pub fn id(&mut self, name: &str) -> Key {
        self.person(name).id
    }

    pub fn name_of(&self, id: &Key) -> String {
        let found = self.people.iter().find(|(_, person)| person.id == *id);
        found.map_or_else(|| id.to_string(), |(name, _)| name.clone())
    }

    pub fn say(&mut self, name: &str, kind: &str, body: Json) -> Ref {
        let now = self.now;
        self.person(name).say(kind, body, now)
    }

    pub fn note(&mut self, names: &[&str]) {
        for name in names {
            self.say(name, "note", object! {});
        }
    }

    /// The witnesses show that they are past the last deadline.
    pub fn check_in(&mut self, game: &Terms, names: &[&str]) {
        for name in names {
            let id = self.id(name);
            let facts = self.facts(game);
            if let Some(due) = moves::check_in(&facts, &replay(&facts, self), id, self.now) {
                self.publish(name, due);
            }
        }
    }

    pub fn publish(&mut self, name: &str, due: Move) -> Ref {
        if let Some(page) = due.page {
            self.put_bytes(page);
        }
        self.say(name, due.kind, due.body)
    }

    pub fn put_bytes(&mut self, raw: Vec<u8>) -> Ref {
        let name = Ref::of(&raw);
        self.blobs.insert(name, raw.into());
        name
    }

    pub fn put(&mut self, value: &Json) -> Ref {
        self.put_bytes(encode(value).expect("a value for a test"))
    }

    /// The body of the line that opens a game.
    pub fn body(&mut self, setup: &Setup) -> Json {
        let mut witnesses: Vec<Key> = setup.witnesses.iter().map(|name| self.id(name)).collect();
        witnesses.sort_unstable();
        let clock = setup.clock;
        object! {
            "title" => "A test game", "about" => "", "play" => setup.play.name(),
            "task" => object! {"family" => "toy", "params" => object! {}, "size" => setup.size, "count" => setup.count},
            "reward" => setup.reward.clone(),
            "clock" => object! {
                "opens" => clock.opens, "ask" => clock.ask, "work" => clock.work, "open" => clock.open,
                "rounds" => clock.rounds,
            },
            "witnesses" => witnesses,
            "seats" => object! {"lobby" => setup.lobby, "bar" => setup.bar, "honors" => setup.honors.clone()},
        }
    }

    pub fn open(&mut self, host: &str, setup: &Setup) -> Terms {
        let body = self.body(setup);
        self.say(host, "game", body);
        terms::read(self.person(host).last()).expect("a game")
    }

    pub fn lines(&self) -> impl Iterator<Item = &Entry> {
        let people = self.people.values().flat_map(|person| &person.feed);
        people.chain(&self.crowd)
    }

    pub fn facts(&self, game: &Terms) -> Facts {
        gather(game.clone(), self.lines(), &self.split)
    }

    pub fn read(&self, game: &Terms) -> Game {
        replay(&self.facts(game), self)
    }

    pub fn pledge(&mut self, game: &Terms, names: &[&str]) {
        for name in names {
            let (id, secret) = (self.id(name), self.person(name).secret);
            let due = moves::pledge(&self.facts(game), id, &secret, self.now);
            self.publish(name, due.expect("a pledge before the start"));
        }
    }

    pub fn stamp(&mut self, game: &Terms, names: &[&str]) {
        for name in names {
            let id = self.id(name);
            let facts = self.facts(game);
            for due in moves::stamps(&facts, &replay(&facts, self), id, self.now, self) {
                self.publish(name, due);
            }
        }
    }

    pub fn drop(&mut self, game: &Terms, names: &[&str]) {
        for name in names {
            let (id, secret) = (self.id(name), self.person(name).secret);
            let facts = self.facts(game);
            if let Some(due) = moves::drops(&facts, &replay(&facts, self), id, &secret, self.now) {
                self.publish(name, due);
            }
        }
    }

    /// Let the host do everything that is due now.
    pub fn host(&mut self, game: &Terms, name: &str) -> Vec<String> {
        let mut done = Vec::new();
        loop {
            let desk = Desk {
                now: self.now,
                invited: &self.invited,
                settlements: &self.settlements,
                patience: PATIENCE,
            };
            let facts = self.facts(game);
            let Some(due) = moves::host_move(&facts, &replay(&facts, self), &desk, self) else {
                return done;
            };
            done.push(format!(
                "{} {}",
                due.kind,
                due.body.get("round").and_then(Json::as_u64).unwrap()
            ));
            self.publish(name, due);
        }
    }

    /// A line of a key that is nobody. Its keys and its signature are wrong, which only the store looks at.
    pub fn stranger(&mut self, who: Key, seq: u64, kind: &str, body: Json) {
        let draft = Draft {
            keys: Keys {
                line: who.0,
                bind: who.0,
            },
            seq,
            prev: (seq > 0).then_some(Ref([0; 32])),
            at: self.now,
            kind,
            body,
        };
        let line = entry::write(draft, |_| [0; 64]).expect("a line");
        self.crowd.push(Entry { feed: who, ..line });
    }

    /// The bytes that a line names under `page`.
    pub fn page_of(&self, line: &Entry) -> Json {
        let name = Ref::parse(line.body.get("page").unwrap().as_str().unwrap()).unwrap();
        page::read(&self.blobs[&name], &name).unwrap()
    }

    pub fn first(&self, game: &Terms, n: u64) -> First {
        let facts = self.facts(game);
        let step = if game.dealt() { Step::Deal } else { Step::Lock };
        let name = facts.host[&(step, n)].what;
        First::read(&page::read(&self.blobs[&name], &name).unwrap()).unwrap()
    }

    pub fn settlement(&self, game: &Terms, n: u64) -> Settle {
        let name = self.facts(game).host[&(Step::Settle, n)].what;
        Settle::read(&page::read(&self.blobs[&name], &name).unwrap()).unwrap()
    }
}
