//! Starting, stopping, and starting again.

use super::super::{again, door::Door, find_running, open, open_running};
use super::*;
use std::fs::{self, Permissions};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn start(home: &Path, port: Option<u16>) -> popperpad_core::Result<App> {
    App::start(Arc::new(Fake::new()), home, port)
}

#[test]
fn stopping_frees_the_port_and_leaves_no_note() {
    let site = Site::new();
    let (port, note) = (site.port(), site.home.path().join("app.json"));
    let mode = fs::metadata(&note).expect("a note").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    thread::scope(|scope| {
        let waiting = scope.spawn(|| site.app.wait());
        let slow = scope.spawn(|| site.send(&site.get("/api/slow")).status);
        until("a question is under way", || site.desk.calls() == 1);
        assert!(!waiting.is_finished());
        let start = Instant::now();
        site.app.stop();
        assert!(start.elapsed() < millis(3_000), "{:?}", start.elapsed());
        waiting.join().expect("the wait ends");
        assert_eq!(slow.join().expect("an answer"), 200, "it got its second");
    });
    assert!(!note.exists());
    TcpListener::bind(("127.0.0.1", port)).expect("the port is free");
    site.app.stop();
}

#[test]
fn a_page_is_only_on_this_computer() {
    let site = Site::new();
    let port = site.port();
    assert_eq!(site.app.url(), format!("http://127.0.0.1:{port}/"));
    // Another address of this computer stands for the network.
    let other = SocketAddr::from(([127, 0, 0, 2], port));
    assert!(TcpStream::connect_timeout(&other, millis(500)).is_err());
}

#[test]
fn ports_are_the_usual_one_or_near_it() {
    let folders = [(); 3].map(|()| tempfile::tempdir().expect("a folder"));
    let first = start(folders[0].path(), None).expect("an app");
    let second = start(folders[1].path(), None).expect("another app");
    assert_ne!(first.url(), second.url());
    let taken = first.inner.door.port();
    assert!(start(folders[2].path(), Some(taken)).is_err());
    assert!(start(folders[2].path(), Some(80)).is_err());
    assert!(!folders[2].path().join("app.json").exists());
}

#[test]
fn one_home_has_one_app() {
    let site = Site::new();
    let home = site.home.path();
    let error = start(home, Some(0)).err().expect("it is open already");
    assert!(error.message.contains("already open"), "{error}");
    assert_eq!(
        find_running(home),
        Some(site.app.url()),
        "the first one is still there"
    );
    site.app.stop();
    assert_eq!(find_running(home), None);
    drop(site.app);
    let again = start(home, Some(0)).expect("a new one");
    assert_eq!(find_running(home), Some(again.url()));
}

#[test]
fn a_second_start_gets_a_page_of_the_first() {
    let site = Site::new();
    let home = site.home.path();
    let running = open_running(home).expect("it is open already");
    assert_eq!(running.url, site.app.url());
    assert_eq!(site.unlock(&running.code).status, 200);
    let files = || {
        fs::read_dir(home)
            .expect("the home")
            .flatten()
            .map(|entry| entry.file_name())
    };
    let forwards = files().filter(|name| name.to_str().is_some_and(open::is_file_name));
    assert_eq!(forwards.count(), 1);
}

#[test]
fn the_door_opens_only_for_who_read_the_note() {
    let site = Site::new();
    let ask = |question: &str| site.send(&site.post("/api/door", question).without("X-PopperPad"));
    let asked = "00".repeat(32);
    for question in [
        "{}".to_owned(),
        format!("{{\"ask\":\"{asked}\",\"open\":true,\"proof\":\"\"}}"),
        format!("{{\"ask\":\"{asked}\",\"open\":true,\"proof\":\"{asked}\"}}"),
        format!("{{\"ask\":\"{asked}\",\"open\":true,\"proof\":null}}"),
        format!("{{\"ask\":7,\"open\":true,\"proof\":\"{asked}\"}}"),
    ] {
        let answer = ask(&question);
        assert_eq!(answer.refusal(), (401, "locked".to_owned()), "{question}");
    }
    let names = fs::read_dir(site.home.path()).expect("the home").flatten();
    let names: Vec<_> = names.map(|entry| entry.file_name()).collect();
    assert!(!names
        .iter()
        .any(|name| name.to_str().is_some_and(open::is_file_name)));
}

/// Another program on the port that a note names. It gets one question.
fn impostor(act: impl FnOnce(&str, &mut TcpStream) + Send + 'static) -> TcpListener {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let own = listener.try_clone().expect("the same port");
    thread::spawn(move || {
        let (mut stream, _) = own.accept().expect("a question");
        let (mut raw, mut size) = ([0; 4096], 0);
        while !raw[..size].ends_with(b"}\n") {
            size += stream.read(&mut raw[size..]).expect("the question");
        }
        let question = String::from_utf8_lossy(&raw[..size]);
        let (_, body) = question.split_once("\r\n\r\n").expect("a head and a body");
        act(body, &mut stream);
    });
    listener
}

fn tell(answer: &str, stream: &mut TcpStream) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        answer.len()
    );
    // Whoever asked may have heard enough.
    _ = stream.write_all((head + answer).as_bytes());
}

#[test]
fn another_program_on_the_port_of_an_old_note_is_not_believed() {
    let home = tempfile::tempdir().expect("a folder");
    let home = home.path();
    let asked = |impostor: TcpListener| {
        let port = impostor.local_addr().expect("an address").port();
        let door = Door::new(port, PATIENCE).expect("a door");
        again::leave_note(home, &door).expect("a note");
        let start = Instant::now();
        assert_eq!(find_running(home), None);
        start.elapsed()
    };
    // It repeats what it was sent, which is all it can know.
    asked(impostor(tell));
    asked(impostor(|_, stream| tell("{\"proof\":\"00\"}", stream)));
    // Neither a flood nor silence holds up a start for long.
    let flood = asked(impostor(|_, stream| {
        tell("", stream);
        while stream.write_all(&[b' '; 1024]).is_ok() {}
    }));
    assert!(flood < millis(1_500), "{flood:?}");
    let silence = asked(impostor(|_, _| thread::sleep(PATIENCE)));
    assert!(silence < millis(5_000), "{silence:?}");
}

#[test]
fn a_note_that_others_could_have_read_or_made_is_ignored() {
    let site = Site::new();
    let home = site.home.path();
    let note = home.join("app.json");
    let text = fs::read(&note).expect("the note");
    fs::set_permissions(&note, Permissions::from_mode(0o644)).expect("a new mode");
    assert_eq!(find_running(home), None);
    fs::set_permissions(&note, Permissions::from_mode(0o600)).expect("a new mode");
    assert_eq!(find_running(home), Some(site.app.url()));

    for bad in [
        &b""[..],
        b"{}",
        b"{\"port\":0,\"secret\":\"00\"}",
        &[b' '; 5_000],
        &text[..40],
    ] {
        fs::write(&note, bad).expect("another note");
        assert_eq!(find_running(home), None);
    }
    let real = home.join("real.json");
    fs::write(&real, &text).expect("a file");
    fs::set_permissions(&real, Permissions::from_mode(0o600)).expect("a mode");
    fs::remove_file(&note).expect("no note");
    std::os::unix::fs::symlink(&real, &note).expect("a link");
    assert_eq!(find_running(home), None);
}

#[test]
fn the_first_opener_that_works_gets_the_file() {
    let file = Path::new("/nothing/open.html");
    let good: [&[&[&str]]; 4] = [
        &[&["true"]],
        &[&["no-such-program-here"], &["false"], &["true"]],
        // Still busy after a second, so it is showing the page.
        &[&["sh", "-c", "sleep 1.3; exit 1"]],
        &[&["test", "/nothing/open.html", "="]],
    ];
    for openers in good {
        open::hand_over(openers, file).unwrap_or_else(|error| panic!("{openers:?}: {error}"));
    }
    for openers in [&[][..], &[&["false"][..]], &[&["no-such-program-here"][..]]] {
        assert!(open::hand_over(openers, file).is_err());
    }
}

#[test]
fn the_log_does_not_grow_for_ever() {
    let site = Site::new();
    let path = site.home.path().join("app.log");
    let log = &site.app.inner.log;
    log.write("000001", "a", &"x\n".repeat(100_000));
    let first = fs::metadata(&path).expect("the log");
    assert_eq!(first.permissions().mode() & 0o777, 0o600);
    assert!(first.len() < 10_000, "a long story is cut short");
    fs::write(&path, "x".repeat((1 << 20) + 1)).expect("a full log");
    log.write("000002", "b", "y");
    let text = fs::read_to_string(&path).expect("the log");
    assert!(
        text.len() < 100 && text.ends_with(" 000002 b: y\n"),
        "{text}"
    );
}
