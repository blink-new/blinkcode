//! Keys as other agents keep them. The file of Claude Code (`keybindings.json`) and that of OpenCode
//! (`keybinds`) can take the place of ours as they are, or as a link to them.

use serde_json::Value;

/// A line of our own file: the keys, and what they do. `None` is nothing.
pub type Entry = (String, Option<String>);

/// What Claude Code calls it, and what we call it.
const CLAUDE_CODE: &[(&str, &str)] = &[
    ("chat:cycleMode", "mode"),
    ("chat:modelPicker", "model"),
    ("chat:thinkingToggle", "effort"),
    ("chat:externalEditor", "editor"),
    ("chat:stash", "aside"),
    ("chat:newline", "new-line"),
    ("chat:undo", "take-back"),
    ("chat:clearInput", "redraw"),
    ("chat:clearScreen", "redraw"),
    ("app:redraw", "redraw"),
    ("app:toggleTranscript", "read"),
    ("history:search", "history"),
    ("task:background", "background"),
];

/// The same for OpenCode, with the names it had before.
const OPENCODE: &[(&str, &str)] = &[
    ("command.palette.show", "commands"),
    ("command_list", "commands"),
    ("prompt.editor", "editor"),
    ("editor_open", "editor"),
    ("model.list", "model"),
    ("model_list", "model"),
    ("variant.cycle", "effort"),
    ("variant_cycle", "effort"),
    ("variant.list", "effort"),
    ("agent.cycle", "mode"),
    ("agent_cycle", "mode"),
    ("session.background", "background"),
    ("session.find", "read"),
    ("prompt.stash", "aside"),
    ("prompt.stash.pop", "aside"),
    ("input.newline", "new-line"),
    ("input_newline", "new-line"),
    ("input.undo", "take-back"),
    ("input_undo", "take-back"),
    ("app.clear", "redraw"),
    ("terminal.suspend", "pause"),
    ("terminal_suspend", "pause"),
    ("session.tab.next_unread", "next"),
    ("app.exit", "/exit"),
    ("app_exit", "/exit"),
    ("help.show", "/help"),
    ("theme.switch", "/theme"),
    ("theme_list", "/theme"),
    ("opencode.status", "/status"),
    ("status_view", "/status"),
    ("session.export", "/export"),
    ("session_export", "/export"),
    ("session.new", "/new"),
    ("session_new", "/new"),
    ("session.list", "/resume"),
    ("session_list", "/resume"),
    ("session.fork", "/fork"),
    ("session_fork", "/fork"),
    ("session.compact", "/compact"),
    ("session_compact", "/compact"),
    ("session.undo", "/undo"),
    ("messages_undo", "/undo"),
    ("session.redo", "/redo"),
    ("messages_redo", "/redo"),
    ("messages.copy", "/copy"),
    ("messages_copy", "/copy"),
    ("diff.open", "/diff"),
    ("mcp.list", "/mcp"),
    ("usage.show", "/usage"),
];

/// Their file in our words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Foreign {
    /// Whose it is.
    pub from: &'static str,
    pub entries: Vec<Entry>,
    /// What there is only over there.
    pub only_there: Vec<String>,
}

/// `None` when the file is one of ours.
pub fn read(text: &str) -> Option<Foreign> {
    let file: Value = serde_json::from_str(text).ok()?;
    if let Some(blocks) = file.get("bindings").and_then(Value::as_array) {
        return Some(of_claude_code(blocks));
    }
    let keybinds = file.get("keybinds").and_then(Value::as_object)?;
    let mut out = Foreign { from: "OpenCode", ..Foreign::default() };
    let leader = keybinds.get("leader").map(keys_of).and_then(|keys| keys.into_iter().next());
    let leader = leader.unwrap_or_else(|| "ctrl+x".to_owned());
    for (name, value) in keybinds.iter().filter(|(name, _)| *name != "leader") {
        let keys = keys_of(value);
        let Some((_, ours)) = OPENCODE.iter().find(|(theirs, _)| theirs == name) else {
            // A key that is only taken away there takes nothing away here.
            out.only_there.extend((!keys.is_empty()).then(|| name.clone()));
            continue;
        };
        if keys.is_empty() {
            let ours = crate::shortcuts::ACTIONS.iter().find(|(action, ..)| action == ours);
            out.entries.extend(ours.map(|(_, key, _)| ((*key).to_owned(), None)));
        }
        let keys = keys.into_iter().map(|key| match key.split_once("<leader>") {
            Some((_, rest)) => format!("{leader} {rest}"),
            None => key,
        });
        out.entries.extend(keys.map(|key| (key, Some((*ours).to_owned()))));
    }
    out.settle();
    Some(out)
}

fn of_claude_code(blocks: &[Value]) -> Foreign {
    let mut out = Foreign { from: "Claude Code", ..Foreign::default() };
    for block in blocks {
        // The keys of its dialogs and lists. Ours have keys that never change.
        let is_everywhere =
            matches!(block["context"].as_str(), Some("Global" | "Chat" | "Task" | "Transcript") | None);
        for (keys, action) in block["bindings"].as_object().into_iter().flatten() {
            let ours = match action.as_str() {
                None if is_everywhere => None,
                None => continue,
                Some(action) => {
                    let command = action.strip_prefix("command:").map(|name| format!("/{name}"));
                    let known = || CLAUDE_CODE.iter().find(|(theirs, _)| *theirs == action);
                    let ours = command.or_else(|| known().map(|(_, ours)| (*ours).to_owned()));
                    if ours.is_none() || !is_everywhere {
                        out.only_there.push(action.to_owned());
                        continue;
                    }
                    ours
                }
            };
            out.entries.push((keys.clone(), ours));
        }
    }
    out.settle();
    out
}

impl Foreign {
    /// Both have contexts, in which a key can do the same thing twice.
    fn settle(&mut self) {
        let mut seen = Vec::new();
        self.entries.retain(|entry| {
            !seen.contains(entry) && {
                seen.push(entry.clone());
                true
            }
        });
        self.only_there.sort();
        self.only_there.dedup();
    }

    /// One line for all that has no counterpart here.
    pub fn problem(&self) -> Option<String> {
        const NAMED: usize = 3;
        let count = self.only_there.len();
        let named = self.only_there.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
        let rest = if count > NAMED { format!(" and {} more", count - NAMED) } else { String::new() };
        (count > 0)
            .then(|| format!("Only {} has this, so its keys do nothing here: {named}{rest}", self.from))
    }
}

/// `"ctrl+k,ctrl+p"`, `["ctrl+k", …]`, `{"key": …}`, and `false` or `"none"` for no key.
fn keys_of(value: &Value) -> Vec<String> {
    match value {
        Value::String(keys) => {
            let keys = keys.split(',').map(str::trim);
            keys.filter(|key| !key.is_empty() && *key != "none").map(str::to_owned).collect()
        }
        Value::Array(all) => all.iter().flat_map(keys_of).collect(),
        Value::Object(one) => one.get("key").map(keys_of).unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(keys: &str, does: &str) -> Entry {
        (keys.to_owned(), (!does.is_empty()).then(|| does.to_owned()))
    }

    /// The examples of its own pages.
    #[test]
    fn claude_codes_file_is_read() {
        let text = r#"{
            "$schema": "https://www.schemastore.org/claude-code-keybindings.json",
            "bindings": [
                {"context": "Chat", "bindings": {
                    "ctrl+e": "chat:externalEditor", "ctrl+s": null, "meta+g": "command:compact",
                    "meta+o": "chat:fastMode"}},
                {"context": "Global", "bindings": {"ctrl+e": "chat:externalEditor"}},
                {"context": "Confirmation", "bindings": {"y": "confirm:yes", "n": null}}
            ]}"#;
        let mut read = read(text).unwrap();
        read.entries.sort();
        assert_eq!(
            read.entries,
            [entry("ctrl+e", "editor"), entry("ctrl+s", ""), entry("meta+g", "/compact")]
        );
        assert_eq!(
            read.problem().unwrap(),
            "Only Claude Code has this, so its keys do nothing here: chat:fastMode, confirm:yes"
        );
    }

    #[test]
    fn opencodes_file_is_read() {
        let text = r#"{"theme": "x", "keybinds": {
            "leader": "ctrl+space", "command.palette.show": "ctrl+k, alt+k", "model.list": "<leader>m",
            "session.new": ["f2", {"key": "f3", "preventDefault": false}], "prompt.stash": "none",
            "input_undo": false, "app.debug": false, "session.pin.toggle": "ctrl+f"}}"#;
        let mut read = read(text).unwrap();
        read.entries.sort();
        let mut wanted = vec![
            entry("alt+k", "commands"),
            entry("ctrl+k", "commands"),
            entry("ctrl+space m", "model"),
            entry("f2", "/new"),
            entry("f3", "/new"),
            entry("ctrl+s", ""),
            entry("ctrl+_", ""),
        ];
        wanted.sort();
        assert_eq!(read.entries, wanted);
        assert_eq!(read.only_there, ["session.pin.toggle"]);
        // Without a leader of one's own it is theirs.
        let text = r#"{"keybinds": {"editor_open": "<leader>e"}}"#;
        assert_eq!(super::read(text).unwrap().entries, [entry("ctrl+x e", "editor")]);
    }

    #[test]
    fn our_own_file_is_none_of_theirs() {
        assert_eq!(read(r#"{"ctrl+e": "editor"}"#), None);
        assert_eq!(read("not json"), None);
    }
}
