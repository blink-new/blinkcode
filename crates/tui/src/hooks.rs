//! `/hooks`: what runs beside the work, when, and by whose word.

use crate::pages::literal;

/// What the words of a hook to the model begin with.
pub const FROM_A_HOOK: &str = "From a hook";

/// One hook as the settings have it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookRow {
    /// Whose it is, and the file it stands in.
    pub from: String,
    /// The moment and what it is for: `PreToolUse Bash`.
    pub when: String,
    /// The command line or the address.
    pub what: String,
    /// Why it doesn't run.
    pub off: Option<String>,
    /// It can answer a permission question, and somebody else than the person wrote it.
    pub answers: bool,
}

impl HookRow {
    /// For lines that are read aloud.
    pub fn in_words(&self) -> String {
        let note = self.note().map(|note| format!(" ({note})")).unwrap_or_default();
        format!("{}: {}{note}. {}", self.when, self.what, self.from)
    }

    /// One that doesn't run answers nothing.
    fn note(&self) -> Option<&str> {
        self.off.as_deref().or(self.answers.then_some("can answer permission questions"))
    }
}

/// All of them as Markdown, those of one file together.
pub fn page(rows: &[HookRow]) -> String {
    if rows.is_empty() {
        return "No hooks run in this session\n".to_owned();
    }
    let mut page = String::new();
    let mut files: Vec<&str> = Vec::new();
    for HookRow { from, .. } in rows {
        if files.contains(&from.as_str()) {
            continue;
        }
        files.push(from);
        page.push_str(&format!("**{}**\n\n| | | |\n|---|---|---|\n", literal(from)));
        for row in rows.iter().filter(|row| row.from == *from) {
            let note = row.note().map(|note| format!("*{}*", literal(note))).unwrap_or_default();
            page.push_str(&format!("| {} | {} | {note} |\n", literal(&row.when), literal(&row.what)));
        }
        page.push('\n');
    }
    page
}
