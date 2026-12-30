//! Notices a model that writes the same words for ever.

/// Look again after this much new text.
const STEP: usize = 4 * 1024;
/// The text that must be nothing but one repeated piece: about 4,000 tokens.
const WINDOW: usize = 16 * 1024;
/// A piece that repeats fewer times than this may be a real list.
const LEAST_REPEATS: usize = 4;

/// Watches the text of one answer. Code blocks are left alone, because a table of zeros or a
/// long ruler is a normal thing to write there; so are the arguments of tool calls.
#[derive(Debug, Default)]
pub(crate) struct RepeatWatch {
    tail: Vec<u8>,
    since_check: usize,
}

impl RepeatWatch {
    /// True once the end of the text is one piece over and over.
    pub fn push(&mut self, text: &str, whole: &str) -> bool {
        self.tail.extend_from_slice(text.as_bytes());
        self.since_check += text.len();
        if self.since_check < STEP || self.tail.len() < WINDOW {
            return false;
        }
        self.since_check = 0;
        let extra = self.tail.len() - WINDOW;
        self.tail.drain(..extra);
        !in_code_block(whole) && shortest_period(&self.tail) * LEAST_REPEATS <= WINDOW
    }
}

fn in_code_block(text: &str) -> bool {
    text.lines().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1
}

/// The length of the shortest piece that gives `bytes` when repeated, found in linear time
/// with the prefix table of Knuth, Morris and Pratt.
fn shortest_period(bytes: &[u8]) -> usize {
    let mut table = vec![0usize; bytes.len()];
    let mut matched = 0;
    for at in 1..bytes.len() {
        while matched > 0 && bytes[at] != bytes[matched] {
            matched = table[matched - 1];
        }
        if bytes[at] == bytes[matched] {
            matched += 1;
        }
        table[at] = matched;
    }
    bytes.len() - matched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stops_after(piece: &str, times: usize) -> Option<usize> {
        let (mut watch, mut whole) = (RepeatWatch::default(), String::new());
        for _ in 0..times {
            whole.push_str(piece);
            if watch.push(piece, &whole) {
                return Some(whole.len());
            }
        }
        None
    }

    /// MODEL-163
    #[test]
    fn endless_words_are_stopped_early() {
        assert!(stops_after("ny", 50_000).unwrap() <= 20 * 1024);
        let paragraph = "Now I will look at the file again to be sure that it is right. ".repeat(6);
        assert!(stops_after(&paragraph, 300).unwrap() <= 24 * 1024);
    }

    /// MODEL-164
    #[test]
    fn normal_long_text_goes_on() {
        let mut watch = RepeatWatch::default();
        let mut whole = String::from("Here is the table:\n```\n");
        for _ in 0..10_000 {
            whole.push_str("0,0,0\n");
            assert!(!watch.push("0,0,0\n", &whole));
        }
        let numbered = (0..20_000).map(|n| format!("item {n} is done\n"));
        let (mut watch, mut whole) = (RepeatWatch::default(), String::new());
        for line in numbered {
            whole.push_str(&line);
            assert!(!watch.push(&line, &whole));
        }
    }
}
