//! The page behind `/secrets`: which keys and passwords there are, for how long, and which commands get them
//! without another question. Never what they are.

use blinkcode_protocol::Keep;

use crate::{
    look::signs::GAP,
    page::Sheet,
    style::{SOFT, TEXT},
    text::{self, Line, wrap},
};

/// A secret that the person gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldSecret {
    /// Of its variable.
    pub name: String,
    pub keep: Keep,
    /// The commands that get it without another question, each with its folder.
    pub allowed: Vec<(String, String)>,
}

/// `None` until they are known.
#[derive(Debug, Default)]
pub struct HeldSecrets(pub Option<Vec<HeldSecret>>);

impl HeldSecrets {
    pub fn name(&self, at: usize) -> Option<String> {
        self.0.as_ref()?.get(at).map(|secret| secret.name.clone())
    }

    pub fn sheet(&self, width: usize) -> Sheet {
        let mut sheet = Sheet::default();
        let none = Line::default();
        let Some(secrets) = &self.0 else { return sheet };
        if secrets.is_empty() {
            let words = "There are none. The agent asks for one when a command needs it, and never sees it.";
            wrap(&Line::new(words, SOFT), width, &none, &none, &mut sheet.rows);
            return sheet;
        }
        for secret in secrets {
            if !sheet.rows.is_empty() {
                sheet.rows.push(Line::default());
            }
            sheet.choices.push(sheet.rows.len());
            let mut line = Line::new(&format!("${}", text::exact(&secret.name)), TEXT.bold());
            line.push(GAP, SOFT);
            line.push(kept_in_words(secret.keep), SOFT);
            wrap(&line, width, &none, &none, &mut sheet.rows);
            for (command, folder) in &secret.allowed {
                let mut line = Line::new(&text::exact(command).replace('\n', " "), TEXT);
                line.push(GAP, SOFT);
                line.push(&format!("in {}", text::exact(folder)), SOFT);
                wrap(&line, width, &none, &none, &mut sheet.rows);
            }
            if secret.allowed.is_empty() {
                sheet.rows.push(Line::new(
                    &text::shorten("Every command that wants it is a question", width),
                    SOFT,
                ));
            }
        }
        sheet.keys.push(('x', "remove"));
        sheet
    }
}

pub fn kept_in_words(keep: Keep) -> &'static str {
    match keep {
        Keep::Command => "for one command",
        Keep::Session => "until this session ends",
        Keep::Project => "in the keychain, for this project",
    }
}
