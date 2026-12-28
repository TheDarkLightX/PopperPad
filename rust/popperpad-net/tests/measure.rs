//! Measurements, not checks: `cargo test --release -p popperpad-net --test measure -- --ignored --nocapture`.

mod common;

use common::{give, raw, status, Computer, Writer, NOW};
use popperpad_commons::name::Ref;
use popperpad_commons::object;
use popperpad_net::file::{export_file, import_file};
use std::time::{Duration, Instant};

/// Processor time of this program so far, in steps of 10 ms.
fn cpu() -> Duration {
    let text = std::fs::read_to_string("/proc/self/stat").expect("Linux");
    let after_name = text.rsplit(") ").next().expect("a name");
    let ticks = after_name.split(' ').skip(11).take(2);
    Duration::from_millis(
        10 * ticks
            .map(|field| field.parse::<u64>().expect("a number"))
            .sum::<u64>(),
    )
}

fn timed<T>(what: &str, count: usize, work: impl FnOnce() -> T) -> T {
    let (begin, before) = (Instant::now(), cpu());
    let out = work();
    let (wall, used) = (begin.elapsed(), cpu() - before);
    let each = wall.as_secs_f64() * 1e6 / count as f64;
    println!(
        "{what}: {wall:.2?} ({used:.2?} of processor time), {each:.1} us each, {:.0} per second",
        1e6 / each
    );
    out
}

/// Results of many players, each with a small answer of its own.
fn results(feeds: u32, each: u32) -> Vec<Vec<u8>> {
    let game = Ref::of(b"a game");
    let of = |who: u32| {
        let mut writer = Writer::new(who);
        let mut line = move |n: u32| {
            let answer = Ref::of(&[who.to_be_bytes(), n.to_be_bytes()].concat());
            writer.say(
                "result",
                object! {"answer" => answer, "game" => game, "round" => 3, "shard" => n},
            )
        };
        (0..each).map(&mut line).collect::<Vec<_>>()
    };
    (0..feeds).flat_map(of).collect()
}

#[test]
#[ignore = "a measurement"]
fn fifty_thousand_lines() {
    let lines = timed("sign 50,000 lines", 50_000, || results(100, 500));
    let bytes: usize = lines.iter().map(Vec::len).sum();
    println!("{} bytes in a line", bytes / lines.len());
    let (host, guest) = (Computer::new(), Computer::new());
    timed("take 50,000 lines in parts of 2,000", 50_000, || {
        lines.chunks(2_000).for_each(|part| give(&host.store, part));
    });
    let size = std::fs::metadata(host.store.folder().join("commons.db"))
        .expect("a file")
        .len();
    let used = host.store.sizes().expect("sizes").newcomers;
    println!(
        "the file has {} bytes for a line, we count {}",
        size / 50_000,
        used / 50_000
    );
    let relay = host.relay();
    guest.knows(relay.address());
    timed("a cold sync of 50,000 lines", 50_000, || {
        // On a busy machine one turn may end before the meeting does.
        let mut added = 0;
        while added < 50_000 {
            added += guest.meet().added;
        }
    });
    timed("a second turn", 1, || guest.meet());
    timed("again, all copies", 50_000, || {
        lines.chunks(2_000).for_each(|part| give(&host.store, part))
    });
    let game = popperpad_commons::name::Ref::of(b"a game");
    drop(timed("read a game of 50,000 lines", 50_000, || {
        host.store.of_game(&terms(game))
    }));
    drop(timed("read one feed of 500 lines", 500, || {
        host.store.feed(&Writer::new(1).me.id, 0, 999)
    }));
    let (_, some) = timed("read 10,000 lines as they arrived", 10_000, || {
        host.store.since(0, 10_000)
    })
    .expect("lines");
    assert_eq!(
        (some.len(), some[0].body.get("game")),
        (10_000, Some(&game.into()))
    );

    let me = guest
        .store
        .heads()
        .expect("heads")
        .iter()
        .map(|head| head.feed)
        .collect::<Vec<_>>();
    guest.store.know(&me, "player", NOW).expect("known");
    let path = guest.folder.path().join("all");
    assert_eq!(
        timed("write a file of 50,000 lines", 50_000, || export_file(
            &guest.store,
            &path
        )),
        Ok(50_000)
    );
    let third = Computer::new();
    let found = timed("read it", 50_000, || import_file(&third.store, &path, NOW)).expect("a file");
    assert_eq!(found.lines, 50_000);
}

fn terms(id: Ref) -> popperpad_commons::terms::Terms {
    use popperpad_commons::terms::{Clock, Play, Reward, Terms};
    Terms {
        id,
        host: Writer::new(1).me.id,
        title: String::new(),
        about: String::new(),
        play: Play::Sweep,
        family: String::new(),
        params: popperpad_commons::Json::Null,
        size: 1,
        count: 1,
        unit: String::new(),
        reward: Reward::Dealt { rate: 1, budget: 1 },
        clock: Clock {
            opens: 0,
            ask: 1,
            work: 1,
            open: 1,
            rounds: 1,
        },
        witnesses: Vec::new(),
        lobby: 1,
        bar: 1,
        honors: Vec::new(),
    }
}

#[test]
#[ignore = "a measurement"]
fn small_files() {
    let (host, guest) = (Computer::new(), Computer::new());
    let lines = results(10, 500);
    give(&host.store, &lines);
    let keys: Vec<_> = (0..10).map(|i| Writer::new(i).me.id).collect();
    for computer in [&host, &guest] {
        computer.store.know(&keys, "player", NOW).expect("known");
    }
    let files: Vec<Vec<u8>> = (0..10_u32)
        .flat_map(|who| (0..500_u32).map(move |n| [who.to_be_bytes(), n.to_be_bytes()].concat()))
        .collect();
    let named: Vec<(Ref, &[u8])> = files
        .iter()
        .map(|data| (Ref::of(data), &data[..]))
        .collect();
    timed("keep 5,000 small files", 5_000, || {
        named
            .chunks(250)
            .for_each(|part| assert_eq!(host.store.put_blobs(part, NOW), Ok(250)));
    });
    let relay = host.relay();
    guest.knows(relay.address());
    let report = timed("5,000 lines with a small file each", 5_000, || guest.meet());
    assert_eq!((report.added, report.blobs), (5_000, 5_000));
}

#[test]
#[ignore = "a measurement"]
fn a_quiet_turn() {
    for feeds in [50, 400, 5_000, 20_000] {
        let (host, guest) = (Computer::new(), Computer::new());
        let lines = results(feeds, 1);
        lines.chunks(2_000).for_each(|part| give(&host.store, part));
        let relay = host.relay();
        guest.knows(relay.address());
        guest.meet();
        guest.meet();
        println!("--- {feeds} feeds");
        timed("a turn with nothing new, both sides", 200, || {
            for _ in 0..200 {
                assert_eq!(guest.meet().answered, 1);
            }
        });
        // The same question as a turn asks, from a guest that costs nothing.
        let key = guest.me();
        let zeros = "0".repeat(32);
        let body = format!("{{\"feeds\":[\"{key}\"],\"print\":\"{zeros}\",\"ranges\":[],\"session\":\"{zeros}\"}}\n");
        let size = body.len();
        let question = format!("POST /v1/heads HTTP/1.1\r\nhost: 127.0.0.1:1\r\nuser-agent: popperpad\r\nconnection: close\r\ncontent-length: {size}\r\n\r\n{body}");
        let answer = raw(relay.address(), question.as_bytes());
        assert_eq!(status(&answer), 200);
        println!(
            "{} bytes there, {} bytes back",
            question.len(),
            answer.len()
        );
        let before = cpu();
        timed("the relay's side, a new connection each", 2_000, || {
            for _ in 0..2_000 {
                assert_eq!(status(&raw(relay.address(), question.as_bytes())), 200);
            }
        });
        // 200 guests that ask every 20 seconds are 10 questions in a second.
        let each = (cpu() - before).as_secs_f64() / 2_000.0;
        println!(
            "200 guests every 20 s use {:.2}% of one processor",
            each * 10.0 * 100.0
        );
        timed("the list of all people", 100, || {
            (0..100).for_each(|_| drop(host.store.heads()))
        });
        let text = object! {"n" => 1};
        timed("write a line of our own", 50, || {
            for _ in 0..50 {
                host.store
                    .append("note", text.clone(), NOW, &[], &[])
                    .expect("a line");
            }
        });
    }
}
