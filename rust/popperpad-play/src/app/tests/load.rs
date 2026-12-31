//! Too much, too slow, too many.

use super::*;

const LARGEST: usize = 512 * 1024;

fn body_of(size: usize) -> Vec<u8> {
    format!("{{\"a\":\"{}\"}}", "x".repeat(size - 8)).into_bytes()
}

#[test]
fn a_body_may_be_large_but_not_huge() {
    let site = Site::new();
    let largest = site.send(&site.post("/api/helper", body_of(LARGEST)));
    assert_eq!(largest.status, 200);
    let calls = site.desk.calls();
    // One byte more is still read to its end, so that the browser gets to hear why.
    for size in [LARGEST + 1, 4 * LARGEST] {
        let answer = site.send(&site.post("/api/helper", body_of(size)));
        assert_eq!(answer.refusal(), (413, "size".to_owned()));
    }
    let mut stream = site.connect();
    let declared = site
        .post("/api/helper", "")
        .with("Content-Length", "99999999999");
    stream.write_all(&declared.bytes()).expect("a head");
    let start = Instant::now();
    assert_eq!(Answer::read(&mut stream).status, 413);
    assert!(
        start.elapsed() < Limits::default().body / 2,
        "nobody waits for it"
    );
    assert_eq!(site.desk.calls(), calls);
}

#[test]
fn a_body_without_an_announced_size_has_the_same_end() {
    let site = Site::new();
    let request = site.post("/api/helper", "").without("Content-Length");
    let request = request.with("Transfer-Encoding", "chunked");
    let chunk = |data: &[u8]| [format!("{:x}\r\n", data.len()).as_bytes(), data, b"\r\n"].concat();

    let mut small = request.clone();
    small.body = [chunk(b"{\"a\""), chunk(b":1}"), chunk(b"")].concat();
    assert_eq!(
        site.send(&small).json().get("body"),
        Some(&object! {"a" => 1})
    );
    let mut over = request.clone();
    over.body = [chunk(&body_of(LARGEST)), chunk(b" "), chunk(b"")].concat();
    assert_eq!(site.send(&over).status, 413);

    let mut stream = site.connect();
    stream.write_all(request.head().as_bytes()).expect("a head");
    let more = chunk(&[b' '; 64 * 1024]);
    let taken = (0..1_000)
        .take_while(|_| stream.write_all(&more).is_ok())
        .count();
    assert!(
        taken < 200,
        "an endless body is cut off, not taken: {taken}"
    );
    assert_eq!(site.desk.calls(), 1);
}

#[test]
fn a_stranger_sends_no_body_worth_reading() {
    let site = Site::new();
    let mut stream = site.connect();
    let declared = site
        .post("/api/helper", "")
        .with("Content-Length", "500000");
    stream
        .write_all(&declared.without("X-PopperPad").bytes())
        .expect("a head");
    let start = Instant::now();
    assert_eq!(Answer::read(&mut stream).status, 401);
    assert!(start.elapsed() < Limits::default().body / 2);
}

#[test]
fn a_slow_body_is_not_waited_for() {
    let site = Site::within(Limits {
        body: millis(300),
        ..Limits::default()
    });
    let request = site.post("/api/helper", "{\"a\":1}");
    let start = Instant::now();
    let mut stream = site.connect();
    stream.write_all(request.head().as_bytes()).expect("a head");
    thread::scope(|scope| {
        let mut writer = stream.try_clone().expect("the same connection");
        // One byte at a time would take 700 milliseconds.
        scope.spawn(move || {
            for byte in b"{\"a\":1}" {
                thread::sleep(millis(100));
                if writer.write_all(&[*byte]).is_err() {
                    return;
                }
            }
        });
        assert_eq!(
            Answer::read(&mut stream).refusal(),
            (408, "slow".to_owned())
        );
    });
    assert!(start.elapsed() >= millis(300));
    assert_eq!(site.desk.calls(), 0);
}

#[test]
fn half_a_body_never_reaches_the_desk() {
    let site = Site::new();
    let request = site.post("/api/helper", "{} ").with("Content-Length", "4");
    let mut stream = site.connect();
    stream.write_all(&request.bytes()).expect("a request");
    stream.shutdown(std::net::Shutdown::Write).expect("the end");
    read_all(&mut stream);
    assert_eq!(site.desk.calls(), 0);
}

#[test]
fn a_head_that_never_ends_is_cut_off() {
    let site = Site::within(Limits {
        head: millis(300),
        ..Limits::default()
    });
    let hung_up = |sent: &[u8]| {
        let start = Instant::now();
        let mut stream = site.connect();
        stream.write_all(sent).expect("some bytes");
        read_all(&mut stream);
        start.elapsed()
    };
    let slow = hung_up(b"GET / HTTP/1.1\r\nHost: 127");
    assert!(slow >= millis(300), "{slow:?}");
    // The same holds between two requests on one connection.
    let kept = site.request("GET", "/art/mark.svg").without("Connection");
    let idle = hung_up(&kept.bytes());
    assert!(idle >= millis(300), "{idle:?}");

    let mut large = site.get("/api/home").with("Padding", &"x".repeat(100_000));
    assert_eq!(site.send(&large).status, 431);
    for _ in 0..100 {
        large = large.also("More", "x");
    }
    assert_eq!(site.send(&large.with("Padding", "x")).status, 431);
    assert_eq!(site.desk.calls(), 0);
}

#[test]
fn a_reader_that_takes_nothing_is_cut_off() {
    let site = Site::within(Limits {
        write: millis(300),
        ..Limits::default()
    });
    let mut stream = site.connect();
    stream
        .write_all(&site.get("/api/large").bytes())
        .expect("a request");
    until("the answer is ready", || site.desk.calls() == 1);
    until("the connection is given up", || {
        site.app.inner.crowd.count() == 0
    });
}

#[test]
fn a_hundred_stuck_connections_do_not_keep_the_owner_out() {
    let site = Site::new();
    let mut page = site.listen();
    page.next().expect("a first message");
    let mut kept = site.connect();
    let question = site.get("/api/home").without("Connection");
    let ask = |kept: &mut TcpStream| {
        kept.write_all(&question.bytes()).expect("a request");
        let mut piece = [0; 4096];
        let size = kept.read(&mut piece).expect("an answer");
        piece[..size].starts_with(b"HTTP/1.1 200 ")
    };
    assert!(ask(&mut kept));

    let halves: [&[u8]; 4] = [
        b"",
        b"GET",
        b"GET / HTTP/1.1\r\nHost: x\r\n",
        b"POST /api/unlock HTTP/1.1\r\n",
    ];
    let stuck: Vec<TcpStream> = (0..100)
        .map(|n| {
            let mut stream = site.connect();
            stream.write_all(halves[n % 4]).expect("some bytes");
            stream
        })
        .collect();
    let start = Instant::now();
    for _ in 0..20 {
        assert_eq!(site.send(&site.get("/api/home")).status, 200);
        assert_eq!(site.send(&site.request("GET", "/")).status, 200);
    }
    assert!(start.elapsed() < millis(3_000), "{:?}", start.elapsed());
    assert!(
        ask(&mut kept),
        "a page that showed the key keeps its connection"
    );
    site.desk.say(vec![object! {"type" => "home"}]);
    assert_eq!(page.next().as_deref(), Some("data: {\"type\":\"home\"}"));
    assert!(site.app.inner.crowd.count() <= Limits::default().connections);
    drop(stuck);
}

#[test]
fn only_so_many_questions_are_worked_on_at_once() {
    let site = Site::within(Limits {
        calls: 2,
        queue: millis(100),
        ..Limits::default()
    });
    thread::scope(|scope| {
        let slow = [(); 2].map(|()| scope.spawn(|| site.send(&site.get("/api/slower")).status));
        until("both are under way", || site.desk.calls() == 2);
        let third = site.send(&site.get("/api/home"));
        assert_eq!(third.refusal(), (503, "busy".to_owned()));
        assert_eq!(site.send(&site.request("GET", "/")).status, 200);
        assert_eq!(slow.map(|one| one.join().expect("an answer")), [200, 200]);
    });
    assert_eq!(site.send(&site.get("/api/home")).status, 200);

    // A question of a page that left still takes its place until it is answered.
    for calls in [4, 5] {
        let mut page = site.connect();
        page.write_all(&site.get("/api/slower").bytes())
            .expect("a request");
        until("the question arrived", || site.desk.calls() == calls);
    }
    assert_eq!(site.send(&site.get("/api/home")).status, 503);
}

/// Numbers that look drawn and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 32).expect("32 bits") % most
    }

    /// The same bytes with up to three small damages.
    fn damage(&mut self, good: &[u8]) -> Vec<u8> {
        let mut raw = good.to_vec();
        for _ in 0..=self.below(3) {
            let at = self.below(raw.len());
            match self.below(4) {
                0 => raw[at] = b" \r\n\0%/:{}\"\\\xff0"[self.below(13)],
                1 if raw.len() > 1 => _ = raw.remove(at),
                2 => raw.truncate(at + 1),
                _ => raw.insert(at, raw[at]),
            }
        }
        raw
    }
}

#[test]
fn noise_is_answered_or_cut_off_and_breaks_nothing() {
    let site = Site::within(Limits {
        head: millis(50),
        body: millis(50),
        ..Limits::default()
    });
    let good = [
        site.request("GET", "/js/main.js").bytes(),
        site.get("/api/games/a%3Ab?all=1&query=%C3%A9").bytes(),
        site.post("/api/helper", "{\"a\":[1,{\"b\":\"\\u00e9\"}]}")
            .bytes(),
        site.post("/api/unlock", "{\"ticket\":\"K7QM-4XRD\"}")
            .bytes(),
        site.post("/api/door", "{\"ask\":\"0\",\"open\":true,\"proof\":\"0\"}")
            .bytes(),
    ];
    let noise = |seed: u64| {
        let mut dice = Dice(seed);
        let answers = (0..100).map(|round| {
            let mut stream = site.connect();
            _ = stream.write_all(&dice.damage(&good[round % good.len()]));
            read_all(&mut stream)
        });
        // Too little of a head to answer is cut off without a word.
        answers
            .map(|answer| {
                (
                    answer.starts_with(b"HTTP/1.1 "),
                    answer.starts_with(b"HTTP/1.1 200 "),
                )
            })
            .collect::<Vec<_>>()
    };
    let answers = thread::scope(|scope| {
        let noise = &noise;
        let threads: Vec<_> = (1..=8)
            .map(|seed| scope.spawn(move || noise(seed)))
            .collect();
        threads
            .into_iter()
            .flat_map(|one| one.join().expect("answers"))
            .collect::<Vec<_>>()
    });
    let answered = answers.iter().filter(|(answered, _)| *answered).count();
    let taken = answers.iter().filter(|(_, taken)| *taken).count();
    assert!(
        answered > 400 && taken > 10,
        "{answered} answered, {taken} taken"
    );
    assert!(!site.home.path().join("app.log").exists(), "no fault");
    assert_eq!(site.send(&site.get("/api/home")).status, 200);
}
