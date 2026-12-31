//! One running computer: the engine's loop, the exchange with others and, if wanted, a relay for them.

use crate::clock::Clock;
use crate::crew::Crew;
use crate::engine::Engine;
use popperpad_commons::value::bad;
use popperpad_commons::Result;
use popperpad_net::relay::{Limits as RelayLimits, Relay};
use popperpad_net::sync::Sync;
use popperpad_net::{open_home, Store};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Seconds between two exchanges when nothing happens here. Rounds last minutes at least, so this is soon enough.
const QUIET: Duration = Duration::from_secs(20);
/// How often to look at the owner's limits, the battery and the temperature.
const MIND: Duration = Duration::from_millis(500);
/// The longest rest after a long turn.
const REST: Duration = Duration::from_secs(1);
/// The longest wait after failures. A computer that was closed for a night is back within this time.
const LONGEST: Duration = Duration::from_secs(300);
/// How often to look for lines that guests brought.
const LOOK: Duration = Duration::from_secs(1);
/// Own news leaves together with what follows it within this time.
const GATHER: Duration = Duration::from_millis(300);

pub struct Node {
    pub engine: Arc<Engine>,
    relay: Option<Relay>,
    sync: Arc<Sync>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

/// How fast this computer lives. Everything but a practice pond uses `Pace::real`.
#[derive(Clone)]
pub struct Pace {
    pub clock: Clock,
    pub quiet: Duration,
    pub turn: Duration,
}

impl Pace {
    #[must_use]
    pub fn real() -> Self {
        Self {
            clock: Clock::real(),
            quiet: QUIET,
            turn: Duration::from_secs(1),
        }
    }

    /// Everything `speed` times faster, down to what threads can do. The clock starts now, or at `least` if that is later.
    #[must_use]
    pub fn fast(speed: u32, least: u64) -> Self {
        let turn = Duration::from_millis(20);
        Self {
            clock: Clock::fast(speed, least),
            quiet: (QUIET / speed).max(turn * 5),
            turn: (Duration::from_secs(1) / speed).max(turn),
        }
    }
}

impl Node {
    /// Opens the home, which is made on the first start, and begins to work.
    pub fn start(home: &Path, pace: Pace, listen: Option<SocketAddr>) -> Result<Self> {
        let store = Arc::new(open_home(home)?);
        let crew = Crew::new(&store)?;
        let engine = Arc::new(Engine::new(store.clone(), pace.clock.clone(), crew)?);
        if !engine.acts() {
            return bad("another PopperPad is running with this folder. Close it first");
        }
        let relay = listen
            .map(|address| {
                Relay::start_at(
                    store.clone(),
                    address,
                    RelayLimits::default(),
                    pace.clock.teller(),
                )
            })
            .transpose()?;
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        let (theirs, quit, turn) = (engine.clone(), stop.clone(), pace.turn);
        threads.push(std::thread::spawn(move || work(&theirs, &quit, turn)));
        let (theirs, quit) = (engine.clone(), stop.clone());
        threads.push(std::thread::spawn(move || {
            while !quit.load(Ordering::SeqCst) {
                theirs.crew.mind(theirs.now(), theirs.online());
                std::thread::sleep(turn.max(MIND));
            }
        }));
        let sync = Arc::new(Sync::new(store.clone()));
        let (theirs, line, quit, quiet) = (engine.clone(), sync.clone(), stop.clone(), pace.quiet);
        threads.push(std::thread::spawn(move || {
            exchange(&theirs, &store, &line, &quit, quiet)
        }));
        Ok(Self {
            engine,
            relay,
            sync,
            stop,
            threads,
        })
    }

    /// Where others reach this relay, if it is one.
    #[must_use]
    pub fn address(&self) -> Option<SocketAddr> {
        self.relay.as_ref().map(Relay::address)
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.sync.stop(); // or a silent relay could hold up the end
        self.engine.ring();
        self.engine.crew.close(); // before the last turn, which may take a while
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        drop(self.relay.take());
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.halt();
    }
}

fn work(engine: &Engine, stop: &AtomicBool, turn: Duration) {
    let mut seen = 0;
    while !stop.load(Ordering::SeqCst) {
        // Look at the number first, so that nothing that arrives during the turn is slept through.
        let before = engine.wait(0, Duration::ZERO);
        let began = Instant::now();
        if let Err(error) = engine.tick() {
            engine.trouble(&error);
        }
        // However much there is to check, half of one core stays free for the owner's own programs.
        std::thread::sleep(began.elapsed().min(REST));
        seen = engine.wait(seen.max(before), turn);
    }
}

fn exchange(engine: &Engine, store: &Store, sync: &Sync, stop: &AtomicBool, quiet: Duration) {
    let (mut pause, mut seen) = (quiet, 0);
    while !stop.load(Ordering::SeqCst) {
        // Before the news leaves, so that whoever asks for the second signature can use it at once.
        if let Err(error) = engine.cover() {
            engine.trouble(&error);
        }
        let row = store.latest().unwrap_or(0);
        let report = sync.once(engine.now());
        let met = report.as_ref().is_ok_and(|report| report.answered > 0);
        let clock = report.as_ref().ok();
        let clock = clock.map_or((None, None), |report| (report.apart, report.time));
        if report.is_ok_and(|report| report.added > 0 || report.blobs > 0) {
            engine.ring();
        }
        pause = if met {
            quiet
        } else {
            (pause * 2).min(LONGEST.max(quiet))
        };
        let reached = || {
            let _ = store.set_setting("last-sync", Some(&engine.now().to_string()));
        };
        if met {
            engine.met(clock.0, clock.1);
            reached();
        }
        // Sleep until something is said here, a guest of our own meeting place brought something, or the pause is over.
        let own = engine.said();
        let until = Instant::now() + pause;
        let brought = || store.latest().is_ok_and(|now| now != row);
        while !stop.load(Ordering::SeqCst) && Instant::now() < until && engine.said() == own {
            seen = engine.wait(
                seen,
                until
                    .saturating_duration_since(Instant::now())
                    .min(LOOK.min(quiet)),
            );
            if engine.said() == own && brought() {
                // Anybody can be a guest, so this does not say that we heard what we missed.
                reached();
                engine.ring();
                pause = quiet;
                break;
            }
        }
        if engine.said() != own {
            std::thread::sleep(GATHER.min(quiet));
        }
    }
}
