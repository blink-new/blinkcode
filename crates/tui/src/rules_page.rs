//! `/permissions`: what the mode does by itself, the rules that count beside it, and where each comes from.

use crate::pages::cell;

/// One rule as it counts now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleRow {
    /// Whose it is, and the file it stands in.
    pub from: String,
    /// In that file. 0: nobody knows, or it stands in none.
    pub line: u32,
    /// `refuses`, `asks` or `allows`.
    pub does: &'static str,
    /// As it was written.
    pub rule: String,
    /// Why it doesn't do what it says.
    pub problem: Option<String>,
}

impl RuleRow {
    fn place(&self) -> String {
        if self.line == 0 { String::new() } else { format!("line {}", self.line) }
    }

    /// For lines that are read aloud.
    pub fn in_words(&self) -> String {
        let more: Vec<String> = [Some(self.place()), self.problem.clone()].into_iter().flatten().collect();
        let more =
            more.iter().filter(|text| !text.is_empty()).map(|text| format!(", {text}")).collect::<String>();
        format!("{} {}: {}{more}", self.does, self.rule, self.from)
    }
}

/// The mode with what it does, then the rules as Markdown, those of one file together.
pub fn page(mode: &str, does: &str, rows: &[RuleRow]) -> String {
    let mut page = format!("**{mode}**\n\n{does}. shift+tab changes the mode\n\n");
    if rows.is_empty() {
        page.push_str("No rules yet. A question that offers \"don't ask again\" adds one\n");
        return page;
    }
    page.push_str(
        "Rules come first. One that refuses beats one that asks, and that beats one that allows\n\n",
    );
    let mut files: Vec<&str> = Vec::new();
    for RuleRow { from, .. } in rows {
        if files.contains(&from.as_str()) {
            continue;
        }
        files.push(from);
        page.push_str(&format!("**{}**\n\n| | | |\n|---|---|---|\n", cell(from)));
        for row in rows.iter().filter(|row| row.from == *from) {
            let more = match &row.problem {
                Some(problem) => format!("**{}**", cell(problem).replace('`', "")),
                None => row.place(),
            };
            // Stars and brackets in a rule are no Markdown.
            let rule = cell(&row.rule).replace('`', "'");
            page.push_str(&format!("| {} | `{rule}` | {more} |\n", row.does));
        }
        page.push('\n');
    }
    page
}
