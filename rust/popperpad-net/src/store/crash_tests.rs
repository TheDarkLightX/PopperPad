//! A real child process is killed at every step of a first start, of writing a line and of a restore. Whatever it
//! leaves on the disk has to be whole, and nobody is asked anything because of it.

use super::*;
use popperpad_core::object;
use rustix::process::{getpid, kill_process, Signal};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const HOME: &str = "POPPERPAD_CRASH_HOME";
const STOP: &str = "POPPERPAD_CRASH_AT";
static STEPS: AtomicU64 = AtomicU64::new(0);

/// Dies here if this is the step to die at.
pub fn step() {
    let here = STEPS.fetch_add(1, Ordering::SeqCst) + 1;
    let stop = std::env::var(STOP).ok().and_then(|stop| stop.parse().ok());
    if stop == Some(here) {
        kill_process(getpid(), Signal::KILL).expect("the end");
    }
}

fn child(name: &str, home: &Path, stop: Option<u64>) -> Child {
    let exe = std::env::current_exe().expect("this test");
    let mut command = Command::new(exe);
    command
        .args(["--ignored", "--exact", "--nocapture"])
        .arg(format!("store::crash_tests::{name}"))
        .env(HOME, home)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(stop) = stop {
        command.env(STOP, stop.to_string());
    }
    command.spawn().expect("a child")
}

fn home_of_child() -> Option<PathBuf> {
    std::env::var_os(HOME).map(PathBuf::from)
}

const WORDS: &str = "legal winner thank year wave sausage worth useful legal winner thank yellow";

fn page(n: u64) -> Vec<u8> {
    format!("page {n}").into_bytes()
}

fn write(store: &Store, n: u64) -> Result<Arc<Entry>> {
    let body = object! {"n" => n, "page" => Ref::of(&page(n))};
    let salt = [("salt", &*n.to_string(), n.to_be_bytes().to_vec())];
    store.append("settle", body, 100 + n, &[page(n)], &salt)
}

/// Every line has its page and its secret, and there is no secret or page of a line that is not there.
fn whole(store: &Store) -> u64 {
    let lines = store.feed(&store.me().id, 0, 99).expect("a feed");
    let count = lines.len() as u64;
    for n in 0..count {
        assert_eq!(
            store.blob(&Ref::of(&page(n))).expect("a store").as_deref(),
            Some(&page(n)[..])
        );
        assert_eq!(
            store.private("salt", &n.to_string()),
            Ok(Some(n.to_be_bytes().to_vec()))
        );
    }
    assert_eq!(store.has_blob(&Ref::of(&page(count))), Ok(false));
    assert_eq!(store.private("salt", &count.to_string()), Ok(None));
    super::tests::audit(store);
    count
}

#[test]
#[ignore = "the child of the next test"]
fn first_start_and_two_lines() {
    let Some(home) = home_of_child() else { return };
    let store = open_home(&home).expect("a store");
    for n in 0..2 {
        write(&store, n).expect("a line");
    }
}

#[test]
fn a_program_killed_at_any_step_leaves_a_line_whole_or_not_at_all() {
    let mut counts = BTreeSet::new();
    let mut stop = 1;
    loop {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        let ended = child("first_start_and_two_lines", &home, Some(stop))
            .wait()
            .expect("a child");
        let store = open_home(&home).unwrap_or_else(|error| panic!("after step {stop}: {error}"));
        assert_eq!(store.unsure(), Ok(None), "after step {stop}");
        let count = whole(&store);
        counts.insert(count);
        write(&store, count).unwrap_or_else(|error| panic!("after step {stop}: {error}"));
        assert_eq!(whole(&store), count + 1);
        if ended.success() {
            break;
        }
        stop += 1;
    }
    println!("killed at each of {} steps", stop - 1);
    assert!(stop > 30, "only {stop} steps");
    assert_eq!(counts, BTreeSet::from([0, 1, 2]));
}

#[test]
#[ignore = "the child of the next test"]
fn restoring() {
    let Some(home) = home_of_child() else { return };
    let store = open_home(&home).expect("a store");
    identity::prepare(store.folder(), WORDS).expect("twelve words");
    drop(store);
    open_home(&home).expect("a store");
}

#[test]
fn a_restore_killed_at_any_step_is_finished_or_never_happened() {
    let restored = Me::of(crate::words::read(WORDS).expect("twelve words")).id;
    let (mut before, mut after) = (0, 0);
    let mut stop = 1;
    loop {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        let store = open_home(&home).expect("a store");
        let old = store.me().id;
        write(&store, 0).expect("a line");
        drop(store);
        let ended = child("restoring", &home, Some(stop))
            .wait()
            .expect("a child");
        let store = open_home(&home).unwrap_or_else(|error| panic!("after step {stop}: {error}"));
        if store.me().id == old {
            before += 1;
            assert_eq!(
                (store.unsure(), whole(&store)),
                (Ok(None), 1),
                "after step {stop}"
            );
        } else {
            after += 1;
            assert_eq!(
                (store.me().id, store.unsure()),
                (restored, Ok(Some(Unsure::Restored)))
            );
            assert!(
                home.join(format!("me-{old}.json")).exists(),
                "the old key is kept"
            );
            assert_eq!(store.known(None), Ok(vec![old]));
        }
        drop(store);
        assert!(!home.join("next.json").exists(), "after step {stop}");
        if ended.success() {
            break;
        }
        stop += 1;
    }
    assert!(before > 3 && after > 10, "{before} before, {after} after");
}

#[test]
#[ignore = "the child of the next test"]
fn writing_without_end() {
    let Some(home) = home_of_child() else { return };
    let store = open_home(&home).expect("a store");
    let mut n = store
        .head(&store.me().id)
        .expect("a store")
        .map_or(0, |head| head.seq + 1);
    loop {
        write(&store, n).expect("a line");
        println!("written {n}");
        n += 1;
    }
}

#[test]
fn what_was_said_to_be_written_is_there_after_a_kill() {
    let folder = tempfile::tempdir().expect("a folder");
    let home = folder.path().join("home");
    let mut last = 0;
    for round in 0..8_u64 {
        let mut child = child("writing_without_end", &home, None);
        let mut said = BufReader::new(child.stdout.take().expect("its words")).lines();
        let first = said.find_map(|line| line.ok()?.strip_prefix("written ")?.parse::<u64>().ok());
        let mut promised = first.expect("a first line");
        std::thread::sleep(Duration::from_micros(900 * round * round));
        child.kill().expect("a child");
        child.wait().expect("a child");
        // What it said before it was killed is still in the pipe.
        for line in said.map_while(Result::ok) {
            let number = line
                .strip_prefix("written ")
                .and_then(|number| number.parse().ok());
            promised = number.unwrap_or(promised);
        }
        let store = open_home(&home).expect("a store");
        assert_eq!(store.unsure(), Ok(None));
        let head = store
            .head(&store.me().id)
            .expect("a store")
            .expect("a feed");
        assert!(
            head.seq == promised || head.seq == promised + 1,
            "{} for {promised}",
            head.seq
        );
        assert!(head.seq > last || round == 0);
        last = head.seq;
        super::tests::audit(&store);
    }
}
