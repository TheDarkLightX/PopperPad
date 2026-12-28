//! Who is connected. Connections that never show the key make room for new ones, so nobody can fill the door.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::task::AbortHandle;
use tokio::time::{sleep, Sleep};

pub struct Crowd {
    most: usize,
    /// In the order they came.
    inside: Mutex<Vec<Guest>>,
}

struct Guest {
    id: u64,
    known: bool,
    end: AbortHandle,
}

impl Crowd {
    pub const fn new(most: usize) -> Self {
        Self {
            most,
            inside: Mutex::new(Vec::new()),
        }
    }

    /// Whether one more can come in. If it is full, the one who has been here longest without the key has to go.
    pub fn make_room(&self) -> bool {
        let mut inside = self.inside();
        if inside.len() < self.most {
            return true;
        }
        let stranger = inside.iter().position(|guest| !guest.known);
        stranger.is_some_and(|at| {
            inside.remove(at).end.abort();
            true
        })
    }

    pub fn enter(&self, id: u64, end: AbortHandle) {
        self.inside().push(Guest {
            id,
            known: false,
            end,
        });
    }

    /// This one showed the key.
    pub fn know(&self, id: u64) {
        let mut inside = self.inside();
        if let Some(guest) = inside.iter_mut().find(|guest| guest.id == id) {
            guest.known = true;
        }
    }

    pub fn leave(&self, id: u64) {
        self.inside().retain(|guest| guest.id != id);
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.inside().len()
    }

    fn inside(&self) -> MutexGuard<'_, Vec<Guest>> {
        // Each change is a single step, so a panic elsewhere leaves nothing half done.
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A connection that ends when the other side takes nothing of what is ready for it.
pub struct Patient {
    stream: TcpStream,
    patience: Duration,
    stuck: Option<Pin<Box<Sleep>>>,
}

impl Patient {
    pub const fn new(stream: TcpStream, patience: Duration) -> Self {
        Self {
            stream,
            patience,
            stuck: None,
        }
    }
}

impl AsyncRead for Patient {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, into)
    }
}

impl AsyncWrite for Patient {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Poll::Ready(done) = Pin::new(&mut self.stream).poll_write(cx, data) {
            self.stuck = None;
            return Poll::Ready(done);
        }
        let patience = self.patience;
        let stuck = self.stuck.get_or_insert_with(|| Box::pin(sleep(patience)));
        ready!(stuck.as_mut().poll(cx));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
