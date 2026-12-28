//! A server on this computer that gives one answer to each connection, whatever it is asked.

use crate::arguments::list;
use popperpad_core::{codec, Json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

pub struct Node {
    address: String,
    is_done: Arc<AtomicBool>,
    serving: JoinHandle<Vec<Vec<u8>>>,
}

impl Node {
    pub fn start(answers: &[Json]) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
        let address = listener.local_addr().expect("its address").to_string();
        let is_done = Arc::new(AtomicBool::new(false));
        let answers: Vec<Vec<u8>> = answers.iter().map(unpacked).collect();
        let is_over = Arc::clone(&is_done);
        let serving = std::thread::spawn(move || serve(&listener, answers, &is_over));
        Self {
            address,
            is_done,
            serving,
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// The address, and what the server was asked: each time the head, and the size and digest of the body.
    pub fn stop(self) -> (String, Json) {
        self.is_done.store(true, Ordering::SeqCst);
        // The server handles the connections in their order, so it has seen all others by then.
        _ = TcpStream::connect(&self.address);
        let requests = self.serving.join().expect("the server ends");
        let shown = requests.iter().map(|request| shown(request, &self.address));
        let shown = Json::from(shown.collect::<Vec<Json>>());
        (self.address, shown)
    }
}

fn serve(listener: &TcpListener, answers: Vec<Vec<u8>>, is_done: &AtomicBool) -> Vec<Vec<u8>> {
    let mut answers = answers.into_iter();
    let mut requests = Vec::new();
    for connection in listener.incoming() {
        let mut connection = connection.expect("a connection");
        if is_done.load(Ordering::SeqCst) {
            break;
        }
        requests.push(read_request(&mut connection));
        // The client can hang up.
        _ = connection.write_all(&answers.next().unwrap_or_default());
    }
    requests
}

fn read_request(connection: &mut TcpStream) -> Vec<u8> {
    let (mut data, mut buffer) = (Vec::new(), vec![0; 65_536]);
    while let Ok(read @ 1..) = connection.read(&mut buffer) {
        data.extend(&buffer[..read]);
        let is_chunked = find(&data, b"\r\nTransfer-Encoding: chunked\r\n").is_some();
        let end: &[u8] = if is_chunked {
            b"\r\n0\r\n\r\n"
        } else {
            b"\r\n\r\n"
        };
        if data.ends_with(end) {
            break;
        }
    }
    data
}

fn find(data: &[u8], wanted: &[u8]) -> Option<usize> {
    data.windows(wanted.len()).position(|part| part == wanted)
}

/// The address and the boundary differ from run to run.
fn shown(request: &[u8], address: &str) -> Json {
    let mut request = replaced(request, address.as_bytes(), b"HOST");
    if let Some(at) = find(&request, b"boundary=") {
        let at = at + b"boundary=".len();
        let boundary = request[at..at + 32].to_vec();
        request = replaced(&request, &boundary, b"BOUNDARY");
    }
    let end = find(&request, b"\r\n\r\n").unwrap_or(request.len());
    let body = &request[request.len().min(end + 4)..];
    let head: String = request[..end].iter().copied().map(char::from).collect();
    let digest = &codec::sha256_bytes(body)["sha256:".len()..];
    vec![head.into(), Json::from(body.len()), digest.into()].into()
}

fn replaced(data: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let (mut done, mut rest) = (Vec::new(), data);
    while let Some(at) = find(rest, old) {
        done.extend(&rest[..at]);
        done.extend(new);
        rest = &rest[at + old.len()..];
    }
    done.extend(rest);
    done
}

/// Bytes as hexadecimal digits. A number says how many of the same byte follow, which is the one before it.
fn unpacked(parts: &Json) -> Vec<u8> {
    let mut data = Vec::new();
    for part in list(parts) {
        match part.as_u64() {
            Some(times) => {
                let last = *data.last().expect("a byte before a number");
                let times = usize::try_from(times).expect("a small number");
                data.resize(data.len() + times, last);
            }
            None => data.extend(crate::bytes(part)),
        }
    }
    data
}
