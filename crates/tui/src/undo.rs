//! What undo would do, before it does it: what comes back, what stays, and what can't.

use blinkcode_protocol::{RewindPlan, report::RewindAction};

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
    out.push(Line::default());

    let choices = choices(plan);
    // What stays and what is lost is always shown; the files that go back share the rest.
    let exceptions = exceptions(plan, width);
    let fixed = out.len() + exceptions.len() + usize::from(!exceptions.is_empty()) + 1 + choices.len();
    let room = height.saturating_sub(fixed).max(1);
    let shown = if plan.file_count as usize > room { room.saturating_sub(1) } else { room };
    for file in plan.files.iter().take(shown) {
        let (verb, style, what) = match file.action {
            RewindAction::Restore => ("Restore", GOOD, "was deleted"),
            RewindAction::Revert => ("Revert", SOFT, ""),
            RewindAction::Remove => ("Remove", SOFT, "was new"),
        };
        let mut result = Line::default();
        if file.action == RewindAction::Revert
            && let Some((added, removed)) = file.lines
        {
            result.push(&format!("+{added}"), GOOD);
            result.push(&format!(" −{removed}"), BAD);
        } else {
            result.push(what, SOFT);
        }
        out.push(ledger(verb, style, &text::exact(&file.path), TEXT, &result, width));
    }
    let hidden = plan.file_count.saturating_sub(shown.min(plan.files.len()) as u64);
    if hidden > 0 {
        let more = format!("and {} more", format::plural(hidden as usize, "file", "files"));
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

fn title(plan: &RewindPlan) -> String {
    let files = format::plural(plan.file_count as usize, "file goes back", "files go back");
    match (plan.conflicts.len(), plan.uncovered.len()) {
        (0, 0) => format!("{files}, nothing is lost"),
        (kept, 0) => format!("{files}, {kept} {} yours", if kept == 1 { "stays" } else { "stay" }),
        (0, lost) => format!("{files}, {lost} can't"),
        (kept, lost) => {
            format!("{files}, {kept} {} yours, {lost} can't", if kept == 1 { "stays" } else { "stay" })
        }
    }
}

fn exceptions(plan: &RewindPlan, width: usize) -> Vec<Line> {
    const MOST: usize = 4;
    let mut out = Vec::new();
    for path in plan.conflicts.iter().take(MOST) {
        let why = Line::new("you changed it since", SOFT);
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

pub fn choices(plan: &RewindPlan) -> Vec<Choice> {
    let mut out =
        vec![Choice::new("Undo files and conversation", "enter"), Choice::new("Undo only the files", "")];
    if !plan.conflicts.is_empty() {
        let what = if plan.conflicts.len() == 1 { "the one" } else { "those" };
        out.push(Choice::new(format!("Undo all, also {what} you changed (a copy is kept)"), ""));
    }
    out.push(Choice::new("Leave everything as it is", "esc"));
    out
}
