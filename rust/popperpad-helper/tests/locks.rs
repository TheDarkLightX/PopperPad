//! What holds a hostile child, seen from inside and from outside.
#![cfg(target_os = "linux")]

mod run;

use popperpad_commons::{object, Json};
use popperpad_helper::worker::{End, Limits, Report, Workers};
use popperpad_kernels::read_answer;
use run::{finish, job, promises, run, workers, CHILD, LIMITS, PATIENT};
use rustix::io::{fcntl_getfd, fcntl_setfd, FdFlags};
use rustix::process::{kill_process, Pid, Signal};
use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The score of the only answer.
fn score(without: &str, family: &str, params: Json) -> u64 {
    match run(without, family, params) {
        (reports, End::Over) => match reports.as_slice() {
            [Report::Answer { score, .. }] => *score,
            _ => panic!("{reports:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn exists(pid: u32) -> bool {
    // A process that is gone but not waited for is a zombie: it has no memory and no command line any more.
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| !line.is_empty())
}

fn gone_within(pid: u32, time: Duration) -> bool {
    let since = Instant::now();
    while exists(pid) {
        if since.elapsed() > time {
            return false;
        }
        sleep(Duration::from_millis(2));
    }
    true
}

/// What a job can do without the last lock shows what the others hold alone, and what it can do without all of them
/// shows that the test would notice.
#[test]
fn each_lock_holds_by_itself() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = object! {"port" => u64::from(listener.local_addr().unwrap().port())};
    let none = "idle,calls,files,writes,forks";
    for (family, params, other) in [
        ("test-open", object! {}, Some("idle,calls,writes,forks")),
        ("test-write", object! {}, Some("idle,calls,writes,forks")),
        ("test-connect", port, None),
        ("test-fork", object! {}, None),
        ("test-thread", object! {}, None),
    ] {
        assert_eq!(
            run("idle", family, params.clone()).1,
            End::Barred,
            "{family}"
        );
        assert_eq!(
            score(none, family, params.clone()),
            1,
            "{family} without locks"
        );
        if let Some(without) = other {
            assert_eq!(
                score(without, family, params),
                0,
                "{family} without {without}"
            );
        }
    }
    _ = std::fs::remove_file("/tmp/popperpad-test-write");
    assert_eq!(
        run("idle,calls,files", "test-write", object! {}).1,
        End::Barred,
        "no byte into a file"
    );
    assert_eq!(
        std::fs::metadata("/tmp/popperpad-test-write")
            .unwrap()
            .len(),
        0
    );
    _ = std::fs::remove_file("/tmp/popperpad-test-write");
    // The parent is this test, so this one is only tried with the lock.
    assert_eq!(run("idle", "test-kill", object! {}).1, End::Barred);
}

/// Most people are not the administrator, for whom a few things work differently.
#[test]
fn the_locks_hold_for_an_ordinary_user_too() {
    let folder = tempfile::tempdir().unwrap();
    let mut program = PathBuf::from(CHILD);
    if rustix::process::getuid().is_root() {
        std::fs::set_permissions(folder.path(), Permissions::from_mode(0o755)).unwrap();
        let (child, start) = (folder.path().join("child"), folder.path().join("start"));
        std::fs::copy(CHILD, &child).unwrap();
        let line = "exec /usr/bin/setpriv --reuid=65534 --regid=65534 --clear-groups";
        std::fs::write(
            &start,
            format!("#!/bin/sh\n{line} {} \"$@\"\n", child.display()),
        )
        .unwrap();
        std::fs::set_permissions(&start, Permissions::from_mode(0o755)).unwrap();
        program = start;
        if !Path::new("/usr/bin/setpriv").exists() {
            return;
        }
    }
    let run = |without: &str, family: &str| {
        let mut workers = Workers::with(program.clone(), vec![format!("without={without}")]);
        workers.start(job(family, object! {}), LIMITS).unwrap();
        finish(&mut workers)
    };
    let score = |without: &str, family: &str| match run(without, family) {
        (reports, End::Over) => match reports.as_slice() {
            [Report::Answer { score, .. }] => *score,
            _ => panic!("{reports:?}"),
        },
        other => panic!("{other:?}"),
    };
    assert_eq!(run("", "test-echo").1, End::Over);
    for family in ["test-open", "test-fork", "test-thread", "test-kill"] {
        assert_eq!(run("idle", family).1, End::Barred, "{family}");
    }
    for family in ["test-fork", "test-thread"] {
        assert_eq!(score("idle,calls,files,writes", family), 0, "{family}");
        assert_eq!(
            score("idle,calls,files,writes,forks", family),
            1,
            "{family}"
        );
    }
    assert_eq!(score("idle,calls,writes,forks", "test-open"), 0);
    assert_eq!(run("idle", "test-eat").1, End::Memory);
    let mut workers = Workers::with(program, vec!["without=calls,files".into()]);
    let line = "A job cannot start another program beside itself.".to_owned();
    assert!(promises(&mut workers).contains(&line));
    // The system does not count the programs of the administrator, so that limit holds nobody there.
    let mine = promises(&mut run::workers("idle,calls,files"));
    assert_eq!(mine.contains(&line), !rustix::process::getuid().is_root());
}

#[test]
fn a_child_gets_no_environment_no_files_and_an_empty_folder() {
    let file = std::fs::File::open("/etc/hostname")
        .or_else(|_| std::fs::File::open("/etc/passwd"))
        .unwrap();
    // As if some library had forgotten to keep it to itself.
    fcntl_setfd(&file, FdFlags::empty()).unwrap();
    assert!(!fcntl_getfd(&file).unwrap().contains(FdFlags::CLOEXEC));
    let fd = object! {"fd" => u64::from(file.as_raw_fd().unsigned_abs())};
    assert_eq!(score("idle,calls,files", "test-fd", fd), 0);
    let (reports, end) = run("idle,calls,files", "test-look", object! {});
    assert_eq!(end, End::Over);
    let [Report::Answer { answer, .. }] = reports.as_slice() else {
        panic!("{reports:?}")
    };
    // Its folder cannot even be listed: it is gone, or no more descriptors are left.
    let seen = read_answer(answer).unwrap();
    assert!(
        [Json::from(vec![0_u64, 0]), Json::from(vec![0_u64, 99])].contains(&seen),
        "{seen:?}"
    );
}

#[test]
fn the_system_agrees_that_the_locks_are_on() {
    let mut workers = workers("");
    workers
        .start(
            job("test-steady", object! {}),
            Limits {
                share: 10,
                ..LIMITS
            },
        )
        .unwrap();
    let (pid, since) = (workers.pid("a").unwrap(), Instant::now());
    let status = || -> BTreeMap<String, String> {
        let text = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let rows = text.lines().filter_map(|line| line.split_once(":\t"));
        rows.map(|(name, value)| (name.to_owned(), value.trim().to_owned()))
            .collect()
    };
    while status()["Seccomp"] != "2" {
        assert!(since.elapsed() < PATIENT);
        sleep(Duration::from_millis(5));
    }
    let status = status();
    assert_eq!(status["Name"], "popperpad-job");
    assert_eq!(status["NoNewPrivs"], "1");
    assert_eq!(status["Threads"], "1");
    // Not on every system. Without it, the job would get as much time as a whole session of the owner's programs.
    if let Ok(group) = std::fs::read_to_string(format!("/proc/{pid}/autogroup")) {
        assert!(group.ends_with(" nice 19\n"), "{group}");
    }
    assert_eq!(status["CapEff"], "0000000000000000");
    assert_eq!(status["CapPrm"], "0000000000000000");
    let limits = std::fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let limit = |name: &str| {
        let line = limits
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap();
        line.split_whitespace()
            .take(2)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(limit("Max cpu time"), ["21", "22"]);
    assert_eq!(limit("Max file size"), ["0", "0"]);
    assert_eq!(limit("Max core file size"), ["1", "1"]);
    assert_eq!(limit("Max open files"), ["3", "3"]);
    assert_eq!(limit("Max processes"), ["0", "0"]);
    assert_eq!(
        limit("Max address space"),
        [LIMITS.memory.to_string(), LIMITS.memory.to_string()]
    );
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    // Counted from the third: session, nice, and the scheduling class, where 5 is the idle one.
    assert_eq!(
        (fields[3], fields[16], fields[38]),
        (pid.to_string().as_str(), "19", "5")
    );
    assert_eq!(
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .count(),
        3
    );
}

/// Only possible where the locks fail.
#[test]
fn what_a_job_started_ends_with_it() {
    for quiet in [false, true] {
        let mut workers = workers("idle,calls,files,writes,forks");
        workers
            .start(job("test-brood", object! {}), LIMITS)
            .unwrap();
        let since = Instant::now();
        let started = loop {
            assert!(since.elapsed() < PATIENT);
            sleep(Duration::from_millis(5));
            if let Some(Report::Answer { answer, .. }) =
                workers.poll().pop().map(|note| note.report)
            {
                break read_answer(&answer).unwrap().as_u64().unwrap() as u32;
            }
        };
        assert!(exists(started));
        if quiet {
            // The job itself is gone, and what it started still holds its pipe.
            let pid = Pid::from_raw(workers.pid("a").unwrap() as i32).unwrap();
            kill_process(pid, Signal::KILL).unwrap();
            assert_eq!(finish(&mut workers).1, End::Broke);
        } else {
            workers.stop("a");
        }
        assert!(gone_within(started, Duration::from_secs(1)));
    }
}

#[test]
fn jobs_end_with_a_parent_that_is_killed() {
    for mode in ["busy", "paused", "held"] {
        let mut parent = Command::new(CHILD)
            .args(["parent", mode])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (mut line, since) = (String::new(), Instant::now());
        BufReader::new(parent.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let pid: u32 = line.trim().parse().unwrap();
        // A program that is just being loaded looks like one that is gone.
        while !exists(pid) {
            assert!(since.elapsed() < PATIENT, "{mode}");
            sleep(Duration::from_millis(1));
        }
        let folder = std::fs::read_link(format!("/proc/{pid}/cwd")).unwrap();
        parent.kill().unwrap();
        parent.wait().unwrap();
        // Nobody is left to hurry it, and with its priority it may wait for the processor to end on.
        assert!(gone_within(pid, Duration::from_secs(10)), "{mode}");
        assert!(!folder.exists(), "{mode}");
    }
}
