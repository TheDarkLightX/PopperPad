//! Every rule of the server, asked over real sockets. Each test here fails without its rule.

mod door;
mod live;
mod load;
mod requests;
mod second;

use super::{App, Limits};
use crate::say::{Desk, Refuse};
use popperpad_core::json::loads_utf8;
use popperpad_core::{object, Json};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Long enough for a busy test machine, and still an end for a test that would hang.
const PATIENCE: Duration = Duration::from_secs(10);

const fn millis(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// A desk that remembers what it was asked and misbehaves when asked to.
struct Fake {
    calls: AtomicUsize,
    seen: Mutex<Vec<bool>>,
    news: Mutex<Receiver<Vec<Json>>>,
    tell: Sender<Vec<Json>>,
}

impl Fake {
    fn new() -> Self {
        let (tell, news) = mpsc::channel();
        Self {
            calls: AtomicUsize::new(0),
            seen: Mutex::default(),
            news: Mutex::new(news),
            tell,
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn seen(&self) -> Vec<bool> {
        self.seen.lock().expect("no panic while it is held").clone()
    }

    fn say(&self, messages: Vec<Json>) {
        self.tell.send(messages).expect("the desk listens");
    }
}

impl Desk for Fake {
    fn get(&self, path: &str, query: &[(String, String)]) -> Result<Json, Refuse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match path {
            "/api/panic" => panic!("the \"secret\" plan\nfailed at line 7"),
            "/api/nan" => Ok(object! {"x" => Json::Float(f64::NAN)}),
            "/api/slow" | "/api/slower" => {
                thread::sleep(millis(if path == "/api/slow" { 400 } else { 1_200 }));
                Ok(object! {})
            }
            "/api/large" => Ok(object! {"text" => "x".repeat(24 << 20)}),
            "/api/refuse" => Err(Refuse {
                say: "We don't know this problem yet.".to_owned(),
                act: Some("Try again in a minute".to_owned()),
                code: "unknown",
                status: 404,
            }),
            "/api/odd-refusal" => Err(Refuse {
                say: "No.".to_owned(),
                act: None,
                code: "odd",
                status: 200,
            }),
            _ => {
                let pairs = query.iter().map(|(name, value)| format!("{name}={value}"));
                Ok(object! {"path" => path, "query" => pairs.collect::<Vec<_>>()})
            }
        }
    }

    fn post(&self, path: &str, body: &Json) -> Result<Json, Refuse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(object! {"path" => path, "body" => body.clone()})
    }

    fn changes(&self, after: u64, patience: Duration) -> (u64, Vec<Json>) {
        let news = self.news.lock().expect("no panic while it is held");
        match news.recv_timeout(patience) {
            Ok(messages) if messages.is_empty() => {
                drop(news);
                panic!("no news today")
            }
            Ok(messages) => (after + 1, messages),
            Err(_) => (after, Vec::new()),
        }
    }

    fn watched(&self, open: bool) {
        let mut seen = self.seen.lock().expect("no panic while it is held");
        seen.push(open);
    }
}

/// An app with a fake desk in a folder of its own.
struct Site {
    app: App,
    desk: Arc<Fake>,
    home: TempDir,
    key: String,
}

impl Site {
    fn new() -> Self {
        Self::within(Limits::default())
    }

    fn within(limits: Limits) -> Self {
        let home = tempfile::tempdir().expect("a folder");
        let desk = Arc::new(Fake::new());
        let app = App::start_within(desk.clone(), home.path(), Some(0), limits);
        let app = app.expect("a running app");
        let key = app.inner.door.unlock(&app.ticket());
        let key = key.expect("a fresh ticket").to_owned();
        Self {
            app,
            desk,
            home,
            key,
        }
    }

    fn port(&self) -> u16 {
        self.app.inner.door.port()
    }

    /// What the page itself would send.
    fn get(&self, path: &str) -> Request {
        self.request("GET", path).with("X-PopperPad", &self.key)
    }

    fn post(&self, path: &str, body: impl AsRef<[u8]>) -> Request {
        let mut request = self
            .request("POST", path)
            .with("X-PopperPad", &self.key)
            .with("Origin", &format!("http://127.0.0.1:{}", self.port()))
            .with("Content-Type", "application/json")
            .with("Content-Length", &body.as_ref().len().to_string());
        request.body = body.as_ref().to_vec();
        request
    }

    fn request(&self, method: &str, path: &str) -> Request {
        Request {
            line: format!("{method} {path} HTTP/1.1"),
            headers: Vec::new(),
            body: Vec::new(),
        }
        .with("Host", &format!("127.0.0.1:{}", self.port()))
        .with("Connection", "close")
    }

    fn unlock(&self, ticket: &str) -> Answer {
        let word = format!("{{\"ticket\":\"{ticket}\"}}");
        let request = self.post("/api/unlock", word);
        self.send(&request.without("X-PopperPad"))
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port())).expect("a connection");
        let patience = Some(PATIENCE);
        stream.set_read_timeout(patience).expect("a time limit");
        stream.set_write_timeout(patience).expect("a time limit");
        stream
    }

    fn send(&self, request: &Request) -> Answer {
        let mut stream = self.connect();
        // The server may answer and leave before it took everything.
        _ = stream.write_all(&request.bytes());
        Answer::read(&mut stream)
    }

    fn listen(&self) -> Stream {
        let mut stream = self.connect();
        let request = self.get("/api/stream").without("Connection");
        stream.write_all(&request.bytes()).expect("a request");
        let mut stream = Stream(BufReader::new(stream));
        assert_eq!(stream.line().as_deref(), Some("HTTP/1.1 200 OK"));
        stream
    }
}

#[derive(Clone)]
struct Request {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn with(self, name: &str, value: &str) -> Self {
        self.without(name).also(name, value)
    }

    fn without(mut self, name: &str) -> Self {
        self.headers.retain(|(known, _)| known != name);
        self
    }

    fn also(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    fn head(&self) -> String {
        let lines = self
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"));
        format!("{}\r\n{}\r\n", self.line, lines.collect::<String>())
    }

    fn bytes(&self) -> Vec<u8> {
        [self.head().as_bytes(), &self.body].concat()
    }
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn read(stream: &mut TcpStream) -> Self {
        let raw = read_all(stream);
        let gap = raw.windows(4).position(|four| four == b"\r\n\r\n");
        let gap = gap.unwrap_or_else(|| panic!("no answer: {:?}", String::from_utf8_lossy(&raw)));
        let head = String::from_utf8(raw[..gap + 2].to_vec()).expect("a head in ASCII");
        let status = head.split(' ').nth(1).and_then(|text| text.parse().ok());
        Self {
            status: status.expect("a status"),
            head: head.to_ascii_lowercase(),
            body: raw[gap + 4..].to_vec(),
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines().filter_map(|line| line.split_once(": "));
        lines
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value)
    }

    fn json(&self) -> Json {
        loads_utf8(&self.body).expect("JSON")
    }

    /// The status and the code of a refusal, which always has a sentence for people.
    fn refusal(&self) -> (u16, String) {
        let told = self.json();
        let error = told.get("error").expect("a refusal");
        let say = error.get("say").and_then(Json::as_str).expect("a sentence");
        assert!(say.ends_with(['.', '/']), "{say}");
        assert!(error.get("do").is_some());
        let code = error.get("code").and_then(Json::as_str).expect("a code");
        (self.status, code.to_owned())
    }
}

/// Everything until the other side leaves. A connection that was cut off counts as left.
fn read_all(stream: &mut TcpStream) -> Vec<u8> {
    let mut raw = Vec::new();
    match stream.read_to_end(&mut raw) {
        Err(error) if error.kind() == ErrorKind::WouldBlock => panic!("nobody hung up"),
        _ => raw,
    }
}

/// An open stream of news.
struct Stream(BufReader<TcpStream>);

impl Stream {
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        let size = self.0.read_line(&mut line).expect("a line in time");
        (size > 0).then(|| line.trim_end().to_owned())
    }

    /// The next message or comment, without what HTTP puts around it.
    fn next(&mut self) -> Option<String> {
        loop {
            let line = self.line()?;
            if line.starts_with("data: ") || line.starts_with(": ") {
                return Some(line);
            }
        }
    }
}

/// Wait until something is so, within the patience of a test.
fn until(what: &str, mut so: impl FnMut() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !so() {
        assert!(Instant::now() < end, "never happened: {what}");
        thread::sleep(millis(5));
    }
}
