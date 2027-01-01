//! From the conversation as it was recorded to one that every provider accepts.
//!
//! A program can be killed between a call and its result, a model can repeat an id, a person
//! can interrupt. Providers refuse a history with such traces, on every later turn. So each
//! request is built from a tidied view, and the record itself stays as it was.
//!
//! The same history always gives the same view, and adding to it only adds to the view. That
//! keeps prompt caches warm.

use std::{
    borrow::{Borrow, Cow},
    collections::{HashMap, HashSet},
};

use blinkcode_protocol::{Message, Part, Role, ToolContent, ToolResult, ToolSpec};
use serde_json::{Value, json};

use crate::{Format, json as text, names::Names, pictures};

const NO_RESULT: &str = "No result: the call was interrupted. It may have partly run.";
const NO_OUTPUT: &str = "(no output)";
const NO_IMAGE: &str = "[A picture was here. This model can't see pictures.]";
const OLD_IMAGE: &str =
    "[An older picture was here. It was left out, because the provider takes no more large ones.]";

/// Whose reasoning may go into this request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Origin {
    pub endpoint: String,
    pub account: Option<String>,
    pub model: String,
    pub format: Format,
}

impl Origin {
    /// Marks reasoning, so that it is only ever sent back to where it came from.
    pub fn mark(&self, fields: Value) -> Value {
        let mut marked = json!({"form": self.format, "endpoint": self.endpoint, "model": self.model});
        // Encrypted reasoning can be read by the account that paid for it and by nobody else.
        if self.format == Format::Responses
            && let Some(account) = &self.account
        {
            marked["account"] = json!(account);
        }
        if let (Value::Object(all), Value::Object(fields)) = (&mut marked, fields) {
            all.extend(fields);
        }
        marked
    }

    fn owns(&self, opaque: &Value) -> bool {
        let is = |name: &str, value: &str| opaque.get(name).and_then(Value::as_str) == Some(value);
        let account = match self.format {
            Format::Responses => opaque.get("account").and_then(Value::as_str) == self.account.as_deref(),
            _ => true,
        };
        account
            && opaque.get("form") == Some(&json!(self.format))
            && is("endpoint", &self.endpoint)
            && is("model", &self.model)
    }
}

pub(crate) struct Rules<'a> {
    pub origin: &'a Origin,
    pub names: &'a Names,
    pub images: bool,
    pub system_midway: bool,
    /// Reasoning in messages before this one is left out, because the provider refused it.
    pub reasoning_from: usize,
    /// Pictures that would make the provider refuse the request, by their place in memory.
    pub left_out: HashSet<usize>,
    /// Tools that came late go in the way of the model's maker, and not as words.
    pub late_tools: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Turn<'a> {
    User(Vec<Shown<'a>>),
    System(&'a str),
    Assistant(Vec<Piece<'a>>),
    /// One for each call of the assistant turn before it, in the order of the calls.
    Results(Vec<Outcome<'a>>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shown<'a> {
    Text(&'a str),
    Image { media_type: &'a str, data: &'a str },
}

#[derive(Debug, PartialEq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    Reasoning {
        text: &'a str,
        opaque: &'a Value,
    },
    /// `arguments` is always a JSON object, written as text.
    Call {
        id: String,
        original_id: &'a str,
        name: String,
        arguments: Cow<'a, str>,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) struct Outcome<'a> {
    pub id: String,
    pub name: String,
    pub content: Vec<Shown<'a>>,
    pub is_error: bool,
    /// What this call loaded, for a model that gets it in its maker's own way.
    pub loaded: &'a [ToolSpec],
}

pub(crate) fn tidy<'a, M: Borrow<Message>>(messages: &'a [M], rules: &Rules) -> Vec<Turn<'a>> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut ids = Ids::new(rules.origin.format);
    for (at, message) in messages.iter().map(Borrow::borrow).enumerate() {
        match message.role {
            Role::System if rules.system_midway && may_stand(rules, &turns, &messages[at + 1..]) => {
                let texts = message.parts.iter().filter_map(plain);
                turns.extend(texts.map(Turn::System));
            }
            // A result is taken from here by the answer that asked for it, and one that
            // nobody asked for is dropped.
            Role::System | Role::User | Role::Tool => {
                let shown = show(message.parts.iter(), rules);
                add_user(&mut turns, shown);
            }
            Role::Assistant => {
                let pieces = pieces(message, at >= rules.reasoning_from, rules, &mut ids);
                let says_something = pieces.iter().any(|piece| !matches!(piece, Piece::Reasoning { .. }));
                if says_something {
                    let results = results(&pieces, &messages[at + 1..], rules);
                    turns.push(Turn::Assistant(pieces));
                    if !results.is_empty() {
                        turns.push(Turn::Results(results));
                    }
                }
            }
        }
    }
    turns
}

/// The Messages form takes a system message only between a user turn and an answer.
fn may_stand<M: Borrow<Message>>(rules: &Rules, turns: &[Turn], rest: &[M]) -> bool {
    rules.origin.format != Format::Messages
        || (matches!(turns.last(), Some(Turn::User(_) | Turn::Results(_)))
            && rest.first().is_none_or(|next| next.borrow().role == Role::Assistant))
}

fn plain(part: &Part) -> Option<&str> {
    match part {
        Part::Text { text } if !text.trim().is_empty() => Some(text),
        _ => None,
    }
}

/// Two user turns in a row become one: strict chat templates refuse them.
fn add_user<'a>(turns: &mut Vec<Turn<'a>>, shown: Vec<Shown<'a>>) {
    if shown.is_empty() {
        return;
    }
    match turns.last_mut() {
        Some(Turn::User(before)) => before.extend(shown),
        _ => turns.push(Turn::User(shown)),
    }
}

fn picture<'a>(media_type: &'a str, data: &'a str, rules: &Rules) -> Shown<'a> {
    match rules.images {
        false => Shown::Text(NO_IMAGE),
        true if rules.left_out.contains(&pictures::place(data)) => Shown::Text(OLD_IMAGE),
        true => Shown::Image { media_type, data },
    }
}

fn show<'a>(parts: impl Iterator<Item = &'a Part>, rules: &Rules) -> Vec<Shown<'a>> {
    parts
        .filter_map(|part| match part {
            Part::Image { media_type, data } => Some(picture(media_type, data, rules)),
            _ => plain(part).map(Shown::Text),
        })
        .collect()
}

fn pieces<'a>(message: &'a Message, reasoning: bool, rules: &Rules, ids: &mut Ids) -> Vec<Piece<'a>> {
    let mut pieces: Vec<Piece> = Vec::new();
    let is_reasoning = |part: Option<&Part>| matches!(part, Some(Part::Reasoning { .. }));
    for (at, part) in message.parts.iter().enumerate() {
        match part {
            Part::Text { text } => {
                // A signature covers the blocks around it, so an empty one between two of them
                // stays where it was.
                let held = rules.origin.format == Format::Messages
                    && reasoning
                    && at > 0
                    && is_reasoning(message.parts.get(at - 1))
                    && is_reasoning(message.parts.get(at + 1));
                if held || !text.trim().is_empty() {
                    pieces.push(Piece::Text(text));
                }
            }
            // Without its opaque part the reasoning broke off. No provider wants it back.
            Part::Reasoning { text, opaque: Some(opaque) } if reasoning && rules.origin.owns(opaque) => {
                pieces.push(Piece::Reasoning { text, opaque });
            }
            Part::ToolCall(call) => pieces.push(Piece::Call {
                id: ids.assign(&call.id),
                original_id: &call.id,
                name: rules.names.send(if call.name.is_empty() { "unknown_tool" } else { &call.name }),
                arguments: arguments(&call.arguments),
            }),
            Part::Reasoning { .. } | Part::Image { .. } | Part::ToolResult(_) | Part::LateTools { .. } => {}
        }
    }
    pieces
}

/// The result of each call: the first one there is, before the model speaks again.
fn results<'a, M: Borrow<Message>>(pieces: &[Piece], after: &'a [M], rules: &Rules) -> Vec<Outcome<'a>> {
    let parts = || {
        let messages = after.iter().map(Borrow::borrow);
        messages.take_while(|message: &&Message| message.role != Role::Assistant).flat_map(|it| &it.parts)
    };
    let loaded = |id: &str| {
        parts().find_map(|part| match part {
            Part::LateTools { call_id, tools } if rules.late_tools && call_id == id => Some(tools.as_slice()),
            _ => None,
        })
    };
    let mut found: Vec<&ToolResult> = parts()
        .filter_map(|part| match part {
            Part::ToolResult(result) => Some(result),
            _ => None,
        })
        .collect();
    let calls = pieces.iter().filter_map(|piece| match piece {
        Piece::Call { id, original_id, name, .. } => Some((id, *original_id, name)),
        _ => None,
    });
    calls
        .map(|(id, original_id, name)| {
            // Taking it out keeps two calls with one id apart.
            let result =
                found.iter().position(|result| result.call_id == original_id).map(|at| found.remove(at));
            let (content, is_error) = match result {
                Some(result) => (outcome(result, rules), result.is_error),
                None => (vec![Shown::Text(NO_RESULT)], true),
            };
            let loaded = loaded(original_id).unwrap_or_default();
            Outcome { id: id.clone(), name: name.clone(), content, is_error, loaded }
        })
        .collect()
}

fn outcome<'a>(result: &'a ToolResult, rules: &Rules) -> Vec<Shown<'a>> {
    let shown: Vec<Shown> = result
        .content
        .iter()
        .filter_map(|content| match content {
            ToolContent::Text { text } if text.trim().is_empty() => None,
            ToolContent::Text { text } => Some(Shown::Text(text)),
            ToolContent::Image { media_type, data } => Some(picture(media_type, data, rules)),
        })
        .collect();
    if shown.is_empty() { vec![Shown::Text(NO_OUTPUT)] } else { shown }
}

/// What the model wrote, as long as it is a JSON object. Anything else would make a server
/// that reads the arguments refuse this and every later turn.
fn arguments(raw: &str) -> Cow<'_, str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Cow::Borrowed("{}");
    }
    let is_object =
        |json: &str| json.starts_with('{') && serde_json::from_str::<serde::de::IgnoredAny>(json).is_ok();
    // `IgnoredAny` accepts half an emoji; a server that reads the text doesn't.
    if is_object(trimmed) && !text::has_lone_surrogate(trimmed) {
        return Cow::Borrowed(trimmed);
    }
    let mended = text::without_lone_surrogates(trimmed);
    if is_object(&mended) {
        return Cow::Owned(mended);
    }
    if let Ok(inner) = serde_json::from_str::<String>(trimmed)
        && is_object(inner.trim())
    {
        return Cow::Owned(inner.trim().to_owned());
    }
    Cow::Owned(json!({"invalid_arguments": raw}).to_string())
}

/// Ids as the provider will accept them, the same for a call and its result.
struct Ids {
    format: Format,
    used: HashSet<String>,
    counts: HashMap<String, usize>,
}

impl Ids {
    fn new(format: Format) -> Self {
        Self { format, used: HashSet::new(), counts: HashMap::new() }
    }

    fn assign(&mut self, id: &str) -> String {
        let fits = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        // Chat servers take back whatever they made; `functions.Bash:0` changed to something
        // else confuses the model that made it.
        let mut clean = if self.format == Format::Chat || (id.chars().all(fits) && id.len() <= 64) {
            id.to_owned()
        } else {
            let kept: String = id.chars().map(|c| if fits(c) { c } else { '_' }).take(40).collect();
            format!("{kept}_{}", crate::names::short_hash(id))
        };
        if clean.is_empty() {
            clean = "call".to_owned();
        }
        if self.used.insert(clean.clone()) {
            return clean;
        }
        let count = self.counts.entry(clean.clone()).or_insert(1);
        loop {
            *count += 1;
            let next = format!("{clean}_{count}");
            if self.used.insert(next.clone()) {
                return next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::ToolCall;

    use super::*;

    fn origin(format: Format) -> Origin {
        Origin { endpoint: "blink".into(), account: Some("a1".into()), model: "m".into(), format }
    }

    fn call(id: &str, arguments: &str) -> Part {
        Part::ToolCall(ToolCall { id: id.into(), name: "Read".into(), arguments: arguments.into() })
    }

    fn assistant(parts: Vec<Part>) -> Message {
        Message { role: Role::Assistant, parts }
    }

    fn result(id: &str, text: &str) -> Message {
        Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::ok(id, text))] }
    }

    fn view(messages: &[Message], format: Format) -> Vec<Turn<'_>> {
        let origin = origin(format);
        let names = Names::default();
        let rules = Rules {
            origin: &origin,
            names: &names,
            images: true,
            system_midway: true,
            reasoning_from: 0,
            left_out: HashSet::new(),
            late_tools: false,
        };
        tidy(messages, &rules)
    }

    fn outcomes(turn: &Turn) -> Vec<(String, String)> {
        let Turn::Results(outcomes) = turn else { panic!("{turn:?}") };
        let text = |o: &Outcome| o.content.iter().map(|c| format!("{c:?}")).collect::<String>();
        outcomes.iter().map(|o| (o.id.clone(), text(o))).collect()
    }

    /// MODEL-126, MODEL-127, MODEL-128, MODEL-129, MODEL-130, MODEL-131, MODEL-136
    #[test]
    fn every_call_has_one_result_right_behind_it_in_order() {
        let messages = [
            Message::user("go"),
            result("nobody", "orphan"),
            assistant(vec![call("a", "{}"), call("b", "{}"), call("c", "{}")]),
            result("c", "third"),
            Message::user("wait"),
            result("a", "first"),
            result("a", "late"),
            Message::assistant("done"),
        ];
        let turns = view(&messages, Format::Chat);
        assert_eq!(turns[0], Turn::User(vec![Shown::Text("go")]));
        let results = outcomes(&turns[2]);
        assert_eq!(results.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert!(results[0].1.contains("first") && results[1].1.contains("interrupted"));
        assert!(results[2].1.contains("third"));
        assert_eq!(turns[3], Turn::User(vec![Shown::Text("wait")]));
        assert_eq!(turns.len(), 5);
    }

    /// MODEL-084, MODEL-085
    #[test]
    fn one_id_for_two_calls_keeps_the_pairs_apart() {
        let messages = [
            assistant(vec![call("x", "{}"), call("x", "{}")]),
            result("x", "one"),
            result("x", "two"),
            assistant(vec![call("x", "{}")]),
            result("x", "three"),
        ];
        let turns = view(&messages, Format::Responses);
        let (first, second) = (outcomes(&turns[1]), outcomes(&turns[3]));
        assert_eq!((first[0].0.as_str(), first[1].0.as_str(), second[0].0.as_str()), ("x", "x_2", "x_3"));
        assert!(first[0].1.contains("one") && first[1].1.contains("two") && second[0].1.contains("three"));
    }

    /// MODEL-086, MODEL-087
    #[test]
    fn ids_change_only_where_a_form_refuses_them() {
        assert_eq!(Ids::new(Format::Chat).assign("functions.Bash:0"), "functions.Bash:0");
        let mut ids = Ids::new(Format::Messages);
        let all: HashSet<String> =
            (0..1000).map(|n| ids.assign(&format!("functions.Bash:{n}/{}", "x".repeat(90)))).collect();
        assert_eq!(all.len(), 1000);
        assert!(
            all.iter().all(|id| id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        );
    }

    /// MODEL-004, MODEL-092, MODEL-093, MODEL-104
    #[test]
    fn arguments_are_always_an_object() {
        for (raw, sent) in [
            ("", "{}"),
            ("null", "{}"),
            (" {\"a\": 1} ", "{\"a\": 1}"),
            ("\"{\\\"a\\\":1}\"", "{\"a\":1}"),
            (r#"{"a":"\ud83d"}"#, "{\"a\":\"\u{FFFD}\"}"),
            (r#"{"a":"\ud83d\ude00 \\ud83d"}"#, r#"{"a":"\ud83d\ude00 \\ud83d"}"#),
        ] {
            assert_eq!(arguments(raw), sent, "{raw}");
        }
        for broken in ["{\"path\":\"a.rs\",\"content\":\"fn main() {", "[1]", "{\"a\":\"\\ud83d", "7"] {
            let sent: Value = serde_json::from_str(&arguments(broken)).unwrap();
            assert_eq!(sent, json!({"invalid_arguments": broken}));
        }
    }

    /// MODEL-132, MODEL-133, MODEL-135, MODEL-158, MODEL-239
    #[test]
    fn empty_messages_vanish_and_neighbours_join() {
        let image = Part::Image { media_type: "image/png".into(), data: "AA==".into() };
        let messages = [
            Message::user("one"),
            assistant(vec![]),
            Message::assistant(" \n"),
            Message { role: Role::User, parts: vec![Part::Text { text: String::new() }, image] },
            assistant(vec![call("a", "{}")]),
            Message { role: Role::Tool, parts: vec![Part::ToolResult(ToolResult::ok("a", ""))] },
        ];
        let turns = view(&messages, Format::Messages);
        let Turn::User(shown) = &turns[0] else { panic!() };
        assert_eq!(shown.len(), 2);
        assert!(matches!(shown[1], Shown::Image { .. }));
        assert!(outcomes(&turns[2])[0].1.contains("(no output)"));
        assert_eq!(turns.len(), 3);
    }

    /// MODEL-144, MODEL-146, MODEL-147, MODEL-220, MODEL-303
    #[test]
    fn reasoning_goes_only_to_where_it_came_from() {
        let reasoning = |opaque: Option<Value>| Part::Reasoning { text: "hm".into(), opaque };
        let count = |opaque: Option<Value>, format| {
            let messages = [assistant(vec![reasoning(opaque), Part::Text { text: "x".into() }])];
            let turns = view(&messages, format);
            let Turn::Assistant(pieces) = &turns[0] else { panic!() };
            pieces.len() - 1
        };
        let own = origin(Format::Responses);
        assert_eq!(count(Some(own.mark(json!({"item": {}}))), Format::Responses), 1);
        assert_eq!(count(None, Format::Responses), 0, "it broke off");
        assert_eq!(count(Some(own.mark(json!({}))), Format::Chat), 0, "another form");
        for other in [
            Origin { model: "n".into(), ..own.clone() },
            Origin { endpoint: "openai".into(), ..own.clone() },
            Origin { account: Some("a2".into()), ..own.clone() },
        ] {
            assert_eq!(count(Some(other.mark(json!({}))), Format::Responses), 0, "{other:?}");
        }
        let alone = [assistant(vec![reasoning(Some(own.mark(json!({}))))])];
        assert!(view(&alone, Format::Responses).is_empty());
    }

    /// MODEL-145
    #[test]
    fn an_empty_text_between_two_signed_blocks_stays() {
        let signed = || Part::Reasoning {
            text: "a \n".into(),
            opaque: Some(origin(Format::Messages).mark(json!({}))),
        };
        let empty = || Part::Text { text: String::new() };
        let messages = [assistant(vec![signed(), empty(), signed(), empty(), call("a", "{}")])];
        let turns = view(&messages, Format::Messages);
        let Turn::Assistant(pieces) = &turns[0] else { panic!() };
        assert_eq!(pieces.len(), 4);
        assert_eq!(pieces[1], Piece::Text(""));
        assert!(matches!(pieces[0], Piece::Reasoning { text: "a \n", .. }));
    }

    /// MODEL-222, MODEL-236
    #[test]
    fn a_model_that_cannot_see_gets_a_note() {
        let image = Part::Image { media_type: "image/png".into(), data: "AA==".into() };
        let messages = [Message { role: Role::User, parts: vec![image] }];
        let origin = origin(Format::Chat);
        let names = Names::default();
        let rules = Rules {
            origin: &origin,
            names: &names,
            images: false,
            system_midway: false,
            reasoning_from: 0,
            left_out: HashSet::new(),
            late_tools: false,
        };
        assert_eq!(tidy(&messages, &rules), [Turn::User(vec![Shown::Text(NO_IMAGE)])]);
    }

    /// MODEL-180, MODEL-211
    #[test]
    fn a_later_instruction_goes_where_the_form_allows_it() {
        let system = || Message::text(Role::System, "be brief");
        let between = [Message::user("a"), system(), Message::assistant("b")];
        assert_eq!(view(&between, Format::Messages)[1], Turn::System("be brief"));
        let misplaced = [Message::assistant("b"), system(), Message::user("a")];
        assert_eq!(
            view(&misplaced, Format::Messages)[1],
            Turn::User(vec![Shown::Text("be brief"), Shown::Text("a")])
        );
    }

    /// MODEL-210: what was sent once is sent the same way again.
    #[test]
    fn adding_to_the_history_only_adds_to_the_view() {
        let messages = [
            Message::user("go"),
            assistant(vec![call("x", "{}"), call("x", "")]),
            result("x", "1"),
            result("x", "2"),
            Message::assistant("so"),
            Message::user("more"),
            assistant(vec![call("x", "{")]),
            result("x", "3"),
        ];
        for format in [Format::Chat, Format::Responses, Format::Messages] {
            let whole = view(&messages, format);
            for end in [1, 4, 5, 6, 8] {
                let part = view(&messages[..end], format);
                assert_eq!(part, whole[..part.len()], "{format:?} {end}");
            }
        }
    }
}
