//! How many tokens a text has, without the tokenizer of every maker.

use blinkcode_protocol::{Message, ModelRequest, Part, ToolContent};

/// A picture whose size nobody can read. Makers scale the largest down to about this.
const LARGE_PICTURE: u64 = 3_200;
/// Pixels of a side that count as one token. Claude takes squares of 28. GPT takes 32 and adds
/// a fifth, which comes to a little less.
const SQUARE: u64 = 28;
/// The longest side makers look at. They make larger pictures smaller first.
const LONGEST_SIDE: u64 = 2_576;
const MOST_PICTURE: u64 = 4_800;
/// Role marks and separators around each message.
const MESSAGE_TOKENS: u64 = 4;

/// An estimate that leans to the high side, because too low a one ends in a refused request.
///
/// Measured in December 2026 with the tokenizers of DeepSeek V4.1, GLM 5.4, MiniMax M3, GPT-OSS,
/// Kimi K3.1 and Qwen4: code really has 63 to 84% of it, prose and tables 82 to 93%, JSON 63 to
/// 92%, Chinese, Japanese and Russian 66 to 97%, hashes and base64 85 to 109%. Qwen gives every
/// digit a token of its own, so columns of numbers have 143% there. What a text can have at most
/// is in the profile of each family.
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
                // Two or three characters of Chinese, Japanese and Korean are often one token.
                '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' => 2,
                _ if c.len_utf8() == 4 => 7,
                // Letters of Cyrillic, Greek or Arabic words.
                _ => 1,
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

/// The size of one part of a message.
pub fn estimate_part(part: &Part) -> u64 {
    match part {
        Part::Text { text } | Part::Reasoning { text, .. } => estimate_tokens(text),
        Part::Image { data, .. } => estimate_picture(data),
        Part::ToolCall(call) => {
            MESSAGE_TOKENS + estimate_tokens(&call.name) + estimate_tokens(&call.arguments)
        }
        Part::ToolResult(result) => result
            .content
            .iter()
            .map(|content| match content {
                ToolContent::Text { text } => estimate_tokens(text),
                ToolContent::Image { data, .. } => estimate_picture(data),
            })
            .sum::<u64>(),
    }
}

/// The size of a picture in tokens. It depends on its pixels and never on its bytes.
pub fn estimate_picture(base64: &str) -> u64 {
    let Some((width, height)) = pixels(base64) else { return LARGE_PICTURE };
    let (width, height) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let scale = (LONGEST_SIDE as f64 / width.max(height) as f64).min(1.0);
    let squares = |side: u64| ((side as f64 * scale) as u64).div_ceil(SQUARE).max(1);
    (squares(width) * squares(height)).min(MOST_PICTURE)
}

/// Width and height from the first bytes of a PNG, GIF, WebP or JPEG.
fn pixels(base64: &str) -> Option<(u32, u32)> {
    // The size of a JPEG comes after what the camera wrote, which can be long.
    let start = &base64.as_bytes()[..base64.len().min(256 * 1024) / 4 * 4];
    let bytes = decode(start);
    let two = |at: usize| Some(u32::from(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?)));
    let little = |at: usize| Some(u32::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)));
    if bytes.starts_with(b"\x89PNG") {
        return Some((two(16)? << 16 | two(18)?, two(20)? << 16 | two(22)?));
    }
    if bytes.starts_with(b"GIF8") {
        return Some((little(6)?, little(8)?));
    }
    if bytes.starts_with(b"RIFF") {
        return match bytes.get(12..16)? {
            b"VP8 " => Some((little(26)? & 0x3fff, little(28)? & 0x3fff)),
            b"VP8L" => {
                let bits = little(21)? | little(23)? << 16;
                Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
            }
            b"VP8X" => {
                let three = |at: usize| Some(little(at)? | u32::from(*bytes.get(at + 2)?) << 16);
                Some((three(24)? + 1, three(27)? + 1))
            }
            _ => None,
        };
    }
    let mut at = 2;
    while bytes.starts_with(b"\xff\xd8") && *bytes.get(at)? == 0xff {
        // The marks of a frame, without those for tables that share their range.
        if matches!(bytes.get(at + 1)?, 0xc0..=0xcf) && !matches!(bytes[at + 1], 0xc4 | 0xc8 | 0xcc) {
            return Some((two(at + 7)?, two(at + 5)?));
        }
        at += 2 + two(at + 2)?.max(2) as usize;
    }
    None
}

/// Base64 up to the first byte that isn't.
fn decode(text: &[u8]) -> Vec<u8> {
    let value = |byte: u8| match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for four in text.as_chunks::<4>().0 {
        let mut bits = 0_u32;
        for (at, byte) in four.iter().enumerate() {
            let Some(value) = value(*byte) else { return bytes };
            bits |= u32::from(value) << (18 - 6 * at);
        }
        bytes.extend_from_slice(&bits.to_be_bytes()[1..]);
    }
    bytes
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

    /// The counts of Claude are those its maker lists for these sizes.
    #[test]
    fn a_picture_counts_by_its_pixels() {
        // The first 24 bytes of a PNG hold its size.
        let png = |width: u32, height: u32| {
            let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            bytes.extend(width.to_be_bytes());
            bytes.extend(height.to_be_bytes());
            encode(&bytes)
        };
        for (width, height, claude) in [
            (200, 200, 64),
            (1_000, 1_000, 1_296),
            (1_092, 1_092, 1_521),
            (1_920, 1_080, 2_691),
            (2_000, 1_500, 3_888),
            (3_840, 2_160, 4_784),
        ] {
            let estimate = estimate_picture(&png(width, height));
            assert!((claude..=claude + 20).contains(&estimate), "{width}×{height}: {estimate} for {claude}");
        }
        let jpeg =
            [0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc4, 0, 3, 9, 0xff, 0xc0, 0, 17, 8, 1, 0, 2, 0, 3, 1];
        assert_eq!(pixels(&encode(&jpeg)), Some((512, 256)));
        assert_eq!(pixels(&encode(b"GIF89a\x40\x01\xf0\x00\0\0")), Some((320, 240)));
        assert_eq!((pixels(""), pixels("not a picture"), pixels("////")), (None, None, None));
    }

    fn encode(bytes: &[u8]) -> String {
        const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let threes = bytes.as_chunks::<3>().0.iter().flat_map(|three| {
            let bits = u32::from(three[0]) << 16 | u32::from(three[1]) << 8 | u32::from(three[2]);
            [18, 12, 6, 0].map(|by| char::from(LETTERS[(bits >> by & 63) as usize]))
        });
        threes.collect()
    }
}
