//! Commands that go on while nobody waits for them, such as a server that the agent has started.

use blinkcode_protocol::{Event, EventBody};
use serde_json::Value;

use crate::{
    agents::Group,
    all_output::End,
    format,
    look::signs::{self, Mark},
    own_folder::without_cd,
    search,
    style::{BAD, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::one_line,
    work_list::Row,
};

/// So many bytes from the end of its file are enough for the last lines, and so many for the page of one.
pub const FOR_A_LIST: u64 = 4 * 1024;
pub const FOR_A_PAGE: u64 = 64 * 1024;
/// How often the files are looked at while somebody does.
pub const LOOK_AGAIN_MS: u64 = 1_000;

#[derive(Debug, Clone)]
pub struct InBackground {
    pub id: String,
    /// The command in one line.
    pub title: String,
    /// The agent that started it, when that isn't the main one.
    pub agent: Option<String>,
    pub since: u64,
    /// Where its output goes. Known as soon as its call has returned.
    pub file: Option<String>,
    /// The end of what it printed.
    end: String,
    pub is_stopping: bool,
    /// When it ended, and with which code. Somebody may have stopped it, and then that isn't known.
    pub ended: Option<(u64, Option<i32>)>,
    /// Nothing comes after what was read.
    is_whole: bool,
    /// It stood in the list since it ended, so the next time it needs no row any more.
    is_seen: bool,
}

impl InBackground {
    fn last_line(&self) -> String {
        let last = self.end.lines().rev().map(str::trim).find(|line| !line.is_empty());
        last.map(|line| text::exact(line).into_owned()).unwrap_or_default()
    }

    /// The newest lines, each in one row.
    pub fn last_rows(&self, width: usize, most: usize) -> Vec<Line> {
        let lines: Vec<&str> = self.end.trim_end().lines().collect();
        let newest = &lines[lines.len().saturating_sub(most)..];
        newest.iter().map(|line| Line::new(&text::shorten(&text::exact(line), width), SOFT)).collect()
    }

    pub fn runs(&self) -> bool {
        self.ended.is_none()
    }

    /// `failed`, `after 1h 00m, exit 101`, for one that has ended by itself.
    pub fn in_words(&self) -> (&'static str, String, Style) {
        let took = |at: u64| format!("after {}", format::elapsed(at.saturating_sub(self.since)));
        match self.ended {
            Some((at, Some(code))) if code != 0 => ("failed", format!("{}, exit {code}", took(at)), WARN),
            Some((at, _)) => ("ended", took(at), SOFT),
            None => ("runs", String::new(), SOFT),
        }
    }

    /// How it goes, and what it printed last.
    fn state(&self) -> (&'static str, Mark, (String, Style)) {
        let last = self.last_line();
        let with = |how: String| if last.is_empty() { how } else { format!("{how} · {last}") };
        match self.ended {
            None if self.is_stopping => (RUN, signs::DOING, ("stopping".into(), SOFT)),
            None => (RUN, signs::DOING, (last, SOFT)),
            Some(_) if self.is_stopping => (ENDED, signs::TO_DO, ("stopped".into(), SOFT)),
            Some((_, Some(code))) if code != 0 => (ENDED, signs::FAILED, (with(format!("exit {code}")), BAD)),
            Some(_) => (ENDED, signs::DONE, (with("ended".into()), SOFT)),
        }
    }
}

const RUN: &str = "Commands";
const ENDED: &str = "Ended";

/// `shell_1 (npm test) ended with exit code 1 after 12 s. Its last lines: …`. The command can have any words in it, so
/// the last ones of the first line count.
fn code_in(note: &str) -> Option<i32> {
    let (_, rest) = note.lines().next()?.rsplit_once("ended with exit code ")?;
    rest.split(' ').next()?.parse().ok()
}

#[derive(Debug, Default)]
pub struct Background {
    all: Vec<InBackground>,
    /// When the files were last asked for, and whether that has no answer yet.
    pub asked_at: u64,
    pub is_asked: bool,
}

impl Background {
    /// `happened` is when it did, and `folder` the one of the session.
    pub fn hear(&mut self, event: &Event, happened: u64, folder: &str) {
        match &event.body {
            EventBody::BackgroundStarted { id, title, .. } => {
                self.all.retain(|known| known.id != *id);
                self.all.push(InBackground {
                    id: id.clone(),
                    title: one_line(without_cd(title, folder)),
                    agent: event.agent_id.clone(),
                    since: happened,
                    file: None,
                    end: String::new(),
                    is_stopping: false,
                    ended: None,
                    is_whole: false,
                    is_seen: false,
                });
            }
            // It keeps its row until somebody has seen it: whoever is about to stop this one would stop another.
            EventBody::BackgroundFinished { id, note } => {
                if let Some(known) = self.get(id) {
                    known.ended = Some((happened, code_in(note)));
                    known.is_whole = known.file.is_none();
                }
                self.asked_at = 0;
            }
            // One that was left running on purpose is nobody's here any more.
            EventBody::BackgroundLeft { id } => self.all.retain(|known| known.id != *id),
            EventBody::ToolFinished { display: Some(display), duration_ms, .. }
            | EventBody::OwnFinished { display: Some(display), duration_ms, .. } => {
                let word = |name: &str| display.get(name).and_then(Value::as_str);
                let (Some(id), Some(file)) = (word("shell_id"), word("file")) else { return };
                let known = self.all.iter_mut().find(|known| known.id == id && known.file.is_none());
                if let Some(known) = known {
                    // It ran before anybody sent it there.
                    (known.file, known.since) =
                        (Some(file.to_owned()), happened.saturating_sub(*duration_ms));
                }
            }
            _ => {}
        }
    }

    pub fn get(&mut self, id: &str) -> Option<&mut InBackground> {
        self.all.iter_mut().find(|command| command.id == id)
    }

    pub fn find(&self, id: &str) -> Option<&InBackground> {
        self.all.iter().find(|command| command.id == id)
    }

    /// How many run.
    pub fn count(&self) -> usize {
        self.all.iter().filter(|command| command.runs()).count()
    }

    /// Nothing of it would have a row when the list is opened now.
    pub fn is_empty(&self) -> bool {
        self.all.iter().all(|command| command.is_seen)
    }

    /// It has one in the list that is open.
    pub fn has_rows(&self) -> bool {
        !self.all.is_empty()
    }

    /// The list is opened. What had ended when it was open the last time isn't there again.
    pub fn open(&mut self) {
        self.all.retain(|command| !command.is_seen);
        self.asked_at = 0;
    }

    /// The list stands on the screen.
    pub fn seen(&mut self) {
        self.all.iter_mut().filter(|command| !command.runs()).for_each(|command| command.is_seen = true);
    }

    /// Where the output of each one is that may have more by now.
    pub fn files(&self) -> Vec<(String, String)> {
        let grows = self.all.iter().filter(|command| !command.is_whole);
        grows.filter_map(|command| Some((command.id.clone(), command.file.clone()?))).collect()
    }

    pub fn learn_end(&mut self, id: &str, end: &Result<End, String>) {
        let asked_at = self.asked_at;
        let Some(command) = self.get(id) else { return };
        command.is_whole = command.ended.is_some_and(|(at, _)| at <= asked_at);
        if let Ok(end) = end {
            command.end.clone_from(&end.text);
        }
    }

    /// Those that fit the words. `agent` gives the name of one.
    pub fn listed(&self, wanted: &str, agent: &dyn Fn(&str) -> String, now: u64) -> Vec<Row> {
        let fits = |command: &&InBackground| {
            wanted.is_empty()
                || [&command.title, &command.end].iter().any(|text| search::contains(text, wanted))
        };
        let row = |command: &InBackground| {
            let (head, mark, last) = command.state();
            let until = command.ended.map_or(now, |(at, _)| at);
            Row {
                id: command.id.clone(),
                head,
                // Below the agents that work, and above those that are done.
                rank: if command.runs() { Group::Working } else { Group::Failed } as u8,
                mark,
                name: command.title.clone(),
                worker: command.agent.as_deref().map(agent).unwrap_or_default(),
                last,
                took: until.saturating_sub(command.since),
                spent: None,
            }
        };
        self.all.iter().filter(fits).map(row).collect()
    }
}

/// One of them on a page, which goes on growing while somebody reads its end.
#[derive(Debug)]
pub struct OneCommand {
    pub command: InBackground,
    /// When it ended.
    pub ended: Option<u64>,
    /// What its file had at the last look.
    pub end: Option<Result<End, String>>,
    /// All of it has been read since it ended.
    pub is_whole: bool,
}

impl OneCommand {
    pub fn new(command: InBackground) -> Self {
        Self { ended: command.ended.map(|(at, _)| at), command, end: None, is_whole: false }
    }

    /// `4m 12s`, `exit 1 after 4m 12s`
    pub fn took(&self, now: u64) -> String {
        let took = format::elapsed(self.ended.unwrap_or(now).saturating_sub(self.command.since));
        match self.command.ended {
            None => took,
            Some(_) if self.command.is_stopping => format!("stopped after {took}"),
            Some((_, Some(code))) if code != 0 => format!("exit {code} after {took}"),
            Some(_) => format!("ended after {took}"),
        }
    }

    pub fn rows(&self, width: usize) -> Vec<Line> {
        let none = Line::default();
        let mut out = Vec::new();
        let mut say = |words: &str| wrap(&Line::new(words, SOFT), width, &none, &none, &mut out);
        let end = match &self.end {
            Some(Ok(end)) => end,
            Some(Err(why)) => {
                say(&format!("Its output {why}"));
                return out;
            }
            None if self.ended.is_none() => return out,
            None => {
                say("It printed nothing");
                return out;
            }
        };
        if end.text.trim().is_empty() {
            say(if self.ended.is_none() { "Nothing printed yet" } else { "It printed nothing" });
            return out;
        }
        if let Some(file) = self.command.file.as_ref().filter(|_| !end.is_all) {
            say(&format!("What it printed before is in {}", text::exact(file)));
            out.push(Line::default());
        }
        for line in end.text.trim_end().lines() {
            wrap(&Line::new(&text::exact(line), TEXT), width, &none, &none, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_how_it_ended() {
        for (note, code) in [
            (
                "shell_1 (npm test) ended with exit code 1 after 12 s. Its last lines:\nended with exit code 5 ",
                Some(1),
            ),
            ("shell_1 (echo ended with exit code 7 x) ended with exit code 0 after 1 s.", Some(0)),
            ("shell_1 (x) ended with exit code -1 after 1 s.", Some(-1)),
            ("shell_1 (x) was stopped: it reached the time limit", None),
            ("", None),
        ] {
            assert_eq!(code_in(note), code, "{note}");
        }
    }
}
