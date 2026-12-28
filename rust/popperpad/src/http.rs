//! A small HTTP client: one request on one connection, which it then closes.
//!
//! It takes no reply that is longer or slower than the caller allows, follows nothing, and uses no proxy unless it is
//! told to. Its errors have the classes and texts of Python's `http.client`.

use crate::files::os_error_without_path;
use num_bigint::BigUint;
use popperpad_core::json::parse_int;
use popperpad_core::pyrepr::repr_str;
use popperpad_core::pytext::{self, is_space};
use popperpad_core::{Error, Result};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Python's limits for one line and for the number of headers.
const MAX_LINE: u64 = 65_536;
const MAX_HEADERS: usize = 100;

/// Who answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
}

impl Server {
    /// The host as a URL and the header `Host` write it.
    fn shown(&self) -> String {
        let host = bracketed(&self.host);
        let usual = if self.is_https { 443 } else { 80 };
        if self.port == usual {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// The host as it stands before a port. An IPv6 address has colons of its own.
fn bracketed(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

/// A server that passes on what we send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxy {
    pub server: Server,
    /// The header that says who we are, if the proxy wants to know.
    pub authorization: Option<String>,
}

/// How long everything may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The server may do nothing for this long.
    pub silence: Duration,
    /// All must be done by then.
    pub deadline: Instant,
}

impl Limits {
    #[must_use]
    pub fn is_over(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// How long the next step may take.
    fn next(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timed_out());
        }
        Ok(left.min(self.silence))
    }
}

fn timed_out() -> io::Error {
    io::Error::new(ErrorKind::TimedOut, "timed out")
}

/// A read or write that ended with its time limit says that it would block.
fn in_time<T>(done: io::Result<T>) -> io::Result<T> {
    done.map_err(|error| match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => timed_out(),
        _ => error,
    })
}

struct Socket {
    tcp: TcpStream,
    limits: Limits,
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.limits.next()?))?;
        in_time(self.tcp.read(buffer))
    }
}

impl Write for Socket {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.limits.next()?))?;
        in_time(self.tcp.write(data))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

enum Stream {
    Plain(Socket),
    Secret(Box<StreamOwned<ClientConnection, Socket>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buffer),
            // Many servers hang up without a word. What the headers promise shows whether something is missing.
            Self::Secret(stream) => match stream.read(buffer) {
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(0),
                read => read,
            },
        }
    }
}

impl Write for Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(data),
            Self::Secret(stream) => stream.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Secret(stream) => stream.flush(),
        }
    }
}

/// The error of Python's `socket.create_connection`, which tells only of the last address.
fn connect_tcp(host: &str, port: u16, limits: Limits) -> Result<Socket> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| no_address(&error))?;
    let mut problem = Error::new("OSError", "getaddrinfo returns an empty list");
    for address in addresses {
        let connected = limits
            .next()
            .and_then(|time| in_time(TcpStream::connect_timeout(&address, time)));
        match connected {
            Ok(tcp) => return Ok(Socket { tcp, limits }),
            Err(error) => problem = os_error_without_path(&error),
        }
    }
    Err(problem)
}

/// Python's `socket.gaierror`. Rust gives the text, but not the number that goes with it.
fn no_address(error: &io::Error) -> Error {
    let text = error.to_string();
    let reason = text.rsplit(": ").next().unwrap_or(&text);
    let code = match reason {
        "Name or service not known" => "[Errno -2] ",
        "Temporary failure in name resolution" => "[Errno -3] ",
        "No address associated with hostname" => "[Errno -5] ",
        _ => "",
    };
    Error::new("OSError", format!("{code}{reason}"))
}

/// Trust whom this computer trusts. `SSL_CERT_FILE` and `SSL_CERT_DIR` can name others.
fn tls_settings() -> Result<ClientConfig> {
    let refused = |error: rustls::Error| Error::new("OSError", error.to_string());
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    #[expect(
        deprecated,
        reason = "a computer of the far future may read what passed, and none of it is secret"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let settings = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(refused)?;
    Ok(settings.with_root_certificates(roots).with_no_client_auth())
}

fn encrypted(socket: Socket, host: &str) -> Result<Stream> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|error| Error::new("OSError", error.to_string()))?;
    let connection = ClientConnection::new(Arc::new(tls_settings()?), name)
        .map_err(|error| Error::new("OSError", error.to_string()))?;
    let mut stream = StreamOwned::new(connection, socket);
    while stream.conn.is_handshaking() {
        let done = stream.conn.complete_io(&mut stream.sock);
        done.map_err(|error| {
            // Tell the server too, if it still listens.
            _ = stream.conn.write_tls(&mut stream.sock);
            os_error_without_path(&error)
        })?;
    }
    Ok(Stream::Secret(Box::new(stream)))
}

/// A connection for one request.
pub struct Connection {
    stream: Stream,
    host: String,
}

/// The parts of a request's body, made as they are sent.
pub type Parts<'a> = &'a mut dyn Iterator<Item = Result<Vec<u8>>>;

impl Connection {
    pub fn open(server: &Server, limits: Limits) -> Result<Self> {
        Self::over(connect_tcp(&server.host, server.port, limits)?, server)
    }

    /// An encrypted connection through a proxy, which cannot read what it passes on.
    pub fn through(server: &Server, proxy: &Proxy, limits: Limits) -> Result<Self> {
        let mut socket = connect_tcp(&proxy.server.host, proxy.server.port, limits)?;
        let host = format!("{}:{}", bracketed(&server.host), server.port);
        let mut ask = format!("CONNECT {host} HTTP/1.1\r\n");
        if let Some(authorization) = &proxy.authorization {
            ask.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
        }
        ask.push_str(&format!("Host: {host}\r\n\r\n"));
        let sent = socket.write_all(ask.as_bytes());
        sent.map_err(|error| os_error_without_path(&error))?;
        // One byte at a time, so that what comes after the reply is left for the encrypted connection.
        let (status, _) = read_head(&mut BufReader::with_capacity(1, &mut socket))?;
        if status != 200 {
            let problem = format!("Tunnel connection failed: {status}");
            return Err(Error::new("OSError", problem));
        }
        Self::over(socket, server)
    }

    fn over(socket: Socket, server: &Server) -> Result<Self> {
        Ok(Self {
            stream: if server.is_https {
                encrypted(socket, &server.host)?
            } else {
                Stream::Plain(socket)
            },
            host: server.shown(),
        })
    }

    /// The same connection, with this text for the host in the request. A proxy needs to know the one behind it.
    #[must_use]
    pub fn for_host(self, host: &str) -> Self {
        Self {
            host: host.to_owned(),
            ..self
        }
    }

    /// Send a request and read the start of the reply. `target` and the headers must be in a form that HTTP allows.
    pub fn request(
        mut self,
        method: &str,
        target: &str,
        headers: &[(&str, &str)],
        body: Option<Parts<'_>>,
    ) -> Result<Response> {
        let mut head = format!(
            "{method} {target} HTTP/1.1\r\nHost: {}\r\nAccept-Encoding: identity\r\n",
            self.host
        );
        match &body {
            Some(_) => head.push_str("Transfer-Encoding: chunked\r\n"),
            None if method == "POST" => head.push_str("Content-Length: 0\r\n"),
            None => {}
        }
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        self.send(head.as_bytes())?;
        if let Some(parts) = body {
            for part in parts {
                let part = part?;
                if part.is_empty() {
                    continue; // It would end the body.
                }
                let mut chunk = format!("{:X}\r\n", part.len()).into_bytes();
                chunk.extend(part);
                chunk.extend(b"\r\n");
                self.send(&chunk)?;
            }
            self.send(b"0\r\n\r\n")?;
        }
        Response::start(BufReader::new(self.stream))
    }

    fn send(&mut self, data: &[u8]) -> Result<()> {
        let sent = self.stream.write_all(data);
        sent.and_then(|()| self.stream.flush())
            .map_err(|error| os_error_without_path(&error))
    }
}

/// Every class of `http.client.HTTPException` that this file raises. They are no `OSError` and no `ValueError`.
#[must_use]
pub fn is_http_error(error: &Error) -> bool {
    matches!(
        error.class,
        "BadStatusLine"
            | "HTTPException"
            | "IncompleteRead"
            | "InvalidURL"
            | "LineTooLong"
            | "RemoteDisconnected"
            | "UnknownProtocol"
    )
}

/// Refuse a host that could smuggle something into a request.
pub fn check_host(host: &str) -> Result<()> {
    match host.chars().find(|one| *one <= ' ' || *one == '\x7f') {
        None => Ok(()),
        Some(wrong) => {
            let (host, wrong) = (repr_str(host), repr_str(&wrong.to_string()));
            let problem = "URL can't contain control characters.";
            Err(Error::new(
                "InvalidURL",
                format!("{problem} {host} (found at least {wrong})"),
            ))
        }
    }
}

fn read_line(stream: &mut impl BufRead, what: &str) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    let read = stream.take(MAX_LINE + 1).read_until(b'\n', &mut line);
    read.map_err(|error| os_error_without_path(&error))?;
    if line.len() as u64 > MAX_LINE {
        let problem = format!("got more than {MAX_LINE} bytes when reading {what}");
        return Err(Error::new("LineTooLong", problem));
    }
    Ok(line)
}

type Headers = Vec<(String, String)>;

/// The lines up to the empty one that ends them.
fn read_header_lines(stream: &mut impl BufRead) -> Result<String> {
    let mut lines = String::new();
    for _ in 0..MAX_HEADERS {
        let line = read_line(stream, "header line")?;
        if matches!(&line[..], b"\r\n" | b"\n" | b"") {
            return Ok(lines);
        }
        lines.extend(line.into_iter().map(char::from));
    }
    let problem = format!("got more than {MAX_HEADERS} headers");
    Err(Error::new("HTTPException", problem))
}

/// The headers as Python's `email.parser` finds them. The first line that has no form of a header ends them.
fn parse_headers(lines: &str) -> Headers {
    let mut headers = Headers::new();
    // Python hangs a line that continues one that it ignores on nothing.
    let mut is_open = false;
    for line in lines_with_ends(lines) {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = headers.last_mut().filter(|_| is_open) {
                value.push_str(line);
            }
            continue;
        }
        is_open = false;
        if line.starts_with("From ") {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            break;
        };
        if !name.chars().all(|character| character.is_ascii_graphic()) {
            break;
        }
        if name.is_empty() {
            continue;
        }
        let value = value.trim_start_matches([' ', '\t']).to_owned();
        headers.push((name.to_ascii_lowercase(), value));
        is_open = true;
    }
    for (_, value) in &mut headers {
        value.truncate(value.trim_end_matches(['\r', '\n']).len());
    }
    headers
}

/// The lines of a text, which can end with `\r` too.
fn lines_with_ends(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let end = match rest.find(['\r', '\n']) {
            Some(at) if rest[at..].starts_with("\r\n") => at + 2,
            Some(at) => at + 1,
            None => rest.len(),
        };
        let (line, after) = rest.split_at(end);
        rest = after;
        (!line.is_empty()).then_some(line)
    })
}

/// The status and the headers of a reply.
fn read_head(stream: &mut impl BufRead) -> Result<(u16, Headers)> {
    loop {
        let line = read_line(stream, "status line")?;
        if line.is_empty() {
            let problem = "Remote end closed connection without response";
            return Err(Error::new("RemoteDisconnected", problem));
        }
        let line: String = line.into_iter().map(char::from).collect();
        let bad = || Error::new("BadStatusLine", line.clone());
        let mut words = line.split(is_space).filter(|word| !word.is_empty());
        let version = words.next().filter(|word| word.starts_with("HTTP/"));
        let version = version.ok_or_else(bad)?;
        let status = words.next().and_then(pytext::int);
        let status = status.and_then(|status| u16::try_from(status).ok());
        let status = status.filter(|status| (100..=999).contains(status));
        let status = status.ok_or_else(bad)?;
        if status == 100 {
            read_header_lines(stream)?;
            continue;
        }
        if !version.starts_with("HTTP/1.") && version != "HTTP/0.9" {
            return Err(Error::new("UnknownProtocol", version));
        }
        return Ok((status, parse_headers(&read_header_lines(stream)?)));
    }
}

/// How the end of a body shows.
enum Body {
    /// So many bytes are still to come. A server can promise any number of them.
    Length(BigUint),
    /// In chunks. The number is what is left of the current one, once there is one.
    Chunks(Option<u64>),
    UntilClosed,
    Ended,
}

impl Body {
    fn new(status: u16, headers: &Headers) -> Result<Self> {
        let has_no_body = matches!(status, 100..=199 | 204 | 304);
        let all = |wanted: &str| {
            let found = headers.iter().filter(move |(name, _)| name == wanted);
            found.map(|(_, value)| value.as_str()).collect::<Vec<_>>()
        };
        let coding = all("transfer-encoding");
        if coding
            .first()
            .is_some_and(|coding| coding.eq_ignore_ascii_case("chunked"))
        {
            return Ok(Self::Chunks(None));
        }
        let lengths = all("content-length").join(",");
        let mut lengths = lengths
            .split(',')
            .map(|length| length.trim_matches([' ', '\t']));
        let length = lengths.next().unwrap_or_default();
        if lengths.any(|other| other != length) {
            let problem = "got conflicting Content-Length values";
            return Err(Error::new("HTTPException", problem));
        }
        let is_number = !length.is_empty() && length.bytes().all(|byte| byte.is_ascii_digit());
        Ok(if is_number {
            let length = parse_int(length)?;
            Self::Length(if has_no_body {
                BigUint::ZERO
            } else {
                length.magnitude().clone()
            })
        } else if has_no_body {
            Self::Length(BigUint::ZERO)
        } else {
            Self::UntilClosed
        })
    }
}

/// A reply whose body is still to be read.
pub struct Response {
    stream: BufReader<Stream>,
    pub status: u16,
    headers: Headers,
    body: Body,
}

impl Response {
    fn start(mut stream: BufReader<Stream>) -> Result<Self> {
        let (status, headers) = read_head(&mut stream)?;
        Ok(Self {
            body: Body::new(status, &headers)?,
            stream,
            status,
            headers,
        })
    }

    /// The first header with this name, which must be in small letters.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    /// How many bytes the server has promised that were not read yet.
    #[must_use]
    pub fn missing(&self) -> Option<&BigUint> {
        match &self.body {
            Body::Length(left) if *left != BigUint::ZERO => Some(left),
            _ => None,
        }
    }

    /// The next bytes of the body, `limit` of them unless it ends before.
    pub fn read(&mut self, limit: u64) -> Result<Vec<u8>> {
        match &self.body {
            Body::Ended => Ok(Vec::new()),
            Body::UntilClosed => self.take(limit),
            Body::Length(left) => {
                let left = left.clone();
                let data = self.take(limit.min(u64::try_from(&left).unwrap_or(u64::MAX)))?;
                self.body = Body::Length(left - data.len());
                Ok(data)
            }
            Body::Chunks(_) => self.read_chunks(limit),
        }
    }

    fn take(&mut self, limit: u64) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        let read = Read::by_ref(&mut self.stream)
            .take(limit)
            .read_to_end(&mut data);
        read.map_err(|error| os_error_without_path(&error))?;
        Ok(data)
    }

    /// An error counts only the bytes of the chunks that this call has read to their end.
    fn read_chunks(&mut self, limit: u64) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        loop {
            let left = self.chunk_left()?;
            let Some(left) = left.ok_or_else(|| incomplete(data.len()))? else {
                return Ok(data);
            };
            let wanted = left.min(limit - data.len() as u64);
            let part = self.take(wanted)?;
            if (part.len() as u64) < wanted {
                return Err(incomplete(data.len()));
            }
            data.extend(part);
            self.body = Body::Chunks(Some(left - wanted));
            if data.len() as u64 == limit {
                return Ok(data);
            }
        }
    }

    /// What is left of the current chunk or the next one. `Some(None)` after the last, and none where no chunk begins.
    fn chunk_left(&mut self) -> Result<Option<Option<u64>>> {
        let current = match self.body {
            Body::Chunks(current) => current,
            _ => return Ok(Some(None)),
        };
        if current.is_some_and(|left| left > 0) {
            return Ok(Some(current));
        }
        if current.is_some() && self.take(2)?.len() < 2 {
            return Ok(None);
        }
        let line = read_line(&mut self.stream, "chunk size")?;
        let Some(size) = chunk_size(&line) else {
            return Ok(None);
        };
        self.body = Body::Chunks(Some(size));
        if size > 0 {
            return Ok(Some(Some(size)));
        }
        while !matches!(
            &read_line(&mut self.stream, "trailer line")?[..],
            b"\r\n" | b"\n" | b""
        ) {}
        self.body = Body::Ended;
        Ok(Some(None))
    }
}

/// The number on the line before a chunk. One that is too large for a `u64` is larger than any body that is read.
fn chunk_size(line: &[u8]) -> Option<u64> {
    let size = line.split(|byte| *byte == b';').next()?;
    let size = size.trim_ascii_end();
    if size.is_empty() || !size.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let digit = |byte: &u8| char::from(*byte).to_digit(16).map_or(0, u64::from);
    Some(size.iter().fold(0, |size: u64, byte| {
        size.saturating_mul(16).saturating_add(digit(byte))
    }))
}

fn incomplete(read: usize) -> Error {
    Error::new(
        "IncompleteRead",
        format!("IncompleteRead({read} bytes read)"),
    )
}
