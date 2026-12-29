//! Answer other computers. Anyone can run this: a relay keeps and passes on what it can check, and nothing else.
//!
//! It never opens a connection because of something a stranger sent, and it knows no question that could name one.

use crate::address::network;
use crate::compare::{answer, print, read_ranges, read_session, Session, CUT};
use crate::identity::random;
use crate::store::{Store, MAX_BLOB};
use crate::wire::{
    add_frame, frames, lines, read, FRAME, MAX_BATCH, MAX_FEEDS, MAX_FILES, MAX_HEAD, MAX_QUESTION,
    SLOWEST,
};
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{HeaderValue, CONNECTION, CONTENT_TYPE, ORIGIN, X_CONTENT_TYPE_OPTIONS};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::{bad, encode, key, list, reference, row, uint, Fields, MAX_INT};
use popperpad_core::{object, Error, Json, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr, TcpListener as Listener};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch, Notify};
use tokio::time::{sleep, sleep_until, timeout, Instant};

/// Time for a request to wait for its turn and to be worked on, beside the time that its bytes need.
const WORK: Duration = Duration::from_secs(60);
/// How long somebody who sent something wrong has to wait.
const GROUNDED: Duration = Duration::from_secs(60);
/// Reading this many bytes of our own table counts like moving one.
const READING: usize = 8;

/// What one computer spends on strangers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Open at once. Each costs a socket and a few kilobytes.
    pub connections: usize,
    /// Of these from one address: a school class behind one router, half of it at the same moment.
    pub each: usize,
    /// To send a question's first lines, or to stay silent between two questions.
    pub silence: Duration,
    /// Bytes per second that a guest has to send or read at least. A slower line than an old phone's holds a place
    /// that others need.
    pub slowest: usize,
    /// Questions worked on at once. The rest wait their turn.
    pub workers: usize,
    /// Bytes that one address may move at once: a first copy of 100,000 lines.
    pub burst: usize,
    /// And per second after that.
    pub rate: usize,
    /// Bytes that every question counts for at least. A write that reaches the disk costs about as much.
    pub floor: usize,
    /// Addresses whose use is remembered.
    pub remembered: usize,
    /// Whether the last limits also hold for this computer itself. They do not as a rule: a web server in front of
    /// this one would look like a single visitor.
    pub count_local: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 128,
            each: 16,
            silence: Duration::from_secs(10),
            slowest: SLOWEST,
            workers: 4,
            burst: 64 << 20,
            rate: 1 << 20,
            floor: 16 << 10,
            remembered: 4_096,
            count_local: false,
        }
    }
}

/// A running relay. It stops when this is dropped.
pub struct Relay {
    address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    /// Port 0 takes any free one, see [`Relay::address`].
    pub fn start(store: Arc<Store>, listen: SocketAddr, limits: Limits) -> Result<Self> {
        Self::start_at(store, listen, limits, Arc::new(now))
    }

    /// The same with another clock, for practice ponds where time runs faster.
    pub fn start_at(
        store: Arc<Store>,
        listen: SocketAddr,
        limits: Limits,
        clock: Tell,
    ) -> Result<Self> {
        let failed = |error: std::io::Error| Error::new("OSError", format!("{listen}: {error}"));
        let listener = Listener::bind(listen).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let address = listener.local_addr().map_err(failed)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .max_blocking_threads(limits.workers.max(1))
            .build()
            .map_err(failed)?;
        let server = Arc::new(Server {
            store,
            limits,
            secret: random()?,
            guests: Mutex::default(),
            meter: Mutex::default(),
            clock,
        });
        let (stop, stopped) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("popperpad-relay".to_owned())
            .spawn(move || {
                runtime.block_on(async {
                    tokio::select! {
                        () = accept(listener, server) => {}
                        _ = stopped => {}
                    }
                });
                // Somebody's last question may still be worked on. Its answer reaches nobody any more.
                runtime.shutdown_background();
            })
            .map_err(failed)?;
        Ok(Self {
            address,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Tells the time in seconds since 1970.
pub type Tell = Arc<dyn Fn() -> u64 + Send + Sync>;

struct Server {
    store: Arc<Store>,
    limits: Limits,
    /// Makes a new random number for every session without remembering it.
    secret: [u8; 32],
    guests: Mutex<Guests>,
    meter: Mutex<BTreeMap<IpAddr, Allowance>>,
    clock: Tell,
}

// --- who may come in -------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Guests {
    next: u64,
    open: BTreeMap<u64, Guest>,
}

struct Guest {
    who: Option<IpAddr>,
    /// Since when nothing was asked. None while a question is worked on.
    silent: Option<Instant>,
    leave: Arc<Notify>,
}

/// A place among the guests. It is free again when this is dropped.
struct Place {
    server: Arc<Server>,
    number: u64,
    who: Option<IpAddr>,
    leave: Arc<Notify>,
}

impl Drop for Place {
    fn drop(&mut self) {
        held(&self.server.guests).open.remove(&self.number);
    }
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn accept(listener: Listener, server: Arc<Server>) {
    let Ok(listener) = TcpListener::from_std(listener) else {
        return;
    };
    loop {
        match listener.accept().await {
            Ok((stream, from)) => {
                if let Some(place) = server.admit(from.ip()) {
                    tokio::spawn(serve(stream, place));
                }
            }
            // For example too many open files. It passes when somebody leaves.
            Err(_) => sleep(Duration::from_millis(100)).await,
        }
    }
}

impl Server {
    /// When every place is taken, whoever has been silent longest makes way.
    fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Place> {
        let who = network(ip);
        let who = (self.limits.count_local || !who.is_loopback()).then_some(who);
        let mut guests = held(&self.guests);
        let same = guests.open.values().filter(|guest| guest.who == who);
        if who.is_some() && same.count() >= self.limits.each {
            return None;
        }
        if guests.open.len() >= self.limits.connections {
            let silent = guests
                .open
                .iter()
                .filter_map(|(number, guest)| guest.silent.map(|since| (since, *number)));
            let (_, longest) = silent.min()?;
            let guest = guests.open.remove(&longest)?;
            guest.leave.notify_one();
        }
        let (number, leave) = (guests.next, Arc::new(Notify::new()));
        guests.next += 1;
        guests.open.insert(
            number,
            Guest {
                who,
                silent: Some(Instant::now()),
                leave: leave.clone(),
            },
        );
        Some(Place {
            server: self.clone(),
            number,
            who,
            leave,
        })
    }
}

impl Place {
    fn silent(&self, since: Option<Instant>) {
        if let Some(guest) = held(&self.server.guests).open.get_mut(&self.number) {
            guest.silent = since;
        }
    }
}

/// Bytes that one address may still move. What is not used grows back.
#[derive(Debug, Clone, Copy)]
struct Allowance {
    left: usize,
    since: Instant,
    grounded: Option<Instant>,
}

impl Server {
    fn allowance(&self, who: IpAddr, now: Instant) -> Allowance {
        let Some(old) = held(&self.meter).get(&who).copied() else {
            return Allowance {
                left: self.limits.burst,
                since: now,
                grounded: None,
            };
        };
        let seconds = now.saturating_duration_since(old.since).as_millis() / 1_000;
        let grown = usize::try_from(seconds)
            .unwrap_or(usize::MAX)
            .saturating_mul(self.limits.rate);
        Allowance {
            left: old.left.saturating_add(grown).min(self.limits.burst),
            // What is left of a second counts next time.
            since: if grown > 0 { now } else { old.since },
            grounded: old.grounded.filter(|until| *until > now),
        }
    }

    fn may_ask(&self, who: Option<IpAddr>) -> bool {
        let Some(who) = who else { return true };
        let allowance = self.allowance(who, Instant::now());
        allowance.grounded.is_none() && allowance.left > 0
    }

    fn charge(&self, who: Option<IpAddr>, size: usize, wrong: bool) {
        let Some(who) = who else { return };
        let now = Instant::now();
        let mut allowance = self.allowance(who, now);
        allowance.left = allowance.left.saturating_sub(size.max(self.limits.floor));
        if wrong {
            allowance.grounded = Some(now + GROUNDED);
        }
        let mut meter = held(&self.meter);
        meter.insert(who, allowance);
        if meter.len() > self.limits.remembered {
            let oldest = meter
                .iter()
                .filter(|(_, use_of)| use_of.grounded.is_none())
                .min_by_key(|(_, use_of)| use_of.since)
                .or(meter.first_key_value())
                .map(|(who, _)| *who);
            oldest.and_then(|who| meter.remove(&who));
        }
    }
}

// --- one connection --------------------------------------------------------------------------------------------------

async fn serve(stream: TcpStream, place: Place) {
    // One clock for everything a guest can be slow at: whatever happens, the next question has to be here by then.
    let (until, moment) = watch::channel(Instant::now() + place.server.limits.silence);
    let _ = stream.set_nodelay(true);
    let service = service_fn(|request| talk(&place, &until, request));
    let connection = http1::Builder::new()
        .max_header_size(MAX_HEAD)
        .max_buf_size(2 * MAX_HEAD)
        .serve_connection(TokioIo::new(stream), service);
    tokio::select! {
        _ = connection => {}
        () = late(moment) => {}
        () = place.leave.notified() => {}
    }
}

async fn late(mut until: watch::Receiver<Instant>) {
    loop {
        let moment = *until.borrow_and_update();
        tokio::select! {
            () = sleep_until(moment) => return,
            changed = until.changed() => if changed.is_err() { return },
        }
    }
}

async fn talk(
    place: &Place,
    until: &watch::Sender<Instant>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (server, limits) = (&place.server, place.server.limits);
    place.silent(None);
    until.send_replace(Instant::now() + limits.time_for(MAX_BLOB) + WORK);
    let reply = server.hear(place.who, request).await;
    server.charge(place.who, reply.cost, reply.wrong);
    until.send_replace(Instant::now() + limits.time_for(reply.body.len()));
    place.silent(Some(Instant::now()));
    let stays = reply.status == StatusCode::OK || reply.status == StatusCode::NOT_FOUND;
    let mut response = Response::new(Full::new(Bytes::from(reply.body)));
    *response.status_mut() = reply.status;
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if !stays {
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
    Ok(response)
}

struct Reply {
    status: StatusCode,
    body: Vec<u8>,
    /// Bytes that this counts for.
    cost: usize,
    /// What was sent breaks the rules, so whoever sent it has to wait a while.
    wrong: bool,
}

impl Reply {
    fn no(status: StatusCode) -> Self {
        Self {
            status,
            body: Vec::new(),
            cost: 0,
            wrong: false,
        }
    }

    fn ok(body: Vec<u8>) -> Self {
        Self {
            cost: body.len(),
            body,
            ..Self::no(StatusCode::OK)
        }
    }

    fn json(value: &Json) -> Result<Self> {
        encode(value).map(Self::ok)
    }
}

/// A question by its method and path, and the most bytes it may bring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Hello,
    Heads,
    Feed(Key, u64),
    Feeds,
    Entries,
    Blob(Ref),
    KeepBlob(Ref),
    Blobs,
    KeepBlobs,
    Lines,
}

impl Asked {
    fn of(method: &Method, path: &str, query: Option<&str>) -> Option<Self> {
        let from = || match query {
            None => Some(0),
            Some(query) => {
                let digits = query.strip_prefix("from=")?;
                let plain = digits.bytes().all(|byte| byte.is_ascii_digit());
                digits.parse().ok().filter(|from| plain && *from <= MAX_INT)
            }
        };
        let (what, name) = path.strip_prefix("/v1/")?.split_once('/').map_or_else(
            || (path.trim_start_matches("/v1/"), None),
            |(what, name)| (what, Some(name)),
        );
        match (method, what, name) {
            (&Method::GET, "hello", None) => Some(Self::Hello),
            (&Method::POST, "heads", None) => Some(Self::Heads),
            (&Method::GET, "feed", Some(name)) => Some(Self::Feed(Key::parse(name).ok()?, from()?)),
            (&Method::POST, "feeds", None) => Some(Self::Feeds),
            (&Method::POST, "entries", None) => Some(Self::Entries),
            (&Method::GET, "blob", Some(name)) => Some(Self::Blob(Ref::parse(name).ok()?)),
            (&Method::PUT, "blob", Some(name)) => Some(Self::KeepBlob(Ref::parse(name).ok()?)),
            (&Method::POST, "blobs", None) => Some(Self::Blobs),
            (&Method::PUT, "blobs", None) => Some(Self::KeepBlobs),
            (&Method::POST, "lines", None) => Some(Self::Lines),
            _ => None,
        }
    }

    const fn most(self) -> usize {
        match self {
            Self::Hello | Self::Feed(..) | Self::Blob(_) => 0,
            Self::Heads | Self::Feeds | Self::Blobs | Self::Lines => MAX_QUESTION,
            Self::Entries => MAX_BATCH,
            Self::KeepBlob(_) => MAX_BLOB,
            Self::KeepBlobs => MAX_BATCH + FRAME * MAX_FILES,
        }
    }
}

impl Limits {
    fn time_for(&self, bytes: usize) -> Duration {
        self.silence + Duration::from_secs((bytes / self.slowest.max(1)) as u64)
    }
}

impl Server {
    /// Everything that can be refused before a byte of the body is read is refused before.
    async fn hear(self: &Arc<Self>, who: Option<IpAddr>, request: Request<Incoming>) -> Reply {
        if !self.may_ask(who) {
            return Reply::no(StatusCode::TOO_MANY_REQUESTS);
        }
        if request.headers().contains_key(ORIGIN) {
            // A web page that somebody is looking at has no business here.
            return Reply::no(StatusCode::FORBIDDEN);
        }
        let uri = request.uri();
        let Some(asked) = Asked::of(request.method(), uri.path(), uri.query()) else {
            return Reply::no(StatusCode::NOT_FOUND);
        };
        let body = request.into_body();
        let Some(size) = body.size_hint().exact() else {
            return Reply::no(StatusCode::LENGTH_REQUIRED);
        };
        if size > asked.most() as u64 {
            return Reply::no(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let size = size as usize;
        let Ok(Ok(body)) = timeout(self.limits.time_for(size), body.collect()).await else {
            return Reply::no(StatusCode::REQUEST_TIMEOUT);
        };
        let (server, body) = (self.clone(), body.to_bytes());
        let work = tokio::task::spawn_blocking(move || server.reply(asked, &body));
        let mut reply = match work.await {
            Ok(Ok(reply)) => reply,
            Ok(Err(error)) if !error.is_os_error() => Reply {
                wrong: true,
                ..Reply::no(StatusCode::BAD_REQUEST)
            },
            // A fault of ours. What went wrong inside is nobody's business.
            _ => Reply::no(StatusCode::INTERNAL_SERVER_ERROR),
        };
        reply.cost += size;
        reply
    }

    fn reply(&self, asked: Asked, body: &[u8]) -> Result<Reply> {
        let store = &self.store;
        match asked {
            Asked::Hello => Reply::json(&object! {"version" => 1}),
            Asked::Heads => self.heads(body),
            Asked::Feed(key, from) => Ok(Reply::ok(store.raws(&key, from, MAX_BATCH)?.concat())),
            Asked::Feeds => self.feeds(body),
            Asked::Entries => self.entries(body),
            Asked::Blob(name) => Ok(store.blob(&name)?.map_or_else(
                || Reply::no(StatusCode::NOT_FOUND),
                |data| Reply::ok(data.to_vec()),
            )),
            Asked::KeepBlob(name) => Ok(if store.put_blob(&name, body, now())? {
                Reply::ok(Vec::new())
            } else {
                Reply::no(StatusCode::INSUFFICIENT_STORAGE)
            }),
            Asked::Blobs => self.blobs(body),
            Asked::Lines => self.lines(body),
            Asked::KeepBlobs => {
                let files = frames(body)?.into_iter().map(|data| (Ref::of(data), data));
                store.put_blobs(&files.collect::<Vec<_>>(), now())?;
                Ok(Reply::ok(Vec::new()))
            }
        }
    }

    /// How far the feeds in some ranges go, unless a fingerprint shows that both sides have the same, and which files
    /// of the named feeds are missing.
    fn heads(&self, body: &[u8]) -> Result<Reply> {
        let question = read(body)?;
        let names = ["feeds", "print", "ranges", "session"];
        let fields = Fields::of(&question, &names, "question")?;
        let feeds = few(fields.list("feeds")?, key)?;
        let ranges = read_ranges(fields.at("ranges"))?;
        let session = read_session(fields.at("session"))?;
        let ours = self.session(&session);
        let sides = [session, ours];
        let rows = self.store.rows(true)?;
        let (mut answers, mut seen) = (Vec::new(), 0);
        let same = match fields.at("print") {
            Json::Null => false,
            theirs => {
                seen += rows.len();
                read_session(theirs)? == print(&rows, &sides)
            }
        };
        for range in ranges.iter().filter(|_| !same) {
            let (answer, count) = answer(&rows, range, &sides, CUT);
            answers.push(answer.json());
            seen += count;
        }
        let mut reply = Reply::json(&object! {
            "answers" => answers,
            "same" => same,
            "session" => hex::encode(ours),
            "time" => (self.clock)(),
            "wants" => self.store.missing_of(&feeds, MAX_FILES)?,
        })?;
        reply.cost += 64 * seen / READING;
        Ok(reply)
    }

    fn session(&self, theirs: &Session) -> Session {
        let all = Sha256::new_with_prefix(self.secret).chain_update(theirs);
        let mut out = Session::default();
        out.copy_from_slice(&all.finalize()[..16]);
        out
    }

    /// Lines of many feeds, `[[feed, first number], ...]`, in that order until the answer is full.
    fn feeds(&self, body: &[u8]) -> Result<Reply> {
        let question = read(body)?;
        let wanted = few(list(&question)?, |pair| {
            let [feed, from] = row(pair)?;
            Ok((key(feed)?, uint(from, MAX_INT)?))
        })?;
        let mut out = Vec::new();
        for (feed, from) in wanted {
            let more = self
                .store
                .raws(&feed, from, MAX_BATCH - out.len())?
                .concat();
            if more.is_empty() && out.len() + 2 * popperpad_commons::entry::MAX_BYTES > MAX_BATCH {
                break;
            }
            out.extend(more);
        }
        Ok(Reply::ok(out))
    }

    fn entries(&self, body: &[u8]) -> Result<Reply> {
        let taken = self.store.take(lines(body), (self.clock)())?;
        if taken.refused > 0 {
            return bad("nobody honest passes on a line that fails its own check");
        }
        let mut feeds: Vec<Key> = taken.added.iter().map(|line| line.feed).collect();
        feeds.dedup();
        feeds.truncate(MAX_FEEDS);
        Reply::json(&object! {
            "added" => taken.added.len(),
            "full" => taken.full.into_iter().take(MAX_FEEDS).collect::<Vec<_>>(),
            "wants" => self.store.missing_of(&feeds, MAX_FILES)?,
        })
    }

    /// Single lines by their names, as many of them as are here.
    fn lines(&self, body: &[u8]) -> Result<Reply> {
        let question = read(body)?;
        let mut out = Vec::new();
        for name in few(list(&question)?, reference)? {
            let line = self.store.line(&name)?;
            if let Some(line) = line.filter(|line| out.len() + line.raw.len() <= MAX_BATCH) {
                out.extend_from_slice(&line.raw);
            }
        }
        Ok(Reply::ok(out))
    }

    /// The files in the order of their names, each with its length, until the answer is full.
    fn blobs(&self, body: &[u8]) -> Result<Reply> {
        let question = read(body)?;
        let names = few(list(&question)?, reference)?;
        let mut out = Vec::new();
        for name in names {
            let data = self.store.blob(&name)?.unwrap_or_default();
            if !out.is_empty() && out.len() + FRAME + data.len() > MAX_BATCH {
                break;
            }
            add_frame(&mut out, &data);
        }
        Ok(Reply::ok(out))
    }
}

/// At most as many as fit in one question.
fn few<T>(items: &[Json], read: impl Fn(&Json) -> Result<T>) -> Result<Vec<T>> {
    if items.len() > MAX_FEEDS.max(MAX_FILES) {
        return bad("too much in one question");
    }
    items.iter().map(read).collect()
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}
