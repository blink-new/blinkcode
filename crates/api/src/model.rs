use std::{pin::Pin, time::Duration};

use blinkcode_protocol::{ModelEvent, ModelRequest};
use futures_core::Stream;

pub type ModelStream = Pin<Box<dyn Stream<Item = Result<ModelEvent, ModelError>> + Send>>;

/// Answers a request with a stream. Dropping the stream hangs up.
///
/// A client reports; it does not retry. Only the engine knows whether something was already
/// shown to the person or run on their machine, so only the engine may send a call again.
#[async_trait::async_trait]
pub trait ModelClient: Send + Sync {
    async fn stream(&self, request: ModelRequest) -> Result<ModelStream, ModelError>;

    /// The same with the money that was set aside for it, for a client that can let another model answer. That one
    /// has a price of its own.
    async fn stream_within(
        &self,
        request: ModelRequest,
        _purse: &dyn Purse,
    ) -> Result<ModelStream, ModelError> {
        self.stream(request).await
    }

    /// The id of the provider that is paid for this model. `None` when nobody can say.
    fn provider_of(&self, _model: &str) -> Option<String> {
        None
    }

    /// What a call to this model that has no answer yet waits for. `None` when nobody can say.
    fn waits_for(&self, _model: &str) -> Option<WaitsFor> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitsFor {
    pub provider: String,
    /// A connection is still being opened.
    pub is_connecting: bool,
    /// How many were opened so far, for all calls together.
    pub connections: u64,
    /// How long it took to open the last one that got ready.
    pub connected_ms: u64,
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

impl Price {
    /// What was read before costs at most a twentieth. One that costs nothing at all runs here, and pays
    /// with time.
    pub fn rereads_cheaply(&self) -> bool {
        self.input > 0.0 && self.cached_input * 20.0 <= self.input
    }
}

/// The money for one call.
#[async_trait::async_trait]
pub trait Purse: Send + Sync {
    /// Somebody has set a limit in dollars. Without one no price matters.
    fn is_limited(&self) -> bool;

    /// About how many tokens the call sends. The price can depend on it.
    fn input(&self) -> u64;

    /// Gives back what was set aside, and sets it aside anew for this model with this price. One that stands in
    /// goes by `provider:model`, whichever provider the session began with. Returns the longest
    /// answer that this pays for, when that is less than the call would like, or why nothing is set aside now.
    /// Then nobody may be asked.
    async fn change_price(&self, model: &str, price: Option<Price>) -> Result<Option<u32>, String>;
}

/// Why a call failed, sorted by what should happen next. `message` is written for a person.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModelError {
    #[error("{message}")]
    SignIn { message: String },
    /// No money, no plan, or a limit somebody set. Trying again can't help.
    #[error("{message}")]
    Payment { message: String, url: Option<String> },
    #[error("{message}")]
    RateLimited { message: String, retry_after: Option<Duration>, status: Option<u16> },
    /// The conversation no longer fits. Compact, then send again.
    #[error("{message}")]
    ContextTooLong { message: String },
    #[error("{message}")]
    Refused {
        message: String,
        /// Something in the request is not wanted, so the same one is refused again and another
        /// may not be. False when it is about who asks.
        about_content: bool,
    },
    #[error("{message}")]
    BadRequest { message: String },
    /// The provider is down or busy, or the network failed before or during the answer.
    #[error("{message}")]
    Unavailable {
        message: String,
        retry_after: Option<Duration>,
        /// The HTTP status, when there was an answer.
        status: Option<u16>,
    },
    /// This computer has no network. Nothing is wrong with the request or the provider.
    #[error("{message}")]
    Offline { message: String },
    /// A server on this computer that isn't running. Somebody has to start it, so waiting is no use.
    #[error("{message}")]
    NotRunning { message: String },
    /// A limit somebody has set doesn't pay for the call. Nothing was sent.
    #[error("{message}")]
    Limit { message: String },
}

impl ModelError {
    /// The same, with one more sentence for the person.
    pub fn with(mut self, more: &str) -> Self {
        let (Self::SignIn { message }
        | Self::Payment { message, .. }
        | Self::RateLimited { message, .. }
        | Self::ContextTooLong { message }
        | Self::Refused { message, .. }
        | Self::BadRequest { message }
        | Self::Unavailable { message, .. }
        | Self::Offline { message }
        | Self::NotRunning { message }
        | Self::Limit { message }) = &mut self;
        let end = if message.ends_with(['.', '!', '?']) { "" } else { "." };
        message.push_str(&format!("{end} {more}"));
        self
    }

    pub fn may_retry(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. }
                | Self::Unavailable { .. }
                | Self::Offline { .. }
                | Self::NotRunning { .. }
        )
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            Self::RateLimited { status, .. } | Self::Unavailable { status, .. } => *status,
            _ => None,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } | Self::Unavailable { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}
