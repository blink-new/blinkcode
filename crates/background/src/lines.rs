//! One JSON object a line, both ways.

use std::io::{self, ErrorKind};

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// A prompt can have pictures in it. More than this is no message of ours.
const LONGEST: u64 = 64 << 20;

/// The next message. `None` when nobody is there any more. The inner error is a line that can't be
/// read, in words that don't repeat it: it could hold a secret.
pub async fn read<T: DeserializeOwned>(
    from: &mut (impl AsyncBufRead + Unpin),
) -> io::Result<Option<Result<T, String>>> {
    loop {
        let mut line = Vec::new();
        let length = from.take(LONGEST).read_until(b'\n', &mut line).await?;
        if length as u64 == LONGEST {
            return Err(ErrorKind::InvalidData.into());
        }
        if length == 0 {
            return Ok(None);
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        return Ok(Some(serde_json::from_slice(&line).map_err(|error| {
            format!("This line is no message that can be read (column {}).", error.column())
        })));
    }
}

pub async fn write(to: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line).await
}
