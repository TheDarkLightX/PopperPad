//! What a request must look like.

use super::super::serve::FILES;
use super::*;
use std::fs;
use std::path::Path;

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'";

/// No answer of any kind may go without these, or say more than it should.
fn is_dressed(answer: &Answer) {
    for (name, value) in [
        ("content-security-policy", POLICY),
        ("cache-control", "no-store"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
    ] {
        assert_eq!(answer.header(name), Some(value), "{}", answer.head);
    }
    for never in ["access-control", "set-cookie", "\nserver:", "x-powered-by"] {
        assert!(!answer.head.contains(never), "{}", answer.head);
    }
}

#[test]
fn the_page_and_all_its_files_are_served_as_they_are() {
    let site = Site::new();
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    assert!(FILES.len() > 3);
    for (address, kind, _) in FILES {
        let answer = site.send(&site.request("GET", address));
        let file = if *address == "/" {
            "index.html"
        } else {
            &address[1..]
        };
        assert_eq!(answer.status, 200, "{address}");
        assert_eq!(answer.header("content-type"), Some(*kind));
        assert_eq!(
            answer.body,
            fs::read(web.join(file)).expect("the file"),
            "{address}"
        );
        is_dressed(&answer);
    }
}

#[test]
fn every_kind_of_answer_carries_the_rules_for_the_browser() {
    let site = Site::new();
    let requests = [
        (site.get("/api/home"), 200),
        (site.post("/api/helper", "{}"), 200),
        (site.request("GET", "/nothing"), 404),
        (site.get("/api/refuse"), 404),
        (site.request("GET", "/api/home"), 401),
        (
            site.post("/api/helper", "{}")
                .with("Origin", "http://evil.example"),
            403,
        ),
        (site.get("/api/home").with("Host", "evil.example"), 421),
        (site.request("DELETE", "/"), 405),
        (site.request("OPTIONS", "/api/home"), 204),
        (site.post("/api/helper", "{"), 400),
        (site.get("/api/panic"), 500),
    ];
    for (request, status) in requests {
        let answer = site.send(&request);
        assert_eq!(answer.status, status, "{}", request.line);
        is_dressed(&answer);
    }
}

#[test]
fn head_and_options_say_what_they_should_and_no_more() {
    let site = Site::new();
    let whole = site.send(&site.request("GET", "/"));
    let head = site.send(&site.request("HEAD", "/"));
    assert_eq!((head.status, head.body.len()), (200, 0));
    let size = whole.body.len().to_string();
    assert_eq!(head.header("content-length"), Some(&*size));
    assert_eq!(head.header("content-type"), whole.header("content-type"));

    // Asked before a request from another origin. The silence about origins is the refusal.
    let options = site.request("OPTIONS", "/api/helper");
    let options = options.with("Origin", "http://evil.example");
    let options = site.send(&options.with("Access-Control-Request-Method", "POST"));
    assert_eq!((options.status, options.body.len()), (204, 0));
    assert_eq!(options.header("allow"), Some("get, head, post, options"));

    let wrong = [
        site.request("HEAD", "/api/home"),
        site.request("PUT", "/api/home"),
        site.request("TRACE", "/"),
        site.request("POST", "/"),
        site.post("/js/main.js", "{}"),
        site.post("/api/stream", "{}"),
    ];
    for request in wrong {
        let answer = site.send(&request);
        assert_eq!(answer.status, 405, "{}", request.line);
        assert!(answer.header("allow").is_some());
    }
    assert_eq!(site.desk.calls(), 0);
}

#[test]
fn a_name_that_leads_here_is_not_this_address() {
    let site = Site::new();
    let port = site.port();
    for host in [
        "evil.example".to_owned(),
        format!("evil.example:{port}"),
        format!("127.0.0.1.evil.example:{port}"),
        format!("localhost.evil.example:{port}"),
        format!("localhost.:{port}"),
        format!("127.1:{port}"),
        format!("[::1]:{port}"),
        "127.0.0.1".to_owned(),
        "localhost:80".to_owned(),
        format!("user@127.0.0.1:{port}"),
        String::new(),
    ] {
        // A page that was led here believes that it is at home, so all else about it is right.
        let own = format!("http://{host}");
        let requests = [
            site.request("GET", "/"),
            site.get("/api/home"),
            site.post("/api/helper", "{}").with("Origin", &own),
            site.post("/api/unlock", "{}").with("Origin", &own),
        ];
        for request in requests {
            let answer = site.send(&request.with("Host", &host));
            assert_eq!(answer.refusal(), (421, "address".to_owned()), "{host}");
        }
    }
    let good = site.get("/api/home");
    let none = good.clone().without("Host");
    let two = good.clone().also("Host", "evil.example");
    let mut whole = good.clone();
    whole.line = format!("GET http://evil.example:{port}/api/home HTTP/1.1");
    for request in [none, two, whole] {
        assert_eq!(site.send(&request).status, 421);
    }
    assert_eq!(site.desk.calls(), 0);

    let other_name = good.with("Host", &format!("localhost:{port}"));
    assert_eq!(site.send(&other_name).status, 200);
}

#[test]
fn only_this_page_may_write() {
    let site = Site::new();
    let port = site.port();
    let good = site.post("/api/helper", "{}");
    assert_eq!(site.send(&good).status, 200);
    let named = format!("http://localhost:{port}");
    let same = good.clone().with("Host", &format!("localhost:{port}"));
    assert_eq!(site.send(&same.with("Origin", &named)).status, 200);

    let mut wrong = vec![good.clone().without("Origin")];
    for origin in [
        "http://evil.example",
        "null",
        "",
        "http://127.0.0.1",
        "http://127.0.0.1:1",
        &named,
        &format!("https://127.0.0.1:{port}"),
        &format!("http://127.0.0.1:{port}/"),
        &format!("http://127.0.0.1:{port}.evil.example"),
    ] {
        wrong.push(good.clone().with("Origin", origin));
        // Reading is refused as well when the browser says that another page asks.
        wrong.push(site.get("/api/home").with("Origin", origin));
    }
    let own = format!("http://127.0.0.1:{port}");
    wrong.push(good.clone().also("Origin", &own));
    for from in ["cross-site", "same-site", "none", "SAME-ORIGIN"] {
        wrong.push(good.clone().with("Sec-Fetch-Site", from));
        wrong.push(site.get("/api/home").with("Sec-Fetch-Site", from));
        let word = site.post("/api/unlock", "{}").without("X-PopperPad");
        wrong.push(word.with("Sec-Fetch-Site", from));
    }
    let before = site.desk.calls();
    for request in wrong {
        let answer = site.send(&request);
        assert_eq!(
            answer.refusal(),
            (403, "sender".to_owned()),
            "{}",
            request.head()
        );
    }
    assert_eq!(site.desk.calls(), before);
    let said = good.with("Sec-Fetch-Site", "same-origin");
    assert_eq!(site.send(&said).status, 200);
}

#[test]
fn another_page_may_lead_here_but_not_take_parts() {
    let site = Site::new();
    let from = |path: &str| {
        site.request("GET", path)
            .with("Sec-Fetch-Site", "cross-site")
    };
    assert_eq!(site.send(&from("/")).status, 200);
    assert_eq!(site.send(&from("/js/main.js")).status, 404);
    let own = site.request("GET", "/js/main.js");
    assert_eq!(
        site.send(&own.with("Sec-Fetch-Site", "same-origin")).status,
        200
    );
}

#[test]
fn nothing_works_without_the_key() {
    let site = Site::new();
    let key = site.key.clone();
    let (get, post) = (site.get("/api/home"), site.post("/api/helper", "{}"));
    let stream = site.get("/api/stream");
    let longer = format!("{key}0");
    let other = key.replace(|c: char| c.is_ascii_digit(), "a");
    for request in [get.clone(), post, stream] {
        let wrong = [
            request.clone().without("X-PopperPad"),
            request.clone().with("X-PopperPad", ""),
            request.clone().with("X-PopperPad", &key[..63]),
            request.clone().with("X-PopperPad", &longer),
            request.clone().with("X-PopperPad", &other),
            request.clone().with("X-PopperPad", &key.to_uppercase()),
            request.clone().also("X-PopperPad", &key),
            request
                .clone()
                .without("X-PopperPad")
                .with("Cookie", &format!("X-PopperPad={key}")),
        ];
        for request in wrong {
            let answer = site.send(&request);
            assert_eq!(
                answer.refusal(),
                (401, "locked".to_owned()),
                "{}",
                request.head()
            );
        }
    }
    let shown = site.request("GET", &format!("/api/home?X-PopperPad={key}"));
    assert_eq!(site.send(&shown).status, 401);
    assert_eq!(site.desk.calls(), 0);
    assert!(site.desk.seen().is_empty(), "a stranger is not a page");
    assert_eq!(site.send(&get).status, 200);
}

#[test]
fn a_form_of_another_page_cannot_pass_for_json() {
    let site = Site::new();
    let good = site.post("/api/helper", "{}");
    for kind in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "application/jsonp",
        "",
    ] {
        let answer = site.send(&good.clone().with("Content-Type", kind));
        assert_eq!(answer.refusal(), (415, "kind".to_owned()), "{kind}");
    }
    assert_eq!(site.send(&good.clone().without("Content-Type")).status, 415);
    let ticket = format!("{{\"ticket\":\"{}\"}}", site.app.ticket());
    let word = site
        .post("/api/unlock", ticket)
        .with("Content-Type", "text/plain");
    assert_eq!(site.send(&word).status, 415);
    let usual = good.with("Content-Type", "Application/JSON; charset=utf-8");
    assert_eq!(site.send(&usual).status, 200);
}

#[test]
fn no_address_leads_out_of_the_page() {
    let site = Site::new();
    for path in [
        "/index.html",
        "/js",
        "/js/",
        "//js/main.js",
        "/js/../js/main.js",
        "/js/%6dain.js",
        "/js/main.js%00",
        "/JS/main.js",
        "/../Cargo.toml",
        "/..%2fCargo.toml",
        "/%2e%2e/Cargo.toml",
        "/%252e%252e/Cargo.toml",
        "/js/..%5c..%5cCargo.toml",
        "/js/....//Cargo.toml",
        "/etc/passwd",
        "//etc/passwd",
        "/file:///etc/passwd",
        "/app.json",
        "/api",
        "/%61pi/home",
    ] {
        let answer = site.send(&site.get(path));
        assert_eq!(answer.refusal(), (404, "unknown".to_owned()), "{path}");
    }
    assert_eq!(site.desk.calls(), 0);
}

#[test]
fn the_desk_sees_only_plain_paths() {
    let site = Site::new();
    let long = format!("/api/{}", "a".repeat(300));
    for path in [
        "/api/",
        "/api//home",
        "/api/home/",
        "/api/../home",
        "/api/./home",
        "/api/%2e%2e/home",
        "/api/%2E/home",
        "/api/a%2fb",
        "/api/a%5cb",
        "/api/a%00",
        "/api/a%0a",
        "/api/%",
        "/api/%4",
        "/api/%+4",
        "/api/%zz",
        "/api/%ff",
        "/api/%e2%80%ae",
        &long,
    ] {
        let answer = site.send(&site.get(path));
        assert_eq!(answer.refusal(), (404, "unknown".to_owned()), "{path}");
    }
    assert_eq!(site.desk.calls(), 0);
    let name = format!("sha256%3A{}", "0f".repeat(32));
    let answer = site.send(&site.get(&format!("/api/games/{name}?all=1")));
    let path = format!("/api/games/sha256:{}", "0f".repeat(32));
    assert_eq!(
        answer.json(),
        object! {"path" => path, "query" => vec!["all=1"]}
    );
}

/// The server keeps no list of addresses below `/api/`: a new one needs a change in the desk alone.
#[test]
fn the_desk_decides_which_addresses_there_are() {
    let site = Site::new();
    let path = format!("/api/games/sha256:{}/watch", "0f".repeat(32));
    let answer = site.send(&site.post(&path, "{\"yes\":true}"));
    let body = object! {"yes" => true};
    assert_eq!(answer.json(), object! {"path" => path, "body" => body});
}

#[test]
fn a_question_is_read_once_and_only_one_way() {
    let site = Site::new();
    let asked = |query: &str| site.send(&site.get(&format!("/api/library?{query}")));
    let pairs = asked("query=two+squares%20%26%20%C3%A9%2B&&x&y=1=2").json();
    let wanted = vec!["query=two squares & é+", "x=", "y=1=2"];
    assert_eq!(pairs.get("query"), Some(&Json::from(wanted)));
    let long = format!("query={}", "a".repeat(5_000));
    for wrong in [
        "a=%",
        "a=%f",
        "a=%ff",
        "%zz=1",
        "a=1&a=2",
        "a=1&%61=2",
        &long,
    ] {
        assert_eq!(asked(wrong).refusal(), (400, "query".to_owned()), "{wrong}");
    }
}

#[test]
fn a_body_is_strict_json_or_nothing() {
    let site = Site::new();
    let nested = |depth: usize| format!("{{\"a\":{}{}}}", "[".repeat(depth), "]".repeat(depth));
    let deep = format!("{{\"a\":{}", "[".repeat(200_000));
    let (fits, too_deep) = (nested(31), nested(32));
    let good = [
        "{}",
        " {\"a\": [1, -2, true, null, \"x\\ud83d\\ude00\"]} ",
        "{\"a\":9007199254740991}",
        "{\"a\":\"[[[{{{\\\"[[[\"}",
        &fits,
    ];
    for body in good {
        let answer = site.send(&site.post("/api/helper", body));
        assert_eq!(answer.status, 200, "{body}");
        assert_eq!(
            answer.json().get("body"),
            Some(&loads_utf8(body.as_bytes()).expect("JSON"))
        );
    }
    let before = site.desk.calls();
    let bad: [&[u8]; 20] = [
        b"",
        b"{",
        b"[]",
        b"1",
        b"null",
        b"\"text\"",
        b"{} {}",
        b"{'a':1}",
        b"{\"a\":1,}",
        b"{\"a\":1.5}",
        b"{\"a\":1e3}",
        b"{\"a\":NaN}",
        b"{\"a\":-Infinity}",
        b"{\"a\":9007199254740992}",
        b"{\"a\":-9007199254740992}",
        b"{\"a\":1,\"a\":2}",
        b"{\"a\":{\"b\":1,\"\\u0062\":2}}",
        b"{\"a\":\"\\ud83d\"}",
        b"{\"a\":\"\xff\"}",
        b"\xef\xbb\xbf{}",
    ];
    for body in bad
        .into_iter()
        .chain([too_deep.as_bytes(), deep.as_bytes()])
    {
        let answer = site.send(&site.post("/api/helper", body));
        let shown = String::from_utf8_lossy(&body[..body.len().min(60)]);
        assert_eq!(answer.refusal(), (400, "body".to_owned()), "{shown}");
    }
    assert_eq!(site.desk.calls(), before);
}

#[test]
fn a_refusal_reaches_the_page_in_its_own_words() {
    let site = Site::new();
    let answer = site.send(&site.get("/api/refuse"));
    let told = object! {
        "say" => "We don't know this problem yet.", "do" => "Try again in a minute", "code" => "unknown",
    };
    assert_eq!(
        (answer.status, answer.json()),
        (404, object! {"error" => told})
    );
    // Whatever the desk says, a refusal is not a success.
    assert_eq!(site.send(&site.get("/api/odd-refusal")).status, 400);
}

#[test]
fn a_fault_in_the_desk_is_a_calm_answer_and_a_line_in_the_log() {
    let site = Site::new();
    for (path, why) in [
        ("/api/panic", "the \\\"secret\\\" plan\\nfailed at line 7"),
        ("/api/nan", "Out of range float values"),
    ] {
        let answer = site.send(&site.get(path));
        assert_eq!(answer.refusal(), (500, "fault".to_owned()));
        let text = String::from_utf8(answer.body.clone()).expect("text");
        for hidden in ["secret", "panic", "line 7", "float", ".rs"] {
            assert!(!text.contains(hidden), "{text}");
        }
        let act = answer
            .json()
            .get("error")
            .and_then(|error| error.get("do"))
            .cloned();
        let act = act.expect("one thing to do");
        let digits = |c: char| !c.is_ascii_digit();
        let number = act
            .as_str()
            .expect("text")
            .split(digits)
            .find(|part| part.len() == 6);
        let number = number.expect("a number to find it again");
        let log = fs::read_to_string(site.home.path().join("app.log")).expect("a log");
        let line = log.lines().last().expect("a line");
        assert!(line.contains(&format!(" {number} GET {path}: ")), "{line}");
        assert!(line.contains(why), "{line}");
    }
    assert_eq!(site.send(&site.get("/api/home")).status, 200, "it lives on");
}
