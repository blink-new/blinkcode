//! What `/review` can look at: the list behind the command, each row with how much it is.

use std::path::Path;

use blinkcode_tui::Choice;

use super::folder::ago;
use crate::session::reviews::{Subject, base, commits, subject};

/// The rows for what stands behind `/review` so far: nothing, or `--commit` and words of its subject. A row
/// that ends with a space opens the next list.
pub fn list(folder: &Path, query: &str, is_trusted: bool) -> Vec<Choice> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    // Without one there is no list, and the command still works as it is typed.
    runtime.map(|runtime| runtime.block_on(rows(folder, query, is_trusted))).unwrap_or_default()
}

async fn rows(folder: &Path, query: &str, is_trusted: bool) -> Vec<Choice> {
    let row = |subject: Subject, also: &str| Choice {
        detail: [&*size(&subject), also].join(if also.is_empty() { "" } else { "   " }),
        value: subject.asked,
        label: Some(subject.name),
        ..Choice::default()
    };
    if let Some(words) = query.trim_start().strip_prefix("--commit") {
        let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
        let found = commits(folder, words).await.into_iter();
        return found.map(|(subject, at)| row(subject, &ago(now.saturating_sub(at * 1_000)))).collect();
    }
    let mut rows = Vec::new();
    match subject(folder, "--uncommitted", is_trusted).await {
        Ok(found) => rows.push(row(found, "")),
        // Why there is nothing is worth a row: somebody looks for exactly this.
        Err(why) => rows.push(Choice {
            value: "--uncommitted".into(),
            label: Some("What isn't committed".into()),
            detail: why.trim_start_matches("There is nothing to review: ").to_owned(),
            ..Choice::default()
        }),
    }
    if let Some(base) = base(folder).await
        && let Ok(found) = subject(folder, &format!("--base {base}"), is_trusted).await
    {
        // It can be the wrong one.
        rows.push(row(found, "or another: /review and its name"));
    }
    rows.push(Choice {
        value: "--commit ".into(),
        label: Some("One commit".into()),
        detail: "Choose it from a list".into(),
        ..Choice::default()
    });
    rows
}

/// `3 files, +40 −12`
fn size(subject: &Subject) -> String {
    match subject.files {
        0 => String::new(),
        files => {
            let s = if files == 1 { "" } else { "s" };
            format!("{files} file{s}, +{} −{}", subject.added, subject.removed)
        }
    }
}
