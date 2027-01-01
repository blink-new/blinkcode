//! What happens on the screen that makes a tip useful, and where it stands.

use blinkcode_protocol::{Access, PermissionMode};

use super::*;
use crate::tips::{Known, Moment, News};

/// A message that waits so long for a command isn't read soon.
const WAITS_MS: u64 = 10_000;
const LONG_COMMAND_MS: u64 = 30_000;
const LONG_TURN_MS: u64 = 60_000;
/// Percent of what the model can read.
const NEARLY_FULL: u64 = 70;
/// The same prompt, the same question, another model: once more than by chance.
const AGAIN: usize = 3;
const MANY: usize = 5;
/// So many words at the start make two prompts the same.
const FIRST_WORDS: usize = 4;

/// What was counted since the session was opened. None of it is kept.
#[derive(Debug, Default)]
pub(super) struct Counted {
    questions: usize,
    asked_about: HashMap<String, usize>,
    began_with: HashMap<String, usize>,
    failed: HashMap<String, usize>,
    /// The commands that run, by the id of their call.
    runs: HashMap<String, String>,
    models: usize,
    /// This turn changed files, and a check passed after that.
    went_well: bool,
}

impl App {
    /// What is known about tips from earlier sessions. Without it none is shown.
    pub fn set_tips(&mut self, known: Known) {
        self.tips.begin(known, self.now);
    }

    /// Whether the one that asks for a star may come: nobody was asked before, in no window.
    pub fn may_ask_for_star(&mut self, may: bool) {
        self.tips.may_ask(may);
    }

    /// What to keep about them.
    pub(super) fn tips_news(&mut self) {
        let news: Vec<News> = self.tips.take_news();
        self.effects.extend(news.into_iter().map(Effect::Tip));
    }

    /// The clock has moved: some moments are nothing but time, and a turn that has run long enough may have its tip.
    pub(super) fn look_at_tips(&mut self) {
        let Some(since) = self.turn.as_ref().map(|turn| turn.since) else { return };
        let ran = self.now.saturating_sub(since);
        let longest = self.transcript.runs_now().iter().map(|(_, since)| *since).min();
        let runs = longest.map_or(0, |since| self.now.saturating_sub(since));
        let waits = self.on_its_way().next().is_some();
        for (is_so, moment) in [
            (waits && runs >= WAITS_MS, Moment::WaitsLong),
            (!waits && runs >= LONG_COMMAND_MS, Moment::LongCommand),
            (ran >= LONG_TURN_MS, Moment::LongTurn),
        ] {
            if is_so {
                self.tips.happened(moment);
            }
        }
        if self.has_room_for_tip() {
            let mut tips = std::mem::take(&mut self.tips);
            let key = |action: &str| match action {
                "send-now" => Some(self.key_for_now()),
                _ => self.key_for(action),
            };
            tips.choose(self.now, ran, self.meter.prompts, &key);
            self.tips = tips;
        }
    }

    /// Only while it simply works. What is said, asked or wrong needs the eyes more.
    fn has_room_for_tip(&self) -> bool {
        let is_covered =
            self.has_page() || self.menu.is_some() || self.panel.is_some() || self.reading.is_some();
        let is_elsewhere =
            self.shown_agent.is_some() || self.agent_list.is_some() || self.transcript.is_scrolled();
        let works = self
            .turn
            .as_ref()
            .is_some_and(|turn| turn.retry.is_none() && turn.silent.is_none() && !turn.is_stopping);
        self.look.tips
            && works
            && self.questions.is_empty()
            && !is_covered
            && !is_elsewhere
            && self.own.is_empty()
    }

    /// What stands in the row below the work, which is empty otherwise.
    pub(super) fn tip_in_view(&self) -> Option<(&str, &str)> {
        self.tips.now().filter(|_| self.has_room_for_tip())
    }

    // ---- Moments ----

    /// A prompt goes out. Its words are only looked at.
    pub(super) fn tips_hear_prompt(&mut self, words: &str) {
        if self.turn.is_some() {
            self.tips.happened(Moment::SentWhileItWorks);
        }
        let lower = words.trim().to_lowercase();
        let begins = |all: &[&str]| all.iter().any(|begin| lower.starts_with(begin));
        if self.options.can_undo
            && begins(&["undo", "revert", "roll back", "rollback", "go back", "no, go back"])
        {
            self.tips.happened(Moment::TakesBack);
        }
        if lower.contains("blink code") || lower.contains("blinkcode") {
            self.tips.happened(Moment::AsksAboutUs);
        }
        for word in
            words.split_whitespace().map(|word| word.trim_matches(['"', '\'', '`', ',', '(', ')', ':']))
        {
            match what_it_names(word) {
                Some(Named::Picture) => self.tips.happened(Moment::WritesPicture),
                Some(Named::File) => self.tips.happened(Moment::WritesPath),
                None => {}
            }
        }
        let first: Vec<&str> = lower.split_whitespace().take(FIRST_WORDS).collect();
        if first.len() == FIRST_WORDS && is_again(&mut self.counted.began_with, first.join(" "), AGAIN) {
            self.tips.happened(Moment::WritesTheSame);
        }
    }

    pub(super) fn tips_hear_own(&mut self, command: &str) {
        let has_changed = !self.work.0.is_empty();
        if has_changed && command.trim_start().starts_with("git diff") {
            self.tips.happened(Moment::LooksWithGit);
        }
    }

    /// An event of the main conversation.
    pub(super) fn tips_hear(&mut self, body: &EventBody) {
        match body {
            EventBody::PermissionRequested { access, .. } => {
                self.counted.questions += 1;
                let asks = matches!(self.mode, PermissionMode::Default | PermissionMode::AcceptEdits);
                if asks && self.counted.questions >= MANY {
                    self.tips.happened(Moment::ManyQuestions);
                }
                if let Access::Execute { command, .. } = access
                    && is_again(&mut self.counted.asked_about, command.clone(), AGAIN)
                {
                    self.tips.happened(Moment::SameQuestion);
                }
            }
            EventBody::ToolStarted { call, access: Access::Execute { command, .. }, .. } => {
                self.counted.runs.insert(call.id.clone(), command.clone());
            }
            EventBody::ToolFinished { call_id, result, .. } => {
                if let Some(command) = self.counted.runs.remove(call_id)
                    && result.is_error
                    && is_again(&mut self.counted.failed, command, AGAIN)
                {
                    self.tips.happened(Moment::FailsAgain);
                }
            }
            EventBody::ModelChanged { .. } => {
                self.counted.models += 1;
                // The first one only says which it is.
                if self.counted.models > AGAIN {
                    self.tips.happened(Moment::ChangesModels);
                }
            }
            EventBody::UsageUpdated { usage, context_window, purpose: None, .. }
                if usage.context() * 100 >= context_window * NEARLY_FULL && *context_window > 0 =>
            {
                self.tips.happened(Moment::NearlyFull);
            }
            EventBody::TurnReceipt { receipt, .. } => {
                let has_changed = receipt.files.changed + receipt.files.created + receipt.files.deleted > 0;
                let has_passed =
                    !receipt.checks.is_empty() && receipt.checks.iter().all(|check| check.exit_code == 0);
                self.counted.went_well = has_changed && has_passed;
            }
            EventBody::TurnFinished { outcome, .. } => {
                self.tips.turn_ends();
                if std::mem::take(&mut self.counted.went_well) && *outcome == TurnOutcome::Done {
                    self.tips.went_well();
                }
            }
            _ => {}
        }
    }
}

fn is_again(counted: &mut HashMap<String, usize>, what: String, times: usize) -> bool {
    /// A session can go on for weeks.
    const MOST: usize = 500;
    if counted.len() >= MOST {
        counted.clear();
    }
    let count = counted.entry(what).or_default();
    *count += 1;
    *count >= times
}

enum Named {
    Picture,
    File,
}

/// A path as people write one by hand. No address, and no fraction or date.
fn what_it_names(word: &str) -> Option<Named> {
    let (folder, name) = word.rsplit_once('/').unwrap_or(("", word));
    let (stem, end) = name.rsplit_once('.')?;
    let is_end = (1..=5).contains(&end.len()) && end.chars().all(|sign| sign.is_ascii_alphanumeric());
    if stem.is_empty() || !is_end || word.contains("://") || word.starts_with('@') {
        return None;
    }
    if ["png", "jpg", "jpeg", "gif", "webp"].contains(&end.to_lowercase().as_str()) {
        return Some(Named::Picture);
    }
    (!folder.is_empty() && end.chars().any(|sign| sign.is_ascii_alphabetic())).then_some(Named::File)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_told_from_everything_with_a_dot() {
        for (word, is) in [
            ("src/cart.ts", Some("file")),
            ("./a.rs", Some("file")),
            ("/home/me/shot.PNG", Some("picture")),
            ("shot.png", Some("picture")),
            ("@src/cart.ts", None),
            ("https://example.com/a.html", None),
            ("package.json", None),
            ("1/2.5", None),
            ("and/or", None),
            ("end.", None),
            ("", None),
        ] {
            let named = what_it_names(word).map(|named| match named {
                Named::File => "file",
                Named::Picture => "picture",
            });
            assert_eq!(named, is, "{word}");
        }
    }
}
