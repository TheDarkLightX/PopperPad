//! Tickets and codes.

use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

const LOCKED: u16 = 401;

fn say(answer: &Answer) -> String {
    let told = answer.json();
    let say = told.get("error").and_then(|error| error.get("say"));
    say.and_then(Json::as_str).expect("a sentence").to_owned()
}

/// Another code than this one, of the right form.
fn wrong(code: &str) -> String {
    let first = if code.starts_with('A') { "B" } else { "A" };
    format!("{first}{}", &code[1..])
}

#[test]
fn a_ticket_gives_the_key_once() {
    let site = Site::new();
    let ticket = site.app.ticket();
    assert_ne!(ticket, site.app.ticket());
    let first = site.unlock(&ticket);
    assert_eq!(first.status, 200);
    let key = first.json().get("key").cloned().expect("the key");
    let key = key.as_str().expect("text");
    let asked = site.request("GET", "/api/home").with("X-PopperPad", key);
    assert_eq!(site.send(&asked).status, 200);
    for ticket in [&ticket, "", "0", &ticket[1..], &"0".repeat(64), "\\u0000"] {
        let answer = site.unlock(ticket);
        assert_eq!(answer.refusal(), (LOCKED, "locked".to_owned()));
        assert!(!answer.head.contains(key));
    }
    let post = |word: &str| site.send(&site.post("/api/unlock", word).without("X-PopperPad"));
    for word in ["{}", "{\"ticket\":null}", "{\"ticket\":[\"a\"]}"] {
        assert_eq!(post(word).status, LOCKED);
    }
    assert_eq!(
        post(&format!("{{\"ticket\":\"{}\"}}", "a".repeat(5_000))).status,
        413
    );
}

#[test]
fn many_who_hold_one_ticket_get_one_key() {
    let site = Site::new();
    for ticket in [site.app.ticket(), site.app.code()] {
        let opened = thread::scope(|scope| {
            let tries = [(); 12].map(|()| scope.spawn(|| site.unlock(&ticket).status == 200));
            tries
                .map(|one| one.join().expect("an answer"))
                .into_iter()
                .filter(|good| *good)
                .count()
        });
        assert_eq!(opened, 1);
    }
}

#[test]
fn tickets_and_codes_grow_old() {
    let site = Site::within(Limits {
        ticket: millis(600),
        ..Limits::default()
    });
    let (ticket, code) = (site.app.ticket(), site.app.code());
    let file = site.app.inner.door.file(site.home.path()).expect("a file");
    assert!(file.exists());
    until("the file is swept away", || !file.exists());
    assert_eq!(site.unlock(&ticket).status, LOCKED);
    assert_eq!(site.unlock(&code).status, LOCKED);
    assert_eq!(site.unlock(&site.app.ticket()).status, 200);
}

#[test]
fn only_the_last_few_tickets_work() {
    let site = Site::new();
    let tickets = [(); 9].map(|()| site.app.ticket());
    assert_eq!(site.unlock(&tickets[0]).status, LOCKED);
    for ticket in &tickets[1..] {
        assert_eq!(site.unlock(ticket).status, 200);
    }
}

#[test]
fn a_code_is_easy_to_type_and_works_once() {
    let site = Site::new();
    let code = site.app.code();
    let (left, right) = code.split_once('-').expect("two halves");
    assert_eq!((left.len(), right.len()), (4, 4));
    assert!(!code.contains(['0', '1', 'I', 'O']), "{code}");
    let typed = format!(" {} {}", left.to_lowercase(), right.to_lowercase());
    assert_eq!(site.unlock(&typed).status, 200);
    assert_eq!(site.unlock(&code).status, LOCKED);

    let (old, new) = (site.app.code(), site.app.code());
    assert_eq!(site.unlock(&old).status, LOCKED);
    assert_eq!(site.unlock(&new).status, 200);
}

#[test]
fn a_code_cannot_be_guessed() {
    let site = Site::new();
    let code = site.app.code();
    let guess = wrong(&code);
    for left in [
        "4 tries are left",
        "3 tries are left",
        "2 tries are left",
        "One try is left",
    ] {
        let answer = site.unlock(&guess);
        assert!(answer.status == LOCKED && say(&answer).contains(left));
        // What cannot be a code is not a guess.
        assert_eq!(site.unlock("ABCD").status, LOCKED);
    }
    assert_eq!(site.unlock(&code).status, 200, "the fifth try counts");

    let code = site.app.code();
    for _ in 0..5 {
        assert_eq!(site.unlock(&wrong(&code)).status, LOCKED);
    }
    assert_eq!(site.unlock(&code).status, LOCKED, "there is no sixth");
}

#[test]
fn the_file_for_the_browser_is_this_persons_alone_and_goes_when_used() {
    let site = Site::new();
    let file = site.app.inner.door.file(site.home.path()).expect("a file");
    let about = fs::metadata(&file).expect("the file");
    assert_eq!(about.permissions().mode() & 0o777, 0o600);
    let text = fs::read_to_string(&file).expect("the file");
    let to = format!("location.replace(\"{}#ticket=", site.app.url());
    let (_, rest) = text.split_once(&to).expect("the way to the page");
    let ticket = &rest[..64];
    assert!(
        !file.to_string_lossy().contains(&ticket[..8]),
        "a name can be seen by others"
    );
    assert_eq!(site.unlock(ticket).status, 200);
    assert!(!file.exists());

    let unused = site.app.inner.door.file(site.home.path()).expect("a file");
    site.app.stop();
    assert!(!unused.exists());
}

#[test]
fn files_that_a_crash_left_are_swept_away() {
    let home = tempfile::tempdir().expect("a folder");
    let names = [
        "open-0123456789abcdef.html",
        "open-me.html",
        "notes.html",
        "open-0123456789abcdeg.html",
    ];
    for name in names {
        fs::write(home.path().join(name), "x").expect("a file");
    }
    let app = App::start(Arc::new(Fake::new()), home.path(), Some(0));
    app.expect("an app").stop();
    let left = names.map(|name| home.path().join(name).exists());
    assert_eq!(left, [false, true, true, true]);
}
