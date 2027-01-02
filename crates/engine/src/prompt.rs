//! What the model is told before the first prompt.
//!
//! The system prompt is the same for the whole session, so that providers can cache it.
//! Everything that is only true here and now is in the opening, which goes in front of the
//! first message and from then on is history like any other.

use std::fmt::Write;

use blinkcode_protocol::{Message, Part, Role};

const PROMPT: &str = include_str!("prompt.md");

/// The parts of a system prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemPrompt {
    /// Used in place of our own words (`--system-prompt`, an agent's definition).
    pub replace: Option<String>,
    /// A few words that help this model family.
    pub for_model: Option<String>,
    /// Added at the end, in this order (`--append-system-prompt`, an output style).
    pub append: Vec<String>,
}

impl SystemPrompt {
    pub fn text(&self) -> String {
        let own = self.replace.as_deref().unwrap_or(PROMPT);
        std::iter::once(own)
            .chain(self.for_model.as_deref().filter(|_| self.replace.is_none()))
            .chain(self.append.iter().map(String::as_str))
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// The state of the world when a session starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opening {
    /// Such as `2026-12-30`.
    pub date: String,
    pub cwd: String,
    /// More folders the person opened for this session.
    pub added_folders: Vec<String>,
    /// Such as `Linux x86_64`.
    pub system: String,
    /// The person's own.
    pub shell: String,
    /// What a command has to do without, where no Bash and no Zsh runs it. A sentence, and empty everywhere else.
    pub plain_shell: String,
    /// Whether a person can answer questions.
    pub attended: bool,
    /// What else the model should know: instruction files, notes, the skills it can load.
    pub more: Vec<String>,
}

/// How every opening begins, which is how it is found again.
const START: &str = "<environment>\n";

impl Opening {
    /// Whether the model of this conversation has read an opening. One that was held in another
    /// program has none.
    pub fn is_in(messages: &[Message]) -> bool {
        let is_opening = |part: &Part| matches!(part, Part::Text { text } if text.starts_with(START));
        messages.iter().any(|message| message.role == Role::User && message.parts.iter().any(is_opening))
    }

    pub fn text(&self) -> String {
        let mut text = String::from(START);
        let mut line = |name: &str, value: &str| {
            if !value.trim().is_empty() {
                writeln!(text, "{name}: {}", value.trim()).ok();
            }
        };
        line("Date", &self.date);
        line("Working folder", &self.cwd);
        line("Also open", &self.added_folders.join(", "));
        line("System", &self.system);
        line("Shell", &self.shell);
        if !self.plain_shell.is_empty() {
            writeln!(text, "{}", self.plain_shell).ok();
        }
        if !self.attended {
            text.push_str(
                "Nobody can answer questions in this run. Decide by yourself, and finish the whole task in one go.\n",
            );
        }
        text.push_str("</environment>");
        for more in self.more.iter().map(|more| more.trim()).filter(|more| !more.is_empty()) {
            write!(text, "\n\n{more}").ok();
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_models::estimate_tokens;

    #[test]
    fn our_own_prompt_is_short_and_names_nothing_that_changes() {
        let prompt = SystemPrompt::default().text();
        let tokens = estimate_tokens(&prompt);
        assert!(tokens < 1_500, "{tokens} tokens");
        for word in ["202", "Date", "git status", "Linux", "macOS"] {
            assert!(!prompt.contains(word), "{word} belongs in the opening");
        }
        assert!(
            prompt.contains("- Commit, amend, rebase,")
                && prompt.contains("- Changes and commits you didn't make belong to the person.")
        );
    }

    /// CC-051, CC-052
    #[test]
    fn the_person_can_replace_the_prompt_or_add_to_it() {
        let added = SystemPrompt {
            append: vec!["From a file.\n".into(), "Inline.".into()],
            for_model: Some("For this family.".into()),
            replace: None,
        };
        assert!(added.text().starts_with("You are Blink Code"));
        assert!(added.text().ends_with("For this family.\n\nFrom a file.\n\nInline."));
        let replaced = SystemPrompt { replace: Some("Only this.".into()), ..added };
        assert_eq!(replaced.text(), "Only this.\n\nFrom a file.\n\nInline.");
    }

    #[test]
    fn the_opening_says_only_what_is_known() {
        let opening = Opening {
            date: "2026-12-30".into(),
            cwd: "/work/shop".into(),
            attended: true,
            more: vec![" \n".into(), "Use tabs.\n".into()],
            ..Opening::default()
        };
        assert_eq!(
            opening.text(),
            "<environment>\nDate: 2026-12-30\nWorking folder: /work/shop\n</environment>\n\nUse tabs."
        );
        assert!(Opening::default().text().contains("Nobody can answer questions"));
        let plain = Opening { plain_shell: "Commands run in `sh`.".into(), more: Vec::new(), ..opening };
        assert!(
            plain.text().ends_with("/work/shop\nCommands run in `sh`.\n</environment>"),
            "{}",
            plain.text()
        );
    }
}
