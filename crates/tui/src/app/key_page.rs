//! `?`: the keys in columns, those that matter most first. `/help` has all of them with more words.

use crate::{
    page::Sheet,
    shortcuts::Shortcuts,
    style::{ACCENT, TEXT},
    text::{self, Line},
};

const KEYS: [(&str, &str); 24] = [
    ("enter", "send"),
    ("shift+enter", "new line"),
    ("tab", "queue a follow-up"),
    ("esc", "stop, or close"),
    ("esc esc", "go back to a prompt"),
    ("up", "earlier prompts"),
    ("/", "commands"),
    ("@", "files"),
    ("!", "run a command"),
    ("shift+tab", "change the mode"),
    ("ctrl+o", "read all of it"),
    ("ctrl+c", "stop, clear, leave"),
    ("ctrl+t", "agents"),
    ("ctrl+r", "search prompts"),
    ("ctrl+g", "open your editor"),
    ("ctrl+v", "paste a picture"),
    ("ctrl+s", "stash the prompt"),
    ("ctrl+b", "run in background"),
    ("ctrl+z", "suspend"),
    ("alt+p", "change the model"),
    ("alt+t", "change the thinking"),
    ("alt+s", "show the steps"),
    ("alt+o", "more or less detail"),
    ("alt+x twice", "stop all agents"),
];

/// A key and its words fit into so many cells.
const COLUMN: usize = 32;
const MOST_COLUMNS: usize = 3;

pub fn sheet(own: &Shortcuts, has_alt: bool, width: usize) -> Sheet {
    let mine = own.own().map(|(keys, does)| (keys, does.to_owned()));
    let ours = KEYS.iter().filter(|(key, _)| has_alt || !key.starts_with("alt+"));
    let all: Vec<(String, String)> =
        mine.chain(ours.map(|(key, does)| ((*key).to_owned(), (*does).to_owned()))).collect();
    let columns = (width / COLUMN).clamp(1, MOST_COLUMNS);
    let height = all.len().div_ceil(columns);
    let each = width / columns;
    let mut rows = vec![Line::default(); height];
    for (at, column) in all.chunks(height.max(1)).enumerate() {
        let keys = column.iter().map(|(key, _)| text::width(key)).max().unwrap_or(0) + 2;
        for (row, (key, does)) in rows.iter_mut().zip(column) {
            row.push(&" ".repeat((at * each).saturating_sub(row.width())), TEXT);
            row.push(&text::shorten(key, each.saturating_sub(1)), ACCENT.bold());
            row.push(&" ".repeat((at * each + keys).saturating_sub(row.width())), TEXT);
            row.push(&text::shorten(does, ((at + 1) * each).saturating_sub(row.width() + 1)), TEXT);
        }
    }
    Sheet { rows, aside: "more in /help".to_owned(), ..Sheet::default() }
}
