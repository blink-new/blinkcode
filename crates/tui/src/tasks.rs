//! Commands that run without anybody waiting for them, and those the person waits for.

use crate::{
    agents::Group,
    format,
    style::{BAD, SOFT, TEXT},
    text::{self, Line},
    transcript::one_line,
};

/// So many that have ended stay in the list.
const ENDED: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    /// The command line.
    pub title: String,
    pub since: u64,
    /// When it ended, and what was said about it.
    pub ended: Option<(u64, String)>,
    /// Where all it prints goes.
    pub file: Option<String>,
}

#[derive(Debug, Default)]
pub struct Tasks {
    all: Vec<Task>,
    /// Files that were named before the task was.
    files: Vec<(String, String)>,
}

impl Tasks {
    pub fn started(&mut self, id: &str, title: &str, now: u64) {
        let at = self.files.iter().position(|(known, _)| known == id);
        let file = at.map(|at| self.files.remove(at).1);
        self.all.retain(|task| task.id != id);
        self.all.push(Task { id: id.to_owned(), title: title.to_owned(), since: now, ended: None, file });
    }

    pub fn ended(&mut self, id: &str, note: &str, now: u64) {
        if let Some(task) = self.all.iter_mut().find(|task| task.id == id) {
            task.ended = Some((now, note.to_owned()));
        }
        let ended = self.all.iter().filter(|task| task.ended.is_some()).count();
        if ended > ENDED
            && let Some(oldest) = self.all.iter().position(|task| task.ended.is_some())
        {
            self.all.remove(oldest);
        }
    }

    /// Its output goes to this file.
    pub fn writes_to(&mut self, id: &str, file: &str) {
        match self.all.iter_mut().find(|task| task.id == id) {
            Some(task) => task.file = Some(file.to_owned()),
            None => self.files.push((id.to_owned(), file.to_owned())),
        }
    }

    pub fn find(&self, id: &str) -> Option<&Task> {
        self.all.iter().find(|task| task.id == id)
    }

    pub fn all(&self) -> &[Task] {
        &self.all
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|task| task.ended.is_none()).count()
    }
}

impl Task {
    pub fn group(&self) -> Group {
        if self.ended.is_some() { Group::Done } else { Group::Working }
    }

    /// The command, and how long it runs or how it ended.
    pub fn row(&self, width: usize, now: u64) -> Line {
        let took = self.ended.as_ref().map_or(now, |(at, _)| *at).saturating_sub(self.since);
        let right = format!("{:>8}", format::elapsed(took));
        let room = width.saturating_sub(right.len() + 1);
        let mut line = Line::new(&text::shorten(&one_line(&self.title), room), TEXT);
        if let Some((_, note)) = &self.ended {
            let left = room.saturating_sub(line.width() + 3);
            if left > 8 {
                let style = if note.contains("exit code 0") { SOFT } else { BAD };
                let note = one_line(note);
                line.push("   ", TEXT);
                line.push(&text::shorten(&note, left), if note.contains("exit code") { style } else { SOFT });
            }
        }
        line.push(&" ".repeat((room + 1).saturating_sub(line.width())), TEXT);
        line.push(&right, SOFT);
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_listed_until_many_others_have_ended() {
        let mut tasks = Tasks::default();
        tasks.writes_to("b1", "/out/b1.txt");
        tasks.started("b1", "npm run dev", 0);
        assert_eq!(tasks.find("b1").unwrap().file.as_deref(), Some("/out/b1.txt"), "named before");
        for n in 2..60 {
            tasks.started(&format!("b{n}"), "true", n);
            tasks.ended(&format!("b{n}"), "ended with exit code 0", n + 1);
        }
        assert_eq!((tasks.running(), tasks.all().len()), (1, ENDED + 1), "what runs always stays");
        for width in [20, 40, 100] {
            assert!(tasks.all().iter().all(|task| task.row(width, 5_000).width() <= width));
        }
    }
}
