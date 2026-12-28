//! Real children, honest and hostile, watched from outside.

mod run;

use popperpad_commons::{object, Json};
use popperpad_helper::worker::{End, Job, Limits, Note, Report, Workers};
use popperpad_kernels::read_answer;
use run::{finish, job, promises, run, workers, LIMITS, PATIENT};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

fn end(family: &str) -> End {
    run("idle", family, object! {}).1
}

fn busy(workers: &mut Workers) -> Duration {
    let since = Instant::now();
    loop {
        workers.poll();
        let used = workers.running()["a"];
        if used > Duration::from_millis(50) {
            return used;
        }
        assert!(since.elapsed() < PATIENT, "it does not run");
        sleep(Duration::from_millis(5));
    }
}

// --- honest jobs ---

#[test]
fn a_job_reports_better_answers_and_ends() {
    let (reports, end) = run("idle", "test-count", object! {"steps" => 50});
    assert_eq!(end, End::Over);
    let scores: Vec<u64> = reports
        .iter()
        .filter_map(|report| match report {
            Report::Answer { score, answer, .. } => {
                assert_eq!(read_answer(answer).unwrap(), Json::from(vec![*score]));
                Some(*score)
            }
            _ => None,
        })
        .collect();
    assert!(
        scores.windows(2).all(|pair| pair[0] < pair[1]),
        "{scores:?}"
    );
    // The search said it once, in a step whose turn to be sent may have been later.
    assert_eq!(scores.last(), Some(&10));
}

#[test]
fn the_search_gets_exactly_what_was_asked() {
    // Answers may hold negative numbers, and settings, which stand in the lines of the commons, may not.
    let least = 1 - (1_i64 << 53);
    let start = object! {"a" => vec![-1_i64, 1, 0, least], "b" => Json::Null};
    let asked = Job {
        params: object! {"text" => "ü\n\"\\[[[", "big" => (1_u64 << 53) - 1},
        shard: Some(41),
        start: Some(start.clone()),
        seed: u64::MAX,
        ..job("test-echo", Json::Null)
    };
    let mut workers = workers("idle");
    workers.start(asked.clone(), LIMITS).unwrap();
    let (reports, end) = finish(&mut workers);
    assert_eq!(end, End::Over);
    let [Report::Answer {
        score: 7, answer, ..
    }] = reports.as_slice()
    else {
        panic!("{reports:?}")
    };
    let told = object! {
        "params" => asked.params.clone(), "seed" => u64::MAX.to_string(), "shard" => 41_u64, "start" => start,
    };
    assert!(read_answer(answer).unwrap().py_eq(&told));
    // A number that no answer may hold is refused before anything starts.
    let start = Some(Json::from(least - 1));
    assert!(workers.start(Job { start, ..asked }, LIMITS).is_err());
}

#[test]
fn every_real_problem_runs_behind_the_locks() {
    let mut workers = workers("idle");
    for family in popperpad_kernels::all() {
        let params = family.example();
        let dealt = family.cut(&params).is_ok();
        let job = Job {
            shard: dealt.then_some(0),
            ..job(family.name(), params.clone())
        };
        workers.start(job.clone(), LIMITS).unwrap();
        let enough = Duration::from_millis(300);
        let (since, mut reports, mut end) = (Instant::now(), Vec::new(), None);
        while end.is_none() && workers.running()["a"] < enough {
            assert!(since.elapsed() < PATIENT);
            sleep(Duration::from_millis(5));
            for note in workers.poll() {
                match note.report {
                    Report::Ended(why) => end = Some(why),
                    report => reports.push(report),
                }
            }
        }
        workers.stop("a");
        // Some problems have no search here, and then the child says the same as a call without it.
        if let Err(error) = family.find(&params, job.shard, job.seed, None) {
            assert_eq!(end, Some(End::Refused(error.message)), "{}", family.name());
            continue;
        }
        assert!(
            matches!(end, None | Some(End::Over)),
            "{}: {end:?}",
            family.name()
        );
        assert!(!reports.is_empty(), "{}", family.name());
        for report in reports {
            let Report::Answer { score, answer, .. } = report else {
                continue;
            };
            let answer = read_answer(&answer).unwrap();
            let checked = family.check(&params, job.shard, &answer, None);
            assert_eq!(checked, Ok(score), "{}", family.name());
        }
    }
}

#[test]
fn jobs_run_side_by_side_and_names_are_used_once() {
    let mut workers = workers("idle");
    for id in ["a", "b", "c"] {
        let job = Job {
            id: id.into(),
            ..job("test-spin", object! {})
        };
        workers.start(job.clone(), LIMITS).unwrap();
        assert_eq!(
            workers.start(job, LIMITS).unwrap_err().message,
            "a job of that name is running"
        );
    }
    assert_eq!(workers.running().len(), 3);
    workers.stop("b");
    workers.stop("nobody");
    assert_eq!(
        workers.running().into_keys().collect::<Vec<_>>(),
        ["a", "c"]
    );
    workers.close();
    assert!(workers.running().is_empty());
    assert_eq!(workers.poll(), []);
    workers
        .start(job("test-echo", object! {}), LIMITS)
        .expect("a new one may start");
}

#[test]
fn a_job_that_cannot_run_is_refused_before_it_starts() {
    let mut workers = workers("idle");
    let good = job("test-echo", object! {});
    let mut refused = |job: &Job, limits: Limits| {
        assert!(workers.start(job.clone(), limits).is_err());
        assert!(workers.running().is_empty());
    };
    refused(
        &good,
        Limits {
            cpu_seconds: 0,
            ..LIMITS
        },
    );
    refused(
        &good,
        Limits {
            cpu_seconds: u64::MAX,
            ..LIMITS
        },
    );
    refused(
        &good,
        Limits {
            memory: 0,
            ..LIMITS
        },
    );
    refused(
        &good,
        Limits {
            memory: (64 << 20) - 1,
            ..LIMITS
        },
    );
    refused(&good, Limits { share: 0, ..LIMITS });
    refused(
        &good,
        Limits {
            share: 101,
            ..LIMITS
        },
    );
    refused(
        &Job {
            id: String::new(),
            ..good.clone()
        },
        LIMITS,
    );
    refused(
        &Job {
            id: "x".repeat(129),
            ..good.clone()
        },
        LIMITS,
    );
    refused(
        &Job {
            params: Json::Float(0.5),
            ..good.clone()
        },
        LIMITS,
    );
    refused(
        &Job {
            params: Json::from("x".repeat(3 << 20)),
            ..good
        },
        LIMITS,
    );
    let mut nowhere = Workers::with("/nowhere/at/all".into(), Vec::new());
    assert!(nowhere.start(job("test-echo", object! {}), LIMITS).is_err());
    assert_eq!(nowhere.protections().len(), 1);
}

#[test]
fn a_refusal_arrives_in_words() {
    let refused = |words: &str| End::Refused(words.into());
    assert_eq!(end("test-refuse"), refused("these settings are  wrong"));
    assert_eq!(
        end("no-such-problem"),
        refused("this version does not know that problem")
    );
}

// --- limits ---

#[test]
fn a_job_ends_when_its_time_is_used_up() {
    for family in ["test-steady", "test-spin"] {
        let mut workers = workers("idle");
        workers
            .start(
                job(family, object! {}),
                Limits {
                    cpu_seconds: 1,
                    ..LIMITS
                },
            )
            .unwrap();
        let (_, end) = finish(&mut workers);
        assert_eq!(end, End::Time, "{family}");
        let used = workers.spent();
        assert!(
            (950..2_500).contains(&used.as_millis()),
            "{family}: {used:?}"
        );
    }
}

#[test]
fn a_job_cannot_take_more_memory_than_it_may() {
    let mut workers = workers("idle");
    workers.start(job("test-eat", object! {}), LIMITS).unwrap();
    let (since, mut most) = (Instant::now(), 0);
    let end = loop {
        if let Some(status) = workers
            .pid("a")
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/status")).ok())
        {
            let peak = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
            let peak =
                peak.and_then(|line| line.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok());
            most = most.max(peak.unwrap_or(0) << 10);
        }
        if let Some(Note {
            report: Report::Ended(end),
            ..
        }) = workers.poll().pop()
        {
            break end;
        }
        assert!(since.elapsed() < PATIENT);
    };
    assert_eq!(end, End::Memory);
    assert!(most <= LIMITS.memory, "{most}");
}

#[test]
fn a_job_that_runs_out_of_memory_says_so_however_it_was_used() {
    assert_eq!(end("test-nibble"), End::Memory);
    assert_eq!(end("test-deep"), End::Memory);
}

#[test]
fn a_share_is_kept_and_can_be_changed_while_the_job_runs() {
    let mut workers = workers("idle");
    workers
        .start(
            job("test-steady", object! {}),
            Limits {
                share: 20,
                ..LIMITS
            },
        )
        .unwrap();
    let used_in = |workers: &mut Workers, time: Duration| {
        let (before, since) = (busy(workers), Instant::now());
        sleep(time);
        (workers.running()["a"] - before).as_secs_f64() / since.elapsed().as_secs_f64()
    };
    let gentle = used_in(&mut workers, Duration::from_secs(1));
    assert!(gentle < 0.27, "{gentle}");
    workers.share(100);
    // Compared with itself, because other programs take their part too.
    let full = used_in(&mut workers, Duration::from_secs(1));
    assert!(full > 1.5 * gentle, "{full} after {gentle}");
    workers.share(10);
    sleep(Duration::from_millis(100));
    let least = used_in(&mut workers, Duration::from_secs(1));
    assert!(least < 0.15, "{least}");
}

#[test]
fn a_pause_uses_no_processor_time_and_loses_nothing() {
    let mut workers = workers("idle");
    workers
        .start(job("test-steady", object! {}), LIMITS)
        .unwrap();
    busy(&mut workers);
    workers.pause();
    sleep(Duration::from_millis(20));
    let at = workers.running()["a"];
    sleep(Duration::from_secs(1));
    assert_eq!(workers.running()["a"], at);
    workers
        .start(
            Job {
                id: "b".into(),
                ..job("test-spin", object! {})
            },
            LIMITS,
        )
        .unwrap();
    sleep(Duration::from_millis(300));
    workers.poll();
    let started = workers.running()["b"];
    assert!(
        started < Duration::from_millis(100),
        "a new job waits too: {started:?}"
    );
    workers.resume();
    let since = Instant::now();
    while workers.running()["a"] <= at + Duration::from_millis(50)
        || workers.running()["b"] <= started
    {
        assert!(since.elapsed() < PATIENT);
        assert!(workers
            .poll()
            .iter()
            .all(|note| !matches!(note.report, Report::Ended(_))));
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn stop_means_gone_within_a_second_whatever_the_job_does() {
    for (without, family) in [
        ("idle", "test-spin"),
        ("idle", "test-eat"),
        ("idle", "test-flood"),
        ("idle", "test-answers"),
        ("idle,calls", "test-shut"),
        ("", "test-steady"),
    ] {
        for paused in [false, true] {
            let mut workers = workers(without);
            workers.start(job(family, object! {}), LIMITS).unwrap();
            let pid = workers.pid("a").unwrap();
            sleep(Duration::from_millis(50));
            if paused {
                workers.pause();
            }
            let since = Instant::now();
            workers.stop("a");
            assert!(since.elapsed() < Duration::from_secs(1), "{family}");
            assert!(!Path::new(&format!("/proc/{pid}")).exists(), "{family}");
        }
    }
}

// --- children that lie ---

#[test]
fn a_child_that_breaks_or_lies_ends_its_job_and_nothing_else() {
    for family in [
        "test-panic",
        "test-panic-early",
        "test-exit",
        "test-float",
        "test-huge",
        "test-nested",
        "test-garbage",
        "test-lie",
        "test-late-ready",
        "test-flood",
    ] {
        assert_eq!(end(family), End::Broke, "{family}");
    }
}

#[test]
fn a_child_that_closes_its_pipe_is_ended() {
    let (_, end) = run("idle,calls", "test-shut", object! {});
    assert_eq!(end, End::Broke);
}

#[test]
fn many_better_answers_become_a_few_notes() {
    let mut workers = workers("idle");
    workers
        .start(job("test-answers", object! {}), LIMITS)
        .unwrap();
    busy(&mut workers);
    let (since, mut answers) = (Instant::now(), Vec::new());
    while since.elapsed() < Duration::from_secs(2) {
        answers.extend(workers.poll());
        sleep(Duration::from_millis(5));
    }
    assert!((2..=9).contains(&answers.len()), "{}", answers.len());
}

#[test]
fn the_owner_is_told_what_really_holds() {
    let told = promises(&mut workers("idle"));
    if cfg!(target_os = "linux") {
        let only = "A job can only calculate: it cannot open a file, use the internet or start another program.";
        assert!(told.iter().any(|line| line == only), "{told:?}");
    }
    let told = promises(&mut workers("idle,calls,files"));
    let gap = "This system has no lock that keeps a job off the internet.";
    assert!(told.iter().any(|line| line == gap), "{told:?}");
    assert!(
        !told.iter().any(|line| line.contains("cannot open")),
        "{told:?}"
    );
}
