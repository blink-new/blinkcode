//! Some makers take large pictures only while there are few in a request. A conversation grows
//! past that number by itself, and then every later turn would be refused.

use std::{borrow::Borrow, collections::HashSet};

use blinkcode_protocol::{Message, Part, ToolContent};

/// The longer side a picture may have where many are together.
const LARGE: u32 = 3_000;
/// So many are left out at a time. Each time the provider reads the conversation anew, so it
/// happens seldom.
const AT_ONCE: usize = 10;
/// A JPEG names its size behind notes of the camera, which can hold a preview.
const LOOK_INTO: usize = 512 * 1024;

/// The oldest pictures, by where their data is in memory, when there are more than `most` and
/// one of them is large.
pub(crate) fn left_out<M: Borrow<Message>>(messages: &[M], most: Option<usize>) -> HashSet<usize> {
    let Some(most) = most else { return HashSet::new() };
    let all: Vec<&str> =
        messages.iter().flat_map(|message| &message.borrow().parts).flat_map(pictures).collect();
    if all.len() <= most || !all.iter().any(|data| longer_side(data).is_none_or(|side| side > LARGE)) {
        return HashSet::new();
    }
    let count = (all.len() - most).div_ceil(AT_ONCE) * AT_ONCE;
    // The newest is what the talk is about, whatever the numbers say.
    all.iter().take(count.min(all.len() - 1)).map(|data| place(data)).collect()
}

/// Where a picture is. The conversation is borrowed while a request is made, so nothing moves.
pub(crate) fn place(data: &str) -> usize {
    data.as_ptr() as usize
}

fn pictures(part: &Part) -> Vec<&str> {
    match part {
        Part::Image { data, .. } => vec![data],
        Part::ToolResult(result) => result
            .content
            .iter()
            .filter_map(|content| match content {
                ToolContent::Image { data, .. } => Some(data.as_str()),
                ToolContent::Text { .. } => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Read from the first bytes. `None` for a kind we don't know.
fn longer_side(data: &str) -> Option<u32> {
    let bytes = decode(data, 32);
    let two = |at: usize| Some(u32::from(*bytes.get(at)?) << 8 | u32::from(*bytes.get(at + 1)?));
    let two_small_first = |at: usize| Some(u32::from(*bytes.get(at)?) | u32::from(*bytes.get(at + 1)?) << 8);
    match bytes.get(..4)? {
        [0x89, b'P', b'N', b'G'] => Some((two(16)? << 16 | two(18)?).max(two(20)? << 16 | two(22)?)),
        [b'G', b'I', b'F', b'8'] => Some(two_small_first(6)?.max(two_small_first(8)?)),
        [0xff, 0xd8, 0xff, _] => side_of_jpeg(&decode(data, LOOK_INTO)),
        [b'R', b'I', b'F', b'F'] => match bytes.get(12..16)? {
            b"VP8X" => {
                let side = |at: usize| Some(two_small_first(at)? | u32::from(*bytes.get(at + 2)?) << 16);
                Some(side(24)?.max(side(27)?) + 1)
            }
            b"VP8 " => Some((two_small_first(26)? & 0x3fff).max(two_small_first(28)? & 0x3fff)),
            b"VP8L" => {
                let sizes = two_small_first(21)? | two_small_first(23)? << 16;
                Some((sizes & 0x3fff).max(sizes >> 14 & 0x3fff) + 1)
            }
            _ => None,
        },
        _ => None,
    }
}

fn side_of_jpeg(bytes: &[u8]) -> Option<u32> {
    let mut at = 2;
    loop {
        let [0xff, kind, high, low] = *bytes.get(at..at + 4)? else { return None };
        // The frame, in any of its forms. The three left out in between are tables.
        if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
            let [a, b, c, d] = *bytes.get(at + 5..at + 9)? else { return None };
            return Some(u32::from(u16::from_be_bytes([a, b]).max(u16::from_be_bytes([c, d]))));
        }
        at += 2 + usize::from(u16::from_be_bytes([high, low]));
    }
}

/// At most `most` bytes from the beginning of a text in Base64.
fn decode(data: &str, most: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let (mut held, mut bits) = (0_u32, 0);
    for letter in data.bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => break,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            if bytes.len() == most {
                break;
            }
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::{Role, ToolResult};

    use super::*;

    fn encode(bytes: &[u8]) -> String {
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for three in bytes.chunks(3) {
            let held = three.iter().fold(0_u32, |held, byte| held << 8 | u32::from(*byte))
                << (8 * (3 - three.len()));
            (0..=three.len()).for_each(|at| text.push(LETTERS[(held >> (18 - 6 * at) & 63) as usize].into()));
        }
        text
    }

    fn png(width: u32, height: u32) -> String {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend([width.to_be_bytes(), height.to_be_bytes()].concat());
        encode(&bytes)
    }

    #[test]
    fn the_size_is_read_from_the_first_bytes_of_each_kind() {
        assert_eq!(longer_side(&png(2_500, 1_200)), Some(2_500));
        assert_eq!(longer_side(&png(80, 70_000)), Some(70_000));
        assert_eq!(longer_side(&encode(b"GIF89a\xc4\x09\x10\0\0\0\0")), Some(2_500));
        // A note of the camera stands before the frame.
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0x40, 0x00];
        jpeg.extend(vec![7; 0x3ffe]);
        jpeg.extend([0xff, 0xc2, 0, 17, 8, 0x0b, 0xb8, 0x09, 0xc4, 3]);
        assert_eq!(longer_side(&encode(&jpeg)), Some(3_000));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend([0xc3, 0x09, 0, 0x57, 0x02, 0]);
        assert_eq!(longer_side(&encode(&webp)), Some(2_500));
        for odd in ["", "A", "not base64 at all", &encode(&[0xff, 0xd8, 0xff, 0xe1, 0xff])] {
            assert_eq!(longer_side(odd), None, "{odd}");
        }
    }

    /// MODEL-231
    #[test]
    fn old_pictures_go_when_many_are_there_and_one_is_large() {
        let talk = |sides: &[u32]| -> Vec<Message> {
            sides
                .iter()
                .map(|side| {
                    let mut result = ToolResult::ok("c", "a screen");
                    let data = png(*side, 100);
                    result.content.push(ToolContent::Image { media_type: "image/png".into(), data });
                    Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] }
                })
                .collect()
        };
        let count = |sides: &[u32]| left_out(&talk(sides), Some(20)).len();
        assert_eq!(count(&[3_500; 20]), 0);
        assert_eq!(count(&[2_500; 60]), 0, "small ones may be many");
        // One more picture changes nothing about the older ones, until ten have come.
        assert_eq!([21, 25, 30, 31].map(|n| count(&vec![3_500; n])), [10, 10, 10, 20]);
        assert_eq!(left_out(&talk(&[3_500; 40]), None).len(), 0);
        let messages = talk(&[3_500; 21]);
        let left = left_out(&messages, Some(20));
        let all: Vec<bool> = messages
            .iter()
            .flat_map(|message| message.parts.iter().flat_map(pictures))
            .map(|data| left.contains(&place(data)))
            .collect();
        assert_eq!(all, [vec![true; 10], vec![false; 11]].concat(), "the oldest");
    }
}
