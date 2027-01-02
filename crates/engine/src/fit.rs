//! Makes texts fit a window: what comes in at once shares the room there is.
//!
//! The largest are shortened first, all by [`cut`], and the whole of each is kept in a file the
//! model can read.

use blinkcode_models::estimate::{estimate_part, estimate_picture, estimate_tokens};
use blinkcode_protocol::{
    Message, Part, ToolContent, ToolSpec,
    cut::{cut, named_in, share_of},
};

use serde_json::{Value, json};

use crate::{SessionLog, compaction::Fit};

/// What a note about a cut takes itself.
const NOTE: u64 = 60;
const NO_ROOM: &str = "[A picture was here. There is no room for it beside the others: look at it alone.]";

/// Shortens the parts of a message from `skip` on when they are too long together. Says how many
/// texts and pictures lost something.
pub(crate) fn fit_message(message: &mut Message, skip: usize, fit: Fit, log: &dyn SessionLog) -> usize {
    if message.parts.iter().skip(skip).map(estimate_part).sum::<u64>() <= fit.whole {
        return 0;
    }
    let room = fit.shortened;
    let mut pictures: Vec<(&mut dyn Droppable, u64)> = Vec::new();
    let mut texts: Vec<&mut String> = Vec::new();
    for part in message.parts.iter_mut().skip(skip) {
        match part {
            Part::Image { data, .. } => {
                let tokens = estimate_picture(data);
                pictures.push((part, tokens));
            }
            Part::Text { text } => texts.push(text),
            Part::ToolResult(result) => {
                for content in &mut result.content {
                    if let ToolContent::Image { data, .. } = content {
                        let tokens = estimate_picture(data);
                        pictures.push((content, tokens));
                    } else if let ToolContent::Text { text } = content {
                        texts.push(text);
                    }
                }
            }
            Part::Reasoning { .. } | Part::ToolCall(_) | Part::LateTools { .. } => {}
        }
    }
    // Pictures can't be shortened, so they may have half of the room, the first ones first.
    let (mut seen, mut lost) = (0, 0);
    for (picture, tokens) in pictures {
        if seen + tokens > room / 2 {
            picture.leave_out();
            lost += 1;
        } else {
            seen += tokens;
        }
    }
    lost + fit_texts(&mut texts, fit.texts.min(room - seen), log)
}

trait Droppable {
    fn leave_out(&mut self);
}

impl Droppable for Part {
    fn leave_out(&mut self) {
        *self = Self::Text { text: NO_ROOM.into() };
    }
}

impl Droppable for ToolContent {
    fn leave_out(&mut self) {
        *self = Self::Text { text: NO_ROOM.into() };
    }
}

/// Bytes of a description of a tool. Longer ones come from servers that put a manual there.
const DESCRIPTION: usize = 8_000;

/// Makes the tools fit beside a conversation. One server must not fill the window of everybody
/// who only might need it.
pub(crate) fn fit_specs(mut specs: Vec<ToolSpec>, window: u64) -> Vec<ToolSpec> {
    let most = usize::try_from(window / 4).unwrap_or(usize::MAX).min(DESCRIPTION);
    for spec in &mut specs {
        if let Some(short) = cut(&spec.description, most, "There is no room for the rest.") {
            spec.description = short;
        }
        if estimate_tokens(&spec.input_schema.to_string()) > window / 8 {
            drop_descriptions(&mut spec.input_schema);
        }
        if estimate_tokens(&spec.input_schema.to_string()) > window / 8 {
            spec.input_schema = json!({"type": "object"});
            spec.description
                .push_str("\nIts arguments are too long to list here. A wrong call says what is missing.");
        }
    }
    specs
}

/// Names and types say how a call must look. What each means is a help.
fn drop_descriptions(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            // A property can be called `description` too, and then it holds an object.
            if fields.get("description").is_some_and(Value::is_string) {
                fields.shift_remove("description");
            }
            fields.values_mut().for_each(drop_descriptions);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_descriptions),
        _ => {}
    }
}

/// Everybody gets the same share, and what a short text leaves over goes to the long ones.
fn fit_texts(texts: &mut [&mut String], room: u64, log: &dyn SessionLog) -> usize {
    let sizes: Vec<u64> = texts.iter().map(|text| estimate_tokens(text)).collect();
    if sizes.iter().sum::<u64>() <= room {
        return 0;
    }
    let share = share_of(&sizes, room);
    let mut lost = 0;
    for (text, size) in texts.iter_mut().zip(sizes) {
        if size > share {
            lost += usize::from(shorten(text, share.saturating_sub(NOTE), size, log));
        }
    }
    lost
}

/// Cuts one text to `most` of its `size` tokens.
fn shorten(text: &mut String, most: u64, size: u64, log: &dyn SessionLog) -> bool {
    cut_to(text, bytes_of(text, most, size), log)
}

/// A text in at most about `most` tokens. For what the session file has anyway.
pub(crate) fn within(text: &str, most: u64) -> String {
    let size = estimate_tokens(text);
    let short = || cut(text, bytes_of(text, most, size), "The whole text is in the session file.");
    if size > most { short().unwrap_or_else(|| text.to_owned()) } else { text.to_owned() }
}

/// The same for a text that nothing else holds: the whole of it is kept in a file that can be read.
pub(crate) fn keep_within(text: &mut String, most: u64, log: &dyn SessionLog) {
    let size = estimate_tokens(text);
    if size > most {
        shorten(text, most, size, log);
    }
}

fn bytes_of(text: &str, most: u64, size: u64) -> usize {
    (text.len() as u128 * u128::from(most) / u128::from(size.max(1))) as usize
}

/// Cuts a text to `bytes` and keeps the whole, unless it already says where that is.
pub(crate) fn cut_to(text: &mut String, bytes: usize, log: &dyn SessionLog) -> bool {
    if text.len() <= bytes {
        return false;
    }
    let whole = named_in(text).map(str::to_owned).unwrap_or_else(|| keep(text, log));
    match cut(text, bytes, &whole) {
        Some(short) => *text = short,
        None => return false,
    }
    true
}

fn keep(text: &str, log: &dyn SessionLog) -> String {
    match log.keep(text) {
        Some(path) => format!("The whole text is in {}.", path.display()),
        None => "Ask for a smaller part of it.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_models::estimate_message;
    use blinkcode_protocol::{Role, ToolResult};

    fn both(tokens: u64) -> Fit {
        Fit { whole: tokens, shortened: tokens, texts: u64::MAX }
    }

    #[test]
    fn a_tool_with_a_manual_for_a_description_leaves_room_for_the_work() {
        let field =
            |n: usize| (format!("f{n}"), json!({"type": "string", "description": "word ".repeat(40)}));
        let spec = |fields: usize, words: usize| ToolSpec {
            name: "t".into(),
            description: format!("Start. {} End.", "word ".repeat(words)),
            input_schema: json!({"type": "object", "properties": serde_json::Map::from_iter((0..fields).map(field))}),
        };
        let small = spec(3, 20);
        assert_eq!(fit_specs(vec![small.clone()], 128_000), [small]);
        let fitted = fit_specs(vec![spec(100, 50_000), spec(5_000, 1)], 32_000);
        assert!(fitted[0].description.len() < 8_300 && fitted[0].description.ends_with(" End."));
        let schema = fitted[0].input_schema.to_string();
        assert!(schema.contains("\"f99\"") && !schema.contains("description"));
        assert_eq!(fitted[1].input_schema, json!({"type": "object"}));
    }

    /// MODEL-189
    #[test]
    fn many_results_at_once_share_the_room() {
        let result = |id: &str, words: usize| Part::ToolResult(ToolResult::ok(id, "word ".repeat(words)));
        let mut parts = vec![result("short", 10)];
        parts.extend((0..9).map(|n| result(&n.to_string(), 20_000)));
        let mut message = Message { role: Role::Tool, parts };
        assert_eq!(fit_message(&mut message, 0, both(30_000), &crate::Unrecorded::default()), 9);
        let size = estimate_message(&message);
        assert!((20_000..=30_500).contains(&size), "{size}");
        assert_eq!(message.parts[0], result("short", 10));
        assert_eq!(fit_message(&mut message, 0, both(31_000), &crate::Unrecorded::default()), 0);
    }

    /// What the program put in front of a prompt stays whole, and so does a short text beside a
    /// long one.
    #[test]
    fn a_long_prompt_loses_its_middle_and_pictures_that_have_no_room() {
        let text = |text: String| Part::Text { text };
        let picture = || Part::Image { media_type: "image/png".into(), data: "?".into() };
        let opening = text("fact ".repeat(3_000));
        let log = format!("What broke?\n{}\nPlease look.", "word ".repeat(50_000));
        let mut parts = vec![opening.clone(), text("Never push.".into()), text(log)];
        parts.extend((0..6).map(|_| picture()));
        let mut message = Message { role: Role::User, parts };
        assert_eq!(
            fit_message(&mut message, 1, both(10_000), &crate::Unrecorded::default()),
            6,
            "a text and 5 pictures"
        );
        assert_eq!(message.parts[..2], [opening, text("Never push.".into())]);
        let Part::Text { text: short } = &message.parts[2] else { panic!() };
        assert!(short.starts_with("What broke?\n") && short.ends_with("\nPlease look."));
        assert_eq!(message.parts[3], picture());
        assert_eq!(message.parts[4], text(NO_ROOM.into()));
        assert!((9_000..13_500).contains(&estimate_message(&message)), "{}", estimate_message(&message));
    }
}
