//! `!` in an empty prompt: from there on it is a command line, and Enter runs what stands in it
//! as in the person's own terminal.

use blinkcode_protocol::{Command, OwnCommand, OwnEnd};

use super::{App, Effect};
use crate::{
    input::{Code, Key},
    menu::{Item, Kind, Menu},
    own, text,
};

/// Earlier commands in the list of what completes one.
const EARLIER: usize = 6;

/// One that runs, and that somebody waits for.
#[derive(Debug)]
pub(super) struct Running {
    pub id: String,
    pub command: String,
    pub since: u64,
    /// When it last printed something.
    pub heard: u64,
    pub is_stopping: bool,
}

/// Tab was pressed, and the files are being looked for.
#[derive(Debug)]
pub(super) struct Completing {
    asked: u64,
    text: String,
    from: usize,
    earlier: Vec<Item>,
}

impl App {
    /// A key that means something else than in a prompt.
    pub(super) fn own_key(&mut self, key: Key) -> bool {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        match key.code {
            Code::Backspace | Code::Escape if is_plain && self.draft.is_empty() => {
                self.draft.set_own(false);
                self.uncover_draft();
            }
            Code::Tab if is_plain => self.complete_own(),
            // A paste of a line with its end, in a terminal that doesn't mark pastes.
            Code::Enter if key.burst => self.say("Enter once more runs it"),
            _ => return false,
        }
        true
    }

    /// The first letter of an empty prompt is `!`.
    pub(super) fn begins_own(&mut self, key: Key) -> bool {
        let is_sign = key.code == Code::Char('!') && !key.ctrl && !key.alt;
        if !is_sign || !self.draft.is_empty() || self.draft.is_own() {
            return false;
        }
        if self.shown_agent.is_some() {
            self.say("Run commands in the main conversation    esc back");
            return false;
        }
        self.draft.set_own(true);
        self.is_command = false;
        (self.menu, self.browsing) = (None, None);
        // Typed over an earlier prompt or in the search for one: what waited under that waits under the command now.
        if let Some(draft) = self.unsent.take().filter(|draft| !draft.is_empty()) {
            self.covered.get_or_insert(draft);
        }
        true
    }

    /// The line in the prompt, when it may run as it stands there. Otherwise it says why not.
    pub(super) fn checked_own(&mut self) -> Option<String> {
        let text = self.draft.full_text();
        let command = text.trim();
        if self.shown_agent.is_some() {
            self.say("Run commands in the main conversation    esc back");
            return None;
        }
        let seen = text::exact(command);
        if seen != command {
            // Letters nobody can see, or that turn others around, would run without being read.
            let visible: String = command
                .chars()
                .filter(|letter| text::exact(&letter.to_string()) == letter.to_string())
                .collect();
            self.draft.set(&visible.into());
            self.say("Removed hidden characters. Press Enter to run the rest.");
            return None;
        }
        if let Some(program) = own::wants_terminal(command)
            && !self.is_confirmed(command)
        {
            self.say(&format!(
                "{program} needs an interactive terminal    ctrl+z open shell    enter run anyway"
            ));
            return None;
        }
        Some(command.to_owned())
    }

    pub(super) fn run_own(&mut self) {
        let Some(command) = self.checked_own() else { return };
        self.remember();
        self.draft.take();
        self.menu = None;
        self.transcript.go_to_end();
        self.start_own(&command);
    }

    /// The only place that makes such a command. Only Enter leads here, at once or when its turn in the line has come.
    /// Gives its id.
    pub(super) fn start_own(&mut self, command: &str) -> String {
        self.tips_hear_own(command);
        self.own_count += 1;
        let id = format!("own{}", self.own_count);
        self.commands.push(Command::RunOwn(OwnCommand::typed_by_the_person(&*id, command)));
        id
    }

    pub(super) fn own_started(&mut self, id: String, command: String) {
        // Those of an earlier run of this session have numbers too.
        let number = id.strip_prefix("own").and_then(|number| number.parse().ok());
        self.own_count = self.own_count.max(number.unwrap_or(0));
        let now = self.now;
        self.transcript_of(None).own_started(&id, &command, now);
        self.own.push(Running { id, command, since: now, heard: now, is_stopping: false });
    }

    pub(super) fn own_finished(
        &mut self,
        id: &str,
        end: (OwnEnd, Option<i32>),
        output: (&str, Option<&serde_json::Value>),
        ms: u64,
    ) {
        self.own.retain(|own| own.id != id);
        let was_stopped = end.0 == OwnEnd::Stopped;
        self.transcript_of(None).own_finished(id, end, output, ms);
        self.own_in_line_ended(id, was_stopped);
    }

    pub(super) fn stop_own(&mut self) {
        if let Some(own) = self.own.iter_mut().rev().find(|own| !own.is_stopping) {
            own.is_stopping = true;
            self.stopped_at = Some(self.now);
            self.commands.push(Command::Stop { id: own.id.clone() });
        }
    }

    /// What somebody waits for goes on by itself. False when there is nothing like that.
    pub(super) fn let_go_on(&mut self) -> bool {
        let own = self.own.iter().rev().find(|own| !own.is_stopping).map(|own| (own.id.clone(), true));
        let works = self.turn.is_some();
        let found = own.or_else(|| self.transcript_of(None).can_go_on().filter(|(_, runs)| *runs || works));
        let Some((id, has_started)) = found else { return false };
        self.tips.used("background");
        if has_started {
            self.commands.push(Command::ToBackground { id });
        } else {
            self.say("It goes to the background as soon as it has started");
            self.goes_behind = Some(id);
        }
        true
    }

    /// Somebody may have wanted it out of the way before it began.
    pub(super) fn has_started(&mut self, id: &str) {
        if let Some(id) = self.goes_behind.take_if(|wanted| wanted == id) {
            self.commands.push(Command::ToBackground { id });
        }
    }

    // ---- Completing one with Tab ----

    fn complete_own(&mut self) {
        let text = self.draft.text()[..self.draft.cursor()].to_owned();
        let asked_before = self.completing.take().filter(|completing| completing.text == text);
        if let Some(first) = asked_before.and_then(|completing| completing.earlier.into_iter().next()) {
            // The disk doesn't answer, and what was run before needs no disk.
            return self.take_completed(&first);
        }
        let is_at_end = self.draft.cursor() == self.draft.text().len();
        let fits = |earlier: &&str| earlier.len() > text.len() && earlier.starts_with(&text);
        let own = self.history.iter().rev().filter(|past| past.is_own);
        let earlier = own.map(|past| past.words.text()).filter(fits).take(EARLIER);
        let earlier: Vec<Item> = earlier
            .filter(|_| is_at_end && !text.trim().is_empty())
            .map(|command| Item::new(command, "earlier"))
            .collect();
        let (from, word) = own::last_word(&text);
        self.asked += 1;
        self.effects.push(Effect::FindPaths { asked: self.asked, folder: self.command_folder.clone(), word });
        self.completing = Some(Completing { asked: self.asked, text, from, earlier });
    }

    /// Files and folders that begin like the last word.
    pub fn found_paths(&mut self, asked: u64, paths: Vec<String>) {
        let Some(completing) = self.completing.take_if(|completing| completing.asked == asked) else {
            return;
        };
        let Completing { text, from, earlier, .. } = completing;
        if !self.draft.is_own() || self.draft.text()[..self.draft.cursor()] != text {
            return;
        }
        let mut items = earlier;
        for path in paths {
            let whole = format!("{}{path}", &text[..from]);
            if whole != text && !items.iter().any(|item| item.label == whole) {
                items.push(Item { value: Some(whole), ..Item::new(path, "") });
            }
        }
        match items.as_slice() {
            [] => self.say("Nothing you ran and no file begins like this"),
            [only] => {
                let only = only.clone();
                self.take_completed(&only);
            }
            _ => {
                let mut menu = Menu::new(Kind::Own, 0);
                menu.show(items, true);
                self.menu = Some(menu);
            }
        }
    }

    pub(super) fn take_completed(&mut self, item: &Item) {
        self.completing = None;
        self.draft.complete(0, item.value.as_ref().unwrap_or(&item.label));
    }

    /// Letters that are typed while the list is open leave what still fits.
    pub(super) fn narrow_own(&mut self, key: Key) {
        let text = self.draft.text()[..self.draft.cursor()].to_owned();
        let Some(menu) = self.menu.as_mut().filter(|menu| menu.kind == Kind::Own) else { return };
        let fits = |item: &Item| item.value.as_ref().unwrap_or(&item.label).starts_with(&text);
        let left: Vec<Item> = menu.items.iter().filter(|item| fits(item)).cloned().collect();
        // After a letter was taken back more may fit than the list knows.
        if left.is_empty() || !matches!(key.code, Code::Char(_)) {
            self.menu = None;
        } else {
            menu.show(left, true);
        }
    }
}
