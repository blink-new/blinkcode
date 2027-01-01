//! What undo would do, before it does it: what comes back, what stays, and what can't.

use std::collections::BTreeMap;

use blinkcode_protocol::{
    RewindPlan,
    message::BROUGHT,
    report::{FileRewind, RewindAction},
};

use crate::{
    choices::{self, Choice, Keyboard},
    format,
    look::frame::ledger,
    style::{BAD, GOOD, SOFT, TEXT, WARN},
    text::{self, Line},
};

/// The rows of the screen, and which of them carries the mark of the chosen action.
pub fn rows(
    (plan, is_chosen): (&RewindPlan, bool),
    selected: usize,
    (armed, keyboard): (bool, Keyboard),
    width: usize,
    height: usize,
) -> (Vec<Line>, usize) {
    let choices = choices(plan, is_chosen);
    let only_new = plan.new_work.as_ref().map(|new| RewindPlan {
        files: new.files.clone(),
        file_count: new.file_count,
        ignored: 0,
        ..plan.clone()
    });
    let plan = only_new.as_ref().unwrap_or(plan);
    // What stays and what is lost is always shown; the files that go back share the rest.
    let exceptions = exceptions(plan, width);
    let keys = if height >= choices::FOR_KEYS { 2 } else { 0 };
    let ignored = usize::from(plan.ignored > 0);
    let prompts = usize::from(plan.prompts.is_some_and(|prompts| prompts > 1));
    let asked =
        4 + prompts + ignored + exceptions.len() + usize::from(!exceptions.is_empty()) + choices.len() + keys;
    // Air is the first thing to go in a low window: one row is for the files.
    let has_air = asked < height;
    let air = |out: &mut Vec<Line>| {
        if has_air {
            out.push(Line::default());
        }
    };
    let mut out = vec![Line::new(&title(plan), TEXT.bold())];
    if plan.new_work.is_some() {
        out.push(Line::new(&text::shorten("After that, another /redo brings this work back", width), SOFT));
    } else {
        // It is the beginning of what the model reads, with our marks around a paste.
        let prompt = text::prose(plan.prompt.replace(BROUGHT.0, "").trim()).replace('\n', " ");
        let line = format!("Back to before “{prompt}");
        out.push(Line::new(&text::shorten(&line, width.saturating_sub(1)), SOFT));
        if let Some(line) = out.last_mut() {
            line.push("”", SOFT);
        }
    }
    if let Some(prompts) = plan.prompts.filter(|prompts| *prompts > 1 && has_air) {
        out.push(Line::new(&format!("The conversation loses {prompts} prompts and their answers"), SOFT));
    }
    air(&mut out);

    let fixed = if has_air { asked } else { out.len() + ignored + exceptions.len() + choices.len() + keys };
    let room = height.saturating_sub(fixed).max(1);
    let rows = group(plan);
    let all: usize = rows.iter().map(|row| row.count).sum();
    let all_listed = rows.len() <= room && all as u64 == known(plan);
    let shown = if all_listed { room } else { room.saturating_sub(1) };
    for row in rows.iter().take(shown) {
        out.push(row.line(width));
    }
    let listed: u64 = rows.iter().take(shown).map(|row| row.count as u64).sum();
    let hidden = known(plan).saturating_sub(listed);
    if hidden > 0 {
        let more = format!("and {hidden} more {}", if hidden == 1 { "file" } else { "files" });
        out.push(ledger("", SOFT, &more, SOFT, &Line::default(), width));
    }
    if plan.ignored > 0 {
        let more = format!("and {}", format::plural(plan.ignored as usize, "ignored file", "ignored files"));
        let key = Line::new("ctrl+o names", SOFT);
        out.push(ledger("", SOFT, &more, SOFT, &key, width));
    }
    if !exceptions.is_empty() {
        air(&mut out);
        out.extend(exceptions);
    }
    air(&mut out);
    let mark = out.len() + selected;
    out.extend(choices::rows(&choices, selected, armed, width));
    choices::end(
        &mut out,
        keyboard.keys(("choose", "leave as it is"), choices::NOTHING, armed, width),
        height,
    );
    (out, mark)
}

/// One file, or a folder whose files all share one fate.
struct Row<'a> {
    path: std::borrow::Cow<'a, str>,
    file: &'a FileRewind,
    count: usize,
}

/// Files of one folder become one row from this many on.
const FOLD_FROM: usize = 3;

/// Files as rows: single files first, then whole folders, the ones Git doesn't have on top.
fn group(plan: &RewindPlan) -> Vec<Row<'_>> {
    let mut folders: BTreeMap<(&str, u8, bool), Vec<&FileRewind>> = BTreeMap::new();
    for file in plan.files.iter().filter(|file| !file.is_ignored) {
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

/// Files that go back and that a person knows of. Ignored ones go back too, and are not counted.
pub fn known(plan: &RewindPlan) -> u64 {
    plan.file_count.saturating_sub(plan.ignored)
}

/// Every file by its name, for the page. The plan has only the first of very many.
pub fn names(plan: &RewindPlan) -> String {
    let list = |is_ignored: bool| {
        let files = plan.files.iter().filter(move |file| file.is_ignored == is_ignored);
        files.map(|file| format!("- `{}`\n", text::exact(&file.path).replace('`', "'"))).collect::<String>()
    };
    let mut out = list(false);
    if plan.ignored > 0 {
        out.push_str(&format!("\n**Ignored by Git**\n\n{}", list(true)));
    }
    let hidden = plan.file_count.saturating_sub(plan.files.len() as u64);
    if hidden > 0 {
        out.push_str(&format!("\nand {}\n", format::plural(hidden as usize, "more file", "more files")));
    }
    out
}

fn title(plan: &RewindPlan) -> String {
    if let Some(new) = &plan.new_work {
        return match new.file_count + new.prompts + new.commands {
            0 => "You changed what the redo would bring back".to_owned(),
            _ => format!("{} since then would go", new.in_words()),
        };
    }
    if plan.file_count == 0 && plan.conflicts.is_empty() && plan.uncovered.is_empty() {
        let is_sure = plan.notes.is_empty();
        return if is_sure { "No file changed since then" } else { "No file goes back" }.to_owned();
    }
    let files = match known(plan) {
        0 if plan.ignored > 0 => {
            format::plural(plan.ignored as usize, "ignored file goes back", "ignored files go back")
        }
        files => format::plural(files as usize, "file goes back", "files go back"),
    };
    match (plan.conflicts.len(), plan.uncovered.len()) {
        (0, 0) => files,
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
        let why = Line::with_code(&text::exact(&lost.reason), SOFT);
        out.push(ledger("Lost", WARN, &text::exact(&lost.path), TEXT, &why, width));
    }
    let hidden = plan.conflicts.len().saturating_sub(MOST) + plan.uncovered.len().saturating_sub(MOST);
    if hidden > 0 {
        out.push(ledger("", SOFT, &format!("and {hidden} more like these"), SOFT, &Line::default(), width));
    }
    for note in &plan.notes {
        let none = Line::default();
        text::wrap(&Line::with_code(&text::prose(note), SOFT), width, &none, &none, &mut out);
    }
    out
}

/// What an answer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Go {
        files: bool,
        conversation: bool,
        /// Also what the person changed since. A copy of that is kept.
        overwrite: bool,
    },
    /// Show the earlier prompts, to go back to one of them.
    Further,
    Leave,
}

/// The answers, the likeliest first and the way out last. One whose prompt `is_chosen` came from the list.
pub fn answers(plan: &RewindPlan, is_chosen: bool) -> Vec<(Choice, Act)> {
    let go = |files, conversation, overwrite| Act::Go { files, conversation, overwrite };
    let mut out = Vec::new();
    if plan.new_work.is_some() {
        out.push((Choice::new("Redo all the same", ""), go(true, true, false)));
    } else if plan.file_count == 0 && plan.conflicts.is_empty() {
        out.push((Choice::new("Go back to there", ""), go(true, true, false)));
    } else {
        out.push((Choice::new("Undo files and conversation", ""), go(true, true, false)));
        out.push((Choice::new("Undo only the files", ""), go(true, false, false)));
        out.push((Choice::new("Undo only the conversation", ""), go(false, true, false)));
    }
    if !plan.conflicts.is_empty() {
        let what = if plan.conflicts.len() == 1 { "the one" } else { "those" };
        let whose = if plan.maybe_yours.is_empty() { "you changed" } else { "that may be yours" };
        let verb = if plan.new_work.is_some() { "Redo" } else { "Undo" };
        let label = format!("{verb} all, also {what} {whose} (a copy is kept)");
        out.push((Choice::new(label, ""), go(true, true, true)));
    }
    if !plan.is_only && plan.new_work.is_none() {
        let label = if is_chosen { "Choose another prompt" } else { "Go back further" };
        out.push((Choice::new(label, ""), Act::Further));
    }
    out.push((Choice::new("Leave everything as it is", "esc"), Act::Leave));
    out
}

pub fn choices(plan: &RewindPlan, is_chosen: bool) -> Vec<Choice> {
    answers(plan, is_chosen).into_iter().map(|(choice, _)| choice).collect()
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
            is_ignored: false,
        };
        RewindPlan {
            files: (0..count).map(file).collect(),
            file_count: count as u64,
            prompts: Some(3),
            ..RewindPlan::default()
        }
    }

    /// What commands did in a home folder isn't known, and that is no loss. With one prompt there is no other.
    #[test]
    fn a_note_is_a_sentence_and_no_loss() {
        let note =
            "Changes made by commands can't be undone here, because this is your home folder. Edits can.";
        let plan = RewindPlan { notes: vec![note.into()], is_only: true, ..plan(1) };
        for width in [40, 100] {
            let (rows, _) = rows((&plan, false), 0, (true, Keyboard::Question), width, 30);
            let text: Vec<&str> = rows.iter().map(|row| row.text.trim()).collect();
            assert_eq!(text[0], "1 file goes back");
            assert!(text.join(" ").contains(note), "{text:?}");
            assert!(!text.iter().any(|row| row.contains("Lost") || row.contains("further")), "{text:?}");
        }
        assert_eq!(title(&RewindPlan { file_count: 0, files: Vec::new(), ..plan }), "No file goes back");
    }

    /// They go back as well, but nobody has to read their names.
    #[test]
    fn ignored_files_are_one_row() {
        let mut plan = plan(5);
        for file in &mut plan.files[2..] {
            (file.is_ignored, file.path) = (true, "__pycache__/a.pyc".into());
        }
        plan.ignored = 3;
        let (rows, _) = rows((&plan, false), 0, (true, Keyboard::Question), 70, 20);
        let text: String = rows.iter().map(|row| format!("{}\n", row.text)).collect();
        assert!(text.starts_with("2 files go back\n"), "{text}");
        assert!(
            text.contains("folder1/1.ts")
                && text.contains("and 3 ignored files")
                && text.contains("ctrl+o names"),
            "{text}"
        );
        assert!(!text.contains("pyc"), "{text}");
        (plan.files, plan.file_count, plan.ignored) = (Vec::new(), 1, 1);
        assert_eq!(title(&plan), "1 ignored file goes back");
    }

    #[test]
    fn every_file_is_counted_and_the_choices_always_fit() {
        for (count, height) in [(1, 20), (3, 12), (50_000, 20), (50_000, 60), (200, 9)] {
            let plan = plan(count);
            let (rows, mark) = rows((&plan, false), 0, (true, Keyboard::Question), 70, height);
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
