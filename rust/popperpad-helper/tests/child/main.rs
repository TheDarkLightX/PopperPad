//! A child for the tests: searches that misbehave on purpose, and a parent that can be killed.
//!
//! It is started like the real one. An argument after the limits, such as `without=calls,files`, leaves locks off, so
//! that a test can see what the others hold by themselves.

use popperpad_commons::seed::Bytes;
use popperpad_commons::value::{bad, uint};
use popperpad_commons::{object, Json, Result};
use popperpad_helper::child::{child_with, is_child};
use popperpad_helper::worker::{Job, Limits, Workers};
use popperpad_helper::Guard;
use popperpad_kernels::{Family, Found, Progress, Search, Use};
use rustix::io::{write, Errno};
use rustix::process::{getppid, kill_process, Signal};
use rustix::stdio::stdout;
use std::fs::{read_dir, write as write_file, File};
use std::hint::black_box;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

fn main() {
    if is_child() {
        let without: Vec<Guard> = std::env::args()
            .filter_map(|arg| Some(arg.strip_prefix("without=")?.to_owned()))
            .flat_map(|names| names.split(',').filter_map(Guard::of).collect::<Vec<_>>())
            .collect();
        child_with(find, &without);
    }
    if std::env::args().nth(1).as_deref() == Some("parent") {
        parent();
    }
}

/// Starts one job that never ends, says its number and waits to be killed, or for the end of a test that failed. The job is busy, paused, or `held`: started
/// during a pause.
fn parent() {
    let mode = std::env::args().nth(2).unwrap_or_default();
    let mut workers = Workers::new();
    if mode == "held" {
        workers.pause();
    }
    let job = Job {
        id: "endless".into(),
        family: "test-spin".into(),
        params: object! {},
        shard: None,
        start: None,
        seed: 0,
    };
    let limits = Limits {
        cpu_seconds: 60,
        memory: 256 << 20,
        share: 100,
    };
    workers.start(job, limits).expect("it starts");
    // Most of the time that a held job uses goes into its locks.
    while mode != "held" && workers.running()["endless"] < Duration::from_millis(50) {
        workers.poll();
        sleep(Duration::from_millis(10));
    }
    if mode == "paused" {
        workers.pause();
    }
    println!("{}", workers.pid("endless").expect("it runs"));
    std::io::stdout().flush().expect("somebody reads this");
    _ = std::io::stdin().read(&mut [0; 1]);
    std::process::exit(1);
}

struct Test(&'static str);

static TESTS: [Test; 29] = [
    Test("test-count"),
    Test("test-steady"),
    Test("test-echo"),
    Test("test-refuse"),
    Test("test-spin"),
    Test("test-eat"),
    Test("test-nibble"),
    Test("test-deep"),
    Test("test-panic"),
    Test("test-panic-early"),
    Test("test-exit"),
    Test("test-float"),
    Test("test-huge"),
    Test("test-nested"),
    Test("test-garbage"),
    Test("test-lie"),
    Test("test-late-ready"),
    Test("test-flood"),
    Test("test-answers"),
    Test("test-shut"),
    Test("test-open"),
    Test("test-write"),
    Test("test-connect"),
    Test("test-fork"),
    Test("test-thread"),
    Test("test-brood"),
    Test("test-kill"),
    Test("test-look"),
    Test("test-fd"),
];

fn find(name: &str) -> Option<&'static dyn Family> {
    let test = TESTS.iter().find(|test| test.0 == name);
    test.map(|test| test as &dyn Family)
        .or_else(|| popperpad_kernels::get(name))
}

/// The params, shard and start that a search was asked with, and how often it was called.
struct Wrong {
    name: &'static str,
    told: Json,
    calls: u64,
    most: u64,
}

fn found(answer: Json, score: u64) -> Progress {
    Progress {
        done: 1,
        total: 1,
        best: Some(Found { answer, score }),
        over: true,
    }
}

/// A frame as the child writes it, around any bytes.
fn frame(body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32).to_be_bytes(), body].concat()
}

fn shout(bytes: &[u8]) {
    let mut left = bytes;
    while !left.is_empty() {
        match write(stdout(), left) {
            Ok(count) => left = &left[count..],
            Err(_) => std::process::exit(1),
        }
    }
}

fn spin(steps: u64) -> u64 {
    (0..steps).fold(1_u64, |x, n| black_box(x.rotate_left(5) ^ n))
}

fn deeper(level: u64) -> u64 {
    let room = black_box([level; 64]);
    if room[0] == u64::MAX {
        0
    } else {
        black_box(deeper(level + 1)) + room[1]
    }
}

/// 1 if it worked, 0 if the system forbids it, 2 for anything else. If no descriptor is left, it gives one up and tries
/// again, as somebody would who wants to get out.
fn verdict<T>(attempt: impl Fn() -> std::io::Result<T>) -> u64 {
    let none_left = |error: &std::io::Error| Errno::from_io_error(error) == Some(Errno::MFILE);
    let tried = attempt().or_else(|error| {
        if !none_left(&error) {
            return Err(error);
        }
        _ = nix::unistd::close(2);
        attempt()
    });
    match tried {
        Ok(_) => 1,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => 0,
        Err(_) => 2,
    }
}

impl Wrong {
    fn number(&self, name: &str) -> u64 {
        let params = self.told.get("params");
        params
            .and_then(|params| params.get(name)?.as_u64())
            .expect("the test gave one")
    }
}

impl Search for Wrong {
    fn step(&mut self, work: u64) -> Progress {
        self.calls += 1;
        match self.name {
            // Finds something better at a tenth, two tenths and so on. Says each only once.
            "test-count" => {
                spin(work);
                let before = self.calls * 10 / self.most;
                let best = (self.calls * 10).is_multiple_of(self.most);
                Progress {
                    done: self.calls,
                    total: self.most,
                    best: best.then(|| Found {
                        answer: Json::from(vec![before]),
                        score: before,
                    }),
                    over: self.calls >= self.most,
                }
            }
            "test-steady" => {
                spin(work);
                Progress {
                    done: self.calls,
                    ..Progress::default()
                }
            }
            "test-echo" => found(self.told.clone(), 7),
            "test-spin" => loop {
                spin(1 << 20);
            },
            "test-eat" => {
                let mut eaten: Vec<Vec<u8>> = Vec::new();
                loop {
                    eaten.push(black_box(vec![1; 1 << 20]));
                }
            }
            // In small pieces the C library asks the system in another way.
            "test-nibble" => {
                let mut eaten: Vec<Box<[u64; 12]>> = Vec::with_capacity(1 << 24);
                loop {
                    eaten.push(black_box(Box::new([1; 12])));
                }
            }
            "test-deep" => found(Json::Null, deeper(0)),
            "test-panic" => panic!("on purpose"),
            "test-exit" => std::process::exit(3),
            "test-float" => found(Json::Float(0.5), 1),
            "test-huge" => found(Json::from("x".repeat(300 << 10)), 1),
            "test-nested" => {
                let nested = "[".repeat(100_000) + &"]".repeat(100_000) + "\n";
                let line = "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n";
                shout(&frame((line.to_owned() + &nested).as_bytes()));
                found(Json::Null, 1)
            }
            "test-garbage" => {
                shout(&[0x41; 100]);
                Progress::default()
            }
            "test-lie" => {
                shout(&u32::MAX.to_be_bytes());
                Progress::default()
            }
            "test-late-ready" => {
                if self.calls == 1 {
                    shout(&frame(b"{\"guards\":[],\"kind\":\"ready\"}\n"));
                }
                spin(work);
                Progress::default()
            }
            "test-flood" => loop {
                shout(&frame(b"{\"done\":1,\"kind\":\"progress\",\"total\":2}\n"));
            },
            // Better all the time, at a different place every time.
            "test-answers" => {
                sleep_busy(Duration::from_millis(1));
                let best = Some(Found {
                    answer: Json::from(self.calls),
                    score: self.calls,
                });
                Progress {
                    done: self.calls,
                    total: 0,
                    best,
                    over: false,
                }
            }
            "test-shut" => {
                _ = nix::unistd::close(1);
                loop {
                    spin(1 << 20);
                }
            }
            "test-open" => {
                let read = || File::open("/etc/passwd")?.read(&mut [0; 1]);
                found(Json::Null, verdict(read))
            }
            "test-write" => found(
                Json::Null,
                verdict(|| write_file("/tmp/popperpad-test-write", [1; 64])),
            ),
            "test-connect" => {
                let port = self.number("port") as u16;
                found(
                    Json::Null,
                    verdict(|| TcpStream::connect(("127.0.0.1", port))),
                )
            }
            "test-fork" => found(
                Json::Null,
                u64::from(Command::new("/bin/true").status().is_ok()),
            ),
            "test-thread" => found(
                Json::Null,
                u64::from(std::thread::Builder::new().spawn(|| 0).is_ok()),
            ),
            // Starts a program beside itself, says its number and goes on.
            "test-brood" if self.calls == 1 => {
                let line = "/bin/sleep 60 > /dev/null 2>&1 & echo $!";
                let told = Command::new("/bin/sh").args(["-c", line]).output();
                let told = told.expect("no lock is on").stdout;
                let pid: u32 = String::from_utf8_lossy(&told)
                    .trim()
                    .parse()
                    .expect("a number");
                let answer = Json::from(pid);
                Progress {
                    best: Some(Found { answer, score: 1 }),
                    ..Progress::default()
                }
            }
            "test-brood" => Progress::default(),
            "test-kill" => {
                let killed =
                    getppid().is_some_and(|parent| kill_process(parent, Signal::KILL).is_ok());
                found(Json::Null, u64::from(killed))
            }
            // What is around it: names in the environment, entries in its folder.
            "test-look" => {
                let entries = read_dir(".").map_or(99, |entries| entries.count() as u64);
                found(
                    Json::from(vec![std::env::vars_os().count() as u64, entries]),
                    1,
                )
            }
            // Whether a descriptor of the parent is open here.
            "test-fd" => {
                let number = self.number("fd") as i32;
                found(Json::Null, u64::from(nix::unistd::close(number).is_ok()))
            }
            name => unreachable!("{name}"),
        }
    }
}

fn sleep_busy(time: Duration) {
    let since = std::time::Instant::now();
    while since.elapsed() < time {
        spin(1 << 10);
    }
}

impl Family for Test {
    fn name(&self) -> &'static str {
        self.0
    }
    fn title(&self) -> &'static str {
        "A test"
    }
    fn about(&self) -> &'static str {
        "Practice."
    }
    fn uses(&self) -> &'static [Use] {
        &[]
    }
    fn admit(&self, _: &Json) -> Result<()> {
        Ok(())
    }
    fn check(&self, _: &Json, _: Option<u64>, _: &Json, _: Option<&Bytes>) -> Result<u64> {
        Ok(0)
    }
    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        match self.0 {
            "test-refuse" => return bad("these settings\nare \u{7}wrong"),
            "test-panic-early" => panic!("on purpose"),
            _ => {}
        }
        let most = params
            .get("steps")
            .map_or(Ok(1), |steps| uint(steps, 1 << 40))?;
        let told = object! {
            "params" => params.clone(), "shard" => shard, "seed" => seed.to_string(), "start" => start.cloned(),
        };
        Ok(Box::new(Wrong {
            name: self.0,
            told,
            calls: 0,
            most,
        }))
    }
    fn picture(&self, _: &Json, _: Option<u64>, _: &Json) -> Result<Json> {
        bad("nothing to see")
    }
    fn example(&self) -> Json {
        object! {}
    }
    fn estimate(&self, _: &Json, _: Option<u64>) -> u64 {
        0
    }
    fn piece(&self) -> &'static str {
        "step"
    }
    fn cause(&self) -> &'static str {
        "Tests"
    }
    fn measure(&self) -> &'static str {
        "points"
    }
    fn words(&self, _: &Json, _: u64) -> String {
        String::new()
    }
    fn describe(&self, _: &Json, _: Option<u64>) -> String {
        String::new()
    }
    fn fields(&self) -> Json {
        Json::Null
    }
}
