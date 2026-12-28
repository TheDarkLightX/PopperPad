//! The server itself: takes connections, applies the rules, hands questions to the desk.

use super::crowd::Patient;
use super::rules::{self, refuse};
use super::{again, live, Inner};
use crate::say::{Desk, Refuse};
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{HeaderValue, ALLOW, CONTENT_LENGTH, CONTENT_TYPE};
use hyper::http::request::Parts;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use popperpad_core::json::{dumps, Layout};
use popperpad_core::{object, Json};
use std::convert::Infallible;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Builder;
use tokio::task::{spawn_blocking, yield_now, JoinError, JoinSet};
use tokio::time::{interval, sleep, timeout};

/// Every file of the page: its address, its type, its content. An address is compared as a whole and never looked up
/// on a disk, so there is no path to climb out of.
pub const FILES: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// An answer to a problem may have 256 KiB, and as JSON inside JSON a little more.
const MAX_BODY: usize = 512 * 1024;
/// A ticket or a short question.
const MAX_WORD: usize = 4 * 1024;
/// A browser reads the answer only after it sent everything. A body up to this much too long is thrown away as it
/// comes, so that the page hears why, and not that PopperPad has stopped.
const MAX_WASTE: usize = 4 << 20;
/// More than any browser sends. The request line and all header lines have to fit.
const MAX_HEAD: usize = 32 * 1024;
const MAX_HEADERS: usize = 64;
/// Answers under way get this long to finish after a stop, and so does work for them.
const GOODBYE: Duration = Duration::from_secs(1);
/// The three tasks beside the questions that call the desk or the disk, and one for coming in.
const OTHER_THREADS: usize = 4;
const METHODS: &str = "GET, HEAD, POST, OPTIONS";

/// Run the server on a thread of its own, so that the caller stays an ordinary program.
pub fn spawn(
    inner: Arc<Inner>,
    listener: std::net::TcpListener,
    home: PathBuf,
) -> io::Result<JoinHandle<()>> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .max_blocking_threads(inner.limits.calls + OTHER_THREADS)
        .thread_name("popperpad-desk")
        .build()?;
    listener.set_nonblocking(true)?;
    let listener = {
        let _inside = runtime.enter();
        TcpListener::from_std(listener)?
    };
    let thread = thread::Builder::new().name("popperpad-page".to_owned());
    thread.spawn(move || {
        runtime.block_on(serve(inner, listener, Arc::from(home)));
        runtime.shutdown_timeout(GOODBYE);
    })
}

async fn serve(inner: Arc<Inner>, listener: TcpListener, home: Arc<Path>) {
    let mut stopped = inner.stop.subscribe();
    let mut beside = JoinSet::new();
    beside.spawn(live::follow(Arc::clone(&inner)));
    beside.spawn(live::notice(Arc::clone(&inner)));
    beside.spawn(sweep(Arc::clone(&inner)));
    let mut guests = JoinSet::new();
    for id in 0.. {
        let stream = tokio::select! {
            stream = next_guest(&inner, &listener, &mut guests) => stream,
            _ = stopped.wait_for(|stopped| *stopped) => break,
        };
        if inner.crowd.make_room() {
            let end = guests.spawn(host(Arc::clone(&inner), Arc::clone(&home), id, stream));
            inner.crowd.enter(id, end);
        }
        // A connection whose request is here already is served before the next ones can push it out.
        yield_now().await;
    }
    drop(listener);
    beside.shutdown().await;
    // Whoever is still here after that is cut off.
    _ = timeout(GOODBYE, async {
        while guests.join_next().await.is_some() {}
    })
    .await;
}

async fn next_guest(inner: &Inner, listener: &TcpListener, guests: &mut JoinSet<()>) -> TcpStream {
    loop {
        tokio::select! {
            came = listener.accept() => match came {
                Ok((stream, _)) => return stream,
                // This program has no more files to open. Some will be closed soon.
                Err(_) => sleep(Duration::from_millis(50)).await,
            },
            Some(left) = guests.join_next() => match left {
                // Nobody is left to tell, so the log is the only place for it.
                Err(error) if error.is_panic() => _ = fault(inner, "a connection", &panic_of(error)),
                _ => {}
            }
        }
    }
}

/// Files with tickets that nobody used go when their time is over, give or take a quarter of it.
async fn sweep(inner: Arc<Inner>) {
    let mut turn = interval(inner.limits.ticket / 4);
    loop {
        turn.tick().await;
        inner.door.sweep();
    }
}

/// Gives a place in the crowd back, however the connection ends.
struct Seat {
    inner: Arc<Inner>,
    home: Arc<Path>,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.inner.crowd.leave(self.id);
    }
}

async fn host(inner: Arc<Inner>, home: Arc<Path>, id: u64, stream: TcpStream) {
    // Short news should not wait for more to come. It only costs time where this does not work.
    _ = stream.set_nodelay(true);
    let mut stopped = inner.stop.subscribe();
    let limits = inner.limits;
    let seat = Seat { inner, home, id };
    let service = service_fn(|request| answer(&seat, request));
    let io = TokioIo::new(Patient::new(stream, limits.write));
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.head)
        .max_headers(MAX_HEADERS)
        .max_buf_size(MAX_HEAD)
        .serve_connection(io, service);
    tokio::pin!(connection);
    // How a connection ends matters to nobody: the page asks again on another one.
    tokio::select! {
        _ = connection.as_mut() => return,
        _ = stopped.wait_for(|stopped| *stopped) => {}
    }
    connection.as_mut().graceful_shutdown();
    _ = connection.await;
}

async fn answer(seat: &Seat, request: Request<Incoming>) -> Result<Response<Reply>, Infallible> {
    let mut response = match route(seat, request).await {
        Ok(response) => response,
        Err(refuse) => refusal(&refuse),
    };
    rules::dress(response.headers_mut());
    Ok(response)
}

async fn route(seat: &Seat, request: Request<Incoming>) -> Result<Response<Reply>, Refuse> {
    let (parts, body) = request.into_parts();
    let door = &seat.inner.door;
    rules::right_address(&parts, door)?;
    let writes = match parts.method {
        Method::GET | Method::HEAD => false,
        Method::POST => true,
        // Without a word about other origins, a browser does not let their pages ask.
        Method::OPTIONS => return Ok(allow(StatusCode::NO_CONTENT, Bytes::new())),
        _ => return Err(wrong_method()),
    };
    let path = parts.uri.path();
    if !path.starts_with("/api/") {
        return if writes {
            Err(wrong_method())
        } else {
            file(&parts)
        };
    }
    if parts.method == Method::HEAD {
        return Err(wrong_method());
    }
    rules::right_sender(&parts, writes)?;
    if writes && matches!(path, "/api/unlock" | "/api/door") {
        rules::right_kind(&parts)?;
        let word = rules::value(&read(seat, &parts, body, MAX_WORD).await?)?;
        return come_in(seat, path == "/api/door", word).await;
    }
    rules::right_key(&parts, door)?;
    seat.inner.crowd.know(seat.id);
    seat.inner
        .presence
        .send_modify(|now| now.last = Some(std::time::Instant::now()));
    if path == "/api/stream" {
        return if writes {
            Err(wrong_method())
        } else {
            stream(&seat.inner)
        };
    }
    let path = rules::path(path)?;
    let what = format!("{} {path}", parts.method);
    if writes {
        rules::right_kind(&parts)?;
        let raw = read(seat, &parts, body, MAX_BODY).await?;
        ask(&seat.inner, &what, move |desk| {
            desk.post(&path, &rules::value(&raw)?)
        })
        .await
    } else {
        let query = rules::query(parts.uri.query())?;
        ask(&seat.inner, &what, move |desk| desk.get(&path, &query)).await
    }
}

fn file(parts: &Parts) -> Result<Response<Reply>, Refuse> {
    let path = parts.uri.path();
    let found = FILES.iter().find(|(address, ..)| *address == path);
    let (_, kind, content) = *found.ok_or_else(rules::nothing_here)?;
    // Anybody may lead a browser to the page itself, but its parts are only for the page.
    if path != "/" && rules::from_elsewhere(&parts.headers) {
        return Err(rules::nothing_here());
    }
    Ok(reply(StatusCode::OK, kind, Bytes::from_static(content)))
}

/// A page gives a ticket or a code and gets the key. A second start of the program asks for one more page.
async fn come_in(seat: &Seat, again: bool, word: Json) -> Result<Response<Reply>, Refuse> {
    let (inner, home) = (Arc::clone(&seat.inner), Arc::clone(&seat.home));
    let told = spawn_blocking(move || {
        if again {
            return again::answer(&inner.door, &home, &word);
        }
        let ticket = word.get("ticket").and_then(Json::as_str);
        let key = inner.door.unlock(ticket.unwrap_or_default())?;
        Ok(object! {"key" => key})
    });
    let told = told
        .await
        .map_err(|error| fault(&seat.inner, "coming in", &panic_of(error)))??;
    Ok(json(
        StatusCode::OK,
        dumps(&told, Layout::Canonical).unwrap_or_default(),
    ))
}

fn stream(inner: &Arc<Inner>) -> Result<Response<Reply>, Refuse> {
    let lines = live::listen(inner).ok_or_else(|| {
        refuse(
            503,
            "pages",
            "Many pages are open. This one looks for news every few seconds.",
        )
    })?;
    let mut response = Response::new(Reply::Live(lines));
    let kind = HeaderValue::from_static("text/event-stream; charset=utf-8");
    response.headers_mut().insert(CONTENT_TYPE, kind);
    Ok(response)
}

/// The bytes of a body, read within a size and a time.
async fn read(
    seat: &Seat,
    parts: &Parts,
    mut body: Incoming,
    most: usize,
) -> Result<Vec<u8>, Refuse> {
    let too_much = || refuse(413, "size", "That is too large to send at once.");
    let declared = parts.headers.get(CONTENT_LENGTH);
    let declared = declared.and_then(|size| size.to_str().ok()?.parse::<usize>().ok());
    if declared.is_some_and(|size| size > most + MAX_WASTE) {
        return Err(too_much());
    }
    let (mut raw, mut size) = (Vec::new(), 0);
    let all = async {
        while let Some(frame) = body.frame().await {
            // The sender left in the middle, so nobody hears this.
            let frame = frame.map_err(|_| refuse(400, "body", "The rest did not arrive."))?;
            let data = frame.into_data().unwrap_or_default();
            size += data.len();
            if size <= most {
                raw.extend_from_slice(&data);
            } else if size > most + MAX_WASTE {
                break;
            }
        }
        Ok::<(), Refuse>(())
    };
    let done = timeout(seat.inner.limits.body, all).await;
    done.map_err(|_| {
        refuse(
            408,
            "slow",
            "That took too long to arrive. Nothing was done.",
        )
    })??;
    if size > most {
        return Err(too_much());
    }
    Ok(raw)
}

/// Let the desk work on a question, on another thread, without ever using more than its share of them.
async fn ask(
    inner: &Arc<Inner>,
    what: &str,
    work: impl FnOnce(&dyn Desk) -> Result<Json, Refuse> + Send + 'static,
) -> Result<Response<Reply>, Refuse> {
    let turn = timeout(inner.limits.queue, Arc::clone(&inner.calls).acquire_owned()).await;
    let Ok(Ok(turn)) = turn else {
        return Err(refuse(
            503,
            "busy",
            "PopperPad is still busy with other questions.",
        ));
    };
    let desk = Arc::clone(&inner.desk);
    let done = spawn_blocking(move || {
        // Kept until the work is over, even if the page has left by then.
        let _turn = turn;
        work(&*desk).map(|value| dumps(&value, Layout::Canonical))
    });
    match done.await {
        Ok(Ok(Ok(text))) => Ok(json(StatusCode::OK, text)),
        Ok(Ok(Err(error))) => Err(fault(inner, what, &error.message)),
        Ok(Err(refuse)) => Err(refuse),
        Err(error) => Err(fault(inner, what, &panic_of(error))),
    }
}

/// What a task said when it panicked.
pub fn panic_of(error: JoinError) -> String {
    match error.try_into_panic() {
        Ok(said) => match said.downcast::<String>() {
            Ok(text) => *text,
            Err(said) => said
                .downcast::<&str>()
                .map_or_else(|_| "a panic".to_owned(), |text| (*text).to_owned()),
        },
        Err(error) => error.to_string(),
    }
}

/// A mistake in this program. The page gets a number, and the log has the rest under it.
fn fault(inner: &Inner, what: &str, why: &str) -> Refuse {
    let number = inner.door.fault();
    inner.log.write(&number, what, why);
    Refuse {
        say: "Something went wrong inside PopperPad on this computer.".to_owned(),
        act: Some(format!(
            "Try again. If it happens again, app.log has it under {number}."
        )),
        code: "fault",
        status: 500,
    }
}

fn wrong_method() -> Refuse {
    refuse(405, "method", "This address cannot be used that way.")
}

fn refusal(refuse: &Refuse) -> Response<Reply> {
    let told = object! {"code" => refuse.code, "do" => refuse.act.as_ref(), "say" => &refuse.say};
    let text = dumps(&object! {"error" => told}, Layout::Canonical).unwrap_or_default();
    match StatusCode::from_u16(refuse.status) {
        Ok(StatusCode::METHOD_NOT_ALLOWED) => {
            let mut response = allow(StatusCode::METHOD_NOT_ALLOWED, text.into());
            response.headers_mut().insert(CONTENT_TYPE, JSON);
            response
        }
        Ok(status) if status.is_client_error() || status.is_server_error() => json(status, text),
        // A refusal must never look like a success.
        _ => json(StatusCode::BAD_REQUEST, text),
    }
}

const JSON: HeaderValue = HeaderValue::from_static("application/json");

fn json(status: StatusCode, text: String) -> Response<Reply> {
    reply(status, "application/json", text.into())
}

fn reply(status: StatusCode, kind: &'static str, content: Bytes) -> Response<Reply> {
    let mut response = Response::new(Reply::Whole(Some(content)));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    response
}

fn allow(status: StatusCode, content: Bytes) -> Response<Reply> {
    let mut response = Response::new(Reply::Whole(Some(content)));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(ALLOW, HeaderValue::from_static(METHODS));
    response
}

/// What goes back: something finished, or news for as long as the page listens.
pub enum Reply {
    Whole(Option<Bytes>),
    Live(live::Lines),
}

impl Body for Reply {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let next = match self.get_mut() {
            Self::Whole(content) => Poll::Ready(content.take().filter(|bytes| !bytes.is_empty())),
            Self::Live(lines) => lines.poll_next(cx),
        };
        next.map(|bytes| bytes.map(|bytes| Ok(Frame::data(bytes))))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Self::Whole(content) => {
                SizeHint::with_exact(content.as_ref().map_or(0, |bytes| bytes.len() as u64))
            }
            Self::Live(_) => SizeHint::default(),
        }
    }
}
