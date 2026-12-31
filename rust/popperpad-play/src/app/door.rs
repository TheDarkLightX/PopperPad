//! Who may come in: a page gets the key once, for a one-use ticket or for the code that was printed.

use super::{broken, open, write_private};
use crate::say::Refuse;
use popperpad_core::Result;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// 32 letters and digits that nobody mistakes for one another, so each one of a code carries five bits.
const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 8;
/// Five guesses at one of 2^40 codes succeed about five times in a million million.
const TRIES: u8 = 5;
/// Pages that somebody can be opening at the same time. One more makes the oldest ticket useless.
const MOST_TICKETS: usize = 8;

/// What a secret is for. Two uses never share one.
#[derive(Clone, Copy)]
enum Purpose {
    Key,
    Note,
    Ticket,
    Code,
    File,
    Fault,
}

pub struct Door {
    /// Drawn once at the start. All other secrets follow from it, so none can fail to be drawn later.
    seed: [u8; 32],
    port: u16,
    key: String,
    life: Duration,
    out: Mutex<Out>,
}

/// What was handed out and still works.
#[derive(Default)]
struct Out {
    made: u64,
    tickets: Vec<Ticket>,
    code: Option<Code>,
}

struct Ticket {
    text: String,
    until: Instant,
    /// The file that takes a browser here, gone with the ticket.
    file: Option<PathBuf>,
}

struct Code {
    letters: String,
    until: Instant,
    tries: u8,
}

impl Door {
    pub fn new(port: u16, life: Duration) -> Result<Self> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed)
            .map_err(|error| broken("This computer has no random numbers", &error))?;
        Ok(Self {
            seed,
            port,
            key: hex::encode(derive(&seed, Purpose::Key, 0)),
            life,
            out: Mutex::default(),
        })
    }

    pub const fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Known to whoever can read this person's files: see `again`.
    pub fn note(&self) -> [u8; 32] {
        derive(&self.seed, Purpose::Note, 0)
    }

    pub fn is_key(&self, given: &[u8]) -> bool {
        given.ct_eq(self.key.as_bytes()).into()
    }

    pub fn ticket(&self, file: Option<PathBuf>) -> String {
        let mut out = self.out();
        let text = hex::encode(self.next(&mut out, Purpose::Ticket));
        if out.tickets.len() == MOST_TICKETS {
            out.tickets.remove(0).tear();
        }
        out.tickets.push(Ticket {
            text: text.clone(),
            until: Instant::now() + self.life,
            file,
        });
        text
    }

    /// A file for the browser that forwards it to the page with a ticket. A ticket on a command line could be read by
    /// every other user of this computer.
    pub fn file(&self, home: &Path) -> std::io::Result<PathBuf> {
        let name = {
            let mut out = self.out();
            open::file_name(&self.next(&mut out, Purpose::File))
        };
        let path = home.join(name);
        let ticket = self.ticket(Some(path.clone()));
        let written = write_private(&path, &open::forward(&self.url(), &ticket));
        written.map(|()| path)
    }

    pub fn code(&self) -> String {
        let mut out = self.out();
        let drawn = self.next(&mut out, Purpose::Code);
        // 256 is a multiple of 32, so every letter is equally likely.
        let letter = |byte: &u8| char::from(LETTERS[usize::from(byte % 32)]);
        let letters: String = drawn[..CODE_LENGTH].iter().map(letter).collect();
        let shown = format!("{}-{}", &letters[..4], &letters[4..]);
        out.code = Some(Code {
            letters,
            until: Instant::now() + self.life,
            tries: TRIES,
        });
        shown
    }

    /// The key, for a ticket or a code that still works.
    pub fn unlock(&self, given: &str) -> Result<&str, Refuse> {
        let mut out = self.out();
        out.sweep();
        let mut tickets = out.tickets.iter();
        if let Some(at) = tickets.position(|ticket| same(&ticket.text, given)) {
            out.tickets.remove(at).tear();
            return Ok(&self.key);
        }
        let typed: String = given
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        // Guessing a ticket is hopeless, so only what looks like a code uses up a try.
        if typed.len() != CODE_LENGTH {
            return Err(locked("This way in was used already, or it is too old."));
        }
        let Some(code) = &mut out.code else {
            return Err(locked("That code does not work any more."));
        };
        if same(&code.letters, &typed) {
            out.code = None;
            return Ok(&self.key);
        }
        code.tries -= 1;
        match code.tries {
            0 => {
                out.code = None;
                Err(locked("That was the last try for this code."))
            }
            1 => Err(locked("That is not the code. One try is left.")),
            left => Err(locked(format!(
                "That is not the code. {left} tries are left."
            ))),
        }
    }

    /// Forget what is too old to work.
    pub fn sweep(&self) {
        self.out().sweep();
    }

    /// Nothing that was handed out works any more, and no file stays behind.
    pub fn close(&self) {
        let mut out = self.out();
        out.code = None;
        out.tickets.drain(..).for_each(|ticket| ticket.tear());
    }

    /// Six digits that a person can read out, to find a fault again in the log.
    pub fn fault(&self) -> String {
        let mut out = self.out();
        let drawn = self.next(&mut out, Purpose::Fault);
        let number = u32::from_be_bytes([drawn[0], drawn[1], drawn[2], drawn[3]]);
        format!("{:06}", number % 1_000_000)
    }

    fn next(&self, out: &mut Out, purpose: Purpose) -> [u8; 32] {
        out.made += 1;
        derive(&self.seed, purpose, out.made)
    }

    fn out(&self) -> MutexGuard<'_, Out> {
        // Every change below is complete after each statement, so a panic elsewhere leaves nothing half done.
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Out {
    fn sweep(&mut self) {
        let now = Instant::now();
        let (old, good) = self
            .tickets
            .drain(..)
            .partition(|ticket| ticket.until <= now);
        self.tickets = good;
        let old: Vec<Ticket> = old;
        old.into_iter().for_each(Ticket::tear);
        self.code.take_if(|code| code.until <= now);
    }
}

impl Ticket {
    fn tear(self) {
        if let Some(file) = self.file {
            // The ticket is useless with or without its file.
            _ = fs::remove_file(file);
        }
    }
}

/// Every part has a fixed length, so two different questions never have the same bytes.
fn derive(seed: &[u8; 32], purpose: Purpose, number: u64) -> [u8; 32] {
    Sha256::new()
        .chain_update(seed)
        .chain_update([purpose as u8])
        .chain_update(number.to_be_bytes())
        .finalize()
        .into()
}

fn same(left: &str, right: &str) -> bool {
    left.as_bytes().ct_eq(right.as_bytes()).into()
}

/// The page shows its form for the code when it hears this status.
pub fn locked(say: impl Into<String>) -> Refuse {
    Refuse {
        say: say.into(),
        act: Some("Open PopperPad again on this computer.".to_owned()),
        code: "locked",
        status: 401,
    }
}
