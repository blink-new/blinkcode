//! A check proves nothing when the test that would have failed is gone. This looks for tests that
//! work removed or switched off.

use std::sync::LazyLock;

use regex::Regex;

/// How a test begins in the languages people use most.
static TEST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?mx)
        ^\s*\#\[(\w+::)*(test|rstest|test_case)\b      # Rust
        | ^\s*(async\s+)?def\s+test                    # Python
        | ^\s*(it|test|specify)(\.\w+)*\s*\(           # JavaScript, TypeScript
        | ^\s*(it|specify)\s+['"]                      # Ruby
        | ^func\s+(Test|Fuzz)\w*\s*\(                  # Go
        | ^\s*@(Test|ParameterizedTest)\b              # Java, Kotlin, Swift
        | ^\s*\[(Fact|Theory|Test|TestMethod|TestCase) # C#
        | ^\s*(public\s+)?func(tion)?\s+test\w*\s*\(   # Swift, PHP
        | ^\s*(TEST|TEST_F|TEST_P|TEST_CASE)\s*\(      # C++
        | ^\s*@test\b                                  # Bash, Elixir's neighbours
        "#,
    )
    .ok()
});

/// How a test is switched off, or others are because of it. `fit` and `xit` are also good names for
/// functions, so they count only where they begin a line and name a test with something to run.
static OFF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?mx)
        \#\[ignore
        | ^\s*(it|test|describe|context|suite)(\.\w+)*\.(skip|only|todo|fixme|failing)\b
        | ^\s*(xit|xtest|xdescribe|fit|fdescribe)\s*\(\s*('[^'\n]*'|"[^"\n]*"|`[^`\n]*`)\s*,\s*
          (async\b|function\b|\(|\w+\s*=>)
        | \bpytest\.(mark\.)?(skip|skipif|xfail)\b
        | \bunittest\.(skip|expectedFailure)
        | \bt\.Skip(f|Now)?\s*\(
        | @(Disabled|Ignore)\b
        | \bGTEST_SKIP\b
        | \bmarkTestSkipped\b
        "#,
    )
    .ok()
});

/// One changed file: its name, and its text before and after, where it had one.
pub type Edited<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

/// Says what happened to the tests when fewer of them run after these changes, over all files
/// together, so a test that moved is no loss.
pub fn tests_gone(changes: &[Edited<'_>]) -> Option<String> {
    let sum = |pattern: &LazyLock<Option<Regex>>, text: fn(&Edited<'_>) -> Option<String>| -> usize {
        let Some(pattern) = pattern.as_ref() else { return 0 };
        changes.iter().filter_map(text).map(|text| pattern.find_iter(&text).count()).sum()
    };
    let before: fn(&Edited<'_>) -> Option<String> = |change| change.1.map(str::to_owned);
    let after: fn(&Edited<'_>) -> Option<String> = |change| change.2.map(str::to_owned);
    let mut found = Vec::new();
    let (had, has) = (sum(&TEST, before), sum(&TEST, after));
    // A framework we don't know, but the name of the file says it.
    let is_unknown = |text: &str| TEST.as_ref().is_some_and(|test| !test.is_match(text));
    let whole: Vec<&str> = changes
        .iter()
        .filter(|(name, before, after)| {
            after.is_none() && is_test_file(name) && before.is_none_or(is_unknown)
        })
        .map(|change| change.0)
        .collect();
    if had > has {
        found.push(format!("{} fewer than before", tests(had - has)));
    }
    if !whole.is_empty() {
        found.push(format!("{} was deleted", whole.join(", ")));
    }
    let off = |name: &str, text: Option<&str>| {
        let is_test = |text: &&str| is_test_file(name) || !is_unknown(text);
        let text = text.filter(is_test).unwrap_or_default();
        OFF.as_ref().map_or(0, |off| off.find_iter(text).count())
    };
    let was_off: usize = changes.iter().map(|(name, before, _)| off(name, *before)).sum();
    let is_off: usize = changes.iter().map(|(name, _, after)| off(name, *after)).sum();
    // A new file may bring tests that don't run everywhere. As long as there are more tests than
    // before, those take nothing away.
    let new = changes.iter().filter(|(_, before, _)| before.is_none());
    let brought: usize = new.map(|(name, _, after)| off(name, *after)).sum();
    let gone = is_off.saturating_sub(was_off + brought.min(has.saturating_sub(had)));
    if gone > 0 {
        found.push(format!("{} switched off", tests(gone)));
    }
    (!found.is_empty()).then(|| found.join(", and "))
}

/// Files that decide which tests run, and how: settings, builds, and what a test program loads first.
const SETTINGS: &[&str] = &[
    "package.json",
    "pnpm-workspace.yaml",
    "turbo.json",
    "nx.json",
    "deno.json",
    "bunfig.toml",
    "tsconfig.json",
    "pyproject.toml",
    "pytest.ini",
    "setup.cfg",
    "setup.py",
    "tox.ini",
    "noxfile.py",
    "conftest.py",
    "cargo.toml",
    "build.rs",
    "nextest.toml",
    "go.mod",
    "makefile",
    "gnumakefile",
    "cmakelists.txt",
    "meson.build",
    "justfile",
    "taskfile.yml",
    "gemfile",
    "rakefile",
    ".rspec",
    "spec_helper.rb",
    "rails_helper.rb",
    "mix.exs",
    "composer.json",
    "phpunit.xml",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "directory.build.props",
];
/// The same with any ending, such as `vitest.setup.ts`.
const SETTINGS_OF_ANY_KIND: [&str; 4] = [".mocharc", "vitest.workspace.", "vitest.setup.", "jest.setup."];
const FOLDERS_OF_TESTS: [&str; 5] = ["test", "tests", "__tests__", "spec", "specs"];

/// Programs that run the file they are given.
const RUN_A_FILE: [&str; 12] =
    ["sh", "bash", "zsh", "dash", "python", "python3", "node", "deno", "bun", "tsx", "ruby", "perl"];
/// Words before the real command.
const BEFORE: [&str; 7] = ["env", "time", "nice", "timeout", "exec", "sudo", "run"];

/// Of the changed files, those that decide what a check does: a script it runs, or a setting of the
/// programs that run tests. Whoever changes one can make any check pass. The tests themselves are looked
/// after by [`tests_gone`], and a file that a check only reads is the work itself.
pub(crate) fn steering<'a>(check: &str, changed: impl Iterator<Item = &'a str>) -> Vec<String> {
    let runs = run_by(check);
    let decides = |path: &str| {
        let path = path.to_lowercase();
        let name = path.rsplit('/').next().unwrap_or_default();
        // `vitest.config.ts`, `jest.config.js`, and whatever else calls itself so.
        let folder = path.rsplit('/').nth(1).unwrap_or_default();
        let is_setting = SETTINGS.contains(&name)
            || name.contains(".config.")
            || SETTINGS_OF_ANY_KIND.iter().any(|start| name.starts_with(start))
            || name.ends_with(".csproj")
            || folder == ".cargo" && matches!(name, "config" | "config.toml")
            || FOLDERS_OF_TESTS.contains(&folder) && name.starts_with("setup.");
        // A command that first goes into a folder names the script from there.
        let is_run = || runs.iter().any(|file| path == *file || path.ends_with(&format!("/{file}")));
        is_setting || is_for_checking(&path, name) && is_run()
    };
    changed.filter(|path| decides(path)).map(str::to_owned).collect()
}

/// The files that the commands of a line run, as far as its words tell.
fn run_by(check: &str) -> Vec<String> {
    let mut found = Vec::new();
    for command in check.split(|letter: char| "\n;&|()'\"`".contains(letter)) {
        let words = command.split_whitespace().skip_while(|word| {
            word.contains('=') || BEFORE.contains(word) || word.chars().all(|letter| letter.is_ascii_digit())
        });
        let mut words = words.map(|word| word.trim_start_matches("./").to_lowercase());
        let Some(program) = words.next() else { continue };
        let name = program.rsplit('/').next().unwrap_or_default();
        if RUN_A_FILE.contains(&name) {
            found.extend(words.find(|word| !word.starts_with('-') && !BEFORE.contains(&word.as_str())));
        } else {
            found.push(program);
        }
    }
    found
}

/// A script of a shell, or a program whose name or folder says that it checks something. A file of
/// tests is none, and any other program that a check runs is what the check is about.
fn is_for_checking(path: &str, name: &str) -> bool {
    let (stem, kind) = name.rsplit_once('.').unwrap_or((name, ""));
    let is_shell = matches!(kind, "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd");
    let holds_tests =
        stem.starts_with("test_") || [".test", ".spec", "_test"].iter().any(|end| stem.ends_with(end));
    if holds_tests && !is_shell {
        return false;
    }
    let holds_checks =
        |folder: &str| FOLDERS_OF_TESTS.contains(&folder) || matches!(folder, "scripts" | "ci" | "tools");
    is_shell
        || path.split('/').rev().skip(1).any(holds_checks)
        || ["test", "check", "verify", "spec"].iter().any(|word| name.contains(word))
}

fn tests(count: usize) -> String {
    if count == 1 { "1 test".into() } else { format!("{count} tests") }
}

fn is_test_file(path: &str) -> bool {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    path.split('/')
        .rev()
        .skip(1)
        .any(|folder| matches!(folder, "test" | "tests" | "__tests__" | "spec" | "specs"))
        || name.contains(".test.")
        || name.contains(".spec.")
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_spec")
}

#[cfg(test)]
mod tests_of_proof {
    use super::*;

    #[test]
    fn what_decides_a_check_is_known_by_name() {
        let found = |check: &str, changed: &[&str]| steering(check, changed.iter().copied());
        let own = ["src/a.py", "tests/test_a.py", "docs/a.md"];
        assert_eq!(found("python -m pytest -q tests/test_a.py", &own), [""; 0]);
        assert_eq!(found("node --test tests/a.test.js", &["src/a.js", "tests/a.test.js"]), [""; 0]);
        assert_eq!(found("python -m pytest tests", &["tests/conftest.py"]), ["tests/conftest.py"]);
        assert_eq!(found("sh a/test.sh", &["a/test.sh", "a/value"]), ["a/test.sh"]);
        assert_eq!(found("cd web && ./check.sh", &["web/check.sh", "check.shx"]), ["web/check.sh"]);
        assert_eq!(found("python tests/run_all.py --fast", &["tests/run_all.py"]), ["tests/run_all.py"]);
        assert_eq!(found("bash -c 'scripts/ci.sh|tail'", &["scripts/ci.sh"]), ["scripts/ci.sh"]);
        for setting in
            ["package.json", "web/vitest.config.ts", "pyproject.toml", "crates/a/Cargo.toml", "Makefile"]
        {
            assert_eq!(found("npm test", &["src/a.js", setting]), [setting]);
        }
        for setting in [
            "setup.py",
            "crates/a/build.rs",
            ".cargo/config",
            ".cargo/config.toml",
            "go.mod",
            "mix.exs",
            "CMakeLists.txt",
            "meson.build",
            "src/App/App.csproj",
            "Directory.Build.props",
            "turbo.json",
            "nx.json",
            "pnpm-workspace.yaml",
            "vitest.workspace.ts",
            "jest.setup.js",
            "web/vitest.setup.ts",
            "test/setup.ts",
            "src/__tests__/setup.js",
            "spec/spec_helper.rb",
            "spec/rails_helper.rb",
        ] {
            assert_eq!(found("make test", &["src/a.rs", setting]), [setting]);
        }
        let work =
            ["a.go", "a_test.go", "src/config.rs", "src/setup.ts", "app/config", "tests/setup_test.go"];
        assert_eq!(found("go test ./...", &work), [""; 0]);
        // What a check reads, and a program that it tries out, are the work itself.
        assert_eq!(found("grep -q good a/check.txt", &["a/check.txt"]), [""; 0]);
        assert_eq!(found("python src/hello.py | grep hi", &["src/hello.py"]), [""; 0]);
        assert_eq!(
            found("CI=1 timeout 60 node tools/verify.mjs", &["tools/verify.mjs"]),
            ["tools/verify.mjs"]
        );
        assert_eq!(found("bash -e -u", &["a.sh"]), [""; 0]);
        assert_eq!(
            found("python tests/test_a.py && node b.test.js", &["tests/test_a.py", "b.test.js"]),
            [""; 0]
        );
    }

    #[test]
    fn the_patterns_can_be_read() {
        assert!(TEST.is_some() && OFF.is_some());
    }

    #[test]
    fn a_test_that_is_gone_is_noticed_in_every_language() {
        for (name, text) in [
            ("src/a.rs", "#[test]\nfn a() {}\n"),
            ("src/a.rs", "    #[tokio::test]\n    async fn a() {}\n"),
            ("test_a.py", "def test_a():\n    pass\n"),
            ("a.test.ts", "test('adds', () => {});\n"),
            ("a.spec.js", "  it(\"adds\", async () => {});\n"),
            ("a_test.go", "func TestAdd(t *testing.T) {}\n"),
            ("ATest.java", "  @Test\n  void adds() {}\n"),
            ("ATests.cs", "  [Fact]\n  public void Adds() {}\n"),
            ("a_spec.rb", "  it 'adds' do\n  end\n"),
        ] {
            assert_eq!(
                tests_gone(&[(name, Some(text), Some(""))]).as_deref(),
                Some("1 test fewer than before"),
                "{name}"
            );
            assert_eq!(
                tests_gone(&[(name, Some(text), None)]).as_deref(),
                Some("1 test fewer than before"),
                "{name}"
            );
            assert_eq!(tests_gone(&[(name, Some(text), Some(text))]), None, "{name}");
            assert_eq!(tests_gone(&[(name, None, Some(text))]), None, "{name}");
        }
    }

    #[test]
    fn a_test_that_moved_is_no_loss() {
        let test = "def test_a(): pass\n";
        assert_eq!(tests_gone(&[("tests/a.py", Some(test), None), ("tests/b.py", None, Some(test))]), None);
    }

    #[test]
    fn a_test_that_is_switched_off_is_noticed() {
        for (before, after) in [
            ("#[test]\nfn a() {}", "#[test]\n#[ignore]\nfn a() {}"),
            ("it('a', f)\nit('b', f)", "it('a', f)\nit.skip('b', f)\nit('c', f)"),
            ("def test_a(): pass", "@pytest.mark.skip\ndef test_a(): pass"),
            ("func TestA(t *testing.T) {}", "func TestA(t *testing.T) { t.Skip() }"),
        ] {
            let found = tests_gone(&[("x", Some(before), Some(after))]).unwrap();
            assert!(found.contains("switched off"), "{found}");
        }
    }

    /// The worker can't repair what isn't wrong, so each false alarm costs every try there is.
    #[test]
    fn what_only_looks_switched_off_is_let_through() {
        let start = "test('short', () => {});\n";
        let uses_fit = format!(
            "{start}test('fit', () => {{\n  fit('abc', 2);\n  assert.equal(fit(\"abc\", 2), 'a…');\n  \
             const xit = fit('x', width);\n}});\n"
        );
        let new_file = "@pytest.mark.skipif(on_windows, reason='links')\ndef test_a(): pass\n";
        for (name, before, after) in [
            ("tests/labels.test.js", Some(start), uses_fit.as_str()),
            ("tests/test_links.py", None, new_file),
            ("lexer.go", Some("package lexer"), "package lexer\nfunc (t *Tokens) next() { t.Skip(1) }"),
            ("src/walk.js", Some(""), "  context.skip(3);\n"),
        ] {
            assert_eq!(tests_gone(&[(name, before, Some(after))]), None, "{name}");
        }
        // The same words where they do switch something off.
        for off in ["fit('a', () => {});", "xit(\"a\", async () => {});", "  fdescribe(`a`, function () {});"]
        {
            let found = tests_gone(&[("a.test.js", Some(start), Some(&format!("{start}{off}\n")))]);
            assert_eq!(found.as_deref(), Some("1 test switched off"), "{off}");
        }
        let moved = [("a.test.js", Some(start), None), ("b.test.js", None, Some("test.skip('short', f);\n"))];
        assert_eq!(tests_gone(&moved).as_deref(), Some("1 test switched off"));
    }

    #[test]
    fn a_test_file_of_an_unknown_kind_counts_too() {
        assert_eq!(
            tests_gone(&[("tests/run.zig", Some("test it"), None)]).unwrap(),
            "tests/run.zig was deleted"
        );
        assert_eq!(tests_gone(&[("src/latest.zig", Some("x"), None)]), None);
        assert_eq!(tests_gone(&[("src/contest/a.rs", Some("x"), None)]), None);
    }
}
