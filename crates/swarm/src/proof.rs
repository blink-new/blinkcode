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

/// How a test is switched off, or others are because of it.
static OFF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?mx)
        \#\[ignore
        | \b(it|test|describe|context|suite)\.(skip|only|todo|fixme|failing)\b
        | \b(xit|xtest|xdescribe|fit|fdescribe)\s*\(
        | \bpytest\.(mark\.)?(skip|skipif|xfail)\b
        | \bunittest\.(skip|expectedFailure)
        | \bt\.Skip(f|Now)?\s*\(
        | @(Disabled|Ignore)\b
        | \bGTEST_SKIP\b
        | \bmarkTestSkipped\b
        ",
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
    let (was_off, is_off) = (sum(&OFF, before), sum(&OFF, after));
    if is_off > was_off {
        found.push(format!("{} switched off", tests(is_off - was_off)));
    }
    (!found.is_empty()).then(|| found.join(", and "))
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
