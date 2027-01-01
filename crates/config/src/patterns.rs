//! Stars in the lists of places for the sandbox. It can only open and close what is there, so a star stands for the files
//! that fit when a command starts, and at the end of a folder for all of it.

use crate::{
    claude_sandbox::Told,
    jsonc::{Kind, Node},
    merge::find,
    origin::Severity,
};

const CLOSING: [&str; 2] = ["unreadable", "readOnly"];
const OPENING: [&str; 2] = ["writable", "readable"];

/// Whether it stands for more than one place. A folder can have such a name too, as `[slug]` does, so ask for that first.
pub fn is_pattern(place: &str) -> bool {
    place.contains(['*', '?', '['])
}

/// Makes a folder of `~/build/**`, and says what another star can't do. `is_there` is asked for the whole text.
pub(crate) fn settle(root: &mut Node, is_there: impl Fn(&str) -> bool) -> Vec<Told> {
    let mut told = Vec::new();
    for (name, closes) in
        CLOSING.map(|name| (name, true)).into_iter().chain(OPENING.map(|name| (name, false)))
    {
        let Some(Node { kind: Kind::List(items), .. }) = find(root, &format!("sandbox.{name}")) else {
            continue;
        };
        for item in items {
            let Kind::Text(text) = &mut item.kind else { continue };
            let typed = text.clone();
            *text = folder_of(text, closes);
            if !is_pattern(text) || is_there(text) {
                continue;
            }
            let (severity, message) = says(&crate::check::clean(&typed), name, text, closes);
            told.push(Told { severity, line: item.line, message });
        }
    }
    told
}

/// To close all that lies in a folder is to close the folder. To open it is more than `*` says.
fn folder_of(text: &str, closes: bool) -> String {
    let mut rest = text;
    while let Some(less) = rest.strip_suffix("/**").or_else(|| rest.strip_suffix("/*").filter(|_| closes)) {
        rest = less;
    }
    match rest {
        "" if text.starts_with('/') => "/".into(),
        "**" | "*" if closes => ".".into(),
        _ => rest.into(),
    }
}

fn says(typed: &str, name: &str, place: &str, closes: bool) -> (Severity, String) {
    if !closes {
        let message =
            format!("`{typed}` in `sandbox.{name}` opens nothing. Only `/**` at the end of a folder does.");
        return (Severity::Hint, message);
    }
    let first = place.strip_prefix('/').and_then(|rest| rest.split('/').next());
    if first.is_some_and(is_pattern) {
        let message = format!(
            "`{typed}` in `sandbox.{name}` closes only what lies in the project, because no folder stands before its first star."
        );
        return (Severity::Once, message);
    }
    let message = format!(
        "`{typed}` in `sandbox.{name}` closes the files that are there when a command starts. One that a command makes is open to it."
    );
    (Severity::Hint, message)
}

#[cfg(test)]
mod tests {
    use super::folder_of;

    #[test]
    fn a_star_at_the_end_is_the_folder() {
        for (text, closes, opens) in [
            ("~/build/**", "~/build", "~/build"),
            ("~/build/**/*", "~/build", "~/build/**/*"),
            ("vendor/*", "vendor", "vendor/*"),
            ("**", ".", "**"),
            ("/**", "/", "/"),
            ("**/*.lock", "**/*.lock", "**/*.lock"),
            ("a/b", "a/b", "a/b"),
        ] {
            assert_eq!([folder_of(text, true), folder_of(text, false)], [closes, opens], "{text}");
        }
    }
}
