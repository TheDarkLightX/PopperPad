//! What the tests of real children share.

use popperpad_commons::Json;
use popperpad_helper::worker::{End, Job, Limits, Note, Report, Workers};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const CHILD: &str = env!("CARGO_BIN_EXE_popperpad-helper-child");
/// Other programs may keep every core busy while these tests run.
pub const PATIENT: Duration = Duration::from_secs(60);

/// Children without the listed locks. Most tests leave off the low priority, or they would take as long as the
/// other programs on this computer want.
pub fn workers(without: &str) -> Workers {
    Workers::with(PathBuf::from(CHILD), vec![format!("without={without}")])
}

pub fn job(family: &str, params: Json) -> Job {
    Job {
        id: "a".into(),
        family: family.into(),
        params,
        shard: None,
        start: None,
        seed: 0,
    }
}

pub const LIMITS: Limits = Limits {
    cpu_seconds: 20,
    memory: 256 << 20,
    share: 100,
};

/// All notes until the end of a job, and that end.
pub fn finish(workers: &mut Workers) -> (Vec<Report>, End) {
    let (mut reports, since) = (Vec::new(), Instant::now());
    loop {
        for Note { id, report } in workers.poll() {
            assert_eq!(id, "a");
            match report {
                Report::Ended(end) => {
                    assert!(
                        workers.running().is_empty(),
                        "an ended job is no longer there"
                    );
                    return (reports, end);
                }
                report => reports.push(report),
            }
        }
        assert!(since.elapsed() < PATIENT, "no end after {reports:?}");
        sleep(Duration::from_millis(2));
    }
}

pub fn run(without: &str, family: &str, params: Json) -> (Vec<Report>, End) {
    let mut workers = workers(without);
    workers
        .start(job(family, params), LIMITS)
        .expect("it starts");
    finish(&mut workers)
}

/// What the owner is told, once the computer had time to find out.
pub fn promises(workers: &mut Workers) -> Vec<String> {
    let since = Instant::now();
    loop {
        let told = workers.protections();
        if !told[0].starts_with("This computer is too busy") {
            return told;
        }
        assert!(since.elapsed() < PATIENT);
    }
}
