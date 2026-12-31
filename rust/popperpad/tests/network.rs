//! The network clients against servers that this test runs. `vectors/rust` has what an IPFS node is told and can say
//! (`ipfs.jsonl`), and what becomes of a search (`internet.jsonl`).
//!
//! `data/server.pem` is a certificate with its key for `kurate.org` and `elsewhere.example`. Only these tests trust its
//! issuer, `data/issuer.pem`.

use num_bigint::BigInt;
use popperpad::adapters::kubo::KuboClient;
use popperpad_core::json::loads;
use popperpad_core::Json;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
const PAGE: &str = r#"{"rows":[{"paper_id":"p","title":"t","category":"cs.AI","categories":[],"authors":[],
    "published":"2026","arxiv_id":"2608.01234v1","ratings":{"score":8.5}}]}"#;

/// The first line of every request that a server has seen.
type Seen = JoinHandle<Vec<String>>;

/// A server that takes one connection for each answer, and its address. `None` is a connection that stays silent.
fn serve(answers: Vec<Option<String>>) -> (String, Seen) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let address = listener.local_addr().expect("its address").to_string();
    let serving = spawn(move || {
        let mut seen = Vec::new();
        for answer in answers {
            let (mut plain, _) = listener.accept().expect("a connection");
            seen.push(read_head(&mut plain));
            if seen.last().is_some_and(|line| line.starts_with("CONNECT")) {
                plain
                    .write_all(b"HTTP/1.1 200 OK\r\n\r\n")
                    .expect("an answer");
                let mut stream = StreamOwned::new(encryption(), plain);
                let asked = read_head(&mut stream);
                if !asked.is_empty() {
                    seen.push(asked);
                    answer_with(&mut stream, answer);
                    stream.conn.send_close_notify();
                    _ = stream.flush();
                }
            } else {
                answer_with(&mut plain, answer);
            }
        }
        seen
    });
    (address, serving)
}

fn encryption() -> ServerConnection {
    let file = format!("{DATA}/server.pem");
    let certificates = CertificateDer::pem_file_iter(&file).expect("the file");
    let certificates = certificates
        .collect::<Result<_, _>>()
        .expect("certificates");
    let key = PrivateKeyDer::from_pem_file(&file).expect("the key");
    #[expect(deprecated, reason = "it is what the program uses")]
    let provider = rustls::crypto::ring::default_provider();
    let settings = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(certificates, key)
        .expect("a certificate and its key");
    ServerConnection::new(Arc::new(settings)).expect("a connection")
}

/// The first line of a request, or nothing if the client hangs up.
fn read_head(stream: &mut impl Read) -> String {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.extend(byte),
            _ => return String::new(),
        }
    }
    let head = String::from_utf8(head).expect("text");
    head.lines().next().unwrap_or_default().to_owned()
}

fn answer_with(stream: &mut impl Write, answer: Option<String>) {
    match answer {
        Some(answer) => stream.write_all(answer.as_bytes()).expect("an answer"),
        None => sleep(Duration::from_secs(2)),
    }
}

fn page(page: &str) -> Option<String> {
    let length = page.len();
    Some(format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{page}"
    ))
}

fn sent_on(place: &str) -> Option<String> {
    Some(format!(
        "HTTP/1.1 302 Found\r\nLocation: {place}\r\nContent-Length: 0\r\n\r\n"
    ))
}

/// The exit code and the output of a search that trusts the issuers in a file and goes through the server.
fn search(folder: &Path, address: &str, issuers: &str) -> (Option<i32>, Json) {
    let done = Command::new(env!("CARGO_BIN_EXE_popperpad"))
        .args(["kurate-discover", "--timeout-seconds", "1"])
        .current_dir(folder)
        .env_remove("no_proxy")
        .env_remove("NO_PROXY")
        .env("https_proxy", format!("http://{address}"))
        .env("SSL_CERT_FILE", format!("{DATA}/{issuers}"))
        .env("SSL_CERT_DIR", folder)
        .output()
        .expect("the program ends");
    let shown = String::from_utf8(done.stdout).expect("text");
    (done.status.code(), loads(&shown).expect("JSON"))
}

fn code_of(shown: &Json) -> Option<&str> {
    shown.get("error")?.get("code")?.as_str()
}

#[test]
fn a_search_is_encrypted_and_goes_where_the_server_sends_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let answers = vec![
        sent_on("https://elsewhere.example/a?b"),
        sent_on("../c"),
        page(PAGE),
    ];
    let (address, seen) = serve(answers);
    let (code, shown) = search(folder.path(), &address, "issuer.pem");
    assert_eq!(code, Some(0), "{shown:?}");
    let found = shown.get("candidate_refs").and_then(Json::as_array);
    assert_eq!(found.map(<[Json]>::len), Some(1));
    let seen = seen.join().expect("the server ends");
    let elsewhere = "CONNECT elsewhere.example:443 HTTP/1.1";
    assert_eq!(seen[0], "CONNECT kurate.org:443 HTTP/1.1");
    assert!(seen[1].starts_with("GET /api/papers-list?dataset=live&"));
    let rest = [elsewhere, "GET /a?b HTTP/1.1", elsewhere, "GET /c HTTP/1.1"];
    assert_eq!(seen[2..], rest);
}

#[test]
fn a_server_must_prove_who_it_is() {
    let folder = tempfile::tempdir().expect("a folder");
    let (address, seen) = serve(vec![sent_on("https://nowhere.example/"), page(PAGE)]);
    let (code, shown) = search(folder.path(), &address, "issuer.pem");
    assert_eq!(
        (code, code_of(&shown)),
        (Some(2), Some("REMOTE_UNAVAILABLE"))
    );
    let seen = seen.join().expect("the server ends");
    assert_eq!(seen[2..], ["CONNECT nowhere.example:443 HTTP/1.1"]);

    let (address, seen) = serve(vec![page(PAGE)]);
    let (code, shown) = search(folder.path(), &address, "no-such-file.pem");
    assert_eq!(
        (code, code_of(&shown)),
        (Some(2), Some("REMOTE_UNAVAILABLE"))
    );
    let seen = seen.join().expect("the server ends");
    assert_eq!(seen, ["CONNECT kurate.org:443 HTTP/1.1"]);
}

#[test]
fn a_silent_server_is_left() {
    let folder = tempfile::tempdir().expect("a folder");
    let (address, _) = serve(vec![None]);
    let start = Instant::now();
    let (code, shown) = search(folder.path(), &address, "issuer.pem");
    assert_eq!(
        (code, code_of(&shown)),
        (Some(2), Some("REMOTE_UNAVAILABLE"))
    );
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// The error of a request to a node, which says `first` and then `again` until the client hangs up.
fn node_error(first: &str, again: &'static str) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let address = listener.local_addr().expect("its address");
    let first = first.to_owned();
    let serving = spawn(move || {
        let (mut stream, _): (TcpStream, _) = listener.accept().expect("a connection");
        read_head(&mut stream);
        stream.write_all(first.as_bytes()).expect("an answer");
        while !again.is_empty() && stream.write_all(again.as_bytes()).is_ok() {
            sleep(Duration::from_millis(5));
        }
    });
    let client = KuboClient::new(&format!("http://{address}"), &BigInt::from(1));
    let error = client.expect("a client").pin("cid").expect_err("no pin");
    serving.join().expect("the client hangs up");
    error.message
}

/// What a computer says when nobody answers there depends on whether it has IPv6, so no recorded answer can cover this.
#[test]
fn a_node_may_have_an_ipv6_address() {
    let client = KuboClient::new("http://[::1]:1", &BigInt::from(5)).expect("a client");
    let error = client.pin("cid").expect_err("nobody is there").message;
    let words = [
        "Connection refused",
        "Address family not supported",
        "Cannot assign requested address",
        "Can't assign requested address",
    ];
    assert!(words.iter().any(|words| error.contains(words)), "{error}");
}

/// Every byte starts the time for silence again, so only the time for all of it ends this.
#[test]
fn a_node_that_never_finishes_is_left() {
    let start = Instant::now();
    for (first, again) in [
        ("", "HTTP/1.1 100 Continue\r\n\r\n"),
        ("HTTP/1.1 200 OK\r\nContent-Length: 10000000\r\n\r\n", "x"),
        ("HTTP/1.1 200 OK\r\n\r\n", "x"),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
            "1\r\nx\r\n",
        ),
    ] {
        let error = node_error(first, again);
        assert_eq!(error, "IPFS pin/add took more than 1 seconds", "{first}");
    }
    assert!(start.elapsed() < Duration::from_secs(8));
}

/// Two readers of one reply that see different ends can be played off against each other. Python has refused these
/// only for a short time, so its answers are not among the recorded ones.
#[test]
fn a_reply_has_one_clear_end() {
    let conflict = "HTTPException: got conflicting Content-Length values";
    let cut = "IncompleteRead: IncompleteRead(0 bytes read)";
    let whole = "0123456789abc";
    for (header, wanted) in [
        ("Content-Length: 3, 3", "012"),
        ("Content-Length: 3\r\nContent-Length: 3", "012"),
        ("Content-Length: 3, 4", conflict),
        ("Content-Length: 3\r\nContent-Length: 4", conflict),
        ("Content-Length: +3", whole),
        ("Content-Length: 1_0", whole),
    ] {
        let error = node_error(&format!("HTTP/1.1 500 No\r\n{header}\r\n\r\n{whole}"), "");
        assert_eq!(error, format!("IPFS pin/add failed: {wanted}"), "{header}");
    }
    for size in ["-1", "+3", "0x3", "1_0", " 3", ""] {
        let head = "HTTP/1.1 500 No\r\nTransfer-Encoding: chunked\r\n\r\n";
        let error = node_error(&format!("{head}{size}\r\n{whole}\r\n0\r\n\r\n"), "");
        assert_eq!(error, format!("IPFS pin/add failed: {cut}"), "{size}");
    }
}
