//! A guess at how many tokens a text is, for when no provider has counted it yet.

use blinkcode_protocol::{Message, Part, ToolContent};

/// What one picture costs, at most, with the large vision models.
const IMAGE_TOKENS: u64 = 1_600;
/// Role, separators and ids around each message.
const MESSAGE_TOKENS: u64 = 6;

/// On the high side for text that splits badly, such as Chinese, base64 or minified code,
/// because a guess that is too low sends a request that no longer fits.
pub fn estimate_tokens(text: &str) -> u64 {
    // Counted in twelfths of a token, to stay in whole numbers.
    let mut twelfths = 0u64;
    let mut word = 0u64;
    let mut mixed = false;
    let mut last_was_break = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            mixed |= c.is_ascii_digit() || (word > 0 && c.is_ascii_uppercase());
            word += 1;
            last_was_break = false;
            continue;
        }
        twelfths += word_cost(word, mixed);
        (word, mixed) = (0, false);
        twelfths += match c {
            ' ' => 0,
            '\n' if last_was_break => 0,
            '\n' => 8,
            c if c.is_ascii() => 8,
            // Two-byte scripts: Latin with accents, Cyrillic, Greek, Hebrew, Arabic.
            c if (c as u32) < 0x800 => 6,
            // Emoji and rare signs take several tokens each.
            c if (c as u32) > 0xFFFF => 30,
            _ => 12,
        };
        last_was_break = c == '\n';
    }
    (twelfths + word_cost(word, mixed)).div_ceil(12)
}

fn word_cost(length: u64, mixed: bool) -> u64 {
    match length {
        0 => 0,
        // Ids, hashes and base64 are cut into very short pieces.
        _ if mixed && length > 12 => length * 8,
        1..=6 => 12,
        _ => length * 12 / 5,
    }
}

pub(crate) fn message_tokens(message: &Message) -> u64 {
    MESSAGE_TOKENS + message.parts.iter().map(part_tokens).sum::<u64>()
}

fn part_tokens(part: &Part) -> u64 {
    match part {
        Part::Text { text } | Part::Reasoning { text, .. } => estimate_tokens(text),
        Part::Image { .. } => IMAGE_TOKENS,
        Part::ToolCall(call) => {
            MESSAGE_TOKENS + estimate_tokens(&call.name) + estimate_tokens(&call.arguments)
        }
        Part::ToolResult(result) => {
            MESSAGE_TOKENS
                + result
                    .content
                    .iter()
                    .map(|content| match content {
                        ToolContent::Text { text } => estimate_tokens(text),
                        ToolContent::Image { .. } => IMAGE_TOKENS,
                    })
                    .sum::<u64>()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-190: each count was made with a current tokenizer family in mind; the guess may be
    /// higher, and never under 70% of it.
    #[test]
    fn hard_text_is_not_underestimated() {
        let english = "The quick brown fox jumps over the lazy dog. ".repeat(100);
        let guess = estimate_tokens(&english);
        assert!((900..=1_400).contains(&guess), "English: {guess}");

        let chinese = "银行今天早上把钱送到了".repeat(100);
        assert!(estimate_tokens(&chinese) >= 770, "Chinese");

        let base64 = "aGVsbG8gd29ybGQhIFRoaXMgaXMgYmFzZTY0".repeat(100);
        assert!(estimate_tokens(&base64) >= base64.len() as u64 / 2, "base64");

        let minified = "function a(b,c){return b[c]||(b[c]={});}".repeat(100);
        assert!(estimate_tokens(&minified) >= 1_400, "minified code");
    }

    #[test]
    fn empty_text_is_free_and_one_letter_is_not() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("a"), 1);
        assert_eq!(estimate_tokens("🧑‍💻"), 6);
    }
}
