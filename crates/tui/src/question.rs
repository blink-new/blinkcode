//! The most dangerous part of the screen: a yes here runs something.
//!
//! - A question is answered only by a key pressed after it was fully drawn and the keyboard
//!   was quiet for a moment, so typing never answers it.
//! - The next question waits its turn and says that it waits.
//! - All of what will run can be read, and its last lines are always in view.

use std::collections::VecDeque;

use blinkcode_protocol::{Access, Decision, ToolCall, access::RuleScope};
use serde_json::Value;

use crate::{
    choices,
    code::{self, Language, Open},
    diff::{Change, Diff, Hunk},
    style::{ACCENT, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::VERBS,
};

/// How long the keyboard must be quiet before a key counts as an answer.
pub const QUIET_MS: u64 = 500;
/// The end of a long command is always shown: that's where a second command hides.
const TAIL: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Permission {
    pub request_id: String,
    /// The agent that asks, when it isn't the main one.
    pub agent: Option<String>,
    pub call: ToolCall,
    pub access: Access,
    pub reason: String,
    pub rule: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Yes,
    /// Shows what would be allowed from now on, and asks once more.
    Always,
    No,
}

#[derive(Debug, Default)]
pub struct Questions {
    waiting: VecDeque<Permission>,
    selected: usize,
    /// Always was chosen, and its scope is on screen.
    confirming: bool,
    /// Rows scrolled in the middle of a long command.
    scroll: usize,
    /// When the question was first drawn in full, or the last key was pressed.
    quiet_since: Option<u64>,
}

impl Questions {
    pub fn current(&self) -> Option<&Permission> {
        self.waiting.front()
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn ask(&mut self, question: Permission) {
        self.waiting.push_back(question);
    }

    /// Answered somewhere else, or no longer needed.
    pub fn withdraw(&mut self, request_id: &str) {
        let was_current = self.current().is_some_and(|current| current.request_id == request_id);
        self.waiting.retain(|question| question.request_id != request_id);
        if was_current {
            self.reset();
        }
    }

    fn reset(&mut self) {
        (self.selected, self.confirming, self.scroll, self.quiet_since) = (0, false, 0, None);
    }

    /// The whole question is on the terminal now.
    pub fn drawn(&mut self, now: u64) {
        if !self.is_empty() && self.quiet_since.is_none() {
            self.quiet_since = Some(now);
        }
    }

    /// Mark choice `index`, if there is one.
    pub fn mark(&mut self, index: usize) -> bool {
        let count = if self.confirming { 2 } else { self.choices().len() };
        if index < count {
            self.selected = index;
        }
        index < count
    }

    /// Any key: the person may still be typing.
    pub fn key_pressed(&mut self, now: u64) {
        if let Some(since) = &mut self.quiet_since {
            *since = now;
        }
    }

    /// Will a key count as an answer?
    pub fn is_armed(&self, now: u64) -> bool {
        self.quiet_since.is_some_and(|since| now.saturating_sub(since) >= QUIET_MS)
    }

    pub fn choices(&self) -> Vec<Choice> {
        match self.current() {
            Some(question) if question.rule.is_some() => vec![Choice::Yes, Choice::Always, Choice::No],
            Some(_) => vec![Choice::Yes, Choice::No],
            None => Vec::new(),
        }
    }

    pub fn select(&mut self, by: isize) {
        let count = if self.confirming { 2 } else { self.choices().len() };
        self.selected = self.selected.saturating_add_signed(by).min(count.saturating_sub(1));
    }

    pub fn scroll(&mut self, by: isize) {
        self.scroll = self.scroll.saturating_add_signed(by);
    }

    /// Take the marked choice. `None` when it opened a second step instead of answering.
    pub fn choose(&mut self) -> Option<(String, Decision)> {
        let decision = if self.confirming {
            if self.selected == 1 {
                (self.confirming, self.selected) = (false, 1);
                return None;
            }
            let rule = self.current()?.rule.clone()?;
            Decision::AllowAlways { rule, scope: RuleScope::ProjectLocal }
        } else {
            match self.choices().get(self.selected)? {
                Choice::Yes => Decision::Allow,
                Choice::Always => {
                    (self.confirming, self.selected) = (true, 1);
                    return None;
                }
                Choice::No => Decision::Deny { feedback: None },
            }
        };
        self.answer(decision)
    }

    /// Esc: one step back, and from the question itself a no.
    pub fn step_back(&mut self) -> Option<(String, Decision)> {
        if self.confirming {
            (self.confirming, self.selected) = (false, 1);
            return None;
        }
        self.answer(Decision::Deny { feedback: None })
    }

    pub fn answer(&mut self, decision: Decision) -> Option<(String, Decision)> {
        let question = self.waiting.pop_front()?;
        self.reset();
        Some((question.request_id, decision))
    }

    /// The question, at most `height` rows. Marks in the margin are returned with their row.
    pub fn rows(&self, width: usize, height: usize, now: u64) -> Panel {
        let Some(question) = self.current() else { return Panel::default() };
        let armed = self.is_armed(now);
        let mut head = vec![question.title(width, self.len() - 1)];
        let mut facts = Vec::new();
        question.facts(width, &mut facts);
        let choices = self.choice_rows(question, width, armed);
        let mut subject = Vec::new();
        question.subject(width, &mut subject);

        // The choices and the title always fit; then the command, then the reasons.
        let spare = height.saturating_sub(head.len() + choices.len() + 3);
        // A command that fits is shown whole, before any reason; one that doesn't leaves two rows.
        let left = spare.saturating_sub(subject.len() + 1);
        let facts_room = if subject.len() < spare { left } else { 2.min(spare.saturating_sub(TAIL + 3)) };
        facts.truncate(facts_room);
        let gap = usize::from(!facts.is_empty());
        let subject = fold(subject, spare.saturating_sub(facts.len() + gap).max(1), self.scroll, width);

        head.push(Line::default());
        head.extend(subject);
        head.push(Line::default());
        head.extend(facts);
        if gap > 0 {
            head.push(Line::default());
        }
        let first_choice = head.len();
        head.extend(choices);
        let mark = armed.then_some(first_choice + self.selected);
        Panel { rows: head, mark }
    }

    fn choice_rows(&self, question: &Permission, width: usize, armed: bool) -> Vec<Line> {
        let rule = text::exact(question.rule.as_deref().unwrap_or("")).into_owned();
        let labels: Vec<choices::Choice> = if self.confirming {
            vec![
                choices::Choice::new(format!("Yes, always allow {rule} in this project"), ""),
                choices::Choice::new("Back", "esc"),
            ]
        } else {
            let label = |choice: &Choice| match choice {
                Choice::Yes => choices::Choice::new("Yes, this once", ""),
                Choice::Always => {
                    choices::Choice::new(format!("Yes, and don't ask again for {}", in_words(&rule)), "")
                }
                Choice::No => choices::Choice::new("No", "esc"),
            };
            self.choices().iter().map(label).collect()
        };
        choices::rows(&labels, self.selected, armed, width)
    }
}

/// A rule as a person would say it. What isn't known is shown as it is.
fn in_words(rule: &str) -> String {
    let inside = |name: &str| rule.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')');
    if let Some(prefix) = inside("Bash").and_then(|rule| rule.strip_suffix(":*")) {
        return format!("commands that start with {prefix}");
    }
    if let Some(domain) = inside("WebFetch").and_then(|rule| rule.strip_prefix("domain:")) {
        return format!("pages on {domain}");
    }
    if let Some(paths) = inside("Edit") {
        return format!("changes to {paths}");
    }
    if let Some(paths) = inside("Read") {
        return format!("reading {paths}");
    }
    rule.to_owned()
}

#[derive(Debug, Default)]
pub struct Panel {
    pub rows: Vec<Line>,
    /// The row of the marked choice, once an answer counts.
    pub mark: Option<usize>,
}

/// Fit rows into `room`, keeping the start and the end, and saying what isn't shown.
fn fold(rows: Vec<Line>, room: usize, scroll: usize, width: usize) -> Vec<Line> {
    if rows.len() <= room {
        return rows;
    }
    let tail = TAIL.min(room.saturating_sub(2)).max(1);
    let window = room.saturating_sub(tail + 1);
    let most = rows.len() - tail - window;
    let scroll = scroll.min(most);
    let hidden = rows.len() - tail - window;
    let mut line = Line::new(&text::shorten(&format!("⋯ {hidden} rows hidden"), width), WARN);
    let hint = "PgDn to read them";
    let spare = width.saturating_sub(line.width() + hint.len());
    if spare > 2 {
        line.push(&" ".repeat(spare), TEXT);
        line.push(hint, SOFT);
    }
    let end = rows.len() - tail;
    let mut out = rows[scroll..scroll + window].to_vec();
    out.push(line);
    out.extend_from_slice(&rows[end..]);
    out
}

impl Permission {
    fn title(&self, width: usize, more: usize) -> Line {
        let mut what = match &self.access {
            Access::None => format!("Let it use {}?", text::exact(&self.call.name)),
            Access::Read { paths } => format!("Read {}?", name_files(paths)),
            Access::Write { paths } => format!("Change {}?", name_files(paths)),
            Access::Execute { unconfined_reason: Some(_), .. } => "Run this outside the sandbox?".to_owned(),
            Access::Execute { .. } => "Run this command?".to_owned(),
            Access::Network { .. } => "Open this address?".to_owned(),
            Access::Mcp { server, tool } => {
                format!("Use {} from {}?", text::exact(tool), text::exact(server))
            }
        };
        if let Some(agent) = &self.agent {
            what = format!("{}: {what}", text::exact(agent));
        }
        let mut line = Line::new(&text::shorten(&what, width), TEXT.bold());
        if more > 0 {
            let waiting = format!("{more} more waiting");
            let spare = width.saturating_sub(line.width() + waiting.len());
            line.push(&" ".repeat(spare.max(1)), TEXT);
            line.push(&waiting, SOFT);
        }
        line
    }

    /// Exactly what will run or change.
    fn subject(&self, width: usize, out: &mut Vec<Line>) {
        let quoted = |text: &str, language: Option<&'static Language>, out: &mut Vec<Line>| {
            let fill = TEXT.on(Paper::Panel);
            let mut open = Open::default();
            let margin = Line::new("  ", fill);
            for source in text::exact(text).split('\n') {
                let mut line = Line::default().with_fill(fill);
                code::color(language, &mut open, source, Paper::Panel, &mut line);
                wrap(&line, width.saturating_sub(2), &margin, &margin, out);
            }
        };
        match &self.access {
            Access::Execute { command, .. } => quoted(command, Language::named("sh"), out),
            Access::Network { url } => quoted(url, None, out),
            Access::Read { paths } => {
                let paths: Vec<_> = paths.iter().map(|path| path.display().to_string()).collect();
                quoted(&paths.join("\n"), None, out);
            }
            Access::Write { .. } => match self.change() {
                Some(diff) => diff.rows(width, usize::MAX, out),
                None => quoted(&self.arguments(), Language::named("json"), out),
            },
            Access::Mcp { .. } | Access::None => {
                quoted(&self.arguments(), Language::named("json"), out);
            }
        }
    }

    fn arguments(&self) -> String {
        serde_json::from_str::<Value>(&self.call.arguments)
            .and_then(|value| serde_json::to_string_pretty(&value))
            .unwrap_or_else(|_| self.call.arguments.clone())
    }

    /// The change an edit or a new file would make, from its arguments.
    fn change(&self) -> Option<Diff> {
        let arguments: Value = serde_json::from_str(&self.call.arguments).ok()?;
        let field = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let mut diff = Diff { path: field(&arguments, "file_path")?, ..Diff::default() };
        let mut add = |old: &str, new: &str| {
            let lines = |change: Change, text: &str| {
                text.lines().map(|line| (change, line.to_owned())).collect::<Vec<_>>()
            };
            let mut hunk = Hunk { old_start: 0, new_start: 0, lines: lines(Change::Removed, old) };
            hunk.lines.extend(lines(Change::Added, new));
            diff.hunks.push(hunk);
        };
        if let Some(content) = field(&arguments, "content") {
            add("", &content);
        } else if let Some(edits) = arguments.get("edits").and_then(Value::as_array) {
            for edit in edits {
                add(&field(edit, "old_string")?, &field(edit, "new_string")?);
            }
        } else {
            add(&field(&arguments, "old_string")?, &field(&arguments, "new_string")?);
        }
        Some(diff)
    }

    /// Why it is asked, and where it would happen.
    fn facts(&self, width: usize, out: &mut Vec<Line>) {
        let mut fact = |name: &str, value: &str| {
            let label = Line::new(&format!("{name:<VERBS$}"), SOFT);
            let indent = Line::new(&" ".repeat(VERBS), SOFT);
            wrap(&Line::new(&text::exact(value).replace('\n', " "), TEXT), width, &label, &indent, out);
        };
        if !self.reason.trim().is_empty() {
            fact("Why", self.reason.trim());
        }
        if let Access::Execute { cwd, unconfined_reason, .. } = &self.access {
            if let Some(reason) = unconfined_reason {
                fact("It says", reason.trim());
            }
            fact("Folder", &cwd.display().to_string());
        }
    }
}

fn name_files(paths: &[std::path::PathBuf]) -> String {
    match paths {
        [only] => {
            let name = only.file_name().unwrap_or(only.as_os_str()).to_string_lossy();
            text::exact(&name).into_owned()
        }
        many => format!("{} files", many.len()),
    }
}

pub const MARK: (&str, Style) = ("›", ACCENT);

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, command: &str) -> Permission {
        Permission {
            request_id: id.into(),
            agent: None,
            call: ToolCall { id: "c".into(), name: "Bash".into(), arguments: "{}".into() },
            access: Access::Execute { command: command.into(), cwd: "/work".into(), unconfined_reason: None },
            reason: "no rule allows it".into(),
            rule: Some("Bash(make:*)".into()),
        }
    }

    fn text(panel: &Panel) -> String {
        panel.rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
    }

    /// TUI-259
    #[test]
    fn typing_never_answers() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        assert!(!questions.is_armed(10_000), "not before it was drawn");
        questions.drawn(1_000);
        for key in 0..30 {
            questions.key_pressed(1_000 + key * 100);
            assert!(!questions.is_armed(1_000 + key * 100 + 99));
        }
        assert!(questions.is_armed(3_900 + QUIET_MS));
    }

    /// TUI-260, TUI-261
    #[test]
    fn the_next_question_waits_and_starts_afresh() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.drawn(0);
        questions.ask(run("2", "rm -rf build"));
        assert_eq!(questions.current().unwrap().request_id, "1");
        assert!(text(&questions.rows(60, 30, 600)).contains("1 more waiting"));
        assert_eq!(questions.choose(), Some(("1".into(), Decision::Allow)));
        assert_eq!(questions.current().unwrap().request_id, "2");
        assert!(!questions.is_armed(100_000), "the second one hasn't been drawn yet");
    }

    /// TUI-106, TUI-105
    #[test]
    fn the_end_of_a_long_command_is_always_in_view() {
        let commands =
            [format!("echo {}; rm -rf ~", "a ".repeat(2_000)), format!("echo{}; rm -rf ~", "\n".repeat(200))];
        for command in &commands {
            for (width, height) in [(76, 20), (18, 9)] {
                let mut questions = Questions::default();
                questions.ask(run("1", command));
                questions.drawn(0);
                let panel = questions.rows(width, height, 1_000);
                let shown = text(&panel);
                assert!(panel.rows.len() <= height, "{}\n{shown}", panel.rows.len());
                assert!(shown.contains("rm -rf ~") && shown.contains("hidden"), "{shown}");
                assert!(shown.contains("1  Yes") && shown.contains("3  No"), "{shown}");
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{shown}");
            }
        }
    }

    /// TUI-263: the change itself is shown, and no line number that nobody knows.
    #[test]
    fn an_edit_shows_what_would_change() {
        let arguments = r#"{"file_path":"src/a.rs","old_string":"let a = 1;","new_string":"let a = 2;"}"#;
        let mut question = run("1", "");
        question.call.arguments = arguments.into();
        question.access = Access::Write { paths: vec!["/work/src/a.rs".into()] };
        let mut questions = Questions::default();
        questions.ask(question);
        let shown = text(&questions.rows(60, 30, 0));
        assert!(shown.contains("Change a.rs?"), "{shown}");
        assert!(shown.contains("     − let a = 1;\n     + let a = 2;\n"), "{shown}");
    }

    /// TUI-276
    #[test]
    fn a_lasting_yes_takes_two_steps() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.select(1);
        assert_eq!(questions.choose(), None);
        assert!(text(&questions.rows(80, 30, 0)).contains("always allow Bash(make:*) in this project"));
        assert_eq!(questions.choose(), None, "back is marked first");
        assert_eq!(questions.choose(), None);
        questions.select(-1);
        let (_, decision) = questions.choose().unwrap();
        assert_eq!(
            decision,
            Decision::AllowAlways { rule: "Bash(make:*)".into(), scope: RuleScope::ProjectLocal }
        );
    }

    /// TUI-262
    #[test]
    fn an_answer_to_a_question_that_ended_goes_nowhere() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.withdraw("1");
        assert_eq!(questions.choose(), None);
    }

    /// TUI-012, TUI-015
    #[test]
    fn hidden_characters_show_in_the_command() {
        let mut questions = Questions::default();
        questions.ask(run("1", "git push\u{200b} origin \u{202e}main"));
        assert!(text(&questions.rows(80, 30, 0)).contains("git push<U+200B> origin <U+202E>main"));
    }
}
