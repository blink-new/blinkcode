//! MCP over lines of JSON, for servers that are processes.
//!
//! The SDK has a transport for this. Ours is separate because of bad servers: an answer that
//! can't be read fails its call at once instead of leaving it to wait, a flood is slowed down
//! where it comes from, and text that isn't MCP is kept to explain a failure.

use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use rmcp::{
    RoleClient,
    model::{ErrorData, RequestId},
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::Transport,
};
use serde::{Deserialize, de::IgnoredAny};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    time::Instant,
};

use crate::text;

/// One message. A larger one is thrown away as it comes in, and its call fails.
pub(crate) const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// How much a server may send before it is slowed down, and how much for each second after.
const BURST: f64 = 64.0 * 1024.0 * 1024.0;
const PER_SECOND: f64 = 32.0 * 1024.0 * 1024.0;

pub(crate) enum Decoded {
    Message(Box<RxJsonRpcMessage<RoleClient>>),
    /// Well-formed, but nothing we know and nothing that waits for us.
    Unknown,
    NotMcp,
}

#[derive(Deserialize)]
struct Envelope {
    jsonrpc: Option<String>,
    id: Option<RequestId>,
    method: Option<IgnoredAny>,
}

pub(crate) fn decode(bytes: &[u8]) -> Decoded {
    let error = match serde_json::from_slice(bytes) {
        Ok(message) => return Decoded::Message(Box::new(message)),
        Err(error) => error,
    };
    let Ok(envelope) = serde_json::from_slice::<Envelope>(bytes) else { return Decoded::NotMcp };
    let (Some(id), None) = (envelope.id, envelope.method) else { return Decoded::Unknown };
    let reason = match envelope.jsonrpc.as_deref() {
        Some("2.0") => error.to_string(),
        Some(other) => format!("it is JSON-RPC {}, not 2.0", text::one_line(other, 20)),
        None => "it doesn't say that it is JSON-RPC 2.0".to_owned(),
    };
    failed_answer(id, format!("its answer can't be read: {reason}"))
}

fn failed_answer(id: RequestId, reason: String) -> Decoded {
    Decoded::Message(Box::new(RxJsonRpcMessage::<RoleClient>::error(
        ErrorData::parse_error(reason, None),
        Some(id),
    )))
}

/// The `id` of a message we only have the start and the end of.
fn id_in(piece: &[u8]) -> Option<RequestId> {
    let text = String::from_utf8_lossy(piece);
    // An `id` further inside belongs to the content, and content comes after these keys.
    let outside = text.find("\"result\"").or_else(|| text.find("\"error\"")).map_or(&*text, |at| &text[..at]);
    let after = outside.split("\"id\"").nth(1)?.trim_start().strip_prefix(':')?.trim_start();
    let end = after.find([',', '}', '\n']).unwrap_or(after.len());
    serde_json::from_str(after[..end].trim()).ok()
}

/// Lets a burst through and then no more than a steady rate, so that a server that floods waits
/// for us and not the other way round.
#[derive(Debug)]
pub(crate) struct Flow {
    left: f64,
    at: Instant,
}

impl Flow {
    pub(crate) fn new() -> Self {
        Self { left: BURST, at: Instant::now() }
    }

    pub(crate) fn took(&mut self, bytes: usize) {
        let now = Instant::now();
        self.left = (self.left + now.duration_since(self.at).as_secs_f64() * PER_SECOND).min(BURST);
        self.at = now;
        self.left -= bytes as f64;
    }

    /// Safe to drop and call again.
    pub(crate) async fn wait(&self) {
        if self.left < 0.0 {
            tokio::time::sleep_until(self.at + Duration::from_secs_f64(-self.left / PER_SECOND)).await;
        }
    }
}

pub(crate) struct Lines<R, W> {
    read: BufReader<R>,
    line: Vec<u8>,
    /// This message is too large: only its start is in `line`, and its end is thrown away.
    too_large: bool,
    flow: Flow,
    write: Arc<tokio::sync::Mutex<Option<W>>>,
    stray: Stray,
}

/// The first text on standard output that wasn't MCP.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stray(Arc<Mutex<Option<String>>>);

impl Stray {
    fn keep(&self, bytes: &[u8]) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.is_none() {
            let shown = text::one_line(&String::from_utf8_lossy(&bytes[..bytes.len().min(1000)]), 120);
            *kept = Some(shown).filter(|shown| !shown.is_empty());
        }
    }

    pub(crate) fn first(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl<R: AsyncRead + Unpin, W> Lines<R, W> {
    pub(crate) fn new(read: R, write: W, stray: Stray) -> Self {
        Self {
            read: BufReader::with_capacity(64 * 1024, read),
            line: Vec::new(),
            too_large: false,
            flow: Flow::new(),
            write: Arc::new(tokio::sync::Mutex::new(Some(write))),
            stray,
        }
    }

    /// Read to the next line end. `false` at the end of the stream. May be dropped at any time:
    /// what was read stays in `line`.
    async fn fill_line(&mut self) -> io::Result<bool> {
        loop {
            self.flow.wait().await;
            let available = self.read.fill_buf().await?;
            if available.is_empty() {
                return Ok(false);
            }
            let end = available.iter().position(|byte| *byte == b'\n');
            let taken = end.map_or(available.len(), |end| end + 1);
            if self.too_large || self.line.len() + taken > MAX_MESSAGE {
                self.too_large = true;
                self.line.truncate(4096);
                self.line.shrink_to(4096);
            } else {
                self.line.extend_from_slice(&available[..taken]);
            }
            self.read.consume(taken);
            self.flow.took(taken);
            if end.is_some() {
                return Ok(true);
            }
        }
    }

    fn take_message(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        let line = std::mem::take(&mut self.line);
        let decoded = if std::mem::take(&mut self.too_large) {
            let limit = MAX_MESSAGE / 1024 / 1024;
            id_in(&line).map_or(Decoded::Unknown, |id| {
                failed_answer(id, format!("its answer is larger than {limit} MB"))
            })
        } else if line.trim_ascii().is_empty() {
            Decoded::Unknown
        } else {
            decode(&line)
        };
        match decoded {
            Decoded::Message(message) => Some(*message),
            Decoded::Unknown => None,
            Decoded::NotMcp => {
                self.stray.keep(&line);
                None
            }
        }
    }
}

impl<R, W> Transport<RoleClient> for Lines<R, W>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    type Error = io::Error;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        let write = Arc::clone(&self.write);
        async move {
            let mut line = serde_json::to_vec(&message)?;
            line.push(b'\n');
            let mut write = write.lock().await;
            let write = write.as_mut().ok_or(io::ErrorKind::NotConnected)?;
            write.write_all(&line).await?;
            write.flush().await
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        loop {
            match self.fill_line().await {
                Ok(true) => {
                    if let Some(message) = self.take_message() {
                        return Some(message);
                    }
                }
                Ok(false) | Err(_) => {
                    if !self.line.is_empty() && !self.too_large {
                        self.stray.keep(&self.line);
                    }
                    return None;
                }
            }
        }
    }

    async fn close(&mut self) -> io::Result<()> {
        // A write that hangs holds the lock; the process is ended anyway.
        if let Ok(mut write) = self.write.try_lock() {
            write.take();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rmcp::model::JsonRpcMessage;

    use super::*;

    async fn read(bytes: &[u8]) -> (Vec<RxJsonRpcMessage<RoleClient>>, Option<String>) {
        let stray = Stray::default();
        let mut lines = Lines::new(bytes, tokio::io::sink(), stray.clone());
        let mut messages = Vec::new();
        while let Some(message) = lines.receive().await {
            messages.push(message);
        }
        (messages, stray.first())
    }

    fn failure(message: &RxJsonRpcMessage<RoleClient>) -> (RequestId, String) {
        match message {
            JsonRpcMessage::Error(error) => (error.id.clone().unwrap(), error.error.message.to_string()),
            other => panic!("not an error: {other:?}"),
        }
    }

    /// SAFE-175, SAFE-176, SAFE-187, SAFE-195
    #[tokio::test]
    async fn an_answer_that_cannot_be_read_fails_its_call() {
        let nested =
            format!(r#"{{"jsonrpc":"2.0","id":1,"result":{}{}}}"#, "[".repeat(10_000), "]".repeat(10_000));
        let cases: [(&[u8], &str); 4] = [
            (nested.as_bytes(), "recursion limit"),
            (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"\xff\"}]}}", "can't be read"),
            (br#"{"jsonrpc":"1.0","id":1,"result":{}}"#, "JSON-RPC 1.0, not 2.0"),
            (br#"{"jsonrpc":"2.0","id":1,"error":{"code":"bad","message":"x","data":{"a":{"a":{}}}}}"#, "can't be read"),
        ];
        for (line, expected) in cases {
            let (messages, _) = read(&[line, b"\n"].concat()).await;
            let (id, message) = failure(&messages[0]);
            assert_eq!(id, RequestId::Number(1));
            assert!(message.contains(expected), "{message}");
        }
    }

    /// SAFE-186
    #[tokio::test]
    async fn a_huge_answer_fails_its_call_and_the_next_one_is_read() {
        let mut bytes = br#"{"jsonrpc":"2.0","id":"a","result":{"id":5,"x":""#.to_vec();
        bytes.resize(MAX_MESSAGE + 10, b'x');
        bytes.extend_from_slice(b"\"}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n");
        let (messages, _) = read(&bytes).await;
        let (id, message) = failure(&messages[0]);
        assert_eq!(id, RequestId::String("a".into()));
        assert!(message.contains("larger than 16 MB"), "{message}");
        assert!(
            matches!(&messages[1], JsonRpcMessage::Response(answer) if answer.id == RequestId::Number(2))
        );
    }

    /// SAFE-174
    #[tokio::test]
    async fn text_between_messages_is_kept_and_does_no_harm() {
        let (messages, stray) =
            read(b"Starting \x1b[1mserver\x1b[0m\n\n[]\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n{\"jsonrpc\":\"2.0\"").await;
        assert_eq!(messages.len(), 1);
        assert_eq!(stray.as_deref(), Some("Starting server"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_flood_is_slowed_down_after_a_burst() {
        let start = Instant::now();
        let mut flow = Flow::new();
        flow.took(BURST as usize);
        flow.wait().await;
        assert_eq!(start.elapsed(), Duration::ZERO);
        flow.took(PER_SECOND as usize * 2);
        flow.wait().await;
        assert!(start.elapsed().as_secs_f64() > 1.9, "{:?}", start.elapsed());
    }
}
