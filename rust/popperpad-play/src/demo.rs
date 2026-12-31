//! A practice pond: a few made-up birds on this computer that play by the real rules, so that a new owner sees how a
//! living pond looks. Every bird is a full PopperPad with its own key and folder, and the work they do is real. Only
//! the clock runs faster, and nothing leaves this computer.

use crate::node::{Node, Pace};
use popperpad_commons::name::Key;
use popperpad_commons::{object, Json, Result};
use popperpad_kernels::templates;
use popperpad_net::{open_home, Store};
use std::path::Path;

/// A round of an hour takes a minute and a half.
const SPEED: u32 = 40;
/// Seconds of the pond between the lock and the opening of a game with sealed answers. When a program is drawn for them,
/// the lock has half of this to reach the witnesses: three real seconds, also on a busy computer.
const HEARD: u64 = 240;
const WITNESSES: [&str; 3] = ["witness-1", "witness-2", "witness-3"];
const HELPERS: [&str; 3] = ["helper-1", "helper-2", "helper-3"];

pub struct Pond {
    /// The owner's own practice computer. Its page is the one to open.
    pub mine: Node,
    others: Vec<Node>,
}

impl Pond {
    pub fn open(home: &Path) -> Result<Self> {
        // The last visit ran ahead of the real time, and nobody can write lines that are older than their last.
        let latest = open_home(&home.join("host"))?
            .heads()?
            .iter()
            .map(|head| head.at)
            .max()
            .unwrap_or(0);
        let pace = Pace::fast(SPEED, latest + 1);
        let host = Node::start(
            &home.join("host"),
            pace.clone(),
            Some(([127, 0, 0, 1], 0).into()),
        )?;
        let address = format!(
            "http://{}",
            host.address().expect("the host was started as a relay")
        );
        let mut others = vec![host];
        for name in WITNESSES.iter().chain(&HELPERS) {
            others.push(Node::start(&home.join(name), pace.clone(), None)?);
        }
        let mine = Node::start(&home.join("mine"), pace, None)?;
        for node in others[1..].iter().chain([&mine]) {
            for old in node.engine.store.peers()? {
                node.engine.store.drop_peer(&old.address.to_string())?; // the host gets another port each time
            }
            node.engine
                .store
                .add_peer(&address, "hand", node.engine.now())?;
        }
        // The clock runs fast here, so quiet hours would come round every few minutes.
        mine.engine
            .crew
            .change(&mine.engine.store, |rules| rules.quiet = None)?;
        let pond = Self { mine, others };
        pond.meet()?;
        pond.play()?;
        Ok(pond)
    }

    /// Everybody in the pond knows the host.
    fn meet(&self) -> Result<()> {
        let host = &self.others[0];
        for node in self.others[1..].iter().chain([&self.mine]) {
            greet(&node.engine.store, &host.engine.me(), node.engine.now())?;
            greet(&host.engine.store, &node.engine.me(), host.engine.now())?;
        }
        Ok(())
    }

    fn play(&self) -> Result<()> {
        let host = &self.others[0].engine;
        let mut witnesses: Vec<Key> = self.others[1..=WITNESSES.len()]
            .iter()
            .map(|node| node.engine.me())
            .collect();
        witnesses.sort_unstable();
        let mut games = Vec::new();
        for template in templates::club_night() {
            let mut body = template.body_for(host.now(), &witnesses, &host.me())?;
            linger(&mut body);
            games.push(host.host(body)?.id);
        }
        for helper in &self.others[1 + WITNESSES.len()..] {
            helper.engine.crew.change(&helper.engine.store, |rules| {
                (rules.on, rules.unwatched, rules.quiet) = (true, true, None);
            })?;
            helper.engine.crew.page(true);
            for game in &games {
                helper.engine.join(game, 3)?;
            }
        }
        Ok(())
    }

    pub fn close(self) {
        self.mine.stop();
        self.others.into_iter().for_each(Node::stop);
    }
}

/// Give the witnesses of a game with sealed answers enough real time between the lock and the opening.
fn linger(body: &mut Json) {
    let sealed = body.get("play").and_then(Json::as_str) != Some("sweep");
    if let Json::Object(fields) = body {
        if let Some(Json::Object(clock)) = fields.get_mut("clock").filter(|_| sealed) {
            clock.insert("ask".to_owned(), HEARD.into());
        }
    }
}

fn greet(store: &Store, who: &Key, now: u64) -> Result<()> {
    if store
        .vouches(&store.me().id)?
        .iter()
        .any(|entry| entry.body.get("key") == Some(&(*who).into()))
    {
        return Ok(());
    }
    store.append("vouch", object! {"key" => *who}, now, &[], &[])?;
    store.know(&[*who], "contact", now)
}
