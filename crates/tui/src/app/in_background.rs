//! What goes on in the background: in the list behind `/tasks`, on a page of its own, and how it is stopped.

use super::*;
use crate::{
    all_output::End,
    background::{FOR_A_LIST, FOR_A_PAGE, LOOK_AGAIN_MS, OneCommand},
    format,
    look::frame,
    page::{Did, Sheet},
    search,
    style::FAINT,
    work_list::{Row, WorkList},
};

/// What ended longer ago isn't said in the last row.
const IS_NEWS_MS: u64 = 60_000;
pub(super) const NOTHING_RUNS: &str = "Nothing runs in the background";

impl App {
    /// Agents and commands, as far as they fit what was typed.
    pub(super) fn listed_work(&self, list: &WorkList) -> Vec<Row> {
        let wanted = search::query(&list.filter.full_text());
        let model = |id: &str| self.model_title(id);
        let agent = |id: &str| self.agents.find(id).map_or(id, |agent| &*agent.name).to_owned();
        let mut rows = self.agents.listed(&wanted, &self.questions.agents(), &model, self.now);
        rows.extend(self.background.listed(&wanted, &agent, self.now));
        // Agents at work come first, because their rows were there before.
        rows.sort_by_key(|row| row.rank);
        rows
    }

    /// `3 agents   2 working   1 done   1 command`
    pub(super) fn totals_of_work(&self) -> Line {
        let commands = self.background.count();
        let words = format::plural(commands, "command", "commands");
        if self.agents.is_empty() {
            let words =
                if commands > 0 { format!("{words} in the background") } else { NOTHING_RUNS.to_owned() };
            return Line::new(&words, TEXT.bold());
        }
        let mut line = self.agents.totals(&self.questions.agents());
        if commands > 0 {
            line.push(&format!("   {words}"), SOFT);
        }
        line
    }

    /// The page of one of them. False when that is no command.
    pub(super) fn open_command(&mut self, id: &str) -> bool {
        let Some(command) = self.background.find(id).cloned() else { return false };
        let title = command.title.clone();
        let mut page = Page::new(&title, About::InBackground(Box::new(OneCommand::new(command))));
        // What it does now stands at its end.
        page.scroll = usize::MAX;
        // Two can have the same title.
        self.page = None;
        self.open_page(page);
        self.background.asked_at = 0;
        self.look_at_background();
        true
    }

    /// Somebody reads the list or the page of one, so what was printed since comes along.
    pub(super) fn look_at_background(&mut self) {
        let (files, most) = match self.page.as_ref().map(|page| &page.about) {
            Some(About::InBackground(one)) if !one.is_whole => {
                let known = self.background.find(&one.command.id).and_then(|command| command.file.clone());
                let file = known.or_else(|| one.command.file.clone());
                (file.map(|file| (one.command.id.clone(), file)).into_iter().collect(), FOR_A_PAGE)
            }
            None if self.agent_list.is_some() => (self.background.files(), FOR_A_LIST),
            _ => return,
        };
        let is_due = self.background.asked_at == 0 || self.now >= self.background.asked_at + LOOK_AGAIN_MS;
        if files.is_empty() || self.background.is_asked || !is_due {
            return;
        }
        (self.background.asked_at, self.background.is_asked) = (self.now, true);
        self.effects.push(Effect::ReadEnds { files, most });
    }

    /// The answer to [`Effect::ReadEnds`].
    pub fn ends_are_read(&mut self, ends: Vec<(String, Result<End, String>)>) {
        self.background.is_asked = false;
        for (id, end) in ends {
            self.background.learn_end(&id, &end);
            if let Some(Page { about: About::InBackground(one), .. }) = &mut self.page
                && one.command.id == id
            {
                one.is_whole = one.ended.is_some_and(|at| at <= self.background.asked_at);
                one.end = Some(end);
            }
        }
    }

    /// Whoever reads its page reads the rest of it. Without a word in `note` the agent was waiting for the end and says
    /// it itself, or it was stopped.
    pub(super) fn background_ended(&mut self, id: &str, note: &str) {
        let Some(command) = self.background.find(id).cloned() else {
            if !note.is_empty() {
                self.transcript_of(None).note(note, SOFT);
            }
            return;
        };
        let mut is_read = self.agent_list.is_some();
        if let Some(Page { about: About::InBackground(one), .. }) = &mut self.page
            && one.command.id == id
        {
            one.ended = command.ended.map(|(at, _)| at);
            one.is_whole = command.file.is_none();
            one.command = command.clone();
            is_read = true;
        }
        if note.is_empty() || command.is_stopping {
            return;
        }
        let (how, took, style) = command.in_words();
        self.transcript_of(command.agent.as_deref()).note(&format!("{} {how} {took}", command.title), style);
        // In a session that goes on, it is told again what ended long ago.
        let happened = command.ended.map_or(self.now, |(at, _)| at);
        if self.has_clock && self.now.saturating_sub(happened) > IS_NEWS_MS {
            return self.background.forget(id);
        }
        if is_read {
            return;
        }
        // Somebody may wait for exactly this, so it stays there for who isn't at the keys.
        let words = format!("{} {how}", text::shorten(&command.title, 40));
        self.notify(words.clone());
        let key = self.key_for("agents").unwrap_or_else(|| "/tasks".into());
        self.say(&format!("{words} · {key}"));
        if let Some(away) = &mut self.away {
            away.command_ended(words);
        }
        let writes = self.typed_at.is_some_and(|at| self.now.saturating_sub(at) < STILL_WRITES_MS);
        if !writes {
            self.stays_until_a_key();
        }
    }

    /// From the page of a command back to the list, with the mark on its row.
    pub(super) fn leave_command(&mut self) -> bool {
        let Some(Page { about: About::InBackground(one), .. }) = &self.page else { return false };
        let marked = Some(one.command.id.clone());
        self.page = None;
        self.agent_list = Some(WorkList { marked, ..WorkList::default() });
        self.step_list(0);
        self.background.asked_at = 0;
        self.look_at_background();
        true
    }

    /// It takes everything along that the command has started. As with Esc, one key is enough: what ran so far stays.
    pub(super) fn stop_in_background(&mut self, id: &str) {
        match self.background.get(id) {
            Some(command) if command.can_stop() => {
                command.is_stopping = true;
                self.commands.push(Command::Stop { id: id.to_owned() });
            }
            Some(command) if command.is_stopping => {}
            Some(command) if command.runs() => self.say("Only its server can end this one"),
            _ => self.say("It has already ended"),
        }
    }

    /// Below the list, where it leaves room: the newest lines of the marked command.
    pub(super) fn draw_last_lines(&self, screen: &mut Screen, place: &Place, first: usize, room: usize) {
        let marked = self.agent_list.as_ref().and_then(|list| list.marked.as_deref());
        let Some(command) = marked.and_then(|id| self.background.find(id)) else { return };
        // An empty row, a line across, another empty one, and two of the command.
        let Some(rows) = room.checked_sub(3).filter(|rows| *rows >= 2) else { return };
        let rows = command.last_rows(place.width, rows);
        if !rows.is_empty() {
            frame::put_row(screen, place, first + 1, &frame::line(place.width, FAINT));
            frame::put_rows(screen, place, first + 3, &rows);
        }
    }

    pub(super) fn command_sheet(&self, one: &OneCommand, width: usize) -> Sheet {
        let runs = one.ended.is_none();
        Sheet {
            rows: one.rows(width),
            aside: one.took(self.now),
            keys: [one.command.can_stop().then_some(('x', "stop")), Some(('c', "copy"))]
                .into_iter()
                .flatten()
                .collect(),
            moves: runs || !one.is_whole,
            ..Sheet::default()
        }
    }

    pub(super) fn command_does(&mut self, did: Did) {
        let Some(Page { about: About::InBackground(one), .. }) = &self.page else { return };
        match did {
            Did::Key('x', _) => {
                let id = one.command.id.clone();
                self.stop_in_background(&id);
            }
            Did::Key('c', _) => {
                let text = one.end.as_ref().and_then(|end| end.as_ref().ok()).map(|end| end.text.clone());
                let copy = |text| Effect::Copy { text, what: "the output".to_owned() };
                self.effects.extend(text.map(copy));
            }
            _ => {}
        }
    }
}
