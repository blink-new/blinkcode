//! What fills the context window, for the person who asks.

use std::collections::{BTreeMap, HashMap};

use blinkcode_models::estimate::{estimate_picture, estimate_tokens};
use blinkcode_protocol::{
    EventBody, Part, Role, ToolCall, ToolContent, ToolSpec,
    message::PROGRAM_MARKS,
    report::{ContextKind, ContextPart, ContextReport},
};

use crate::{agent::Agent, fit::fit_specs, record::server_of};

/// Our own marks around texts of a kind, and where the name of the text stands.
const MARKS: [(&str, &str, ContextKind); 7] = [
    ("<instructions file=\"", "</instructions>", ContextKind::Instructions),
    ("<skill name=\"", "</skill>", ContextKind::Skill),
    ("<skills>", "</skills>", ContextKind::Skills),
    ("<notes>", "</notes>", ContextKind::Notes),
    ("<attached ", "</attached>", ContextKind::Attachment),
    ("<earlier-work>", "</earlier-work>", ContextKind::Summary),
    ("<own-command>", "</own-command>", ContextKind::Result),
];
/// What comes from the person's own files and servers.
const OWN: [ContextKind; 4] =
    [ContextKind::Instructions, ContextKind::Server, ContextKind::Skills, ContextKind::Notes];
/// How many of its parts the line names.
const NAMED: usize = 4;
/// A set-up that adds less than this to a request is not worth a word.
const WORTH_A_LINE: u64 = 1_000;
/// A part below this share of the window is not worth advice.
const LARGE_PERCENT: u64 = 3;

pub(crate) fn estimate_spec(spec: &ToolSpec) -> u64 {
    estimate_tokens(&spec.name)
        + estimate_tokens(&spec.description)
        + estimate_tokens(&spec.input_schema.to_string())
}

#[derive(Default)]
struct Filling(BTreeMap<(ContextKind, String), u64>);

impl Filling {
    fn add(&mut self, kind: ContextKind, name: impl Into<String>, tokens: u64) {
        *self.0.entry((kind, name.into())).or_default() += tokens;
    }

    /// Takes a text of ours apart. What stands between the marks is of kind `rest`.
    fn take_apart(&mut self, mut text: &str, rest: ContextKind) {
        loop {
            let next =
                MARKS.iter().filter_map(|mark| Some((text.find(mark.0)?, mark))).min_by_key(|(at, _)| *at);
            let Some((at, (open, close, kind))) = next else { break };
            let inside = &text[at..];
            let Some(end) = inside.find(close).map(|end| end + close.len()) else { break };
            self.add(rest, "", estimate_tokens(&text[..at]));
            let head = inside[open.len()..].lines().next().unwrap_or_default();
            let command = || inside.lines().find_map(|line| line.strip_prefix("$ ")).unwrap_or_default();
            let name = match kind {
                ContextKind::Result => command(),
                ContextKind::Attachment => head.split('"').nth(1).unwrap_or_default(),
                ContextKind::Summary | ContextKind::Skills | ContextKind::Notes => "",
                _ => head.split('"').next().unwrap_or_default(),
            };
            self.add(*kind, name, estimate_tokens(&inside[..end]));
            text = &inside[end..];
        }
        self.add(rest, "", estimate_tokens(text));
    }

    /// Makes the sum of the parts the count we know, the largest first.
    fn adding_up_to(self, used: u64) -> Vec<ContextPart> {
        let mut parts: Vec<ContextPart> = self
            .0
            .into_iter()
            .filter(|(_, tokens)| *tokens > 0)
            .map(|((kind, name), tokens)| ContextPart { kind, name, tokens })
            .collect();
        let sum: u64 = parts.iter().map(|part| part.tokens).sum();
        for part in &mut parts {
            part.tokens = (part.tokens as f64 * used as f64 / sum.max(1) as f64) as u64;
        }
        parts.sort_by_key(|part| std::cmp::Reverse(part.tokens));
        let rounded: u64 = parts.iter().map(|part| part.tokens).sum();
        if let Some(largest) = parts.first_mut() {
            largest.tokens += used - rounded;
        }
        parts
    }
}

/// What a call was about: the tool, and the file or words it was given.
pub(crate) fn about(call: &ToolCall) -> String {
    let input = crate::parse_arguments(&call.arguments).unwrap_or_default();
    let given = ["file_path", "notebook_path", "path", "command", "pattern", "url", "query", "description"]
        .iter()
        .find_map(|key| input[*key].as_str());
    let given: String =
        given.unwrap_or_default().lines().next().unwrap_or_default().chars().take(100).collect();
    format!("{} {given}", call.name).trim_end().to_owned()
}

impl Agent {
    pub fn show_filling(&self) {
        let info = self.info();
        let used = self.context_tokens();
        let parts = self.filling().adding_up_to(used);
        let advice = advice(&parts, info.context_window);
        let report = ContextReport {
            model: self.using.model.clone(),
            window: info.context_window,
            summary_at: self.compaction.auto.then(|| self.compaction.limit(&info)),
            used,
            parts,
            advice,
        };
        self.host.emit(EventBody::Context { report });
    }

    /// Tells what the person's own set-up adds to every request, when it is worth a line.
    pub async fn tell_setup(&self) {
        let mut filling = self.filling();
        // Tools that have no room come as a list of names.
        let names = self.notes.iter().flat_map(|note| note.split([',', ' ', '\n']));
        for name in names {
            if let Some(server) = server_of(name) {
                filling.add(ContextKind::Server, server, estimate_tokens(name));
            }
        }
        let mut parts: Vec<(ContextKind, String, u64)> =
            filling.0.into_iter().map(|((kind, name), tokens)| (kind, name, tokens)).collect();
        parts.retain(|(kind, ..)| OWN.contains(kind));
        parts.sort_by_key(|part| std::cmp::Reverse(part.2));
        let tokens = parts.iter().map(|part| part.2).sum();
        if tokens < WORTH_A_LINE {
            return;
        }
        let around = std::sync::Arc::clone(&self.host.shared.parts.surroundings);
        if tokio::task::spawn_blocking(move || around.tells_setup(tokens)).await.unwrap_or_default() {
            self.host.emit(EventBody::Notice { text: setup_line(tokens, &parts) });
        }
    }

    fn filling(&self) -> Filling {
        let mut filling = Filling::default();
        filling.add(ContextKind::Program, "", estimate_tokens(&self.system));
        for spec in fit_specs(self.host.tools.specs(), self.info().context_window) {
            let tokens = estimate_spec(&spec);
            match server_of(&spec.name) {
                Some(server) => filling.add(ContextKind::Server, server, tokens),
                None => filling.add(ContextKind::Tool, spec.name, tokens),
            }
        }
        if let Some(opening) = self.opening.as_ref().filter(|_| self.history.is_empty()) {
            filling.take_apart(opening, ContextKind::Facts);
        }
        let mut calls: HashMap<String, String> = HashMap::new();
        for message in self.history.messages() {
            for part in &message.parts {
                match (part, message.role) {
                    (Part::Text { text }, Role::Assistant) => {
                        filling.add(ContextKind::Answers, "", estimate_tokens(text));
                    }
                    (Part::Text { text }, _) => {
                        let is_ours = PROGRAM_MARKS.iter().any(|mark| text.starts_with(mark));
                        let rest = if is_ours { ContextKind::Facts } else { ContextKind::Prompts };
                        filling.take_apart(text, rest);
                    }
                    (Part::Reasoning { text, .. }, _) => {
                        filling.add(ContextKind::Thinking, "", estimate_tokens(text));
                    }
                    // The result beside it was counted with the same words.
                    (Part::LateTools { .. }, _) => {}
                    (Part::Image { data, .. }, _) => {
                        filling.add(ContextKind::Pictures, "", estimate_picture(data));
                    }
                    (Part::ToolCall(call), _) => {
                        let name = about(call);
                        filling.add(ContextKind::Result, name.clone(), estimate_tokens(&call.arguments));
                        calls.insert(call.id.clone(), name);
                    }
                    (Part::ToolResult(result), _) => {
                        let name = calls.get(&result.call_id).cloned().unwrap_or_default();
                        for content in &result.content {
                            match content {
                                ToolContent::Text { text } => {
                                    filling.add(ContextKind::Result, name.clone(), estimate_tokens(text));
                                }
                                ToolContent::Image { data, .. } => {
                                    filling.add(ContextKind::Pictures, "", estimate_picture(data));
                                }
                            }
                        }
                    }
                }
            }
        }
        filling
    }
}

fn setup_line(tokens: u64, parts: &[(ContextKind, String, u64)]) -> String {
    let shown = parts.iter().take(NAMED).map(|(kind, name, tokens)| match kind {
        ContextKind::Server => format!("the MCP server {name} {tokens}"),
        ContextKind::Skills => format!("the list of skills {tokens}"),
        ContextKind::Notes => format!("notes {tokens}"),
        _ => format!("{name} {tokens}"),
    });
    let mut shown = shown.collect::<Vec<_>>().join(", ");
    if parts.len() > NAMED {
        shown.push_str(&format!(", and {} smaller parts", parts.len() - NAMED));
    }
    format!("Your own set-up adds about {tokens} tokens to every request: {shown}. /context shows all of it.")
}

/// What the person can do about the largest parts.
fn advice(parts: &[ContextPart], window: u64) -> Vec<String> {
    let large = window * LARGE_PERCENT / 100;
    let mut advice: Vec<String> = parts
        .iter()
        .filter(|part| part.tokens >= large)
        .filter_map(|part| {
            let ContextPart { name, tokens, .. } = part;
            match part.kind {
                ContextKind::Server => Some(format!(
                    "The tools of the MCP server {name} take {tokens} tokens in every request. Switch it off while \
                     you don't need it."
                )),
                ContextKind::Instructions => Some(format!(
                    "{name} takes {tokens} tokens in every request. Keep in it what is always needed, and move the \
                     rest into a skill."
                )),
                ContextKind::Attachment | ContextKind::Skill => {
                    Some(format!("{name} takes {tokens} tokens and stays until the next summary."))
                }
                _ => None,
            }
        })
        .collect();
    let of_kind = |kind| parts.iter().filter(|part| part.kind == kind).map(|part| part.tokens).sum::<u64>();
    let results = of_kind(ContextKind::Result);
    if results >= large * 5 {
        let largest = parts.iter().find(|part| part.kind == ContextKind::Result);
        let which = largest.map(|part| format!(", most of all {}", part.name)).unwrap_or_default();
        advice.insert(
            0,
            format!("Results of tools take {results} tokens{which}. `/compact` replaces them by a summary."),
        );
    }
    advice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_of_ours_is_taken_apart_by_its_marks() {
        let mut filling = Filling::default();
        let text = "<environment>\nDate: today\n</environment>\n\n<instructions file=\"/p/AGENTS.md\" from=\"project\">\nAlways test what you change.\n</instructions>\n\n<skills>\nLoad one with Skill:\n- release\n</skills>\n<attached file=\"a.rs\" lines=\"1-2\">\nfn a() {}\n</attached>";
        filling.take_apart(text, ContextKind::Facts);
        let names: Vec<(ContextKind, &str)> =
            filling.0.keys().map(|(kind, name)| (*kind, name.as_str())).collect();
        assert_eq!(
            names,
            [
                (ContextKind::Instructions, "/p/AGENTS.md"),
                (ContextKind::Skills, ""),
                (ContextKind::Facts, ""),
                (ContextKind::Attachment, "a.rs"),
            ]
        );
        let parts = filling.adding_up_to(1_000);
        assert_eq!(parts.iter().map(|part| part.tokens).sum::<u64>(), 1_000);
        assert!(parts.is_sorted_by_key(|part| std::cmp::Reverse(part.tokens)));
    }

    #[test]
    fn a_mark_without_an_end_loses_nothing() {
        let mut filling = Filling::default();
        filling.take_apart("before <skill name=\"x\"> and no end", ContextKind::Prompts);
        assert_eq!(filling.0.len(), 1);
    }
}
