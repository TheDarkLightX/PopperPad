//! The child: locks itself in, reads one job, searches in small slices and reports.
//!
//! It is the same program as its parent, started again with a first argument that no person types. So parent and child
//! always have the same version, also while an update replaces the file.

use crate::lock::{down, Guard};
use crate::wire::{self, plain, Close, Order, Reader, Said, MAX_JOB};
use popperpad_commons::value::bad;
use popperpad_commons::Result;
use popperpad_kernels::{write_answer, Family, Found, Progress, Search};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::io::{read, write, Errno};
use rustix::stdio::{stdin, stdout};
use rustix::time::{clock_gettime, ClockId};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::exit;
use std::time::{Duration, Instant};

/// The first argument of a child.
pub const CHILD: &str = "popperpad-job";

/// Processor time between two looks at the clock. Short enough that a changed limit or a lost parent is noticed at
/// once, and a thousand times longer than what the look costs.
const SLICE: Duration = Duration::from_millis(20);
/// Elementary steps of the first slice, about a millisecond for the slowest of them.
const FIRST: u64 = 1 << 17;
/// Better answers are sent at most this often. A person cannot follow more, and each is checked again.
const BETWEEN_ANSWERS: Duration = Duration::from_millis(250);
/// Nothing but a moving bar depends on progress.
const BETWEEN_PROGRESS: Duration = Duration::from_secs(1);

pub type Find = fn(&str) -> Option<&'static dyn Family>;

/// Whether this process was started as a child. Ask this first in `main`, before anything opens a file or a thread.
#[must_use]
pub fn is_child() -> bool {
    std::env::args_os().nth(1).is_some_and(|arg| arg == CHILD)
}

/// Runs one job with the problems that came with PopperPad.
pub fn child_main() -> ! {
    child_with(popperpad_kernels::get, &[])
}

/// The same with other problems and without some of the locks, for the tests.
#[doc(hidden)]
pub fn child_with(find: Find, without: &[Guard]) -> ! {
    // What a search says when it breaks goes nowhere, and must not take the forbidden calls that printing it does.
    std::panic::set_hook(Box::new(|_| {}));
    let close = run(find, without).unwrap_or(Close::Broke);
    _ = send(&Said::End(close));
    exit(0)
}

fn run(find: Find, without: &[Guard]) -> Result<Close> {
    let limits: Vec<u64> = std::env::args()
        .skip(2)
        .take(3)
        .filter_map(|arg| arg.parse().ok())
        .collect();
    let &[cpu_seconds, memory, share] = limits.as_slice() else {
        return bad("a child needs its limits");
    };
    let held = match down(cpu_seconds, memory, without) {
        Ok(held) => held,
        Err(why) => return Ok(Close::Refused(why.to_owned())),
    };
    send(&Said::Ready(held))?;
    let mut parent = Parent {
        share: share.clamp(1, 100),
        reader: Reader::default(),
    };
    let order = parent.order()?;
    let Some(family) = find(&order.family) else {
        return Ok(Close::Refused(
            "this version does not know that problem".into(),
        ));
    };
    Ok(work(
        family,
        &order,
        &mut parent,
        Duration::from_secs(cpu_seconds),
    ))
}

fn work(family: &dyn Family, order: &Order, parent: &mut Parent, time: Duration) -> Close {
    let begun = catch_unwind(AssertUnwindSafe(|| {
        family.find(&order.params, order.shard, order.seed, order.start.as_ref())
    }));
    let mut search = match begun {
        Ok(Ok(search)) => search,
        Ok(Err(error)) => return Close::Refused(plain(&error.message)),
        Err(_) => return Close::Broke,
    };
    let (mut report, mut size) = (Report::default(), FIRST);
    loop {
        let before = cpu_time();
        let Some(progress) = step(search.as_mut(), size) else {
            return Close::Broke;
        };
        let now = cpu_time();
        let used = now.saturating_sub(before);
        let (over, late) = (progress.over, now >= time);
        let said = report.choose(progress, over || late);
        if said
            .and_then(|said| said.as_ref().map_or(Ok(()), send))
            .is_err()
        {
            return Close::Broke;
        }
        if over || late {
            return if over { Close::Over } else { Close::Time };
        }
        size = next_size(size, used);
        parent.listen(used);
    }
}

/// `None` if the search broke.
fn step(search: &mut dyn Search, size: u64) -> Option<Progress> {
    catch_unwind(AssertUnwindSafe(|| search.step(size))).ok()
}

/// As many steps as should take one slice. Changes by at most a factor of 4 at once, because one slow slice says
/// little about the next.
fn next_size(size: u64, used: Duration) -> u64 {
    let wanted = u128::from(size) * SLICE.as_nanos() / used.as_nanos().max(1);
    let wanted = u64::try_from(wanted).unwrap_or(u64::MAX);
    wanted.clamp(size / 4, size.saturating_mul(4)).max(1)
}

/// The processor time this process has used, which is what its limit counts.
pub fn cpu_time() -> Duration {
    clock_gettime(ClockId::ProcessCPUTime)
        .try_into()
        .unwrap_or_default()
}

/// Decides which steps are worth a message.
#[derive(Default)]
struct Report {
    sent: Option<Instant>,
    /// The score of the last answer that was sent.
    said: Option<u64>,
    /// Better than that, and not sent yet.
    best: Option<Found>,
}

impl Report {
    /// Takes in what a step found, and says what is due.
    fn choose(&mut self, progress: Progress, last: bool) -> Result<Option<Said>> {
        let Progress {
            done, total, best, ..
        } = progress;
        // A better one that has to wait for its turn is kept, because the search may not repeat it.
        let known = self.best.as_ref().map(|best| best.score).or(self.said);
        if let Some(new) = best.filter(|new| known.is_none_or(|score| new.score > score)) {
            self.best = Some(new);
        }
        let since = self.sent.map_or(Duration::MAX, |sent| sent.elapsed());
        let turn = last || since >= BETWEEN_ANSWERS;
        let said = match self.best.take_if(|_| turn) {
            Some(Found { answer, score }) => {
                self.said = Some(score);
                Said::Answer {
                    done,
                    total,
                    score,
                    answer: write_answer(&answer)?,
                }
            }
            None if last || since >= BETWEEN_PROGRESS => Said::Progress { done, total },
            None => return Ok(None),
        };
        self.sent = Some(Instant::now());
        Ok(Some(said))
    }
}

/// The pipe from the parent: first the job, then one byte for each change of the share.
struct Parent {
    share: u64,
    reader: Reader,
}

impl Parent {
    fn order(&mut self) -> Result<Order> {
        loop {
            if let Some(raw) = self.reader.next(MAX_JOB)? {
                let order = wire::ordered(&raw)?;
                let rest = self.reader.rest();
                self.change(&rest);
                return Ok(order);
            }
            let bytes = receive();
            self.reader.push(&bytes);
        }
    }

    fn change(&mut self, bytes: &[u8]) {
        if let Some(share) = bytes.last() {
            self.share = u64::from(*share).clamp(1, 100);
        }
    }

    /// Rests for as long as the share asks after `used` time of work, or until the parent says something.
    fn listen(&mut self, used: Duration) {
        let rest = |share: u64| used * u32::try_from(100 - share).unwrap_or(0) / share as u32;
        let since = Instant::now();
        loop {
            let left = rest(self.share).saturating_sub(since.elapsed());
            if heard(Some(left)) {
                let bytes = receive();
                self.change(&bytes);
            } else {
                return;
            }
        }
    }
}

/// Whether the parent said something or is gone, within some time or ever.
fn heard(within: Option<Duration>) -> bool {
    let input = stdin();
    let mut pipe = [PollFd::new(&input, PollFlags::IN)];
    let within = within.map(|time| Timespec::try_from(time).expect("a rest is short"));
    !matches!(poll(&mut pipe, within.as_ref()), Ok(0) | Err(Errno::INTR))
}

/// What the parent said. Waits for it. If the parent is gone, there is nothing left to do here.
fn receive() -> Vec<u8> {
    let mut bytes = vec![0; 1 << 16];
    loop {
        match read(stdin(), &mut bytes) {
            Ok(0) => exit(0),
            Ok(count) => {
                bytes.truncate(count);
                return bytes;
            }
            Err(Errno::INTR) => {}
            Err(_) => exit(1),
        }
    }
}

/// Waits while the pipe is full. The parent decides how much it wants to read.
fn send(said: &Said) -> Result<()> {
    let bytes = wire::say(said)?;
    let mut left = bytes.as_slice();
    while !left.is_empty() {
        match write(stdout(), left) {
            Ok(count) => left = &left[count..],
            Err(Errno::INTR) => {}
            Err(_) => exit(1),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::Json;

    #[test]
    fn slices_grow_and_shrink_toward_their_length() {
        assert_eq!(next_size(1_000, SLICE), 1_000);
        assert_eq!(next_size(1_000, SLICE / 2), 2_000);
        assert_eq!(next_size(1_000, SLICE * 2), 500);
        // Never by more than 4 at once, never to nothing, never past the largest number.
        assert_eq!(next_size(1_000, Duration::ZERO), 4_000);
        assert_eq!(next_size(1_000, SLICE * 1_000), 250);
        assert_eq!(next_size(1, SLICE * 1_000), 1);
        assert_eq!(next_size(u64::MAX, Duration::ZERO), u64::MAX);
    }

    #[test]
    fn a_better_answer_waits_for_its_turn_and_is_not_forgotten() {
        let best = |score| Progress {
            best: Some(Found {
                answer: Json::from(score),
                score,
            }),
            ..Progress::default()
        };
        let mut report = Report::default();
        let mut told = |progress, last, later: Duration| {
            report.sent = report.sent.and_then(|sent| sent.checked_sub(later));
            match report.choose(progress, last).unwrap() {
                Some(Said::Answer { score, answer, .. }) => {
                    assert_eq!(answer, format!("{score}\n").into_bytes());
                    Some(score)
                }
                Some(_) => Some(0),
                None => None,
            }
        };
        let now = Duration::ZERO;
        assert_eq!(told(best(5), false, now), Some(5), "the first one at once");
        for score in [6, 8, 7] {
            assert_eq!(told(best(score), false, now), None);
        }
        assert_eq!(told(Progress::default(), false, now), None);
        let turn = told(Progress::default(), false, BETWEEN_ANSWERS);
        assert_eq!(turn, Some(8), "the best one, said once by the search");
        // Then only that it goes on, and that not too often.
        assert_eq!(told(best(8), false, BETWEEN_ANSWERS), None);
        assert_eq!(told(best(8), false, BETWEEN_PROGRESS), Some(0));
        // At the end nothing waits, and nothing is said twice.
        assert_eq!(told(best(9), true, now), Some(9));
        assert_eq!(told(best(9), true, now), Some(0));
    }
}
