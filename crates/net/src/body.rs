//! A body that two connections may carry at the same time, and that arrives whole over one of them
//! at most. Each gets all of it but the last piece, which goes to whoever has room for it first.
//! Without its end a request can't be read, so nothing is answered, or paid, twice.

use std::{
    convert::Infallible,
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, Instant},
};

use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use tokio::sync::watch;

/// A connection asks for the next piece once it has room, so with HTTP/2 the pieces also say how far
/// the server is.
const PIECE: usize = 16 * 1024;

/// How long a request took to get away, from its beginning on. [`crate::Net::send`] puts it among the
/// extensions of the answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Until it had a connection, which takes no time when one was open.
    pub connected: Duration,
    /// Until the last of it was handed over. What the system still holds then, up to about 64 KB, may
    /// be on its way for longer.
    pub whole: Duration,
}

/// How far a request is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Progress {
    /// Pieces handed over, by all who carry it.
    pub pieces: usize,
    /// Who got the last one.
    pub carrier: Option<u8>,
    pub sent: Sent,
}

/// One request that is under way.
#[derive(Clone)]
pub(crate) struct Sending {
    whole: Bytes,
    progress: watch::Sender<Progress>,
    since: Instant,
}

impl Sending {
    pub fn new(whole: Bytes) -> Self {
        Self { whole, progress: watch::Sender::default(), since: Instant::now() }
    }

    pub fn is_empty(&self) -> bool {
        self.whole.is_empty()
    }

    pub fn progress(&self) -> watch::Receiver<Progress> {
        self.progress.subscribe()
    }

    pub fn sent(&self) -> Sent {
        self.progress.borrow().sent
    }

    pub fn carrier(&self) -> Option<u8> {
        self.progress.borrow().carrier
    }

    /// The body for the one with this number.
    pub fn for_carrier(&self, number: u8) -> Pieces {
        Pieces { rest: self.whole.clone(), number, connected: None, sending: self.clone() }
    }
}

pub(crate) struct Pieces {
    rest: Bytes,
    number: u8,
    /// It is asked for its first piece when there is a connection.
    connected: Option<Duration>,
    sending: Sending,
}

impl Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.rest.is_empty() {
            return Poll::Ready(None);
        }
        let is_last = self.rest.len() <= PIECE;
        let (number, now_at) = (self.number, self.sending.since.elapsed());
        let connected = *self.connected.get_or_insert(now_at);
        let goes_on = self.sending.progress.send_if_modified(|now| {
            if is_last && now.carrier.is_some() {
                return false;
            }
            now.pieces += 1;
            if is_last {
                now.carrier = Some(number);
                now.sent = Sent { connected, whole: now_at };
            }
            true
        });
        if !goes_on {
            // The other one has it. Whoever waits for this one drops it, so nobody has to be woken.
            return Poll::Pending;
        }
        if is_last {
            tracing::debug!(target: "net", bytes = self.sending.whole.len(), ms = now_at.as_millis() as u64, "the request is on its way");
        }
        let size = self.rest.len().min(PIECE);
        Poll::Ready(Some(Ok(Frame::data(self.rest.split_to(size)))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use std::task::Waker;

    use super::*;

    fn next(body: &mut Pieces) -> Option<usize> {
        match Pin::new(body).poll_frame(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Some(Ok(frame))) => frame.into_data().ok().map(|data| data.len()),
            Poll::Ready(_) => Some(0),
            Poll::Pending => None,
        }
    }

    #[test]
    fn only_one_gets_the_last_piece() {
        let sending = Sending::new(Bytes::from(vec![b'x'; 2 * PIECE + 5]));
        let (mut first, mut second) = (sending.for_carrier(1), sending.for_carrier(2));
        assert_eq!((next(&mut first), next(&mut first)), (Some(PIECE), Some(PIECE)));
        assert_eq!((next(&mut second), sending.carrier()), (Some(PIECE), None));
        assert_eq!((next(&mut second), next(&mut second)), (Some(PIECE), Some(5)));
        assert_eq!((next(&mut first), next(&mut second)), (None, Some(0)));
        let now = *sending.progress().borrow();
        assert_eq!((now.pieces, now.carrier), (5, Some(2)));
        assert!(now.sent.whole > now.sent.connected);
        assert!(second.is_end_stream() && !first.is_end_stream());
    }
}
