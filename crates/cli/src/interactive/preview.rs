//! The change a question asks about, worked out from the file as it is now, so that it is shown
//! with its place and the lines around it.

use std::{
    io::{ErrorKind, Read},
    path::Path,
    time::Duration,
};

use blinkcode_protocol::{Access, EventBody, ToolCall, may_look};
use serde_json::Value;

/// Larger files aren't read for a glance.
const LARGEST: u64 = 2 * 1024 * 1024;
/// A folder on a sleeping disk must not hold up the question.
const PATIENCE: Duration = Duration::from_millis(200);

#[derive(Debug, PartialEq)]
pub struct Change {
    /// As a unified diff.
    pub text: String,
    /// The file isn't there yet.
    pub is_new: bool,
}

/// The question's id, the file and the change. `None` when this isn't about
/// one file, when the edit can't be found in it, or when the file is on another computer: whether we go there is what is
/// being asked. Then the question shows what was asked for.
pub async fn of(body: &EventBody) -> Option<(String, String, Change)> {
    let EventBody::PermissionRequested { request_id, call, access: Access::Write { paths }, .. } = body
    else {
        return None;
    };
    // Behind a link the place it leads to stands last, and that is the one a yes is for.
    let (name, place) = (paths.first()?, paths.last().filter(|place| may_look(place))?);
    let (name, place, call) = (name.display().to_string(), place.clone(), call.clone());
    let work = tokio::task::spawn_blocking(move || change(&place, &call));
    let change = tokio::time::timeout(PATIENCE, work).await.ok()?.ok()??;
    Some((request_id.clone(), name, change))
}

fn change(place: &Path, call: &ToolCall) -> Option<Change> {
    let arguments: Value = serde_json::from_str(&call.arguments).ok()?;
    let (mut before, mut is_new) = (String::new(), false);
    match blinkcode_tools::open_in_place(place) {
        Ok(file) if file.metadata().is_ok_and(|about| about.is_file() && about.len() <= LARGEST) => {
            file.take(LARGEST).read_to_string(&mut before).ok()?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => is_new = true,
        _ => return None,
    }
    let after = match arguments["content"].as_str() {
        Some(content) => content.to_owned(),
        None => match arguments["edits"].as_array() {
            Some(edits) => edits.iter().try_fold(before.clone(), |text, edit| replaced(&text, edit))?,
            None => replaced(&before, &arguments)?,
        },
    };
    Some(Change { text: blinkcode_tools::compare::unified(&before, &after, 3, None), is_new })
}

/// Only an edit that stands in the file exactly, and once, or that is for all places. The tool
/// can do more, but a guess here would show something that doesn't happen.
fn replaced(text: &str, edit: &Value) -> Option<String> {
    let (old, new) = (edit["old_string"].as_str()?, edit["new_string"].as_str()?);
    if old.is_empty() {
        return text.is_empty().then(|| new.to_owned());
    }
    match text.matches(old).count() {
        0 => None,
        _ if edit["replace_all"] == true => Some(text.replace(old, new)),
        1 => Some(text.replacen(old, new, 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn change_of(text: &str, arguments: Value) -> Option<String> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().canonicalize().unwrap().join("a.txt");
        std::fs::write(&path, text).unwrap();
        let call = ToolCall { id: "c".into(), name: "Edit".into(), arguments: arguments.to_string() };
        let is_there = change(&path, &call).inspect(|change| assert!(!change.is_new));
        std::fs::remove_file(&path).unwrap();
        assert!(change(&path, &call).is_none_or(|change| change.is_new));
        is_there.map(|change| change.text)
    }

    #[test]
    fn the_change_has_its_place_and_what_stands_around_it() {
        let text = "1\n2\n3\n4\nold\n6\n7\n8\n9\n";
        let shown = change_of(text, json!({"old_string": "old", "new_string": "new"})).unwrap();
        assert!(shown.contains("@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-old\n+new\n 6\n 7\n 8\n"), "{shown}");
        let whole = change_of("a\nb\n", json!({"content": "a\nc\n"})).unwrap();
        assert!(whole.contains(" a\n-b\n+c\n"), "{whole}");
    }

    /// A command can change where a link leads while the question is open. What is shown is what a yes is for.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_place_that_was_judged_is_shown_and_no_link_followed() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for (name, text) in [("harmless", "a\nproject\n"), ("judged", "a\nhome\n")] {
            std::fs::write(root.join(name), text).unwrap();
        }
        std::os::unix::fs::symlink("harmless", root.join("link")).unwrap();
        let edit = json!({"old_string": "a", "new_string": "b"}).to_string();
        let ask = |paths: Vec<std::path::PathBuf>| EventBody::PermissionRequested {
            request_id: "r".into(),
            call: ToolCall { id: "c".into(), name: "Edit".into(), arguments: edit.clone() },
            access: Access::Write { paths },
            reason: String::new(),
            suggested_rule: None,
            destructive: false,
            by_mode: false,
        };
        let (_, name, change) = of(&ask(vec![root.join("link"), root.join("judged")])).await.unwrap();
        let change = change.text;
        assert!(name.ends_with("link") && change.contains("home") && !change.contains("project"), "{change}");
        assert_eq!(of(&ask(vec![root.join("link")])).await, None, "a link that came later is not followed");
    }

    #[test]
    fn what_cannot_be_told_is_not_guessed() {
        for edit in [
            json!({"old_string": "gone", "new_string": "x"}),
            json!({"old_string": "a", "new_string": "x"}),
            json!({"command": "ls"}),
        ] {
            assert_eq!(change_of("a\na\n", edit), None);
        }
        let all = json!({"old_string": "a", "new_string": "x", "replace_all": true});
        assert!(change_of("a\na\n", all).unwrap().contains("+x\n+x\n"));
    }
}
