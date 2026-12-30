//! How many tokens a text has, without the tokenizer of every maker.

use blinkcode_protocol::{Message, ModelRequest, Part, ToolContent};

/// What a picture counts for, whatever its size in bytes. Makers scale pictures down first.
const IMAGE_TOKENS: u64 = 1_600;
/// Role marks and separators around each message.
const MESSAGE_TOKENS: u64 = 4;

/// An estimate that leans to the high side, because too low a one ends in a refused request.
/// Prose comes out near the truth; base64, minified code and Chinese a little above it.
pub fn estimate_tokens(text: &str) -> u64 {
    // Thirds of a token, so that no float is needed on the way.
    let mut thirds: u64 = 0;
    let mut word = 0_u64;
    let mut mixed = false;
    let end_word = |word: &mut u64, mixed: &mut bool, thirds: &mut u64| {
        if *word > 0 {
            // Ordinary words are one token, plus one for every six letters beyond the first
            // six. Long or mixed runs (keys, base64, hashes) break into tiny pieces.
            *thirds += if *mixed || *word > 20 { *word * 2 } else { 3 + (*word - 1) / 6 * 3 };
            *word = 0;
            *mixed = false;
        }
    };
    let mut previous = '\0';
    for c in text.chars() {
        if c.is_ascii_alphabetic() {
            mixed |= word > 0 && c.is_ascii_uppercase() && previous.is_ascii_lowercase();
            word += 1;
        } else if c.is_ascii_digit() {
            mixed = true;
            word += 1;
        } else {
            end_word(&mut word, &mut mixed, &mut thirds);
            thirds += match c {
                ' ' => 0,
                '\n' | '\t' | '\r' if previous == c => 0,
                _ if c.is_ascii() && previous == c => 1,
                _ if c.is_ascii() => 3,
                // Chinese, Japanese, Korean and emoji: a token or more each.
                '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' => 4,
                _ if c.len_utf8() == 4 => 7,
                _ => 2,
            };
        }
        previous = c;
    }
    end_word(&mut word, &mut mixed, &mut thirds);
    thirds.div_ceil(3)
}

/// The size of a whole request. Use the provider's own count where there is one, and this for
/// what was added since.
pub fn estimate_request(request: &ModelRequest) -> u64 {
    let tools: u64 = request
        .tools
        .iter()
        .map(|tool| {
            estimate_tokens(&tool.name)
                + estimate_tokens(&tool.description)
                + estimate_tokens(&tool.input_schema.to_string())
        })
        .sum();
    let messages: u64 = request.messages.iter().map(|message| estimate_message(message)).sum();
    estimate_tokens(&request.system) + tools + messages
}

/// The size of one message in a request.
pub fn estimate_message(message: &Message) -> u64 {
    MESSAGE_TOKENS + message.parts.iter().map(estimate_part).sum::<u64>()
}

fn estimate_part(part: &Part) -> u64 {
    match part {
        Part::Text { text } | Part::Reasoning { text, .. } => estimate_tokens(text),
        Part::Image { .. } => IMAGE_TOKENS,
        Part::ToolCall(call) => {
            MESSAGE_TOKENS + estimate_tokens(&call.name) + estimate_tokens(&call.arguments)
        }
        Part::ToolResult(result) => result
            .content
            .iter()
            .map(|content| match content {
                ToolContent::Text { text } => estimate_tokens(text),
                ToolContent::Image { .. } => IMAGE_TOKENS,
            })
            .sum::<u64>(),
        // The result beside it says the same in words, and only one of the two is sent.
        Part::LateTools { .. } => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-190. The real counts are of the o200k tokenizer.
    #[test]
    fn hard_text_is_not_counted_too_low() {
        for (text, real) in [
            ("The quick brown fox jumps over the lazy dog.", 10),
            ("fn main() {\n    println!(\"hello\");\n}\n", 10),
            ("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk", 29),
            ("今天天气很好，我们一起去公园散步吧。", 13),
        ] {
            let estimate = estimate_tokens(text);
            assert!(estimate * 10 >= real * 7, "{text}: {estimate} for {real}");
            assert!(estimate <= real * 2, "{text}: {estimate} for {real}");
        }
        assert_eq!(estimate_tokens(""), 0);
    }

    #[test]
    fn a_picture_counts_the_same_whatever_its_bytes() {
        let image = |size| Part::Image { media_type: "image/png".into(), data: "A".repeat(size) };
        assert_eq!(estimate_part(&image(10)), estimate_part(&image(5_000_000)));
    }
}
