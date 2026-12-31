//! The page behind `/secrets`: which keys and passwords there are, for how long, and which commands get them
//! without another question. Never what they are.

use blinkcode_protocol::{Keep, Reach};

use crate::{
    look::signs::GAP,
    page::Sheet,
    style::{SOFT, TEXT, WARN},
    text::{self, Line, wrap},
};

/// A secret that the person gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldSecret {
    /// Of its variable.
    pub name: String,
    pub keep: Keep,
    /// The commands that get it without another question.
    pub allowed: Vec<AllowedCommand>,
}

/// A command the person said yes to: these words, in this folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedCommand {
    pub command: String,
    pub folder: String,
    pub reach: Reach,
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
            for allowed in &secret.allowed {
                let command = text::exact(&allowed.command).replace('\n', " ");
                wrap(&Line::new(&command, TEXT), width, &none, &none, &mut sheet.rows);
                let mut line = Line::new(&format!("in {}", text::exact(&allowed.folder)), SOFT);
                line.push(GAP, SOFT);
                let (words, style) = match &allowed.reach {
                    Reach::Hosts { list } if !list.is_empty() => {
                        (format!("can send it to {}", text::exact(&list.join(", "))), SOFT)
                    }
                    Reach::Nowhere | Reach::Hosts { .. } => ("can't send it".to_owned(), SOFT),
                    Reach::Anywhere => ("can send it anywhere".to_owned(), WARN),
                };
                line.push(&words, style);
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
