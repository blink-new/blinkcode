use blinkcode_api::{CommandOutput, Stream};
use tokio::sync::mpsc::{self, Receiver, Sender};

/// A reader-sized chunk. The public queue holds sixteen of these chunks.
pub(crate) const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) struct OutputMessage {
    pub(crate) stream: Stream,
    pub(crate) bytes: Vec<u8>,
}

pub(crate) fn internal_channel() -> (Sender<OutputMessage>, Receiver<OutputMessage>) {
    mpsc::channel(16)
}

/// Forward complete chunks to the bounded public queue.
///
/// A slow reader applies back-pressure to the child pipe, just like a normal pipe. If the
/// receiver is dropped, the reader still drains the internal queue so the child is not left
/// blocked by a UI that went away.
pub(crate) async fn forward_output(mut input: Receiver<OutputMessage>, public: Sender<CommandOutput>) {
    while let Some(message) = input.recv().await {
        if public.send(CommandOutput { stream: message.stream, bytes: message.bytes }).await.is_err() {
            while input.recv().await.is_some() {}
            break;
        }
    }
}
