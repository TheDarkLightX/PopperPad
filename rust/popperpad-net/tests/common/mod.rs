//! Computers on this machine that talk over real sockets.
#![allow(dead_code)] // Not every test file uses all of it.

use popperpad_commons::entry::{self, Draft};
use popperpad_commons::name::Key;
use popperpad_commons::{Entry, Json};
use popperpad_net::relay::{Limits, Relay};
use popperpad_net::store::{open_home_with, Limits as Space};
use popperpad_net::sync::{Policy, Report, Sync};
use popperpad_net::{Me, Store};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

pub const NOW: u64 = 1_800_000_000;

pub struct Computer {
    pub folder: TempDir,
    pub store: Arc<Store>,
    pub sync: Sync,
}

impl Computer {
    pub fn new() -> Self {
        Self::with(Space::default())
    }

    pub fn with(space: Space) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let store = open_home_with(&folder.path().join("home"), space).expect("a new store");
        let store = Arc::new(store);
        let policy = Policy {
            patience: Duration::from_secs(8),
            ..Policy::default()
        };
        Self {
            folder,
            sync: Sync::with(store.clone(), policy),
            store,
        }
    }

    pub fn me(&self) -> Key {
        self.store.me().id
    }

    pub fn relay(&self) -> Relay {
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        Relay::start(self.store.clone(), any, Limits::default()).expect("a free port")
    }

    pub fn knows(&self, address: SocketAddr) {
        self.store
            .add_peer(&format!("http://{address}"), "hand", NOW)
            .expect("an address");
    }

    pub fn say(&self, kind: &str, body: Json) -> Arc<Entry> {
        self.store
            .append(kind, body, NOW, &[], &[])
            .expect("a line")
    }

    pub fn meet(&self) -> Report {
        self.meet_at(NOW)
    }

    pub fn meet_at(&self, now: u64) -> Report {
        self.sync.once(now).expect("a working computer")
    }

    /// Everything about everybody, to compare two computers.
    pub fn all(&self) -> Vec<Vec<u8>> {
        let mut heads = self.store.heads().expect("feeds");
        heads.sort_by_key(|head| head.feed);
        let lines = heads.iter().flat_map(|head| {
            let mut lines = self.store.raws(&head.feed, 0, usize::MAX).expect("lines");
            lines.sort();
            lines
        });
        lines.collect()
    }
}

/// Somebody who signs lines without a computer of their own.
pub struct Writer {
    pub me: Me,
    pub last: Option<Entry>,
}

impl Writer {
    pub fn new(seed: u32) -> Self {
        let mut secret = [0; 16];
        secret[..4].copy_from_slice(&seed.to_be_bytes());
        Self {
            me: Me::for_tests(secret),
            last: None,
        }
    }

    pub fn say(&mut self, kind: &str, body: Json) -> Vec<u8> {
        let draft = Draft {
            keys: self.me.keys,
            seq: self.last.as_ref().map_or(0, |last| last.seq + 1),
            prev: self.last.as_ref().map(|last| last.id),
            at: NOW,
            kind,
            body,
        };
        let new = entry::write(draft, |message| self.me.sign(message)).expect("a valid line");
        self.last = Some(new.clone());
        new.raw
    }

    pub fn twin(&self) -> Self {
        Self {
            me: self.me.clone(),
            last: self.last.clone(),
        }
    }
}

pub fn give(store: &Store, raws: &[Vec<u8>]) {
    let taken = store
        .take(raws.iter().map(Vec::as_slice), NOW)
        .expect("a store");
    assert_eq!(taken.refused, 0);
}

/// Send bytes as they are and read whatever comes until the other side closes, or for a while.
pub fn raw(address: SocketAddr, question: &[u8]) -> Vec<u8> {
    let mut socket = TcpStream::connect(address).expect("somebody listens");
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("a socket");
    // The other side may already have refused.
    let _ = socket.write_all(question);
    let mut answer = Vec::new();
    let _ = socket.read_to_end(&mut answer);
    answer
}

pub fn status(answer: &[u8]) -> u16 {
    let text = String::from_utf8_lossy(answer);
    text.split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
}
