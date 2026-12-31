//! Counts the connections of a client as they are opened, encryption included.

use std::{
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    task::{Context, Poll},
    time::Instant,
};

use tower_layer::Layer;
use tower_service::Service;

/// What all lines of a program did.
#[derive(Default)]
pub(crate) struct Counts {
    pub opened: AtomicU64,
    /// How long the last one took that got ready.
    pub took_ms: AtomicU64,
}

/// The connections of one client.
#[derive(Clone, Default)]
pub(crate) struct Line(Arc<Opening>);

#[derive(Default)]
struct Opening {
    under_way: AtomicU64,
    had_one: AtomicBool,
    counts: Arc<Counts>,
}

impl Line {
    pub fn counted_by(counts: &Arc<Counts>) -> Self {
        Self(Arc::new(Opening { counts: Arc::clone(counts), ..Opening::default() }))
    }

    pub fn is_opening(&self) -> bool {
        self.0.under_way.load(Relaxed) > 0
    }

    pub fn had_one(&self) -> bool {
        self.0.had_one.load(Relaxed)
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

struct UnderWay {
    line: Line,
    since: Instant,
}

impl UnderWay {
    fn begin(line: &Line) -> Self {
        line.0.under_way.fetch_add(1, Relaxed);
        let number = line.0.counts.opened.fetch_add(1, Relaxed) + 1;
        tracing::debug!(target: "net", number, "opening a connection");
        Self { line: line.clone(), since: Instant::now() }
    }

    fn is_ready(&self) {
        let ms = self.since.elapsed().as_millis() as u64;
        self.line.0.had_one.store(true, Relaxed);
        self.line.0.counts.took_ms.store(ms, Relaxed);
        tracing::debug!(target: "net", ms, "the connection is ready, encryption included");
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.line.0.under_way.fetch_sub(1, Relaxed);
    }
}

impl<S> Layer<S> for Line {
    type Service = Watched<S>;

    fn layer(&self, inner: S) -> Watched<S> {
        Watched { inner, line: self.clone() }
    }
}

#[derive(Clone)]
pub(crate) struct Watched<S> {
    inner: S,
    line: Line,
}

impl<S, A> Service<A> for Watched<S>
where
    S: Service<A>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(context)
    }

    fn call(&mut self, address: A) -> Self::Future {
        let under_way = UnderWay::begin(&self.line);
        let opened = self.inner.call(address);
        Box::pin(async move {
            let connection = opened.await?;
            under_way.is_ready();
            Ok(connection)
        })
    }
}
