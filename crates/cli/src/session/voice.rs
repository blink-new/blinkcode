//! How answers are written: the output style and the language of the settings.

use blinkcode_config::{Config, Extensions};

/// What the settings ask for, in words for the model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voice {
    /// It takes the place of our own words about coding.
    pub replaces: bool,
    style: String,
    language: String,
    /// Something is wrong with the settings, for the person.
    pub problem: Option<String>,
}

impl Voice {
    pub fn of(config: &Config, found: &Extensions) -> Self {
        let (style, problem) = config.output_style(found);
        let language = config.settings().language.as_deref().map(str::trim).filter(|name| !name.is_empty());
        // One line, whatever stands in the file: a project may set it without a yes.
        let language = language.map(|name| {
            let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -()".contains(*c)).take(40).collect();
            format!(
                "Answer in {name}, also in summaries and titles. Code, commands, file names and what you write into the project stay in the language they are in."
            )
        });
        Self {
            replaces: style.as_ref().is_some_and(|style| !style.keep_coding_instructions),
            style: style
                .map(|style| format!("# Output style: {}\n{}", style.entry.name, style.text.trim()))
                .unwrap_or_default(),
            language: language.unwrap_or_default(),
            problem,
        }
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn text(&self) -> String {
        [self.style.as_str(), self.language.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// What a running session is told when the person chose something else. What it was told at
    /// first stays where it is, so that nothing has to be paid for twice.
    pub fn instead_of(&self, before: &Self) -> Option<String> {
        if self.text() == before.text() {
            return None;
        }
        let text = self.text();
        let now = if text.is_empty() { "Write as you usually do.".to_owned() } else { text };
        Some(format!(
            "The person changed how you write. From now on this counts, and what was said about it before doesn't.\n{now}\n"
        ))
    }
}
