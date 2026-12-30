//! Messages with a `Content-Length` in front of them.

use serde_json::Value;

/// More than any honest server sends in one message.
const LARGEST: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct Reader {
    bytes: Vec<u8>,
}

impl Reader {
    /// Add what arrived and take out the messages that are complete. `None` when this is not
    /// a language server talking.
    pub fn push(&mut self, bytes: &[u8]) -> Option<Vec<Value>> {
        self.bytes.extend_from_slice(bytes);
        let mut messages = Vec::new();
        loop {
            let Some(end) = find(&self.bytes, b"\r\n\r\n") else {
                return (self.bytes.len() < 64 * 1024).then_some(messages);
            };
            let head = String::from_utf8_lossy(&self.bytes[..end]).to_ascii_lowercase();
            // Some print a greeting first. It ends where the first real head begins.
            let length = head.rsplit("content-length:").next().filter(|_| head.contains("content-length:"));
            let length: usize = length?.lines().next()?.trim().parse().ok()?;
            if length > LARGEST {
                return None;
            }
            let from = end + 4;
            if self.bytes.len() < from + length {
                return Some(messages);
            }
            if let Ok(message) = serde_json::from_slice(&self.bytes[from..from + length]) {
                messages.push(message);
            }
            self.bytes.drain(..from + length);
        }
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|window| window == wanted)
}

pub fn framed(message: &Value) -> Vec<u8> {
    let body = message.to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn messages_are_found_wherever_the_pieces_end() {
        let (one, two) = (json!({"id": 1, "text": "é"}), json!({"id": 2}));
        let bytes = [b"Welcome!\n".to_vec(), framed(&one), framed(&two)].concat();
        for step in 1..bytes.len() {
            let mut reader = Reader::default();
            let found: Vec<Value> = bytes.chunks(step).flat_map(|part| reader.push(part).unwrap()).collect();
            assert_eq!(found, [one.clone(), two.clone()]);
        }
    }

    #[test]
    fn nonsense_is_given_up() {
        assert!(Reader::default().push(&vec![b'x'; 70_000]).is_none());
        assert!(Reader::default().push(b"Content-Length: 99999999999\r\n\r\n").is_none());
        assert!(Reader::default().push(b"Hello: x\r\n\r\n").is_none());
    }
}
