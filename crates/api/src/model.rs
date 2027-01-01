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
        | Self::NotRunning { message }) = &mut self;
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
