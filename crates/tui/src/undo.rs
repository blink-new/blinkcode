//! What undo would do, before it does it: what comes back, what stays, and what can't.

use std::collections::BTreeMap;

use blinkcode_protocol::{
    RewindPlan,
    report::{FileRewind, RewindAction},
};

use crate::{
    choices::{self, Choice},
    format,
    style::{BAD, GOOD, SOFT, TEXT, WARN},
    text::{self, Line},
    transcript::ledger,
};

/// The rows of the screen, and which of them carries the mark of the chosen action.
pub fn rows(
    plan: &RewindPlan,
    selected: usize,
    armed: bool,
    width: usize,
    height: usize,
) -> (Vec<Line>, usize) {
    let mut out = vec![Line::new(&title(plan), TEXT.bold())];
    let prompt = text::prose(plan.prompt.trim()).replace('\n', " ");
    out.push(Line::new(&text::shorten(&format!("Back to before “{prompt}"), width.saturating_sub(1)), SOFT));
    if let Some(line) = out.last_mut() {
        line.push("”", SOFT);
    }
    if let Some(prompts) = plan.prompts.filter(|_| height >= ROOMY) {
        let what = match prompts {
            1 => "that prompt and its answer".to_owned(),
            all => format!("{all} prompts and their answers"),
        };
        out.push(Line::new(&format!("The conversation loses {what}"), SOFT));
    }
    out.push(Line::default());

    let choices: Vec<Choice> = choices(plan).into_iter().map(|(choice, _)| choice).collect();
    // What stays and what is lost is always shown; the files that go back share the rest.
    let exceptions = exceptions(plan, width);
    let fixed = out.len() + exceptions.len() + usize::from(!exceptions.is_empty()) + 1 + choices.len();
    let room = height.saturating_sub(fixed).max(1);
    let rows = group(plan);
    let all_listed = rows.len() <= room && plan.files.len() as u64 == plan.file_count;
    let shown = if all_listed { room } else { room.saturating_sub(1) };
    for row in rows.iter().take(shown) {
        out.push(row.line(width));
    }
    let listed: u64 = rows.iter().take(shown).map(|row| row.count as u64).sum();
    let hidden = plan.file_count.saturating_sub(listed);
    if hidden > 0 {
        let more = format!("and {hidden} more {}", if hidden == 1 { "file" } else { "files" });
        out.push(ledger("", SOFT, &more, SOFT, &Line::default(), width));
    }
    if !exceptions.is_empty() {
        out.push(Line::default());
        out.extend(exceptions);
    }
    out.push(Line::default());
    let mark = out.len() + selected;
    out.extend(choices::rows(&choices, selected, armed, width));
    (out, mark)
}

/// One file, or a folder whose files all share one fate.
struct Row<'a> {
    path: std::borrow::Cow<'a, str>,
    file: &'a FileRewind,
    count: usize,
}

/// A lower screen is for the files and the choices alone.
const ROOMY: usize = 12;

/// Files of one folder become one row from this many on.
const FOLD_FROM: usize = 3;

/// Files as rows: single files first, then whole folders, the ones Git doesn't have on top.
fn group(plan: &RewindPlan) -> Vec<Row<'_>> {
    let mut folders: BTreeMap<(&str, u8, bool), Vec<&FileRewind>> = BTreeMap::new();
    for file in &plan.files {
        let folder = file.path.rfind(['/', '\\']).map_or("", |at| &file.path[..=at]);
        folders.entry((folder, file.action as u8, file.not_in_git)).or_default().push(file);
    }
    let mut rows = Vec::new();
    for ((folder, ..), files) in folders {
        if !folder.is_empty() && files.len() >= FOLD_FROM && files[0].action != RewindAction::Revert {
            rows.push(Row { path: folder.into(), file: files[0], count: files.len() });
        } else {
            rows.extend(files.iter().map(|file| Row { path: file.path.as_str().into(), file, count: 1 }));
        }
    }
    rows.sort_by_key(|row| (!row.file.not_in_git, row.file.action != RewindAction::Restore, row.count > 1));
    rows
}

impl Row<'_> {
    fn line(&self, width: usize) -> Line {
        let (verb, style, one, many) = match self.file.action {
            RewindAction::Restore => ("Restore", GOOD, "was deleted", "were deleted"),
            RewindAction::Revert => ("Revert", TEXT, "was changed", "were changed"),
            RewindAction::Remove => ("Remove", TEXT, "is new", "are new"),
        };
        let mut result = Line::default();
        if self.file.not_in_git {
            result.push("not in Git, ", WARN);
        }
        match self.file.lines {
            Some((added, removed)) if self.count == 1 && self.file.action == RewindAction::Revert => {
                result.push(&format!("+{added}"), GOOD);
                result.push(&format!(" −{removed}"), BAD);
            }
            _ if self.count > 1 => result.push(&format!("{} files {many}", self.count), SOFT),
            _ => result.push(one, SOFT),
        }
        ledger(verb, style, &text::exact(&self.path), TEXT, &result, width)
    }
}

fn title(plan: &RewindPlan) -> String {
    let files = match plan.file_count {
        0 => "No file goes back".to_owned(),
        files => format::plural(files as usize, "file goes back", "files go back"),
    };
    match (plan.conflicts.len(), plan.uncovered.len()) {
        (0, 0) => format!("{files}, nothing is lost"),
        (kept, 0) => format!("{files}, {kept} {} yours", if kept == 1 { "stays" } else { "stay" }),
        (0, lost) => format!("{files}, {lost} can't"),
        (kept, lost) => {
            format!("{files}, {kept} {} yours, {lost} can't", if kept == 1 { "stays" } else { "stay" })
        }
    }
}

/// Not said for sure, because nobody can tell who wrote a file.
const MAYBE_YOURS: &str = "changed while a command ran, maybe by you";

fn exceptions(plan: &RewindPlan, width: usize) -> Vec<Line> {
    const MOST: usize = 4;
    let mut out = Vec::new();
    for path in plan.conflicts.iter().take(MOST) {
        let is_unsure = plan.maybe_yours.contains(path);
        let why = Line::new(if is_unsure { MAYBE_YOURS } else { "you changed it since" }, SOFT);
        out.push(ledger("Keep", TEXT, &text::exact(path), TEXT, &why, width));
    }
    for lost in plan.uncovered.iter().take(MOST) {
        let why = Line::new(&text::exact(&lost.reason), SOFT);
        out.push(ledger("Lost", WARN, &text::exact(&lost.path), TEXT, &why, width));
    }
    let hidden = plan.conflicts.len().saturating_sub(MOST) + plan.uncovered.len().saturating_sub(MOST);
    if hidden > 0 {
        out.push(ledger("", SOFT, &format!("and {hidden} more like these"), SOFT, &Line::default(), width));
    }
    out
}

/// What goes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    pub files: bool,
    pub conversation: bool,
    /// The files that somebody else changed since, too.
    pub also_yours: bool,
}

/// The choices, and what each does. The one that does nothing is the last.
pub fn choices(plan: &RewindPlan) -> Vec<(Choice, Option<Way>)> {
    let way = |files, conversation| Some(Way { files, conversation, also_yours: false });
    let mut out = Vec::new();
    let has_files = plan.file_count > 0;
    if has_files {
        out.push((Choice::new("Undo files and conversation", "enter"), way(true, true)));
        out.push((Choice::new("Undo only the files", ""), way(true, false)));
    }
    let hint = if has_files { "" } else { "enter" };
    out.push((Choice::new("Undo only the conversation", hint), way(false, true)));
    if !plan.conflicts.is_empty() {
        let what = if plan.conflicts.len() == 1 { "the one" } else { "those" };
        let whose = if plan.maybe_yours.is_empty() { "you changed" } else { "that may be yours" };
        let all = Way { files: true, conversation: true, also_yours: true };
        out.push((Choice::new(format!("Undo all, also {what} {whose} (a copy is kept)"), ""), Some(all)));
    }
    out.push((Choice::new("Leave everything as it is", "esc"), None));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(count: usize) -> RewindPlan {
        let file = |at: usize| FileRewind {
            path: format!("folder{}/{at}.ts", at % 90),
            action: RewindAction::Restore,
            lines: None,
            not_in_git: false,
        };
        RewindPlan {
            files: (0..count).map(file).collect(),
            file_count: count as u64,
            prompts: Some(3),
            ..RewindPlan::default()
        }
    }

    #[test]
    fn every_file_is_counted_and_the_choices_always_fit() {
        for (count, height) in [(1, 20), (3, 12), (50_000, 20), (50_000, 60), (200, 9)] {
            let plan = plan(count);
            let (rows, mark) = rows(&plan, 0, true, 70, height);
            let text: String = rows.iter().map(|row| format!("{}\n", row.text)).collect();
            assert!(rows.len() <= height, "{count} files in {height} rows\n{text}");
            assert!(rows[mark].text.contains("Undo files and conversation"));
            let number = |line: &str| line.split_whitespace().find_map(|word| word.parse::<u64>().ok());
            let total: u64 = text
                .lines()
                .skip(1)
                .filter(|line| line.contains("Restore") || line.contains(" more "))
                .map(|line| if line.contains("file") { number(line).unwrap_or(1) } else { 1 })
                .sum();
            assert_eq!(total, count as u64, "{text}");
        }
    }
}
