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
}

impl HookRow {
    /// For lines that are read aloud.
    pub fn in_words(&self) -> String {
        let off = self.off.as_ref().map(|why| format!(" ({why})")).unwrap_or_default();
        format!("{}: {}{off}. {}", self.when, self.what, self.from)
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
            let off = row.off.as_ref().map(|why| format!("*{}*", literal(why))).unwrap_or_default();
            page.push_str(&format!("| {} | {} | {off} |\n", literal(&row.when), literal(&row.what)));
        }
        page.push('\n');
    }
    page
}
