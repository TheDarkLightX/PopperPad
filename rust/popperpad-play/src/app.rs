//! The local web app: a small server for the one person at this computer.
//!
//! It listens on 127.0.0.1, which alone keeps nobody out. Every website this person visits can make the browser send
//! requests here, and so can every program and every other user of the computer. So a request counts only if it names
//! this address exactly, comes from this page, and carries the key that the page got for a one-use ticket.

mod again;
mod crowd;
mod door;
mod live;
mod log;
mod open;
mod rules;
mod serve;
#[cfg(test)]
mod tests;

pub use again::{find_running, open_running, Running};
pub use open::open_page;

use crate::say::Desk;
use hyper::body::Bytes;
use popperpad_core::{Error, Result};
use std::fmt::Display;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::{broadcast, watch, Semaphore};

/// Easy to type, and in the range that no system hands out by itself.
const USUAL_PORT: u16 = 47474;
/// A browser keeps its settings for each port, so a second home or a demo gets the next port, the same every time.
const PORTS_TO_TRY: u16 = 10;

/// How much of everything one person can need. Tests use smaller ones.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Open connections. A browser opens at most six to one address, so this is ten browsers.
    connections: usize,
    /// Pages that hear news at once. Each takes one of a browser's six connections for good, and a page must keep
    /// some for its questions. Pages beyond this ask every few seconds instead.
    streams: usize,
    /// Questions worked on at once, each on its own thread. One page asks at most five things together.
    calls: usize,
    /// The longest wait for one of those threads. The page itself gives up after 20 seconds.
    queue: Duration,
    /// Time for the head of a request, and for silence between two requests. A page without news asks every five
    /// seconds, so this keeps its connection.
    head: Duration,
    /// Time for a body. Half a mebibyte takes milliseconds on one computer.
    body: Duration,
    /// How long a reader may take nothing of an answer that is ready.
    write: Duration,
    /// A comment on a quiet stream, so that both sides notice when the other is gone.
    beat: Duration,
    /// How long the desk may wait for something new before it is asked again. Stopping takes as long at worst.
    patience: Duration,
    /// How long a ticket or a code works: time for a slow browser to start, or to type eight letters.
    ticket: Duration,
    /// A browser lets a hidden page act only once a minute, so a page counts as closed after three.
    grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 60,
            streams: 4,
            calls: 8,
            queue: Duration::from_secs(10),
            head: Duration::from_secs(30),
            body: Duration::from_secs(10),
            write: Duration::from_secs(30),
            beat: Duration::from_secs(15),
            patience: Duration::from_secs(1),
            ticket: Duration::from_secs(120),
            grace: Duration::from_secs(180),
        }
    }
}

/// Everything the parts of the server share.
struct Inner {
    desk: Arc<dyn Desk>,
    door: door::Door,
    log: log::Log,
    limits: Limits,
    crowd: crowd::Crowd,
    calls: Arc<Semaphore>,
    presence: watch::Sender<live::Presence>,
    news: broadcast::Sender<Bytes>,
    stop: watch::Sender<bool>,
}

/// The running web app. It ends with [`App::stop`] or when it is dropped.
pub struct App {
    inner: Arc<Inner>,
    home: PathBuf,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Two of these on one home would each believe that the page is theirs.
    _lock: File,
}

impl App {
    /// Serve `desk` to this person's browser. Without a port it takes the usual one, or one near it if that is taken.
    pub fn start(desk: Arc<dyn Desk>, home: &Path, port: Option<u16>) -> Result<Self> {
        Self::start_within(desk, home, port, Limits::default())
    }

    fn start_within(
        desk: Arc<dyn Desk>,
        home: &Path,
        port: Option<u16>,
        limits: Limits,
    ) -> Result<Self> {
        let mut folder = DirBuilder::new();
        let made = folder.recursive(true).mode(0o700).create(home);
        made.map_err(|error| broken("The folder for PopperPad cannot be made", &error))?;
        let lock = lock(&home.join("app.lock"))?;
        let listener = listen(port)?;
        let port = listener
            .local_addr()
            .map_err(|error| broken("The address of the page is unknown", &error))?
            .port();
        let door = door::Door::new(port, limits.ticket)?;
        open::sweep(home);
        again::leave_note(home, &door)?;
        let inner = Arc::new(Inner {
            desk,
            door,
            log: log::Log::new(home.join("app.log")),
            limits,
            crowd: crowd::Crowd::new(limits.connections),
            calls: Arc::new(Semaphore::new(limits.calls)),
            presence: watch::Sender::new(live::Presence::default()),
            news: broadcast::Sender::new(live::MOST_WAITING),
            stop: watch::Sender::new(false),
        });
        let thread = serve::spawn(Arc::clone(&inner), listener, home.to_owned())
            .map_err(|error| broken("The page cannot be served", &error))?;
        Ok(Self {
            inner,
            home: home.to_owned(),
            thread: Mutex::new(Some(thread)),
            _lock: lock,
        })
    }

    /// The address for people, without anything secret in it.
    #[must_use]
    pub fn url(&self) -> String {
        self.inner.door.url()
    }

    /// A new ticket. It opens one page once: `url` followed by `#ticket=` and this.
    #[must_use]
    pub fn ticket(&self) -> String {
        self.inner.door.ticket(None)
    }

    /// A new code to print, for a browser that could not be opened. The one before it stops working.
    #[must_use]
    pub fn code(&self) -> String {
        self.inner.door.code()
    }

    /// Take the page away. Answers under way get a second to finish. The desk is not told that the page closed.
    pub fn stop(&self) {
        self.inner.stop.send_replace(true);
        self.wait();
    }

    /// Return when the page is gone: after [`App::stop`] on another thread, or if the server itself broke.
    pub fn wait(&self) {
        // Held until the thread is over, so that everybody who waits comes back only then.
        let mut thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = thread.take() {
            // A panic there has nothing more to tell.
            _ = thread.join();
            again::take_note_away(&self.home);
            self.inner.door.close();
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
    }
}

fn broken(what: &str, error: &dyn Display) -> Error {
    Error::new("OSError", format!("{what}: {error}"))
}

/// The lock goes when this program ends, however it ends.
fn lock(path: &Path) -> Result<File> {
    let what = "PopperPad cannot lock its folder";
    let mut options = OpenOptions::new();
    let options = options.write(true).create(true).truncate(false).mode(0o600);
    let file = options.open(path).map_err(|error| broken(what, &error))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::new(
            "OSError",
            "PopperPad is already open for this folder",
        )),
        Err(TryLockError::Error(error)) => Err(broken(what, &error)),
    }
}

fn listen(port: Option<u16>) -> Result<TcpListener> {
    let bind = |port| TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    let listener = match port {
        // A browser leaves port 80 out of the address, and the others below 1024 belong to the system.
        Some(1..=1023) => return Err(Error::value("Choose a port from 1024 to 65535.")),
        Some(port) => bind(port),
        None => (USUAL_PORT..USUAL_PORT + PORTS_TO_TRY)
            .find_map(|port| bind(port).ok())
            .map_or_else(|| bind(0), Ok),
    };
    listener.map_err(|error| broken("The page's port cannot be used", &error))
}

/// Write a new file that only its owner can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes()).inspect_err(|_| {
        // Half a file helps nobody. If it cannot be removed either, the first error says why.
        _ = fs::remove_file(path);
    })
}
