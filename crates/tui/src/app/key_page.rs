//! `?` shows the common keys in columns. `/help` adds the other keys and usage notes.

use crate::{
    page::Sheet,
    pages::cell,
    shortcuts::{ACTIONS, Shortcuts},
    style::{ACCENT, TEXT},
    text::{self, Line},
};

struct Binding {
    keys: &'static str,
    label: &'static str,
    note: &'static str,
    common: bool,
}

impl Binding {
    fn first_key(&self) -> &str {
        self.keys.split_once(' ').map_or(self.keys, |(first, _)| first)
    }
}

fn key(keys: &'static str, label: &'static str, note: &'static str) -> Binding {
    Binding { keys, label, note, common: true }
}

fn extra(keys: &'static str, label: &'static str, note: &'static str) -> Binding {
    Binding { keys, label, note, common: false }
}

struct Guide<'a> {
    custom: Vec<(String, &'a str)>,
    defaults: Vec<Binding>,
}

fn defaults(mac: bool) -> Vec<Binding> {
    let paste = if mac { "paste an image" } else { "paste text or an image" };
    let newline = "start a new line";
    vec![
        key("enter", "send", "add to the current task while it's running"),
        key("shift+enter", newline, "or type \\ then press enter"),
        key("tab", "queue a follow-up", "move to the next question when several are waiting"),
        key("esc", "stop or close", ""),
        key(
            "esc esc",
            "clear or go back",
            "↑ restores a cleared prompt. If the prompt is empty, choose an earlier one.",
        ),
        key("up", "browse prompts", "down moves forward"),
        key("/", "show commands", ""),
        key("/context", "show context use", "or click the percentage in the corner"),
        key("@", "find files", "folders work too"),
        key("!", "run a command", "outside the sandbox    tab complete    backspace exit when empty"),
        key("shift+tab", "change the mode", ""),
        key("alt+x twice", "stop all agents", "keep this session open"),
        key("ctrl+o", "show all", "search the conversation or expand a long paste"),
        key("ctrl+c", "stop or exit", "clear the prompt before exiting"),
        key("ctrl+t", "show agents", "open, answer or stop a running agent    again for the steps"),
        key("ctrl+r", "search prompts", ""),
        key("ctrl+g", "open your editor", "ctrl+x ctrl+e does the same"),
        key("cmd+v", "paste text", ""),
        key("ctrl+s", "save draft", "press again at an empty prompt to restore it"),
        key("ctrl+v", paste, ""),
        key("ctrl+b", "run in background", "press twice in tmux"),
        #[cfg(unix)]
        key("ctrl+z", "pause and go to the shell", "type fg to resume"),
        key("alt+p", "change the model", ""),
        key("alt+t", "change how long it thinks", ""),
        key("alt+s", "show or hide steps", ""),
        key("alt+o", "switch views", "normal, verbose or focus"),
        extra("ctrl+p", "show commands", "move up in a multiline prompt · esc restores your draft"),
        extra("drag", "copy selected text", "hold Shift (Option on Mac) to select in the terminal"),
        extra("ctrl+j", newline, ""),
        extra("ctrl+_", "undo typing", ""),
        extra("ctrl+alt+z", "redo typing", ""),
        extra("ctrl+a", "go to the start of the line", ""),
        extra("ctrl+e", "go to the end of the line", ""),
        extra("ctrl+w", "cut a word", ""),
        extra("ctrl+u", "cut to the start of the line", ""),
        extra("ctrl+k", "cut to the end of the line", ""),
        extra("ctrl+y", "paste what you cut", ""),
        extra("pageup", "scroll up a page", "shift+up scrolls one line"),
        extra("pagedown", "scroll down a page", "shift+down scrolls one line"),
        extra("ctrl+n", "go down a line, or to the next prompt", ""),
        extra(":smile:", "type a picture by its name", ""),
        extra("ctrl+l", "redraw the screen", ""),
    ]
}

/// The row of an action of the file, by the key that it has at first. Not every computer has each.
fn row_of<'a>(action: &str, defaults: &'a [Binding]) -> Option<(&'a Binding, &'static str)> {
    let (_, default) = ACTIONS.iter().find(|(name, _)| *name == action)?;
    defaults.iter().find(|entry| entry.first_key() == *default).map(|entry| (entry, *default))
}

/// What people read for an action of the file, everywhere. A command keeps its own name.
pub(crate) fn key_name(action: &str) -> &str {
    row_of(action, &defaults(false)).map_or(action, |(entry, _)| entry.label)
}

fn guide(own: &Shortcuts, mac: bool) -> Guide<'_> {
    let mut defaults = defaults(mac);
    // A rebound key keeps the action's label. A slash command keeps the user's words.
    let mut custom = Vec::new();
    for (mut keys, action) in own.own() {
        let mut label = action;
        if let Some((entry, default)) = row_of(action, &defaults) {
            label = entry.label;
            keys.push_str(&entry.keys[default.len()..]);
        }
        custom.push((keys, label));
    }
    defaults.retain(|entry| {
        (mac || entry.keys != "cmd+v")
            && !custom.iter().any(|(keys, _)| keys.split_whitespace().next() == Some(entry.first_key()))
    });
    Guide { custom, defaults }
}

pub(super) fn help(own: &Shortcuts, has_alt: bool) -> String {
    let mut page = String::new();
    let Guide { custom, defaults } = guide(own, cfg!(target_os = "macos"));
    for (keys, label) in custom {
        if page.is_empty() {
            page.push_str("**Your keys**\n\n| | |\n|---|---|\n");
        }
        page.push_str(&format!("| {} | {} |\n", cell(&keys), cell(label)));
    }
    if !page.is_empty() {
        page.push('\n');
    }
    page.push_str("**Keys**\n\n| | |\n|---|---|\n");
    let mut option = String::new();
    for Binding { keys, label, note, .. } in defaults {
        let table = if !has_alt && keys.contains("alt+") { &mut option } else { &mut page };
        let gap = if note.is_empty() { "" } else { " · " };
        table.push_str(&format!("| {keys} | {label}{gap}{note} |\n"));
    }
    if !option.is_empty() {
        page.push_str("\nTo use these shortcuts, set Option to send Alt (Esc+ or Meta) in your terminal.\n\n| | |\n|---|---|\n");
        page.push_str(&option);
    }
    page
}

/// A key and its words fit into so many cells.
const COLUMN: usize = 33;
const MOST_COLUMNS: usize = 3;

pub fn sheet(own: &Shortcuts, has_alt: bool, width: usize) -> Sheet {
    let Guide { custom, defaults } = guide(own, cfg!(target_os = "macos"));
    let ours = defaults
        .into_iter()
        .filter(|entry| entry.common && (has_alt || !entry.keys.contains("alt+")))
        .map(|entry| (entry.keys.to_owned(), entry.label));
    let all: Vec<_> = custom.into_iter().chain(ours).collect();
    let columns = (width / COLUMN).clamp(1, MOST_COLUMNS);
    let height = all.len().div_ceil(columns);
    let each = width / columns;
    let mut rows = vec![Line::default(); height];
    for (at, column) in all.chunks(height.max(1)).enumerate() {
        let keys = column.iter().map(|(key, _)| text::width(key)).max().unwrap_or(0) + 2;
        let end = if at + 1 == columns { width } else { (at + 1) * each - 1 };
        for (row, (key, does)) in rows.iter_mut().zip(column) {
            row.push(&" ".repeat((at * each).saturating_sub(row.width())), TEXT);
            row.push(&text::shorten(key, each.saturating_sub(1)), ACCENT.bold());
            row.push(&" ".repeat((at * each + keys).saturating_sub(row.width())), TEXT);
            row.push(&text::shorten(does, end.saturating_sub(row.width())), TEXT);
        }
    }
    Sheet { rows, aside: "more in /help".to_owned(), ..Sheet::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A system has 24 to 26 of these keys. In two columns a long name on the right would cut what the keys there do, so
    /// the long ones are in the first half on each of them.
    #[test]
    fn long_names_of_keys_stand_on_the_left_on_every_system() {
        let common: Vec<_> = defaults(true).into_iter().filter(|entry| entry.common).collect();
        let last = common.iter().rposition(|entry| entry.keys.len() > "ctrl+x".len() + 1).unwrap();
        assert!(last < 12, "{} is at {last}", common[last].keys);
    }

    /// F-0648: the paste hints depend on the platform, even after Option starts sending Alt.
    #[test]
    fn a_mac_has_separate_text_and_image_hints() {
        let paste = |mac| {
            guide(&Shortcuts::default(), mac)
                .defaults
                .into_iter()
                .filter(|entry| entry.common && entry.keys.ends_with("+v"))
                .map(|entry| (entry.keys, entry.label))
                .collect::<Vec<_>>()
        };
        assert_eq!(paste(true), [("cmd+v", "paste text"), ("ctrl+v", "paste an image")]);
        assert_eq!(paste(false), [("ctrl+v", "paste text or an image")]);
    }
}
