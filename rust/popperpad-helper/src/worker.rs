//! One fresh child process for each job, watched from outside.
//!
//! Nothing here knows about games, people or keys. The parent believes nothing a child says: a child that sends
//! nonsense, too much or nothing at all is ended, and whoever gets an answer checks it again.

use crate::child::CHILD;
use crate::lock::{hurry, words, Guard};
use crate::wire::{self, Close, Order, Reader, Said, MAX_SAID};
use popperpad_commons::value::bad;
use popperpad_commons::{Error, Json, Result};
use rustix::fs::{fcntl_setfl, OFlags};
use rustix::io::{read, write, Errno};
use rustix::process::{kill_process, kill_process_group, Pid, Signal};
use rustix::process::{waitid, WaitId, WaitIdOptions};
use std::collections::BTreeMap;
use std::io;
#[cfg(target_os = "linux")]
use std::os::fd::AsFd;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Longer than any phase of a round, and far from where a clock overflows.
const MAX_SECONDS: u64 = 366 * 86_400;
/// The program itself needs a few mebibytes, and an answer has to exist several times while it is sent.
const LEAST_MEMORY: u64 = 64 << 20;
const MAX_ID: usize = 128;
/// A child sends at most 4 messages a second. Twice that, and a few for the start and the end, is no child of ours.
const MESSAGES_A_SECOND: u64 = 8;
const FREE_MESSAGES: u64 = 16;
/// Holds an answer of any size, so that a child does not wait for the next look at its pipe.
#[cfg(target_os = "linux")]
const PIPE: usize = 512 << 10;
/// What one look at a pipe reads before it goes on to the next job: one message of any size.
const LOOK: usize = MAX_SAID + 4;
/// A killed process is gone in milliseconds, unless every core is busy.
const PATIENCE: Duration = Duration::from_secs(1);
/// If it takes longer than this, every core is busy. Not at once, because a system does it only ten times a second and
/// the next job needs one of those.
const SLOW: Duration = Duration::from_millis(20);
/// Longer than a child needs to lock itself in, and short enough for a page that waits for the answer.
const GLANCE: Duration = Duration::from_millis(200);

/// Search for an answer to one problem.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: String,
    /// The name of a problem in `popperpad_kernels`.
    pub family: String,
    pub params: Json,
    pub shard: Option<u64>,
    /// A published answer to improve on.
    pub start: Option<Json>,
    pub seed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Processor time, not time on the clock.
    pub cpu_seconds: u64,
    /// Bytes, the program itself included.
    pub memory: u64,
    /// Percent of the time that a core may work, from 1 to 100.
    pub share: u64,
}

/// Something that became of a job.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: String,
    pub report: Report,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    Progress {
        done: u64,
        total: u64,
    },
    /// Better than the one before, says the child. The answer is JSON in its one encoding and within `MAX_ANSWER`.
    /// Whether it is an answer is for the receiver to check.
    Answer {
        done: u64,
        total: u64,
        score: u64,
        answer: Vec<u8>,
    },
    /// The last note about a job. Its process is gone.
    Ended(End),
}

/// Why a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The search has nothing more to do.
    Over,
    Time,
    Memory,
    /// The problem does not accept these settings. The words come from the child.
    Refused(String),
    /// It tried something that no job may do.
    Barred,
    /// It crashed, fell silent for good or sent nonsense.
    Broke,
}

impl End {
    /// One sentence for the owner.
    #[must_use]
    pub fn say(&self) -> String {
        match self {
            Self::Over => "This job is finished.".into(),
            Self::Time => "This job used up its time.".into(),
            Self::Memory => "This job needed more memory than it may use.".into(),
            Self::Refused(words) => format!("This job cannot run: {words}."),
            Self::Barred => "This job tried something no job may do, so it was stopped.".into(),
            Self::Broke => "This job stopped by itself.".into(),
        }
    }
}

/// All jobs of this computer. Dropping it ends them.
pub struct Workers {
    program: PathBuf,
    extra: Vec<String>,
    starter: Option<Starter>,
    running: BTreeMap<String, Running>,
    /// Killed, but not gone within the time a caller waits.
    leaving: Vec<Running>,
    paused: bool,
    spent: Duration,
    guards: Option<Vec<Guard>>,
    /// A child that is only there to tell the guards.
    probe: Option<Running>,
    /// It ended without a word, or could not even start.
    refused: bool,
}

impl Default for Workers {
    fn default() -> Self {
        Self::new()
    }
}

impl Workers {
    /// The children are this program itself, so its `main` has to begin with
    /// `if child::is_child() { child::child_main() }`.
    #[must_use]
    pub fn new() -> Self {
        // This name works even when an update has replaced the file since the start.
        let same = PathBuf::from("/proc/self/exe");
        let program = if cfg!(target_os = "linux") {
            same
        } else {
            std::env::current_exe().unwrap_or(same)
        };
        Self::with(program, Vec::new())
    }

    /// Another program as the child, for the tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with(program: PathBuf, extra: Vec<String>) -> Self {
        Self {
            program,
            extra,
            starter: None,
            running: BTreeMap::new(),
            leaving: Vec::new(),
            paused: false,
            spent: Duration::ZERO,
            guards: None,
            probe: None,
            refused: false,
        }
    }

    /// Starts a job. While everything is paused, a new job waits too.
    pub fn start(&mut self, job: Job, limits: Limits) -> Result<()> {
        if job.id.is_empty() || job.id.len() > MAX_ID {
            return bad("a job needs a short name");
        }
        if self.running.contains_key(&job.id) {
            return bad("a job of that name is running");
        }
        let order = Order {
            family: job.family,
            params: job.params,
            shard: job.shard,
            start: job.start,
            seed: job.seed,
        };
        let running = self.launch(limits, wire::order(&order)?)?;
        self.running.insert(job.id, running);
        Ok(())
    }

    fn launch(&mut self, limits: Limits, order: Vec<u8>) -> Result<Running> {
        let Limits {
            cpu_seconds,
            memory,
            share,
        } = limits;
        if !(1..=MAX_SECONDS).contains(&cpu_seconds) || !(1..=100).contains(&share) {
            return bad("a job needs time to run");
        }
        if memory < LEAST_MEMORY {
            return bad("no job fits into so little memory");
        }
        let failed = |error: io::Error| {
            Error::new("OSError", format!("a job could not be started: {error}"))
        };
        let home = tempfile::Builder::new()
            .prefix("popperpad-job-")
            .tempdir()
            .map_err(failed)?;
        let mut command = Command::new(&self.program);
        command
            .arg(CHILD)
            .args([cpu_seconds, memory, share].map(|limit| limit.to_string()))
            .args(&self.extra)
            // For a test that starts jobs and forgot to be a child: Rust's tests then run none of themselves again.
            .arg("--exact")
            .env_clear()
            .current_dir(home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let starter = match &mut self.starter {
            Some(starter) => starter,
            none => none.insert(Starter::new().map_err(failed)?),
        };
        let child = starter.start(command).map_err(failed)?;
        let mut running = Running::new(child, home, order, share).map_err(failed)?;
        running.held = self.paused;
        running.feed();
        Ok(running)
    }

    /// What happened since the last call. Never waits. Call it a few times a second.
    pub fn poll(&mut self) -> Vec<Note> {
        self.leaving.retain_mut(|running| running.gone().is_none());
        self.look_at_probe();
        let (mut notes, mut gone) = (Vec::new(), Vec::new());
        for (id, running) in &mut self.running {
            let news = running.look();
            if let Some(guards) = news.guards {
                self.guards = Some(guards);
            }
            if news.end.is_some() {
                gone.push(id.clone());
            }
            let ended = news.end.map(Report::Ended);
            let reports = news.answer.into_iter().chain(news.progress).chain(ended);
            notes.extend(reports.map(|report| Note {
                id: id.clone(),
                report,
            }));
        }
        for id in gone {
            let running = self.running.remove(&id).expect("it was looked at above");
            self.spent += running.used;
        }
        notes
    }

    /// The running jobs and the processor time each has used.
    pub fn running(&mut self) -> BTreeMap<String, Duration> {
        let times = self.running.iter_mut();
        times
            .map(|(id, running)| (id.clone(), running.time()))
            .collect()
    }

    /// The processor time of all jobs since the start, ended ones included.
    pub fn spent(&mut self) -> Duration {
        self.running().values().sum::<Duration>() + self.spent
    }

    /// Stops the use of the processor at once. A paused job loses nothing, and keeps its memory.
    pub fn pause(&mut self) {
        self.paused = true;
        for running in self.running.values_mut() {
            running.held = true;
            running.signal(Signal::STOP);
        }
    }

    pub fn resume(&mut self) {
        self.paused = false;
        for running in self.running.values_mut() {
            running.held = false;
            running.signal(Signal::CONT);
            running.feed();
        }
    }

    /// Changes the share of the time that running jobs may use, in percent.
    pub fn share(&mut self, percent: u64) {
        let percent = percent.clamp(1, 100);
        for running in self.running.values_mut() {
            if running.share != percent {
                running.share = percent;
                running.queue.push(percent as u8);
                running.feed();
            }
        }
    }

    /// Ends a job, whatever it does, within a second. There is no note about it. Unknown names are fine.
    pub fn stop(&mut self, id: &str) {
        let running = self.running.remove(id);
        self.end(running.into_iter().collect());
    }

    /// Ends all jobs. New ones can still be started.
    pub fn close(&mut self) {
        let running = std::mem::take(&mut self.running).into_values();
        let all = running.chain(self.probe.take()).collect();
        self.end(all);
    }

    fn end(&mut self, mut ending: Vec<Running>) {
        for running in &mut ending {
            self.spent += running.time();
            running.kill();
        }
        self.leaving.append(&mut ending);
        let since = Instant::now();
        loop {
            self.leaving.retain_mut(|running| running.gone().is_none());
            if self.leaving.is_empty() || since.elapsed() > PATIENCE {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// What really holds a job on this computer, in sentences for its owner.
    ///
    /// The first job tells. If nobody has asked for one yet, a child starts that only locks itself in and says what
    /// worked. That takes some milliseconds. On a computer that is too busy for it, this says so and knows more later.
    pub fn protections(&mut self) -> Vec<String> {
        if self.guards.is_none() && self.probe.is_none() && !self.refused {
            let limits = Limits {
                cpu_seconds: 1,
                memory: 2 * LEAST_MEMORY,
                share: 100,
            };
            self.probe = self.launch(limits, Vec::new()).ok();
            self.refused = self.probe.is_none();
        }
        let since = Instant::now();
        while self.probe.is_some() && since.elapsed() < GLANCE {
            thread::sleep(Duration::from_millis(1));
            self.look_at_probe();
        }
        match &self.guards {
            Some(guards) => words(guards),
            None if self.refused => vec!["This system did not let us start a job at all.".into()],
            None => vec![
                "This computer is too busy to say what holds a job here. Look again later.".into(),
            ],
        }
    }

    fn look_at_probe(&mut self) {
        let Some(mut probe) = self.probe.take() else {
            return;
        };
        let News { guards, end, .. } = probe.look();
        let (known, gone) = (guards.is_some(), end.is_some());
        if known {
            self.guards = guards;
        }
        match (known, gone) {
            (_, true) => self.refused = !known,
            (true, false) => {
                probe.kill();
                self.leaving.push(probe);
            }
            (false, false) => self.probe = Some(probe),
        }
    }

    #[doc(hidden)]
    #[must_use]
    pub fn pid(&self, id: &str) -> Option<u32> {
        self.running.get(id).map(|running| running.child.id())
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.close();
    }
}

/// Starts all children from one thread that lives as long as they may. Linux ends a child when the thread that
/// started it ends, not when the whole program does.
struct Starter {
    ask: Sender<Command>,
    made: Receiver<io::Result<Child>>,
}

impl Starter {
    fn new() -> io::Result<Self> {
        let ((ask, asked), (make, made)) = (channel::<Command>(), channel());
        let run = move || {
            while let Ok(mut command) = asked.recv() {
                if make.send(command.spawn()).is_err() {
                    return;
                }
            }
        };
        thread::Builder::new()
            .name("popperpad-starter".into())
            .spawn(run)?;
        Ok(Self { ask, made })
    }

    fn start(&self, command: Command) -> io::Result<Child> {
        let gone = |()| io::Error::other("the thread that starts them is gone");
        self.ask.send(command).map_err(|_| gone(()))?;
        self.made.recv().map_err(|_| gone(()))?
    }
}

struct Running {
    child: Child,
    /// Its empty folder, removed as soon as the child is inside.
    home: Option<TempDir>,
    input: ChildStdin,
    output: ChildStdout,
    /// Not yet written to the child.
    queue: Vec<u8>,
    /// Nothing is written now. A child that starts during a pause waits for its job without using the processor. It
    /// could be stopped too, but one that has not locked itself in yet would then outlive a killed parent.
    held: bool,
    share: u64,
    reader: Reader,
    since: Instant,
    messages: u64,
    /// Processor time when it was last read.
    used: Duration,
    /// Killed, for this reason if it is known.
    ending: Option<Option<End>>,
    killed: Instant,
    /// It got back the priority to end quickly.
    hurried: bool,
}

/// The latest of everything a child said since the last look. Progress is only what came after the answer.
#[derive(Default)]
struct News {
    guards: Option<Vec<Guard>>,
    progress: Option<Report>,
    answer: Option<Report>,
    end: Option<End>,
}

impl Running {
    fn new(mut child: Child, home: TempDir, queue: Vec<u8>, share: u64) -> io::Result<Self> {
        let input = child.stdin.take().expect("it was asked for");
        let output = child.stdout.take().expect("it was asked for");
        #[cfg(target_os = "linux")]
        for pipe in [input.as_fd(), output.as_fd()] {
            // A smaller pipe works too, only slower.
            _ = rustix::pipe::fcntl_setpipe_size(pipe, PIPE);
        }
        fcntl_setfl(&input, OFlags::NONBLOCK)?;
        fcntl_setfl(&output, OFlags::NONBLOCK)?;
        Ok(Self {
            child,
            home: Some(home),
            input,
            output,
            queue,
            held: false,
            share,
            reader: Reader::default(),
            since: Instant::now(),
            messages: 0,
            used: Duration::ZERO,
            ending: None,
            killed: Instant::now(),
            hurried: false,
        })
    }

    /// Signals the child and whatever it may have started. Nobody else can have its number before it is waited for.
    fn signal(&self, signal: Signal) {
        let pid = Pid::from_child(&self.child);
        _ = kill_process(pid, signal);
        // The group exists only after the child has made it.
        _ = kill_process_group(pid, signal);
    }

    /// After this it does not take another step of its search, however long the rest of its end takes.
    fn kill(&mut self) {
        self.signal(Signal::KILL);
        self.killed = Instant::now();
    }

    /// How a killed child ended, once it is gone.
    fn gone(&mut self) -> Option<End> {
        match self.child.try_wait() {
            Ok(None) => {
                if !self.hurried && self.killed.elapsed() > SLOW {
                    self.hurried = hurry(self.child.id());
                }
                None
            }
            Ok(Some(status)) => Some(cause(status)),
            // Somebody else has waited for it, so nobody knows any more.
            Err(_) => Some(End::Broke),
        }
    }

    /// Writes what fits into the pipe. A child that is gone is noticed when it is read.
    fn feed(&mut self) {
        while !self.held && !self.queue.is_empty() {
            match write(&self.input, &self.queue) {
                Ok(count) => drop(self.queue.drain(..count)),
                Err(Errno::INTR) => {}
                Err(_) => return,
            }
        }
    }

    fn time(&mut self) -> Duration {
        // A process that ended but was not waited for still has its times.
        self.used = processor_time(self.child.id())
            .unwrap_or(self.used)
            .max(self.used);
        self.used
    }

    fn look(&mut self) -> News {
        let mut news = News::default();
        if self.ending.is_none() {
            self.feed();
            if let Err(why) = self.listen(&mut news) {
                self.time();
                self.kill();
                self.ending = Some(why);
            }
        }
        if let Some(why) = self.ending.clone() {
            news.end = self.gone().map(|cause| why.unwrap_or(cause));
        }
        news
    }

    /// Reads messages into `news`. An error says that the child has to go, and why if it said so itself.
    fn listen(&mut self, news: &mut News) -> Result<(), Option<End>> {
        let (mut bytes, mut seen) = ([0; 1 << 16], 0);
        while seen < LOOK {
            // Before the read, so that nothing it wrote before its end is missed.
            let over = self.over();
            match read(&self.output, &mut bytes) {
                Ok(0) => return Err(None),
                Ok(count) => {
                    seen += count;
                    self.reader.push(&bytes[..count]);
                    self.understand(news)?;
                }
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) if !over => return Ok(()),
                Err(_) => return Err(None),
            }
        }
        Ok(())
    }

    fn understand(&mut self, news: &mut News) -> Result<(), Option<End>> {
        let nonsense = |_| Some(End::Broke);
        while let Some(raw) = self.reader.next(MAX_SAID).map_err(nonsense)? {
            self.messages += 1;
            let allowed = FREE_MESSAGES + MESSAGES_A_SECOND * self.since.elapsed().as_secs();
            let first = self.home.is_some();
            match wire::heard(&raw).map_err(nonsense)? {
                _ if self.messages > allowed => return Err(Some(End::Broke)),
                Said::End(close) => return Err(Some(close.into())),
                Said::Ready(guards) if first => {
                    self.home = None;
                    news.guards = Some(guards);
                }
                Said::Progress { done, total } if !first => {
                    news.progress = Some(Report::Progress { done, total });
                }
                Said::Answer {
                    done,
                    total,
                    score,
                    answer,
                } if !first => {
                    news.progress = None;
                    news.answer = Some(Report::Answer {
                        done,
                        total,
                        score,
                        answer,
                    });
                }
                _ => return Err(Some(End::Broke)),
            }
        }
        Ok(())
    }

    /// Whether the process has ended by itself, even if something else still holds its pipe.
    fn over(&self) -> bool {
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let pid = WaitId::Pid(Pid::from_child(&self.child));
        !matches!(waitid(pid, look), Ok(None))
    }
}

impl From<Close> for End {
    fn from(close: Close) -> Self {
        match close {
            Close::Over => Self::Over,
            Close::Time => Self::Time,
            Close::Refused(words) => Self::Refused(words),
            Close::Broke => Self::Broke,
        }
    }
}

/// Why a child is gone that did not say so itself.
fn cause(status: ExitStatus) -> End {
    let by = |signal: Signal| status.signal() == Some(signal.as_raw());
    if by(Signal::SYS) || by(Signal::XFSZ) {
        End::Barred
    } else if by(Signal::XCPU) {
        End::Time
    } else if by(Signal::ABORT) {
        // How a Rust program ends when it gets no more memory.
        End::Memory
    } else {
        End::Broke
    }
}

/// The processor time a process has used in all its threads, from outside.
#[cfg(target_os = "linux")]
fn processor_time(pid: u32) -> Option<Duration> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program stands in brackets and may hold anything. Fields 14 and 15 count the ticks in the
    // program and in the kernel.
    let mut after = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks = after.next()?.parse::<u64>().ok()? + after.next()?.parse::<u64>().ok()?;
    let second = rustix::param::clock_ticks_per_second();
    Some(Duration::from_millis(ticks.checked_mul(1_000)? / second))
}

/// `ps` is the only way without unsafe code. It says minutes, seconds and hundredths.
#[cfg(not(target_os = "linux"))]
fn processor_time(pid: u32) -> Option<Duration> {
    let mut ask = Command::new("/bin/ps");
    ask.args(["-o", "time=", "-p", &pid.to_string()])
        .env_clear();
    clock_text(&String::from_utf8(ask.output().ok()?.stdout).ok()?)
}

/// `[[days-]hours:]minutes:seconds[.hundredths]`.
#[cfg(any(test, not(target_os = "linux")))]
fn clock_text(text: &str) -> Option<Duration> {
    let (days, rest) = text.trim().split_once('-').unwrap_or(("0", text.trim()));
    let (whole, part) = rest.split_once('.').unwrap_or((rest, "0"));
    let mut seconds = days.parse::<u64>().ok()?;
    let parts: Vec<u64> = whole
        .split(':')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [hours, minutes, rest] = match parts.as_slice() {
        [minutes, rest] => [0, *minutes, *rest],
        [hours, minutes, rest] => [*hours, *minutes, *rest],
        _ => return None,
    };
    seconds = seconds
        .checked_mul(24)?
        .checked_add(hours)?
        .checked_mul(60)?
        .checked_add(minutes)?;
    seconds = seconds.checked_mul(60)?.checked_add(rest)?;
    let part: u64 = part.get(..2).unwrap_or("0").parse().ok()?;
    Some(Duration::from_millis(
        seconds.checked_mul(1_000)? + part * 10,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_of_ps_is_read() {
        let read = |text: &str| clock_text(text).map(|time| time.as_millis());
        assert_eq!(read("  0:00.03\n"), Some(30));
        assert_eq!(read("12:34.56"), Some(754_560));
        assert_eq!(read("01:02:03"), Some(3_723_000));
        assert_eq!(read("2-01:00:00"), Some(176_400_000));
        for odd in [
            "",
            "5",
            "x:1",
            "1:2:3:4",
            "1:2.x9",
            "99999999999999999999:1",
        ] {
            assert_eq!(read(odd), None, "{odd}");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn processor_time_is_what_the_process_sees_itself() {
        let seen = || {
            (
                processor_time(std::process::id()).unwrap(),
                crate::child::cpu_time(),
            )
        };
        while seen().1 < Duration::from_millis(100) {}
        let (outside, inside) = seen();
        // The system counts in hundredths of a second, for each of the two kinds.
        assert!(
            inside.abs_diff(outside) < Duration::from_millis(50),
            "{inside:?} {outside:?}"
        );
        assert_eq!(processor_time(u32::MAX), None);
    }
}
