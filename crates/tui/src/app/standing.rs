//! How it stands with this session, for whoever looks at another one, and what this one knows of the
//! others.

use super::{App, Effect};
use crate::{
    agents::Group,
    beside::{Beside, Who},
    style::WARN,
    text,
};

pub(super) fn needs_somebody(beside: &Beside) -> bool {
    beside.state == Group::NeedsYou && !beside.is_elsewhere
}

impl App {
    /// How it stands here, for the list in another session.
    pub fn standing(&self, place: usize) -> Beside {
        let waits = self.questions.gist();
        let since = self.turn.as_ref().map(|turn| turn.since).or(self.own.first().map(|own| own.since));
        let transcript = if self.shown_agent.is_some() { &self.parked.0 } else { &self.transcript };
        let (ended, went_wrong) = self.rests;
        let state = match (&waits, self.is_at_work()) {
            (Some(_), _) => Group::NeedsYou,
            (None, true) => Group::Working,
            (None, false) if went_wrong => Group::Failed,
            (None, false) => Group::Done,
        };
        Beside {
            who: Who::Here(place),
            title: self.called.clone().unwrap_or_else(|| "New session".to_owned()),
            state,
            line: waits.or_else(|| transcript.last_line()).unwrap_or_default(),
            since: since.unwrap_or(ended),
            dollars: self.meter.dollars,
            is_new: false,
            is_elsewhere: false,
        }
    }

    pub fn is_at_work(&self) -> bool {
        self.turn.is_some() || self.agents.running() > 0 || !self.own.is_empty() || !self.queue.is_empty()
    }

    /// Nothing would be lost if it were closed now and opened again from its file.
    pub fn is_finished(&self) -> bool {
        let has_draft = |draft: &crate::composer::Composer| !draft.is_blank();
        !self.is_at_work()
            && self.questions.is_empty()
            && !has_draft(&self.draft)
            && !has_draft(&self.parked.1)
            && self.aside.is_empty()
    }

    /// Nobody has said anything here yet.
    pub fn is_unused(&self) -> bool {
        self.is_finished() && self.called.is_none()
    }

    /// The other sessions of this window, and the ids of all that are open here. True when that
    /// changes what is on the screen.
    pub fn set_beside(&mut self, beside: Vec<Beside>, open: Vec<String>) -> bool {
        self.open_here = open;
        let in_short = self.sessions_in_short();
        let is_new = self.beside != beside;
        self.beside = beside;
        is_new && (self.agent_list.is_some() || in_short != self.sessions_in_short())
    }

    /// The list is on the screen, and wants to know what the files say.
    pub fn is_listing(&self) -> bool {
        self.agent_list.is_some()
    }

    pub fn look(&self) -> &super::Look {
        &self.look
    }

    /// The window is in the back, as far as the terminal says.
    pub fn is_away(&self) -> bool {
        self.is_away
    }

    /// What the files say about sessions that aren't open here.
    pub fn set_stored(&mut self, stored: Vec<Beside>) {
        self.stored = stored;
    }

    /// The end of what a command printed, or why it can't be shown.
    pub fn show_output(&mut self, title: &str, output: Result<String, String>) {
        match output {
            Ok(output) => self.transcript.output_page(title, &output),
            Err(why) => self.say(&why),
        }
    }

    /// Everybody but this session, those of this window first.
    pub(super) fn others(&self) -> Vec<Beside> {
        let is_here =
            |beside: &&Beside| matches!(&beside.who, Who::Stored(id) if self.open_here.contains(id));
        self.beside.iter().chain(self.stored.iter().filter(|beside| !is_here(beside))).cloned().collect()
    }

    /// Shown now. `from` is the session somebody came from for a look, by its title.
    pub fn arrive(&mut self, from: Option<&str>) {
        self.is_visited = from.is_some();
        self.agent_list = None;
        if let Some(from) = from {
            let from = text::shorten(&text::exact(from), 40).into_owned();
            self.say(&format!("esc goes back to {from}"));
        }
    }

    /// Words for the session itself. From here on it is where somebody works, and Esc stops again.
    pub(super) fn settles_here(&mut self) {
        self.is_visited = false;
    }

    /// Whether Esc leads back to another session.
    pub(super) fn is_on_a_visit(&self) -> bool {
        self.is_visited && self.shown_agent.is_none() && self.draft.is_empty() && !self.draft.is_own()
    }

    pub(super) fn go_back(&mut self) {
        self.is_visited = false;
        self.effects.push(Effect::GoBack);
    }

    /// The words at the right of the last line: who needs somebody, or how many there are.
    pub(super) fn sessions_in_short(&self) -> Option<(String, crate::style::Style)> {
        let waiting = self.beside.iter().filter(|beside| needs_somebody(beside)).count();
        if waiting > 0 {
            let verb = if waiting == 1 { "needs" } else { "need" };
            return Some((format!("{waiting} {verb} you, ctrl+n"), WARN));
        }
        let ended = self.beside.iter().filter(|beside| beside.is_new).count();
        if ended > 0 {
            return Some((format!("{ended} done, ctrl+n"), crate::style::GOOD));
        }
        let working = self.beside.iter().filter(|beside| beside.state == Group::Working).count();
        (working > 0).then(|| (format!("{working} at work"), crate::style::TEXT))
    }
}
