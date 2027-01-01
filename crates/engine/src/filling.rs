//! What fills the context window, for the person who asks.

use std::collections::{BTreeMap, HashMap};

use blinkcode_models::{
    estimate::{estimate_picture, estimate_tokens},
    estimate_tool,
};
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
/// What a summary takes the place of. The person's own words, their files and skills in use stay.
const SUMMED_UP: [ContextKind; 5] = [
    ContextKind::Result,
    ContextKind::Answers,
    ContextKind::Thinking,
    ContextKind::Attachment,
    ContextKind::Pictures,
];
/// A set-up that adds less than this to a request is not worth a word.
const WORTH_A_LINE: u64 = 1_000;
/// A part below this share of the window is not worth advice.
const LARGE_PERCENT: u64 = 3;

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
            self.add_rest(rest, &text[..at]);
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
        self.add_rest(rest, text);
    }

    /// Of many tools the model gets only the names, each in a line. They are there because of their server.
    fn add_rest(&mut self, kind: ContextKind, text: &str) {
        let mut others = text.to_owned();
        if kind == ContextKind::Facts && text.contains("\nmcp__") {
            let (names, rest): (Vec<&str>, Vec<&str>) =
                text.lines().partition(|line| server_of(line).is_some());
            for name in names {
                self.add(ContextKind::Server, server_of(name).unwrap_or_default(), estimate_tokens(name));
            }
            others = rest.join("\n");
        }
        self.add(kind, "", estimate_tokens(&others));
    }

    fn sum(&self) -> u64 {
        self.0.values().sum()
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
    let given = ["file_path", "notebook_path", "pattern", "path", "command", "url", "query", "description"]
        .iter()
        .find_map(|key| input[*key].as_str());
    let given: String =
        given.unwrap_or_default().lines().next().unwrap_or_default().chars().take(100).collect();
    format!("{} {given}", call.name).trim_end().to_owned()
}

impl Agent {
    pub fn show_filling(&mut self) {
        let info = self.info();
        // Asked before their tools are counted: one that starts meanwhile then stands here, and the page asks again.
        // The other way round it would stand nowhere.
        let servers = self.host.shared.parts.servers.as_ref();
        let starting = servers.map(|servers| servers.starting()).unwrap_or_default();
        let (tools, texts) = self.still_to_come();
        let filling = self.filling(tools, &texts);
        // Before the first request nothing was counted, and what goes before the first prompt isn't there yet.
        let was_sent = self.fixed_tokens > 0 && !self.opening_due;
        let used = if was_sent { self.context_tokens() } else { filling.sum() };
        let parts = filling.adding_up_to(used);
        let advice = advice(&parts, info.context_window);
        let report = ContextReport {
            model: self.using.model.clone(),
            window: info.context_window,
            summary_at: self.compaction.auto.then(|| self.compaction.limit(&info)),
            used,
            is_estimate: !self.history.was_counted(),
            parts,
            starting,
            advice,
        };
        self.host.emit(EventBody::Context { report });
    }

    /// With the tools and texts that are still to come.
    fn filling(&self, tools: Vec<ToolSpec>, texts: &[String]) -> Filling {
        let mut filling = Filling::default();
        filling.add(ContextKind::Program, "", estimate_tokens(&self.system));
        let mut all = self.host.tools.specs();
        let new = tools.into_iter().filter(|tool| !all.iter().any(|known| known.name == tool.name));
        all.extend(new.collect::<Vec<_>>());
        for spec in fit_specs(all, self.info().context_window) {
            let tokens = estimate_tool(&spec);
            match server_of(&spec.name) {
                Some(server) => filling.add(ContextKind::Server, server, tokens),
                None => filling.add(ContextKind::Tool, spec.name, tokens),
            }
        }
        if let Some(opening) = self.opening.as_ref().filter(|_| self.opening_due) {
            filling.take_apart(opening, ContextKind::Facts);
        }
        texts.iter().for_each(|text| filling.take_apart(text, ContextKind::Facts));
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

/// What the person can do about it, the most useful first. The parts stand beside it with their sizes, so
/// nothing is told twice.
fn advice(parts: &[ContextPart], window: u64) -> Vec<String> {
    let large = window * LARGE_PERCENT / 100;
    let of = |kinds: &[ContextKind]| -> u64 {
        parts.iter().filter(|part| kinds.contains(&part.kind)).map(|part| part.tokens).sum()
    };
    let mut advice = Vec::new();
    // The summary itself takes a little of it.
    let room = of(&SUMMED_UP) * 9 / 10;
    if room >= large * 5 {
        advice.push(format!("`/compact` makes about {} tokens of room and keeps a summary.", short(room)));
    }
    let own = of(&OWN);
    if own >= WORTH_A_LINE {
        advice.push(format!("Your setup adds about {} tokens to each request", short(own)));
    }
    let of_part = |part: &ContextPart| {
        let ContextPart { name, tokens, .. } = part;
        match part.kind {
            ContextKind::Server => {
                Some(format!("Switch off the MCP server {name} while you don't need it: `/mcp`"))
            }
            ContextKind::Instructions => Some(format!(
                "Keep in {name} what is always needed. The rest can be a skill, which is read when it is used."
            )),
            ContextKind::Attachment | ContextKind::Skill => {
                Some(format!("{name} takes {} tokens and stays until the next summary.", short(*tokens)))
            }
            _ => None,
        }
    };
    advice.extend(parts.iter().filter(|part| part.tokens >= large).filter_map(of_part));
    advice
}

/// `950`, `9.1k`, `38k`.
fn short(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..10_000 => format!("{:.1}k", tokens as f64 / 1e3).replace(".0k", "k"),
        _ => format!("{}k", (tokens + 500) / 1_000),
    }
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
