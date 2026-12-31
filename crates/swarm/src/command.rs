//! Runs a check to its end and keeps the beginning and the end of what it prints.

use std::{collections::VecDeque, time::Duration};

use blinkcode_api::{CommandRequest, CommandRunner};
use tokio::{sync::mpsc, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::Ran;

/// How much of the output is kept at each end.
const KEPT: usize = 32 * 1024;
/// How long a command that is stopped gets to end by itself.
const GRACE: Duration = Duration::from_secs(2);
/// What was printed before the end can arrive a moment after it. Something the command left
/// running in the background is not waited for.
const LAST_WORDS: Duration = Duration::from_millis(200);

/// Without an exit code when it took longer than `limit` or was stopped. An error when it could
/// not start.
pub async fn run_to_end(
    runner: &dyn CommandRunner,
    request: CommandRequest,
    limit: Duration,
    stop: &CancellationToken,
) -> Result<Ran, String> {
    let mut command = runner.start(request).await.map_err(|error| error.to_string())?;
    // Taken out, so that output can be read while we wait for the end.
    let mut output = std::mem::replace(command.output(), mpsc::channel(1).1);
    let mut kept = Kept::default();
    let mut is_open = true;
    let end = Instant::now() + limit;
    let exit_code = loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => break None,
            chunk = output.recv(), if is_open => match chunk {
                Some(chunk) => kept.add(&chunk.bytes),
                None => is_open = false,
            },
            code = command.wait() => break Some(code.map_err(|error| error.to_string())?),
            () = tokio::time::sleep_until(end) => break None,
        }
    };
    let last = Instant::now() + LAST_WORDS;
    while let Ok(Some(chunk)) = tokio::time::timeout_at(last, output.recv()).await {
        kept.add(&chunk.bytes);
    }
    // Also what it left running: the next check needs the port.
    command.stop(GRACE).await.ok();
    Ok(Ran { exit_code, output: kept.text() })
}

#[derive(Default)]
struct Kept {
    start: Vec<u8>,
    end: VecDeque<u8>,
    left_out: usize,
}

impl Kept {
    fn add(&mut self, bytes: &[u8]) {
        let room = KEPT.saturating_sub(self.start.len()).min(bytes.len());
        self.start.extend(&bytes[..room]);
        self.end.extend(&bytes[room..]);
        let over = self.end.len().saturating_sub(KEPT);
        self.end.drain(..over);
        self.left_out += over;
    }

    fn text(self) -> String {
        let end: Vec<u8> = self.end.into();
        let start = String::from_utf8_lossy(&self.start).into_owned();
        let gap = if self.left_out > 0 {
            format!("\n[{} bytes are left out here]\n", self.left_out)
        } else {
            String::new()
        };
        format!("{start}{gap}{}", String::from_utf8_lossy(&end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_of_a_long_output_are_kept() {
        let mut kept = Kept::default();
        kept.add(b"first\n");
        for _ in 0..100 {
            kept.add(&[b'x'; 5_000]);
        }
        kept.add(b"\nlast");
        let text = kept.text();
        assert!(
            text.starts_with("first\n") && text.ends_with("\nlast") && text.contains("bytes are left out")
        );
        assert!(text.len() < 2 * KEPT + 100);
        let mut short = Kept::default();
        short.add(&vec![b'y'; KEPT + 10]);
        assert_eq!(short.text().len(), KEPT + 10);
    }
}
