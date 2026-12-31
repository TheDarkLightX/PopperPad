//! A relay that lies in every way we could think of, next to an honest one.

mod common;

use common::{give, Computer, Writer, NOW};
use popperpad_commons::name::Ref;
use popperpad_commons::object;
use popperpad_net::relay::Relay;
use popperpad_net::store::Limits as Space;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A question as it came, and the honest answer to it.
struct Turn<'a> {
    path: &'a str,
    body: Vec<u8>,
    /// How many came before it.
    number: usize,
}

type Lie = fn(&mut TcpStream, Turn<'_>);

/// Passes questions on to an honest relay and changes the answers.
struct Liar {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Liar {
    fn start(honest: SocketAddr, lie: Lie) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let address = listener.local_addr().expect("a port");
        let (stop, count) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let quit = stop.clone();
        std::thread::spawn(move || {
            for guest in listener.incoming() {
                if quit.load(Ordering::SeqCst) {
                    return;
                }
                let (Ok(guest), count) = (guest, count.clone()) else {
                    continue;
                };
                std::thread::spawn(move || serve(guest, honest, lie, &count));
            }
        });
        Self { address, stop }
    }
}

impl Drop for Liar {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
    }
}

/// Head and body of one message, or nothing at the end.
fn message(socket: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        socket.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).ok()?;
    let size = head.lines().find_map(|line| {
        line.to_ascii_lowercase()
            .strip_prefix("content-length: ")?
            .trim()
            .parse()
            .ok()
    });
    let mut body = vec![0; size.unwrap_or(0)];
    socket.read_exact(&mut body).ok()?;
    Some((head, body))
}

fn serve(mut guest: TcpStream, honest: SocketAddr, lie: Lie, count: &AtomicUsize) {
    while let Some((head, body)) = message(&mut guest) {
        let mut other = TcpStream::connect(honest).expect("an honest relay");
        other
            .write_all(&[head.as_bytes(), &body].concat())
            .expect("a relay");
        let (_, answer) = message(&mut other).expect("an answer");
        let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
        let number = count.fetch_add(1, Ordering::SeqCst);
        lie(
            &mut guest,
            Turn {
                path: &path,
                body: answer,
                number,
            },
        );
    }
}

fn say(guest: &mut TcpStream, body: &[u8]) {
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
    let _ = guest.write_all(&[head.as_bytes(), body].concat());
}

fn on(guest: &mut TcpStream, turn: Turn<'_>, path: &str, change: impl FnOnce(Vec<u8>) -> Vec<u8>) {
    let body = if turn.path == path {
        change(turn.body)
    } else {
        turn.body
    };
    say(guest, &body);
}

const FEEDS: &str = "/v1/feeds";
const HEADS: &str = "/v1/heads";
const BLOBS: &str = "/v1/blobs";

fn endless(guest: &mut TcpStream, head: &str) {
    let _ = guest.write_all(head.as_bytes());
    let part = [b'x'; 65_536];
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(20) && guest.write_all(&part).is_ok() {}
}

fn lines(body: &[u8]) -> Vec<Vec<u8>> {
    body.split_inclusive(|byte| *byte == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

/// Every lie, and whether it can be told from an honest relay that has less than others.
const LIES: &[(&str, Lie, bool)] = &[
    (
        "withholds all lines",
        |guest, turn| on(guest, turn, FEEDS, |_| Vec::new()),
        false,
    ),
    (
        "withholds every other line",
        |guest, turn| {
            on(guest, turn, FEEDS, |body| {
                lines(&body).into_iter().step_by(2).flatten().collect()
            });
        },
        false,
    ),
    (
        "turns the order around",
        |guest, turn| {
            on(guest, turn, FEEDS, |body| {
                lines(&body).into_iter().rev().flatten().collect()
            });
        },
        false,
    ),
    (
        "cuts the last line",
        |guest, turn| {
            on(guest, turn, FEEDS, |mut body| {
                body.truncate(body.len() * 2 / 3);
                body
            })
        },
        true,
    ),
    (
        "changes one byte",
        |guest, turn| {
            on(guest, turn, FEEDS, |mut body| {
                let half = body.len() / 2;
                body[half] ^= 1;
                body
            })
        },
        true,
    ),
    (
        "sends lines of somebody else",
        |guest, turn| {
            on(guest, turn, FEEDS, |mut body| {
                body.extend(Writer::new(99).say("note", object! {}));
                body
            })
        },
        true,
    ),
    (
        "claims more than there is",
        |guest, turn| {
            on(guest, turn, HEADS, |body| {
                String::from_utf8(body)
                    .expect("JSON")
                    .replace(",49,\"sha", ",4900000,\"sha")
                    .into_bytes()
            })
        },
        false,
    ),
    (
        "sends other files",
        |guest, turn| {
            on(guest, turn, BLOBS, |mut body| {
                if let Some(last) = body.last_mut() {
                    *last ^= 1;
                }
                body
            })
        },
        true,
    ),
    (
        "cuts files",
        |guest, turn| {
            on(guest, turn, BLOBS, |mut body| {
                body.pop();
                body
            })
        },
        true,
    ),
    (
        "sends no JSON",
        |guest, turn| on(guest, turn, HEADS, |_| b"<html>".to_vec()),
        true,
    ),
    (
        "answers with parts for ever",
        |guest, turn| {
            on(guest, turn, HEADS, |body| {
                let text = String::from_utf8(body).expect("JSON");
                let end = text.find(",\"same\"").expect("a session");
                let parts = format!("[\"\",\"{0}\"],[\"8\",\"{0}\"]", "0".repeat(32));
                format!("{{\"answers\":[{{\"parts\":[{parts}]}}]{}", &text[end..]).into_bytes()
            })
        },
        true,
    ),
    (
        "changes the session",
        |guest, turn| {
            let digit = turn.number % 10;
            on(guest, turn, HEADS, |body| {
                let text = String::from_utf8(body).expect("JSON");
                let at = text.find("\"session\":\"").expect("a session") + 11;
                format!("{}{digit}{}", &text[..at], &text[at + 1..]).into_bytes()
            });
        },
        false,
    ),
    (
        "announces a huge answer",
        |guest, _| {
            let _ = guest.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n");
        },
        true,
    ),
    (
        "sends without end",
        |guest, _| endless(guest, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"),
        true,
    ),
    (
        "sends parts without end",
        |guest, _| {
            let _ = guest.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
            while guest.write_all(b"4\r\nabcd\r\n").is_ok() {}
        },
        true,
    ),
    (
        "sends headers without end",
        |guest, _| endless(guest, "HTTP/1.1 200 OK\r\nX: "),
        true,
    ),
    (
        "sends us somewhere else",
        |guest, turn| {
            let place = guest.local_addr().expect("a socket");
            let _ = guest.write_all(
                format!(
                    "HTTP/1.1 307 Go\r\nLocation: http://{place}{}\r\nContent-Length: 0\r\n\r\n",
                    turn.path
                )
                .as_bytes(),
            );
        },
        true,
    ),
    (
        "hangs up",
        |guest, _| {
            let _ = guest.shutdown(std::net::Shutdown::Both);
        },
        false,
    ),
    (
        "says no",
        |guest, _| {
            let _ = guest.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n");
        },
        true,
    ),
];

struct Scene {
    honest: Computer,
    relay: Relay,
    lines: usize,
}

fn scene() -> Scene {
    let honest = Computer::new();
    let mut raws = Vec::new();
    for i in 0..4 {
        let mut writer = Writer::new(i);
        raws.extend((0..50).map(|n| writer.say("note", object! {"n" => n})));
    }
    give(&honest.store, &raws);
    let page = vec![5; 30_000];
    let body = object! {"page" => Ref::of(&page)};
    honest
        .store
        .append("settle", body, NOW, &[page], &[])
        .expect("a line");
    let relay = honest.relay();
    Scene {
        honest,
        relay,
        lines: 201,
    }
}

#[test]
fn no_lie_does_any_harm() {
    let Scene {
        honest,
        relay,
        lines,
    } = scene();
    std::thread::scope(|scope| {
        for (what, lie, plain) in LIES {
            let (honest, relay) = (&honest, &relay);
            scope.spawn(move || {
                let liar = Liar::start(relay.address(), *lie);
                let guest = Computer::new();
                guest
                    .store
                    .know(&[honest.me()], "host", NOW)
                    .expect("known");
                guest.knows(liar.address);
                let begin = Instant::now();
                let alone = guest.meet();
                assert_eq!(
                    !alone.lies.is_empty(),
                    *plain,
                    "a relay that {what}: {alone:?}"
                );
                // Whatever came in is true.
                let good = honest.all();
                assert!(
                    guest.all().iter().all(|line| good.contains(line)),
                    "a relay that {what}"
                );

                guest.knows(relay.address());
                for i in 1..4 {
                    guest.meet_at(NOW + i);
                }
                assert_eq!(guest.all().len(), lines, "a relay that {what}");
                assert_eq!(guest.all(), good, "a relay that {what}");
                assert_eq!(guest.store.missing(9), Ok(vec![]), "a relay that {what}");
                println!("a relay that {what}: {:?}", begin.elapsed());
            });
        }
    });
}

#[test]
fn a_relay_that_never_answers_delays_nobody() {
    let Scene { honest, relay, .. } = scene();
    let liar = Liar::start(relay.address(), |_, _| {
        std::thread::sleep(Duration::from_secs(30))
    });
    let guest = Computer::new();
    guest.knows(liar.address);
    guest.knows(relay.address());
    let begin = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(|| guest.meet());
        while guest.all().len() < honest.all().len() {
            assert!(
                begin.elapsed() < Duration::from_secs(6),
                "the honest one waits for the other"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    // A program that stops does not wait for it either.
    let other = Computer::new();
    other.knows(liar.address);
    let begin = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(|| other.meet());
        std::thread::sleep(Duration::from_millis(100));
        other.sync.stop();
    });
    assert!(begin.elapsed() < Duration::from_secs(3));
    // The next turn does not ask the silent one again while the first question is still open.
    honest.say("note", object! {"n" => 1});
    let begin = Instant::now();
    let report = guest.meet();
    assert_eq!((report.answered, report.added), (1, 1));
    assert!(begin.elapsed() < Duration::from_secs(6));
}

#[test]
fn a_page_to_log_in_is_not_held_against_a_relay() {
    let Scene {
        honest,
        relay,
        lines,
    } = scene();
    // Until somebody logs in, a hotel answers everything with its own page.
    static LOGGED_IN: AtomicBool = AtomicBool::new(false);
    let hotel = Liar::start(relay.address(), |guest, turn| {
        say(
            guest,
            if LOGGED_IN.load(Ordering::SeqCst) {
                &turn.body
            } else {
                b"<html>Welcome!</html>"
            },
        );
    });
    let guest = Computer::new();
    guest.knows(hotel.address);
    assert_eq!(guest.meet().lies.len(), 1);
    LOGGED_IN.store(true, Ordering::SeqCst);
    assert_eq!(guest.meet_at(NOW + 1).added, lines);
    assert_eq!(guest.all(), honest.all());
}

#[test]
fn hundreds_of_people_who_are_not_there_cost_one_answer() {
    let guest = Computer::with(Space::default());
    let honest = Computer::new();
    let relay = honest.relay();
    // Heads of feeds nobody can deliver.
    let liar = Liar::start(relay.address(), |guest, turn| {
        on(guest, turn, HEADS, |body| {
            let text = String::from_utf8(body).expect("JSON");
            let end = text.find(",\"same\"").expect("a session");
            let row = |i: u32| format!("[\"{:08x}{}\",7,\"{}\"]", i, "0".repeat(56), Ref::of(&[7]));
            let rows: Vec<String> = (0..1_000).map(row).collect();
            format!(
                "{{\"answers\":[{{\"rows\":[{}]}}]{}",
                rows.join(","),
                &text[end..]
            )
            .into_bytes()
        });
    });
    guest.knows(liar.address);
    let begin = Instant::now();
    let report = guest.meet();
    assert_eq!((report.answered, report.added), (1, 0));
    assert!(begin.elapsed() < Duration::from_secs(5));
}
