//! The tests of the repository, and the ids each one names.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::Context;
use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::{ids, tables::Place};

/// One test. It proves the ids in its comment and in its body.
#[derive(Debug, Clone)]
pub struct Test {
    /// The crate it lives in, or `bench`.
    pub home: String,
    pub name: String,
    pub place: Place,
    pub ids: BTreeSet<String>,
    /// It starts the real program, or belongs to the benchmark.
    pub program: bool,
    /// CI never runs it.
    pub skipped: bool,
}

/// Every test in `crates/` and `bench/`. `xtask` is left out: its tests are full of made-up ids.
pub fn tests(root: &Path) -> anyhow::Result<Vec<Test>> {
    let mut files = Vec::new();
    for folder in ["crates", "bench"] {
        list(&root.join(folder), &mut files)?;
    }
    files.sort();
    let mut tests = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).with_context(|| format!("can't read {}", path.display()))?;
        let file = path.strip_prefix(root).unwrap_or(&path);
        if file.extension().is_some_and(|ending| ending == "py") {
            tests.extend(python(file, &text));
        } else {
            tests.extend(rust(file, &text)?);
        }
    }
    Ok(tests)
}

pub fn list(folder: &Path, files: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(folder).with_context(|| format!("can't list {}", folder.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        // Links could lead in a circle, and `.venv` holds the tests of other people.
        if entry.file_type()?.is_dir() {
            if !name.to_string_lossy().starts_with('.') && name != "target" {
                list(&path, files)?;
            }
        } else if path.extension().is_some_and(|ending| ending == "rs" || ending == "py") {
            files.push(path);
        }
    }
    Ok(())
}

fn home(file: &Path) -> String {
    let mut parts = file.components().map(|part| part.as_os_str().to_string_lossy().into_owned());
    match (parts.next(), parts.next()) {
        (Some(folder), Some(name)) if folder == "crates" => name,
        (Some(folder), _) => folder,
        _ => String::new(),
    }
}

fn test(file: &Path, name: String, lines: &[&str], from: usize, to: usize, skipped: bool) -> Test {
    let text = lines.get(from - 1..to).unwrap_or_default().join("\n");
    let home = home(file);
    Test {
        program: home == "bench" || file.starts_with("crates/cli/tests"),
        home,
        name,
        place: Place { file: file.to_owned(), line: from },
        ids: ids::find(&text).into_iter().collect(),
        skipped,
    }
}

/// Reads the file as Rust does, so that a brace in a text or a test inside `proptest!` is no
/// problem.
fn rust(file: &Path, text: &str) -> anyhow::Result<Vec<Test>> {
    let tokens: TokenStream =
        text.parse().map_err(|error| anyhow::anyhow!("{} is no Rust: {error}", file.display()))?;
    // Limits need the optimised build. The CI job `limits` runs them, and only from these files.
    let limits = file.file_name().is_some_and(|name| name == "load.rs");
    let lines: Vec<&str> = text.lines().collect();
    let mut tests = Vec::new();
    walk(tokens, &mut |name, from, to, ignored| {
        tests.push(test(file, name, &lines, from, to, ignored && !limits));
    });
    Ok(tests)
}

/// What stood in front of a function: its attributes, and doc comments, which are attributes too.
#[derive(Default)]
struct Before {
    from: Option<usize>,
    test: bool,
    ignored: bool,
}

fn walk(tokens: TokenStream, found: &mut impl FnMut(String, usize, usize, bool)) {
    let mut tokens = tokens.into_iter().peekable();
    let mut before = Before::default();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(sign) if sign.as_char() == '#' => {
                before.from.get_or_insert(sign.span().start().line);
                if let Some(TokenTree::Group(attribute)) = tokens.peek()
                    && attribute.delimiter() == Delimiter::Bracket
                {
                    let path = path(attribute.stream());
                    before.test |= path == "test";
                    before.ignored |= path == "ignore";
                    tokens.next();
                }
            }
            TokenTree::Ident(word) if word == "fn" => {
                let before = std::mem::take(&mut before);
                let name = tokens.peek().map(ToString::to_string).unwrap_or_default();
                let body = tokens.by_ref().find_map(|token| match token {
                    TokenTree::Group(body) if body.delimiter() == Delimiter::Brace => Some(body),
                    _ => None,
                });
                if let (true, Some(from), Some(body)) = (before.test, before.from, body) {
                    found(name, from, body.span_close().end().line, before.ignored);
                }
            }
            TokenTree::Ident(word)
                if ["pub", "async", "unsafe", "const", "extern"].iter().any(|w| word == w) => {}
            TokenTree::Group(group) => {
                if group.delimiter() == Delimiter::Brace {
                    walk(group.stream(), found);
                    before = Before::default();
                }
            }
            _ => before = Before::default(),
        }
    }
}

/// The last name of an attribute's path: `test` for `#[tokio::test(…)]`.
fn path(attribute: TokenStream) -> String {
    let mut last = String::new();
    for token in attribute {
        match token {
            TokenTree::Ident(word) => last = word.to_string(),
            TokenTree::Punct(sign) if sign.as_char() == ':' => {}
            _ => break,
        }
    }
    last
}

/// `def test_…` with the comments and marks right above it, down to the next line that isn't
/// indented deeper.
fn python(file: &Path, text: &str) -> Vec<Test> {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut tests = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let start = line.trim_start().trim_start_matches("async ");
        let Some(rest) = start.strip_prefix("def test_") else { continue };
        let name = format!("test_{}", rest.split('(').next().unwrap_or_default());
        let above = lines[..index].iter().rev().take_while(|line| {
            indent(line) == indent(lines[index]) && line.trim_start().starts_with(['#', '@'])
        });
        let from = index - above.count();
        let below = lines[index + 1..]
            .iter()
            .take_while(|line| line.trim().is_empty() || indent(line) > indent(lines[index]))
            .count();
        let skipped = lines[from..index].iter().any(|line| line.contains("mark.skip"));
        tests.push(test(file, name, &lines, from + 1, index + 1 + below, skipped));
    }
    tests
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(tests: &[Test]) -> Vec<(&str, Vec<&str>, bool)> {
        tests
            .iter()
            .map(|t| (t.name.as_str(), t.ids.iter().map(String::as_str).collect(), t.skipped))
            .collect()
    }

    #[test]
    fn ids_count_in_the_comment_and_the_body_of_a_test_and_nowhere_else() {
        let text = r##"
            //! MODEL-001
            /// MODEL-002: a helper proves nothing.
            fn helper() { let brace = "}"; }

            /// MODEL-003, MODEL-004: with a brace in a text.
            #[tokio::test(flavor = "multi_thread")]
            pub(crate) async fn first() {
                let text = r#"} MODEL-005"#; // MODEL-006
            }

            #[cfg(test)]
            mod inner {
                proptest! {
                    #![proptest_config(Config::default())]
                    /// MODEL-007
                    #[test]
                    fn second(x in 0..3) { assert!(x < 3, "MODEL-008"); }
                }
                // MODEL-009
                #[test]
                #[ignore = "slow"]
                fn third() {}
            }
        "##;
        let found = rust(Path::new("crates/models/tests/decode.rs"), text).unwrap();
        assert_eq!(
            names(&found),
            [
                ("first", vec!["MODEL-003", "MODEL-004", "MODEL-005", "MODEL-006"], false),
                ("second", vec!["MODEL-007", "MODEL-008"], false),
                ("third", vec![], true),
            ]
        );
        assert!(found[0].home == "models" && !found[0].program);
        assert_eq!(found[0].place.line, 6);
    }

    #[test]
    fn a_limit_counts_because_ci_runs_it() {
        let text = "/// STATE-178\n#[test]\n#[ignore = \"a limit\"]\nfn large() {}\n";
        assert!(!rust(Path::new("crates/store/tests/load.rs"), text).unwrap()[0].skipped);
        assert!(rust(Path::new("crates/store/tests/other.rs"), text).unwrap()[0].skipped);
    }

    #[test]
    fn a_test_in_python_is_found_with_its_comment_and_text() {
        let text =
            "# F-0001\n@mark\ndef test_a(tmp):\n    \"\"\"F-0002\"\"\"\n\n    x = 1\n\n\n# F-0003\nY = 2\n";
        let found = python(Path::new("bench/tests/test_a.py"), text);
        assert_eq!(names(&found), [("test_a", vec!["F-0001", "F-0002"], false)]);
        assert!(found[0].home == "bench" && found[0].program);
    }
}
