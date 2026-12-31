//! Which files the list after `@` offers, and in which order.

use crate::changes::holds_secrets;

/// It stands in the list without being asked for. Names with a dot don't, but for those that people mean when
/// they speak of their project, and neither does a file with keys or passwords.
pub fn is_usual(name: &str) -> bool {
    let is_meant = |part: &str| part == ".github" || part.starts_with(".env.");
    !holds_secrets(name) && name.split('/').all(|part| !part.starts_with('.') || is_meant(part))
}

/// Whether somebody who typed this has asked for one that isn't usual: by a dot, and for a file with keys or
/// passwords by its whole name.
pub fn is_asked_for(name: &str, query: &str) -> bool {
    if holds_secrets(name) {
        let (name, query) = (name.to_lowercase(), query.to_lowercase());
        return name.strip_suffix(&query).is_some_and(|before| before.is_empty() || before.ends_with('/'));
    }
    has_dot(query)
}

/// Whether it, or a folder it is in, begins with a dot.
pub fn has_dot(name: &str) -> bool {
    name.split('/').any(|part| part.starts_with('.'))
}

/// What the list shows before anything was typed: those somebody has worked on lately, and then all by name, the
/// ones nearer to the top first. `None` when nobody wants it any more.
pub fn in_order<'a>(
    lately: &[String],
    names: impl Iterator<Item = &'a str>,
    most: usize,
    is_stale: impl Fn() -> bool,
) -> Option<Vec<String>> {
    let depth = |name: &str| name.trim_end_matches('/').matches('/').count();
    let mut found: Vec<(usize, String, &str)> = Vec::new();
    let mut deepest = usize::MAX;
    for (at, name) in names.enumerate() {
        if at % 4_096 == 0 && is_stale() {
            return None;
        }
        let depth = depth(name);
        if depth > deepest || lately.iter().any(|known| known == name) {
            continue;
        }
        let without_dots = name.trim_start_matches('.').replace("/.", "/").to_lowercase();
        found.push((depth, without_dots, name));
        // Keep only what can still be shown.
        if found.len() > most * 64 {
            found.sort_unstable();
            found.truncate(most);
            deepest = found.last().map_or(usize::MAX, |(depth, ..)| *depth);
        }
    }
    found.sort_unstable();
    let by_name = found.into_iter().map(|(_, _, name)| name.to_owned());
    Some(lately.iter().cloned().chain(by_name).take(most).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2N16, 2F11
    #[test]
    fn names_with_a_dot_and_keys_have_to_be_asked_for() {
        for name in
            ["lib/", "LICENSE", ".github/", ".github/workflows/ci.yml", ".env.example", "web/.env.sample"]
        {
            assert!(is_usual(name), "{name}");
        }
        for (name, asked, not_asked) in [
            (".zshrc", ".", "zshrc"),
            (".dbus/", ".d", "dbus"),
            ("web/.cache/x.js", "web/.c", "x.js"),
            (".env", ".env", ".en"),
            ("web/.env.local", "WEB/.env.local", "env.local"),
            ("web/.env.local", ".env.local", ".env"),
            ("deploy/server.pem", "server.pem", "server"),
            (".ssh/id_rsa", "id_rsa", "."),
        ] {
            assert!(!is_usual(name) && is_asked_for(name, asked), "{name} for {asked}");
            assert!(!is_asked_for(name, not_asked), "{name} for {not_asked}");
        }
    }

    #[test]
    fn the_newest_come_first_and_then_all_by_name() {
        let names =
            ["test/", "test/app.js", "lib/", "lib/app.js", "LICENSE", "index.js", ".github/", "b/c/d.js"];
        let lately = ["test/app.js".to_owned(), "test/".to_owned()];
        let list = |most| in_order(&lately, names.into_iter(), most, || false).unwrap_or_default();
        let all =
            ["test/app.js", "test/", ".github/", "index.js", "lib/", "LICENSE", "lib/app.js", "b/c/d.js"];
        assert_eq!(list(50), all);
        assert_eq!(list(4), all[..4]);
        assert!(in_order(&lately, names.into_iter(), 9, || true).is_none());
        // Of very many only the first are kept on the way.
        let many: Vec<String> =
            (0..9_000).rev().map(|n| format!("d/{n:04}")).chain(["z".to_owned()]).collect();
        let inside = ["a/lib/", "a/.github/", "a/AGENTS.md"];
        let sorted = in_order(&[], inside.into_iter(), 9, || false).unwrap_or_default();
        assert_eq!(sorted, ["a/AGENTS.md", "a/.github/", "a/lib/"], "a dot doesn't count");
        let first = in_order(&[], many.iter().map(String::as_str), 2, || false).unwrap_or_default();
        assert_eq!(first, ["z", "d/0000"]);
    }
}
