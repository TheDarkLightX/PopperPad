//! What strangers can and cannot do to a relay, over real sockets.

mod common;

use common::{give, raw, status, Computer, Writer};
use popperpad_commons::name::Ref;
use popperpad_commons::object;
use popperpad_net::relay::{Limits, Relay};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

fn start(computer: &Computer, limits: Limits) -> Relay {
    let any = SocketAddr::from(([127, 0, 0, 1], 0));
    Relay::start(computer.store.clone(), any, limits).expect("a free port")
}

/// Limits that hold for this computer too, and that a test can wait for.
fn strict() -> Limits {
    Limits {
        silence: Duration::from_millis(400),
        slowest: 4 << 20,
        count_local: true,
        ..Limits::default()
    }
}

fn ask(address: SocketAddr, method: &str, path: &str, body: &[u8]) -> Vec<u8> {
    let size = body.len();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {size}\r\n\r\n");
    raw(address, &[head.as_bytes(), body].concat())
}

fn body_of(answer: &[u8]) -> &[u8] {
    let head = answer
        .windows(4)
        .position(|end| end == b"\r\n\r\n")
        .expect("a head");
    &answer[head + 4..]
}

#[test]
fn every_question_has_an_answer() {
    let host = Computer::new();
    let relay = start(&host, Limits::default());
    let to = relay.address();
    let mut ann = Writer::new(1);
    let page = b"the page".to_vec();
    let name = Ref::of(&page);
    let lines = [
        ann.say("note", object! {"n" => 1}),
        ann.say("settle", object! {"page" => name}),
    ];
    let key = ann.me.id;

    assert_eq!(
        body_of(&ask(to, "GET", "/v1/hello", b"")),
        b"{\"version\":1}\n"
    );
    assert_eq!(
        status(&ask(to, "GET", &format!("/v1/blob/{name}"), b"")),
        404
    );
    assert_eq!(
        status(&ask(to, "PUT", &format!("/v1/blob/{name}"), &page)),
        507,
        "nobody names it yet"
    );
    let answer = ask(to, "POST", "/v1/entries", &lines.concat());
    let expected = format!("{{\"added\":2,\"full\":[],\"wants\":[\"{name}\"]}}\n");
    assert_eq!(body_of(&answer), expected.as_bytes());
    assert_eq!(
        status(&ask(
            to,
            "PUT",
            &format!("/v1/blob/{name}"),
            b"another page"
        )),
        400
    );
    assert_eq!(
        status(&ask(to, "PUT", &format!("/v1/blob/{name}"), &page)),
        200
    );
    assert_eq!(
        body_of(&ask(to, "GET", &format!("/v1/blob/{name}"), b"")),
        page
    );
    assert_eq!(
        body_of(&ask(to, "GET", &format!("/v1/feed/{key}"), b"")),
        lines.concat()
    );
    assert_eq!(
        body_of(&ask(to, "GET", &format!("/v1/feed/{key}?from=1"), b"")),
        lines[1]
    );
    assert_eq!(
        body_of(&ask(to, "GET", &format!("/v1/feed/{key}?from=2"), b"")),
        b""
    );
    let question = format!("[[\"{key}\",1],[\"{}\",0]]\n", Writer::new(2).me.id);
    assert_eq!(
        body_of(&ask(to, "POST", "/v1/feeds", question.as_bytes())),
        lines[1]
    );
    let session = "0".repeat(32);
    let question = format!(
        "{{\"feeds\":[],\"print\":null,\"ranges\":[[\"\",null]],\"session\":\"{session}\"}}\n"
    );
    let answer = ask(to, "POST", "/v1/heads", question.as_bytes());
    let text = String::from_utf8(body_of(&answer).to_vec()).expect("text");
    assert!(
        text.starts_with(&format!(
            "{{\"answers\":[{{\"rows\":[[\"{key}\",1,\"sha256:"
        )),
        "{text}"
    );
}

#[test]
fn what_is_not_a_question_is_refused_before_it_costs_anything() {
    let host = Computer::new();
    let relay = start(&host, Limits::default());
    let to = relay.address();
    let key = Writer::new(1).me.id;
    for (method, path) in [
        ("GET", "/"),
        ("GET", "/v1/"),
        ("GET", "/v1/hello/"),
        ("GET", "/v1/feed/../../me.json"),
        ("GET", "/v1/feed/%2e%2e%2fme.json"),
        ("GET", "/v1/blob/sha256:00"),
        ("DELETE", "/v1/hello"),
        ("POST", "/v1/hello"),
        ("GET", "/v1/feed/x?from=1"),
    ] {
        assert_eq!(status(&ask(to, method, path, b"")), 404, "{method} {path}");
    }
    for query in [
        "from=-1",
        "from=",
        "from=1&x=2",
        "from=99999999999999999999999",
        "limit=1",
        "from=%31",
    ] {
        assert_eq!(
            status(&ask(to, "GET", &format!("/v1/feed/{key}?{query}"), b"")),
            404,
            "{query}"
        );
    }
    for (path, body) in [
        ("/v1/heads", &b""[..]),
        ("/v1/heads", b"{}\n"),
        ("/v1/heads", b"{\"feeds\":[],\"print\":null,\"ranges\":[[\"5\",\"4\"]],\"session\":\"00000000000000000000000000000000\"}\n"),
        ("/v1/heads", b"{\"feeds\":[],\"print\":null,\"ranges\":[],\"session\":\"00\"}\n"),
        ("/v1/feeds", b"[[1,2]]\n"),
        ("/v1/feeds", b"[ ]\n"),
        ("/v1/blobs", b"[\"sha256:0\"]\n"),
        ("/v1/entries", b"{}\n"),
        ("/v1/entries", b"\xff\xfe"),
    ] {
        assert_eq!(status(&ask(to, "POST", path, body)), 400, "{path}");
    }
    assert_eq!(
        status(&ask(to, "PUT", "/v1/blobs", b"\0\0\0\x09short")),
        400
    );
    let deep = format!("{}{}\n", "[".repeat(30_000), "]".repeat(30_000));
    assert_eq!(status(&ask(to, "POST", "/v1/feeds", deep.as_bytes())), 400);

    let head = "POST /v1/entries HTTP/1.1\r\nHost: x\r\n";
    for (rest, code) in [
        ("Content-Length: 1048577\r\n\r\n", 413),
        ("Content-Length: 99999999999999\r\n\r\n", 413),
        (
            "Transfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            411,
        ),
        (
            "Origin: http://example.org\r\nContent-Length: 0\r\n\r\n",
            403,
        ),
        ("Content-Length: 5\r\nContent-Length: 6\r\n\r\nhello", 400),
        ("Content-Length: -5\r\n\r\n", 400),
    ] {
        assert_eq!(
            status(&raw(to, format!("{head}{rest}").as_bytes())),
            code,
            "{rest}"
        );
    }
    let long = format!(
        "GET /v1/hello HTTP/1.1\r\nX: {}\r\n\r\n",
        "y".repeat(100_000)
    );
    assert!([431, 400, 0].contains(&status(&raw(to, long.as_bytes()))));
    let other_protocol = b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03\r\n\r\n";
    assert!([400, 0].contains(&status(&raw(to, other_protocol))));
    assert_eq!(
        status(&ask(to, "GET", "/v1/hello", b"")),
        200,
        "and it still answers"
    );
    assert_eq!(host.all().len(), 0);
}

#[test]
fn silent_and_slow_guests_do_not_keep_others_out() {
    let host = Computer::new();
    let mut ann = Writer::new(1);
    let text = "x".repeat(15_000);
    let lines: Vec<_> = (0..60)
        .map(|_| ann.say("note", object! {"text" => text.as_str()}))
        .collect();
    give(&host.store, &lines);
    let relay = start(
        &host,
        Limits {
            connections: 20,
            count_local: false,
            ..strict()
        },
    );
    let to = relay.address();
    let begin = Instant::now();

    // Some say nothing, some stop in the middle of a question, some never read the answer.
    let mut stuck: Vec<TcpStream> = Vec::new();
    let feed = format!("GET /v1/feed/{} HTTP/1.1\r\nHost: x\r\n\r\n", ann.me.id);
    for i in 0..120 {
        let mut socket = TcpStream::connect(to).expect("somebody listens");
        let start = match i % 4 {
            0 => &b""[..],
            1 => b"GET /v1/hel",
            2 => b"POST /v1/entries HTTP/1.1\r\nContent-Length: 1000000\r\n\r\nabc",
            _ => feed.as_bytes(),
        };
        let _ = socket.write_all(start);
        stuck.push(socket);
        if i % 30 == 29 {
            assert!(gets_in(to), "after {i} guests that are stuck");
        }
    }
    assert!(
        begin.elapsed() < Duration::from_secs(20),
        "{:?}",
        begin.elapsed()
    );
    for mut socket in stuck {
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a socket");
        // Closed or reset, but not left open.
        let ended = socket.read_to_end(&mut Vec::new());
        assert!(!ended.is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock));
    }
}

/// A guest may be sent away while every place is taken by somebody who is being served.
fn gets_in(to: SocketAddr) -> bool {
    (0..40).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        status(&ask(to, "GET", "/v1/hello", b"")) == 200
    })
}

#[test]
fn a_question_that_comes_byte_by_byte_is_cut_off() {
    let host = Computer::new();
    let relay = start(&host, strict());
    let mut socket = TcpStream::connect(relay.address()).expect("somebody listens");
    let question = b"GET /v1/hello HTTP/1.1\r\nHost: a-long-name-that-takes-a-while\r\n\r\n";
    let sent = question.iter().take_while(|byte| {
        std::thread::sleep(Duration::from_millis(50));
        socket.write_all(&[**byte]).is_ok()
    });
    assert!(
        sent.count() < question.len(),
        "every byte came in time, but not all of them"
    );
}

#[test]
fn one_address_gets_a_few_places_and_so_many_bytes() {
    let host = Computer::new();
    let limits = Limits {
        each: 3,
        silence: Duration::from_secs(20),
        burst: 200_000,
        rate: 1,
        ..strict()
    };
    let relay = start(&host, limits);
    let to = relay.address();
    let mut places: Vec<TcpStream> = (0..3)
        .map(|_| TcpStream::connect(to).expect("a place"))
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        status(&ask(to, "GET", "/v1/hello", b"")),
        0,
        "a fourth one is sent away"
    );
    places.clear();
    assert!(gets_in(to));

    // Every question counts for 16 kB at least.
    let codes: Vec<u16> = (0..15)
        .map(|_| status(&ask(to, "GET", "/v1/hello", b"")))
        .collect();
    assert_eq!(
        codes.iter().filter(|code| **code == 200).count(),
        12,
        "{codes:?}"
    );
    assert_eq!(codes.last(), Some(&429));
}

#[test]
fn whoever_sends_something_wrong_has_to_wait() {
    let host = Computer::new();
    let relay = start(&host, strict());
    let to = relay.address();
    let mut line = Writer::new(1).say("note", object! {"n" => 1});
    assert_eq!(status(&ask(to, "POST", "/v1/entries", &line)), 200);
    line[10] ^= 1;
    assert_eq!(status(&ask(to, "POST", "/v1/entries", &line)), 400);
    assert_eq!(status(&ask(to, "GET", "/v1/hello", b"")), 429);
}

#[test]
fn a_relay_stops_when_it_is_told_to() {
    let host = Computer::new();
    let relay = start(&host, Limits::default());
    let to = relay.address();
    let open = TcpStream::connect(to).expect("somebody listens");
    let begin = Instant::now();
    relay.stop();
    assert!(begin.elapsed() < Duration::from_secs(3));
    TcpStream::connect(to).expect_err("nobody listens any more");
    drop(open);
    assert!(
        Relay::start(host.store.clone(), to, Limits::default()).is_ok(),
        "the port is free again"
    );
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let address = taken.local_addr().expect("a port");
    assert!(Relay::start(host.store.clone(), address, Limits::default()).is_err());
}
