//! The change a question asks about, worked out from the file as it is now, so that it is shown
//! with its place and the lines around it.

use std::{fs, path::Path, time::Duration};

use blinkcode_protocol::{Access, EventBody, ToolCall};
use serde_json::Value;
use similar::TextDiff;

/// Larger files aren't read for a glance.
const LARGEST: u64 = 2 * 1024 * 1024;
/// A folder on a sleeping disk must not hold up the question.
const PATIENCE: Duration = Duration::from_millis(200);

/// The question's id, the file and the change as a unified diff. `None` when this isn't about
/// one file, or when the edit can't be found in it: then the question shows what was asked for.
pub async fn of(body: &EventBody) -> Option<(String, String, String)> {
    let EventBody::PermissionRequested { request_id, call, access: Access::Write { paths }, .. } = body
    else {
        return None;
    };
    // Behind a link the place it leads to is named second.
    let path = paths.first()?;
    let (path, call) = (path.clone(), call.clone());
    let name = path.display().to_string();
    let work = tokio::task::spawn_blocking(move || change(&path, &call));
    let change = tokio::time::timeout(PATIENCE, work).await.ok()?.ok()??;
    Some((request_id.clone(), name, change))
}

fn change(path: &Path, call: &ToolCall) -> Option<String> {
    let arguments: Value = serde_json::from_str(&call.arguments).ok()?;
    let before = match fs::metadata(path) {
        Ok(file) if file.is_file() && file.len() <= LARGEST => fs::read_to_string(path).ok()?,
        Ok(_) => return None,
        Err(_) => String::new(),
    };
    let after = match arguments["content"].as_str() {
        Some(content) => content.to_owned(),
        None => match arguments["edits"].as_array() {
            Some(edits) => edits.iter().try_fold(before.clone(), |text, edit| replaced(&text, edit))?,
            None => replaced(&before, &arguments)?,
        },
    };
    let diff = TextDiff::from_lines(&before, &after);
    Some(diff.unified_diff().context_radius(3).to_string())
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
        let path = folder.path().join("a.txt");
        fs::write(&path, text).unwrap();
        change(&path, &ToolCall { id: "c".into(), name: "Edit".into(), arguments: arguments.to_string() })
    }

    #[test]
    fn the_change_has_its_place_and_what_stands_around_it() {
        let text = "1\n2\n3\n4\nold\n6\n7\n8\n9\n";
        let shown = change_of(text, json!({"old_string": "old", "new_string": "new"})).unwrap();
        assert!(shown.contains("@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-old\n+new\n 6\n 7\n 8\n"), "{shown}");
        let whole = change_of("a\nb\n", json!({"content": "a\nc\n"})).unwrap();
        assert!(whole.contains(" a\n-b\n+c\n"), "{whole}");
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
