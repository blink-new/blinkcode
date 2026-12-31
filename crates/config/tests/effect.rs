//! A setting that nobody reads is a promise nobody keeps. This compares the schema with the code.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{fs, path::Path};

use blinkcode_config::IDLE;
use regex::Regex;

/// A setting as `settings.rs` declares it: where it stands in the file, and how the code calls it.
struct Declared {
    path: String,
    /// Such as `screen`, for those in a group.
    group: Option<String>,
    field: String,
}

fn source(path: &Path, all: &mut Vec<String>) {
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            source(&path, all);
        } else if path.extension().is_some_and(|end| end == "rs") && !path.ends_with("config/src/settings.rs")
        {
            let text = fs::read_to_string(&path).unwrap();
            // What only a test reads has no effect.
            let tests = ["\n#[cfg(test", "\n#[cfg(all(test"].iter().filter_map(|mark| text.find(mark)).min();
            all.push(text[..tests.unwrap_or(text.len())].to_owned());
        }
    }
}

/// The settings at the top and those in a group of their own. What stands in a list or a table, such
/// as a hook or a server, has a name of the person's in its path and isn't covered.
fn declared() -> Vec<Declared> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(here.join("src/settings.rs")).unwrap();
    let (is_group, is_field) = (
        Regex::new(r"^\s*pub struct (\w+) \{").unwrap(),
        Regex::new(r#"^\s*(\w+) "([^"]+)": (.+) = \w+, \w+;"#).unwrap(),
    );
    let (mut group, mut rows) = (String::new(), Vec::new());
    for line in text.lines() {
        if let Some(found) = is_group.captures(line) {
            group = found[1].to_owned();
        } else if let Some(found) = is_field.captures(line) {
            rows.push((group.clone(), found[1].to_owned(), found[2].to_owned(), found[3].to_owned()));
        }
    }
    let top: Vec<_> = rows.iter().filter(|(group, ..)| group == "Settings").cloned().collect();
    assert!(top.len() > 30, "the form of settings.rs has changed, and this test reads nothing");
    let mut all = Vec::new();
    for (_, field, key, kind) in &top {
        all.push(Declared { path: key.clone(), group: None, field: field.clone() });
        for (_, inner, name, _) in rows.iter().filter(|(group, ..)| group == kind) {
            all.push(Declared {
                path: format!("{key}.{name}"),
                group: Some(field.clone()),
                field: inner.clone(),
            });
        }
    }
    all
}

/// A provider has a setting of this name as well, which is named by itself, and before a start it is only
/// checked that the program is there. Code has a language, too, and styles are found but none is told to the
/// model. Take a name out when the one at the top does something.
const SHARED: [&str; 3] = ["apiKeyHelper", "language", "outputStyle"];

/// Many names are common words. So one in a group counts as read only where the group is read too.
#[test]
fn every_setting_has_an_effect_or_says_that_it_has_none() {
    let mut code = Vec::new();
    for package in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap() {
        let folder = package.unwrap().path().join("src");
        if folder.is_dir() {
            source(&folder, &mut code);
        }
    }
    let reads = |field: &str| {
        let field = Regex::new(&format!(r"\.{field}\b[^(]")).unwrap();
        code.iter().map(|text| field.is_match(text)).collect::<Vec<_>>()
    };
    let is_idle = |path: &str| {
        IDLE.iter().any(|idle| path == idle.path || path.starts_with(&format!("{}.", idle.path)))
    };
    let (mut silent, mut wrong) = (Vec::new(), Vec::new());
    for Declared { path, group, field } in declared() {
        let mut found = reads(&field);
        if let Some(name) = path.strip_prefix("enabled.") {
            // They are looked up by the key of their kind.
            found = code.iter().map(|text| text.contains(&format!("=> \"{name}\","))).collect();
        } else if let Some(group) = group {
            found.iter_mut().zip(reads(&group)).for_each(|(found, group)| *found &= group);
        }
        match (found.contains(&true), is_idle(&path)) {
            (false, false) => silent.push(path),
            (true, true) if !SHARED.contains(&path.as_str()) => wrong.push(path),
            _ => {}
        }
    }
    assert!(silent.is_empty(), "nobody reads {silent:?}. Wire them, or add them to `IDLE` in effect.rs");
    assert!(wrong.is_empty(), "{wrong:?} are read now, so take them out of `IDLE` in effect.rs");
}
