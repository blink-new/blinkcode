//! What fills the context window, for the person who asks.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use blinkcode_models::{
    estimate::{estimate_picture, estimate_tokens},
    estimate_tool,
};
use blinkcode_protocol::{
    EventBody, Message, Part, Role, ToolCall, ToolContent, ToolSpec,
    message::PROGRAM_MARKS,
    report::{ContextHint, ContextKind, ContextPart, ContextReport},
};

use crate::{agent::Agent, fit::fit_specs, host::AgentHost, lock, record::server_of};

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
/// A set-up that adds less than this to a request is not worth a word.
const WORTH_A_LINE: u64 = 1_000;
/// After so many calls it says something that none of them went to a server.
const SOME_WORK: usize = 5;

/// What is known of a part: its size, and how many there are of it.
#[derive(Default)]
struct Size {
    tokens: u64,
    count: u32,
}

#[derive(Default)]
struct Filling {
    parts: BTreeMap<(ContextKind, String), Size>,
    /// Every tool of a server once, whether the model has all of it or only its name.
    tools: BTreeSet<String>,
    /// The servers that were used, and whether that is all there ever was.
    used: BTreeSet<String>,
    was_summed_up: bool,
    calls: usize,
}

impl Filling {
    fn add(&mut self, kind: ContextKind, name: impl Into<String>, tokens: u64) {
        self.was_summed_up |= kind == ContextKind::Summary;
        self.parts.entry((kind, name.into())).or_default().tokens += tokens;
    }

    /// One more of something that can be there more than once.
    fn count(&mut self, kind: ContextKind, name: &str) {
        self.parts.entry((kind, name.to_owned())).or_default().count += 1;
    }

    /// The tool of a server, or the line with its name.
    fn add_tool_of(&mut self, server: &str, tool: &str, tokens: u64) {
        self.add(ContextKind::Server, server, tokens);
        let name = tool.split([' ', ':']).next().unwrap_or(tool);
        if self.tools.insert(name.to_owned()) {
            self.count(ContextKind::Server, server);
        }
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
            if *kind == ContextKind::Skills {
                (0..skills_in_list(&inside[..end])).for_each(|_| self.count(*kind, name));
            }
            text = &inside[end..];
        }
        self.add_rest(rest, text);
    }

    /// What goes with every request.
    fn add_fixed(&mut self, system: &str, tools: Vec<ToolSpec>) {
        self.add(ContextKind::Program, "", estimate_tokens(system));
        for spec in tools {
            let tokens = estimate_tool(&spec);
            match server_of(&spec.name) {
                Some(server) => self.add_tool_of(server, &spec.name, tokens),
                None => self.add(ContextKind::Tool, spec.name, tokens),
            }
        }
    }

    fn add_messages(&mut self, messages: &[Arc<Message>]) {
        let mut calls: HashMap<String, String> = HashMap::new();
        let mut made: HashSet<(String, String)> = HashSet::new();
        for message in messages {
            for part in &message.parts {
                match (part, message.role) {
                    (Part::Text { text }, Role::Assistant) => {
                        self.add(ContextKind::Answers, "", estimate_tokens(text));
                    }
                    (Part::Text { text }, _) => {
                        let is_ours = PROGRAM_MARKS.iter().any(|mark| text.starts_with(mark));
                        let rest = if is_ours { ContextKind::Facts } else { ContextKind::Prompts };
                        self.take_apart(text, rest);
                    }
                    (Part::Reasoning { text, .. }, _) => {
                        self.add(ContextKind::Thinking, "", estimate_tokens(text));
                    }
                    // The result beside it was counted with the same words.
                    (Part::LateTools { .. }, _) => {}
                    (Part::Image { data, .. }, _) => {
                        self.add(ContextKind::Pictures, "", estimate_picture(data));
                        self.count(ContextKind::Pictures, "");
                    }
                    (Part::ToolCall(call), _) => {
                        let name = about(call);
                        self.add(ContextKind::Result, name.clone(), estimate_tokens(&call.arguments));
                        self.calls += 1;
                        self.used.extend(server_of(&call.name).map(str::to_owned));
                        // Two parts of one file are two things, and the same part twice is one.
                        let is_again = !made.insert((call.name.clone(), call.arguments.clone()));
                        let part = (ContextKind::Result, name.clone());
                        if is_again || self.parts.get(&part).is_none_or(|size| size.count == 0) {
                            self.count(ContextKind::Result, &name);
                        }
                        calls.insert(call.id.clone(), name);
                    }
                    (Part::ToolResult(result), _) => {
                        let name = calls.get(&result.call_id).cloned().unwrap_or_default();
                        for content in &result.content {
                            match content {
                                ToolContent::Text { text } => {
                                    self.add(ContextKind::Result, name.clone(), estimate_tokens(text));
                                }
                                ToolContent::Image { data, .. } => {
                                    self.add(ContextKind::Pictures, "", estimate_picture(data));
                                    self.count(ContextKind::Pictures, "");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Of many tools the model gets only the names, each in a line. They are there because of their server.
    fn add_rest(&mut self, kind: ContextKind, text: &str) {
        let mut others = text.to_owned();
        if kind == ContextKind::Facts && text.contains("\nmcp__") {
            let (names, rest): (Vec<&str>, Vec<&str>) =
                text.lines().partition(|line| server_of(line).is_some());
            for name in names {
                self.add_tool_of(server_of(name).unwrap_or_default(), name, estimate_tokens(name));
            }
            others = rest.join("\n");
        }
        self.add(kind, "", estimate_tokens(&others));
    }

    fn sum(&self) -> u64 {
        self.parts.values().map(|size| size.tokens).sum()
    }

    /// Makes the sum of the parts the count we know, the largest first.
    fn adding_up_to(self, used: u64) -> Vec<ContextPart> {
        // At the beginning nothing was used, and what was called before a summary nobody can see any more.
        let is_unused = |kind: ContextKind, name: &String| {
            let is_known = self.calls >= SOME_WORK && !self.was_summed_up;
            kind == ContextKind::Server && is_known && !self.used.contains(name)
        };
        let mut parts: Vec<ContextPart> = self
            .parts
            .iter()
            .filter(|(_, size)| size.tokens > 0)
            .map(|((kind, name), size)| ContextPart {
                kind: *kind,
                name: name.clone(),
                tokens: size.tokens,
                count: size.count,
                is_unused: is_unused(*kind, name),
            })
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

/// How many skills the list names. Those whose description has no room stand in one line.
fn skills_in_list(list: &str) -> usize {
    let in_line = |line: &str| match line.strip_prefix("Only by name: ") {
        Some(names) => names.split(", ").count(),
        None => usize::from(line.starts_with("- ")),
    };
    list.lines().map(in_line).sum()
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
        // Asked before their tools are counted: one that starts meanwhile then stands here, and the page asks again.
        // The other way round it would stand nowhere.
        let starting = self.host.starting_servers();
        let (late, texts) = self.still_to_come();
        let mut tools = self.host.tools.specs();
        let new = late.into_iter().filter(|tool| !tools.iter().any(|known| known.name == tool.name));
        tools.extend(new.collect::<Vec<_>>());
        let mut filling = Filling::default();
        filling.add_fixed(&self.system, fit_specs(tools, self.info().context_window));
        let opening = self.opening.as_ref().filter(|_| self.opening_due);
        opening.into_iter().chain(&texts).for_each(|text| filling.take_apart(text, ContextKind::Facts));
        filling.add_messages(&self.history.messages());
        // Before the first request nothing was counted, and what goes before the first prompt isn't there yet.
        let was_sent = self.fixed_tokens > 0 && !self.opening_due;
        let used = if was_sent { self.context_tokens() } else { filling.sum() };
        self.host.tell_filling(&self.using.model, filling, (used, self.history.was_counted()), starting);
    }
}

/// The conversation as it was sent last. In the middle of a step nobody but the agent can look at it.
pub(crate) struct Sent {
    pub messages: Vec<Arc<Message>>,
    pub used: u64,
    pub was_counted: bool,
}

impl AgentHost {
    /// What fills the request that is being answered. False when that was told before, or when there is none.
    pub fn show_what_was_sent(&self) -> bool {
        let Some(Sent { messages, used, was_counted }) = lock(&self.sent).take() else { return false };
        let starting = self.starting_servers();
        let mut filling = Filling::default();
        let model = {
            let request = lock(&self.last_request);
            let Some(request) = &*request else { return false };
            filling.add_fixed(&request.system, request.tools.clone());
            request.model.clone()
        };
        filling.add_messages(&messages);
        self.tell_filling(&model, filling, (used, was_counted), starting);
        true
    }

    fn starting_servers(&self) -> Vec<String> {
        let servers = self.shared.parts.servers.as_ref();
        servers.map(|servers| servers.starting()).unwrap_or_default()
    }

    fn tell_filling(
        &self,
        model: &str,
        filling: Filling,
        (used, was_counted): (u64, bool),
        starting: Vec<String>,
    ) {
        let info = self.shared.parts.catalog.info(model);
        let compaction = &self.shared.compaction;
        let mut report = ContextReport {
            model: model.to_owned(),
            window: info.context_window,
            summary_at: compaction.auto.then(|| compaction.limit(&info)),
            used,
            is_estimate: !was_counted,
            parts: filling.adding_up_to(used),
            starting,
            advice: Vec::new(),
        };
        report.advice = advice(&report);
        self.emit(EventBody::Context { report });
    }
}

/// For a script and for plain lines. The page says the same with its keys, and has a number for each kind.
fn advice(report: &ContextReport) -> Vec<String> {
    let own = report.parts.iter().filter(|part| OWN.contains(&part.kind)).map(|part| part.tokens).sum();
    let set_up =
        (own >= WORTH_A_LINE).then(|| format!("Your setup adds about {} tokens to each request", short(own)));
    let (summary, others): (Vec<_>, Vec<_>) =
        report.hints().into_iter().partition(|hint| matches!(hint, ContextHint::Summary(_)));
    summary.into_iter().map(in_words).chain(set_up).chain(others.into_iter().map(in_words)).collect()
}

fn in_words(hint: ContextHint<'_>) -> String {
    match hint {
        ContextHint::Summary(room) => {
            format!("`/compact` makes about {} tokens of room and keeps a summary.", short(room))
        }
        ContextHint::Unused(ContextPart { name, tokens, .. }) => format!(
            "The MCP server {name} takes {} tokens and wasn't used. Switch it off: `/mcp`",
            short(*tokens)
        ),
        ContextHint::Again(ContextPart { name, tokens, count, .. }) => {
            let file = name.split_once(' ').map_or(&**name, |(_, file)| file);
            format!("{file} was read {count} times and takes {} tokens.", short(*tokens))
        }
        ContextHint::Long(ContextPart { name, .. }) => format!(
            "Keep in {name} what is always needed. The rest can be a skill, which is read when it is used."
        ),
    }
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
            filling.parts.keys().map(|(kind, name)| (*kind, name.as_str())).collect();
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
        assert_eq!(filling.parts.len(), 1);
    }

    fn call(id: &str, name: &str, arguments: &str) -> Arc<Message> {
        let call = ToolCall { id: id.into(), name: name.into(), arguments: arguments.into() };
        Arc::new(Message { role: Role::Assistant, parts: vec![Part::ToolCall(call)] })
    }

    #[test]
    fn skills_are_counted_with_and_without_their_description() {
        let list = "<skills>\nLoad one with Skill:\n- release: How we publish.\n- test\nOnly by name: a, b, c\n</skills>";
        let mut filling = Filling::default();
        filling.take_apart(list, ContextKind::Facts);
        let parts = filling.adding_up_to(100);
        assert_eq!((parts[0].kind, parts[0].count), (ContextKind::Skills, 5));
    }

    /// Another part of a file is another thing. The same part again is the same thing twice.
    #[test]
    fn what_was_read_again_is_counted() {
        let mut filling = Filling::default();
        filling.add_messages(&[
            call("1", "Read", r#"{"file_path": "/p/a.rs"}"#),
            call("2", "Read", r#"{"file_path": "/p/a.rs"}"#),
            call("3", "Read", r#"{"file_path": "/p/b.rs", "offset": 1}"#),
            call("4", "Read", r#"{"file_path": "/p/b.rs", "offset": 900}"#),
        ]);
        let parts = filling.adding_up_to(1_000);
        let count = |name: &str| parts.iter().find(|part| part.name == name).map(|part| part.count);
        assert_eq!((count("Read /p/a.rs"), count("Read /p/b.rs")), (Some(2), Some(1)));
    }

    /// A tool of which the model has the name and then all of it is one tool. Whether a server was used nobody knows any
    /// more after a summary.
    #[test]
    fn a_server_has_its_tools_and_says_when_nobody_used_it() {
        let tool = |name: &str| ToolSpec {
            name: name.into(),
            description: "Does it.".into(),
            input_schema: serde_json::json!({"type": "object"}),
        };
        let parts = |summary: &str, calls: usize| {
            let mut filling = Filling::default();
            filling.add_fixed("", vec![tool("mcp__web__open"), tool("mcp__tides__low")]);
            let names = "More tools:\nmcp__web__open: opens a page\nmcp__web__close: closes it\n";
            filling.take_apart(&format!("{summary}{names}"), ContextKind::Facts);
            filling.add_messages(&vec![call("1", "mcp__tides__low", "{}"); calls]);
            let parts = filling.adding_up_to(10_000).into_iter();
            let servers = parts.filter(|part| part.kind == ContextKind::Server);
            let mut servers: Vec<_> = servers.map(|part| (part.name, part.count, part.is_unused)).collect();
            servers.sort();
            servers
        };
        assert_eq!(parts("", SOME_WORK), [("tides".into(), 1, false), ("web".into(), 2, true)]);
        assert_eq!(parts("", 1), [("tides".into(), 1, false), ("web".into(), 2, false)]);
        let summary = "<earlier-work>\nThe web was used.\n</earlier-work>\n";
        assert_eq!(parts(summary, SOME_WORK), [("tides".into(), 1, false), ("web".into(), 2, false)]);
    }
}
