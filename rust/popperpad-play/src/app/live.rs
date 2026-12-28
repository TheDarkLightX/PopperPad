//! News for open pages, and whether any page is open at all.

use super::serve::panic_of;
use super::Inner;
use hyper::body::Bytes;
use popperpad_core::json::{dumps, Layout};
use popperpad_core::Json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

/// Messages kept for a page that is slow to read. Past this it is told to look at everything again.
pub const MOST_WAITING: usize = 64;
/// The page refuses longer ones, and asks for the whole state when told to look again.
const MAX_MESSAGE: usize = 1 << 19;
/// Changes that come together travel together. Nobody sees a twentieth of a second.
const GATHER: Duration = Duration::from_millis(50);
/// After a fault in the desk, before it is asked for news again.
const REST: Duration = Duration::from_secs(1);
/// The page asks for everything on screen when it hears a message without content.
const LOOK_AGAIN: Bytes = Bytes::from_static(b"data: {\"type\":\"event\"}\n\n");
const STILL_HERE: Bytes = Bytes::from_static(b": still here\n\n");

/// The pages that are open, as far as anybody can tell.
#[derive(Debug, Clone, Copy, Default)]
pub struct Presence {
    pub streams: usize,
    /// The last time a page with the key asked something or let go of its stream.
    pub last: Option<Instant>,
}

/// Counts one stream for as long as it lasts.
struct Listener(Arc<Inner>);

impl Drop for Listener {
    fn drop(&mut self) {
        self.0.presence.send_modify(|now| {
            now.streams -= 1;
            now.last = Some(Instant::now());
        });
    }
}

/// The lines for one page, until it leaves or the app stops.
pub struct Lines {
    next: mpsc::Receiver<Bytes>,
    _counted: Listener,
}

impl Lines {
    pub fn poll_next(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Bytes>> {
        self.next.poll_recv(cx)
    }
}

/// A stream for one more page, if there is room for one.
pub fn listen(inner: &Arc<Inner>) -> Option<Lines> {
    let mut room = false;
    inner.presence.send_if_modified(|now| {
        room = now.streams < inner.limits.streams;
        now.streams += usize::from(room);
        room
    });
    let counted = room.then(|| Listener(Arc::clone(inner)))?;
    let (to, next) = mpsc::channel(1);
    let news = inner.news.subscribe();
    let stopped = inner.stop.subscribe();
    tokio::spawn(forward(news, to, stopped, inner.limits.beat));
    Some(Lines {
        next,
        _counted: counted,
    })
}

async fn forward(
    mut news: broadcast::Receiver<Bytes>,
    to: mpsc::Sender<Bytes>,
    mut stopped: watch::Receiver<bool>,
    beat: Duration,
) {
    // Something may have changed between the page's last question and this stream.
    let mut line = LOOK_AGAIN;
    loop {
        let sent = async {
            to.send(line).await.ok()?;
            match timeout(beat, news.recv()).await {
                Ok(Ok(message)) => Some(message),
                Ok(Err(RecvError::Lagged(_))) => Some(LOOK_AGAIN),
                Ok(Err(RecvError::Closed)) => None,
                Err(_quiet) => Some(STILL_HERE),
            }
        };
        let next = tokio::select! {
            next = sent => next,
            _ = stopped.wait_for(|stopped| *stopped) => None,
        };
        match next {
            Some(next) => line = next,
            None => return,
        }
    }
}

/// Asks the desk what is new, once for all pages, and only while one listens.
pub async fn follow(inner: Arc<Inner>) {
    let mut presence = inner.presence.subscribe();
    let mut after = 0;
    while presence.wait_for(|now| now.streams > 0).await.is_ok() {
        let (desk, patience) = (Arc::clone(&inner.desk), inner.limits.patience);
        match spawn_blocking(move || desk.changes(after, patience)).await {
            Ok((next, messages)) => {
                after = next;
                for message in &messages {
                    // Without a listener there is nobody to tell.
                    _ = inner.news.send(line_of(message));
                }
                sleep(GATHER).await;
            }
            Err(error) => {
                let number = inner.door.fault();
                inner.log.write(&number, "news", &panic_of(error));
                sleep(REST).await;
            }
        }
    }
}

/// JSON escapes line feeds inside texts, so a message is always one line.
fn line_of(message: &Json) -> Bytes {
    match dumps(message, Layout::Canonical) {
        Ok(text) if text.len() <= MAX_MESSAGE => format!("data: {text}\n\n").into(),
        _ => LOOK_AGAIN,
    }
}

/// Tells the desk when the first page comes and when the last one has been gone for a while.
pub async fn notice(inner: Arc<Inner>) {
    let mut presence = inner.presence.subscribe();
    let mut closed = None;
    loop {
        let came = presence.wait_for(|now| now.streams > 0 || now.last > closed);
        if came.await.is_err() {
            return;
        }
        tell(&inner, true).await;
        loop {
            let gone = match presence.wait_for(|now| now.streams == 0).await {
                Ok(now) => now.last,
                Err(_) => return,
            };
            let quiet = gone.map_or(Duration::MAX, |last| last.elapsed());
            if quiet >= inner.limits.grace {
                closed = gone;
                break;
            }
            sleep(inner.limits.grace - quiet).await;
        }
        tell(&inner, false).await;
    }
}

async fn tell(inner: &Arc<Inner>, open: bool) {
    let desk = Arc::clone(&inner.desk);
    if let Err(error) = spawn_blocking(move || desk.watched(open)).await {
        let number = inner.door.fault();
        inner.log.write(&number, "page seen", &panic_of(error));
    }
}
