//! News for pages, and the desk's view of whether any page is open.

use super::*;

const AGAIN: &str = "data: {\"type\":\"event\"}";

#[test]
fn news_reaches_every_page_until_the_app_stops() {
    let site = Site::new();
    let mut pages = [site.listen(), site.listen()];
    for page in &mut pages {
        assert_eq!(
            page.next().as_deref(),
            Some(AGAIN),
            "it may have missed something"
        );
    }
    let text = "two\nlines\r\n\r\ndata: {\"type\":\"forged\"}";
    site.desk.say(vec![
        object! {"type" => "home", "text" => text},
        object! {"type" => "game", "ref" => "a"},
        object! {"type" => "event", "text" => "x".repeat(1 << 19)},
    ]);
    for page in &mut pages {
        let first = page.next().expect("a message");
        let read = loads_utf8(&first.as_bytes()["data: ".len()..]).expect("one line of JSON");
        assert_eq!(read.get("text").and_then(Json::as_str), Some(text));
        assert_eq!(
            page.next().as_deref(),
            Some("data: {\"ref\":\"a\",\"type\":\"game\"}")
        );
        assert_eq!(
            page.next().as_deref(),
            Some(AGAIN),
            "too long to send whole"
        );
    }
    let start = Instant::now();
    site.app.stop();
    for page in &mut pages {
        let last = std::iter::from_fn(|| page.line())
            .filter(|line| !line.is_empty())
            .last();
        assert_eq!(last.as_deref(), Some("0"), "ended, not cut off");
    }
    assert!(start.elapsed() < millis(3_000), "{:?}", start.elapsed());
}

#[test]
fn the_head_of_a_stream_is_right() {
    let site = Site::new();
    let mut stream = site.listen();
    let mut head = String::new();
    while let Some(line) = stream.line().filter(|line| !line.is_empty()) {
        head += &(line.to_ascii_lowercase() + "\n");
    }
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    assert!(head.contains("cache-control: no-store"), "{head}");
    assert!(
        head.contains("content-security-policy: default-src 'none'"),
        "{head}"
    );
}

#[test]
fn a_quiet_stream_shows_that_it_is_alive() {
    let site = Site::within(Limits {
        beat: millis(100),
        ..Limits::default()
    });
    let start = Instant::now();
    let mut page = site.listen();
    page.next().expect("a first message");
    for _ in 0..3 {
        assert_eq!(page.next().as_deref(), Some(": still here"));
    }
    let spent = start.elapsed();
    assert!(spent >= millis(300) && spent < millis(5_000), "{spent:?}");
}

#[test]
fn a_page_that_left_gives_its_stream_back() {
    let site = Site::new();
    let mut pages: Vec<Stream> = (0..4).map(|_| site.listen()).collect();
    let answer = site.send(&site.get("/api/stream"));
    assert_eq!(answer.refusal(), (503, "pages".to_owned()));
    drop(pages.pop());
    // Long before the next beat.
    until("one is free", || {
        site.app.inner.presence.borrow().streams == 3
    });
    pages.push(site.listen());
    assert!(pages[3].next().is_some());
}

#[test]
fn a_page_that_reads_slowly_is_told_to_look_again() {
    let site = Site::new();
    let mut page = site.listen();
    page.next().expect("a first message");
    let large = |n: u64| object! {"n" => n, "text" => "x".repeat(200_000), "type" => "game"};
    // Together more than all buffers on the way.
    site.desk.say((0..300).map(large).collect());
    site.desk.say(vec![object! {"type" => "home"}]);
    let (mut whole, mut again) = (0, 0);
    loop {
        match page.next().expect("the stream goes on").as_str() {
            AGAIN => again += 1,
            "data: {\"type\":\"home\"}" => break,
            _ => whole += 1,
        }
    }
    assert!(
        again >= 1 && whole < 300,
        "{whole} whole, {again} times again"
    );
}

#[test]
fn a_fault_while_asking_for_news_does_not_end_the_news() {
    let site = Site::new();
    let mut page = site.listen();
    page.next().expect("a first message");
    site.desk.say(Vec::new());
    site.desk.news.clear_poison();
    until("the fault is in the log", || {
        let log = std::fs::read_to_string(site.home.path().join("app.log"));
        log.is_ok_and(|log| log.contains(" news: no news today"))
    });
    site.desk.say(vec![object! {"type" => "home"}]);
    assert_eq!(page.next().as_deref(), Some("data: {\"type\":\"home\"}"));
}

#[test]
fn the_desk_hears_when_the_first_page_comes_and_the_last_has_gone() {
    let grace = millis(800);
    let site = Site::within(Limits {
        grace,
        ..Limits::default()
    });
    assert_eq!(site.send(&site.request("GET", "/")).status, 200);
    thread::sleep(millis(50));
    assert!(
        site.desk.seen().is_empty(),
        "a page without the key is nobody"
    );

    let page = site.listen();
    until("the first page is seen", || site.desk.seen() == [true]);
    let second = site.listen();
    drop(page);
    thread::sleep(grace + millis(200));
    assert_eq!(site.desk.seen(), [true], "one is still open");

    // Loading the page again takes a moment.
    drop(second);
    thread::sleep(grace / 4);
    let third = site.listen();
    thread::sleep(grace + millis(200));
    assert_eq!(site.desk.seen(), [true]);

    let start = Instant::now();
    drop(third);
    until("the last one has gone", || {
        site.desk.seen() == [true, false]
    });
    assert!(start.elapsed() >= grace, "{:?}", start.elapsed());

    // A page whose stream does not work asks every few seconds.
    for _ in 0..8 {
        assert_eq!(site.send(&site.get("/api/home")).status, 200);
        thread::sleep(grace / 4);
    }
    assert_eq!(site.desk.seen(), [true, false, true]);
    until("that one has gone too", || {
        site.desk.seen() == [true, false, true, false]
    });
}
