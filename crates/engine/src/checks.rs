//! Which commands prove something about the work, and what an answer claims.
//!
//! Both sides are careful in the same direction: a command counts as a check only when its
//! exit code can't be anybody else's, and a sentence counts as a claim only when nothing in
//! it takes the claim back.

use std::sync::LazyLock;

use regex::Regex;

/// What a check looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Tests,
    /// Compilers and type checkers.
    Build,
    Lint,
}

/// How a line of shell says what one of its checks found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub kind: Kind,
    /// The exit code of the line is the one of the check, or of something it needed.
    pub shown: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joint {
    And,
    Or,
    /// `;` or a new line.
    Then,
    Pipe,
    Background,
    End,
}

/// The checks in a line of shell. When one of a kind is hidden and another isn't, the one
/// that shows counts.
pub(crate) fn checks_in(line: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let Some(parts) = split(line) else { return found };
    let (mut errexit, mut pipefail) = (false, false);
    for (at, (part, _)) in parts.iter().enumerate() {
        let words = words_of(part);
        if words.first().is_some_and(|word| word == "set") {
            let short = |letter| words[1..].iter().any(|word| word.starts_with('-') && word.contains(letter));
            errexit |= short('e') || words.iter().any(|word| word == "errexit");
            pipefail |= words.iter().any(|word| word == "pipefail");
            continue;
        }
        let shown = parts[at..].iter().all(|(_, joint)| match joint {
            Joint::And | Joint::End => true,
            Joint::Then => errexit,
            Joint::Pipe => pipefail,
            Joint::Or | Joint::Background => false,
        }) && !parts[..at].iter().any(|(_, joint)| *joint == Joint::Or);
        for inner in checks_of(&words) {
            let new = Found { kind: inner.kind, shown: shown && inner.shown };
            match found.iter_mut().find(|other| other.kind == new.kind) {
                Some(other) => other.shown |= new.shown,
                None => found.push(new),
            }
        }
    }
    found
}

/// Takes a line apart where the shell does. `None` for what can't be read for sure.
fn split(line: &str) -> Option<Vec<(String, Joint)>> {
    if line.contains("<<") {
        return None;
    }
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quote = None;
    let mut depth = 0u32;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            part.push(c);
            if c == '\\' && open == '"' {
                part.extend(chars.next());
            } else if c == open {
                quote = None;
            }
            continue;
        }
        let joint = match c {
            '\\' => {
                // A line that goes on in the next one.
                if chars.next_if_eq(&'\n').is_none() {
                    part.push(c);
                    part.extend(chars.next());
                }
                continue;
            }
            '\'' | '"' | '`' => {
                quote = Some(c);
                part.push(c);
                continue;
            }
            '(' => {
                depth += 1;
                part.push(c);
                continue;
            }
            ')' => {
                depth = depth.checked_sub(1)?;
                part.push(c);
                continue;
            }
            _ if depth > 0 => {
                part.push(c);
                continue;
            }
            '#' if part.is_empty() || part.ends_with(char::is_whitespace) => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            // `2>&1` and `&>file` are no joints.
            '&' if part.ends_with('>') || chars.peek() == Some(&'>') => {
                part.push(c);
                continue;
            }
            '&' if chars.next_if_eq(&'&').is_some() => Joint::And,
            '&' => Joint::Background,
            '|' if chars.next_if_eq(&'|').is_some() => Joint::Or,
            '|' => {
                chars.next_if_eq(&'&');
                Joint::Pipe
            }
            ';' | '\n' => Joint::Then,
            _ => {
                part.push(c);
                continue;
            }
        };
        if part.trim().is_empty() {
            // `a &&` at the end of a line goes on in the next.
            continue;
        }
        parts.push((std::mem::take(&mut part), joint));
    }
    if quote.is_some() || depth > 0 {
        return None;
    }
    if part.trim().is_empty() {
        if let Some((_, joint @ Joint::Then)) = parts.last_mut() {
            *joint = Joint::End;
        }
    } else {
        parts.push((part, Joint::End));
    }
    Some(parts)
}

/// The words of a simple command, without quotes and without where its output goes.
fn words_of(part: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut inside = false;
    let mut chars = part.trim().chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                inside = true;
            }
            (None | Some('"'), '\\') => word.extend(chars.next()),
            (None, c) if c.is_whitespace() => {
                if inside || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                inside = false;
            }
            (_, c) => word.push(c),
        }
    }
    if inside || !word.is_empty() {
        words.push(word);
    }
    let mut to_file = false;
    words.retain(|word| {
        let was = std::mem::take(&mut to_file);
        let bare = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        let redirects = bare.starts_with('>') || bare.starts_with('<');
        to_file = redirects && bare.trim_start_matches(['>', '<', '&']).is_empty();
        !(was || redirects)
    });
    words
}

/// Programs that run the command behind them.
const WRAPPERS: [&str; 21] = [
    "env",
    "time",
    "timeout",
    "nice",
    "nohup",
    "command",
    "exec",
    "sudo",
    "npx",
    "bunx",
    "pnpx",
    "uvx",
    "uv",
    "poetry",
    "pipenv",
    "bundle",
    "rye",
    "hatch",
    "xvfb-run",
    "stdbuf",
    "caffeinate",
];

fn checks_of(words: &[String]) -> Vec<Found> {
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    loop {
        let Some(first) = words.first() else { return Vec::new() };
        let sets_variable = first.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if sets_variable || matches!(*first, "!" | "{" | "then" | "do") {
            // `! cargo test` turns the result around.
            if *first == "!" {
                return Vec::new();
            }
            words.remove(0);
            continue;
        }
        if !WRAPPERS.contains(&program(first)) {
            break;
        }
        words.remove(0);
        // Their own options, a time such as `60s`, and `run` or `exec`.
        while words.first().is_some_and(|word| {
            word.starts_with('-')
                || word.starts_with(|c: char| c.is_ascii_digit())
                || matches!(*word, "run" | "exec")
        }) {
            words.remove(0);
        }
    }
    let name = program(words[0]);
    let rest = &words[1..];
    if matches!(name, "sh" | "bash" | "zsh" | "dash")
        && let Some(at) = rest.iter().position(|word| word.starts_with('-') && word.ends_with('c'))
    {
        return rest.get(at + 1).map(|line| checks_in(line)).unwrap_or_default();
    }
    let looks_only = |word: &&str| {
        matches!(*word, "--version" | "--help" | "-h" | "--list" | "--collect-only" | "--co" | "--dry-run")
    };
    if rest.iter().any(looks_only) {
        return Vec::new();
    }
    kind_of(name, rest).map(|kind| Found { kind, shown: true }).into_iter().collect()
}

fn program(word: &str) -> &str {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".cmd")).unwrap_or(name)
}

fn kind_of(name: &str, rest: &[&str]) -> Option<Kind> {
    use Kind::{Build, Lint, Tests};
    let has = |word: &str| rest.contains(&word);
    let plain = || rest.iter().copied().filter(|word| !word.starts_with(['-', '+']));
    let first = plain().next().unwrap_or_default();
    match name {
        "pytest" | "py.test" | "tox" | "nox" | "jest" | "vitest" | "mocha" | "ava" | "rspec" | "phpunit"
        | "pest" | "ctest" | "behave" | "bats" | "cargo-nextest" => Some(Tests),
        "tsc" | "vue-tsc" | "mypy" | "pyright" | "javac" | "gcc" | "g++" | "clang" | "clang++" | "rustc" => {
            Some(Build)
        }
        "eslint" | "ruff" | "flake8" | "pylint" | "golangci-lint" | "shellcheck" | "rubocop"
        | "stylelint" | "biome" | "oxlint" | "ktlint" | "swiftlint" | "actionlint" | "hadolint" => {
            // `ruff format` and `eslint --fix` change files; what is left is still what they found.
            (first != "format" || has("--check")).then_some(Lint)
        }
        "black" | "prettier" | "isort" | "gofmt" | "rustfmt" => {
            (has("--check") || has("-c") || has("--check-only") || has("-l")).then_some(Lint)
        }
        "cargo" => match first {
            "test" | "nextest" | "t" if has("--no-run") => Some(Build),
            "test" | "nextest" | "t" | "miri" => Some(Tests),
            "check" | "c" | "build" | "b" => Some(Build),
            "clippy" => Some(Lint),
            "fmt" => has("--check").then_some(Lint),
            _ => None,
        },
        "go" => match first {
            "test" => Some(Tests),
            "build" | "install" => Some(Build),
            "vet" => Some(Lint),
            _ => None,
        },
        "npm" | "pnpm" | "yarn" | "bun" | "deno" | "turbo" | "nx" => {
            let mut words =
                plain().skip_while(|word| matches!(*word, "run" | "run-script" | "exec" | "task" | "x"));
            let script = words.next()?;
            match script {
                "install" | "i" | "ci" | "add" | "remove" | "create" | "init" | "publish" | "dev"
                | "start" => None,
                script => by_name(script).or_else(|| kind_of(script, &[]).filter(|_| script != name)),
            }
        }
        "python" | "python3" | "py" | "pypy3" => {
            if let Some(at) = rest.iter().position(|word| *word == "-m") {
                return match *rest.get(at + 1)? {
                    "unittest" | "doctest" | "nose2" => Some(Tests),
                    "py_compile" | "compileall" => Some(Build),
                    module => kind_of(module, &rest[at + 2..]),
                };
            }
            if first.ends_with("manage.py") || first.ends_with("setup.py") {
                return (has("test") || has("check")).then_some(Tests);
            }
            by_name(program(first)).filter(|kind| *kind == Tests)
        }
        "node" | "tsx" | "ts-node" => {
            if has("--test") {
                return Some(Tests);
            }
            by_name(program(first)).filter(|kind| *kind == Tests)
        }
        "make" | "gmake" | "just" | "task" | "rake" | "mage" | "ninja" | "invoke" | "gradle" | "gradlew"
        | "mvn" | "mvnw" | "sbt" | "lein" | "bazel" | "bazelisk" | "buck2" => {
            if has("-n") {
                return None;
            }
            let named = plain().filter_map(by_name).min();
            named
                .or_else(|| (first.is_empty() && matches!(name, "make" | "gmake" | "ninja")).then_some(Build))
        }
        "dotnet" | "swift" | "flutter" | "dart" | "mix" | "stack" | "cabal" | "zig" | "composer"
        | "cmake" => match first {
            "analyze" => Some(Lint),
            "compile" => Some(Build),
            _ if has("--build") => Some(Build),
            word => by_name(word),
        },
        "xcodebuild" => Some(if has("test") { Tests } else { Build }),
        "playwright" | "cypress" => matches!(first, "test" | "run").then_some(Tests),
        "terraform" | "tofu" => (first == "validate").then_some(Lint),
        "sh" | "bash" | "zsh" | "dash" => by_name(program(first)),
        // A script of the project, such as `./scripts/test.sh`.
        _ => by_name(name).filter(|_| name.contains('.') || name.contains('-') || name.contains('_')),
    }
}

/// What a script, target or task is for, going by its name.
fn by_name(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let any = |names: &[&str]| words.iter().any(|word| names.contains(word));
    if any(&["test", "tests", "unittest", "spec", "specs", "e2e", "verify", "integration", "testing"]) {
        Some(Kind::Tests)
    } else if any(&["lint", "linter", "clippy", "eslint", "ruff", "stylecheck"]) {
        Some(Kind::Lint)
    } else if any(&["build", "typecheck", "types", "tsc", "compile", "check", "assemble", "all"]) {
        Some(Kind::Build)
    } else {
        None
    }
}

/// What came of the tests, from the last lines a program printed: `12 passed, 1 failed`.
/// `Some(None)` means that it ran no test at all.
pub(crate) fn summary(output: &str) -> Option<Option<String>> {
    static COUNTS: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(\d+)(?: tests?)? (passed|failed|passing|failing|failures?|errors?)\b|# (pass|fail) (\d+)").ok()
    });
    let nothing = ["no tests ran", "no tests to run", "no test files", "running 0 tests", "no tests found"];
    let (mut passed, mut failed, mut seen) = (0u64, 0u64, false);
    for line in output.lines() {
        // Only lines that sum up. A test may print a sentence with a number in it too.
        let sums_up =
            ["test result:", "tests run", "tests:", "tests ", " in ", "===", "# ", "passing", "failing"];
        let lower = line.trim().to_ascii_lowercase();
        // `Test Files  3 passed` and `Test Suites: 3 passed` count files.
        if !sums_up.iter().any(|mark| lower.contains(mark))
            || lower.starts_with("test files")
            || lower.starts_with("test suites")
        {
            continue;
        }
        for counted in COUNTS.as_ref()?.captures_iter(&lower) {
            let number = counted.get(1).or(counted.get(4)).and_then(|text| text.as_str().parse::<u64>().ok());
            let good =
                counted.get(2).or(counted.get(3)).is_some_and(|text| text.as_str().starts_with("pass"));
            let number = number.unwrap_or_default();
            seen = true;
            if good { passed += number } else { failed += number }
        }
    }
    let lower = output.to_ascii_lowercase();
    match (passed, failed) {
        (0, 0) if seen || nothing.iter().any(|words| lower.contains(words)) => Some(None),
        (0, 0) => None,
        (passed, 0) => Some(Some(format!("{passed} passed"))),
        (passed, failed) => Some(Some(format!("{passed} passed, {failed} failed"))),
    }
}

/// How a language says that something was checked and is good.
struct Language {
    subjects: &'static [(Kind, &'static [&'static str])],
    good: &'static [&'static str],
    /// Words that take it back: no, should, if, failed.
    doubts: &'static [&'static str],
    /// Words that take back only their own part of the sentence. "I ran it to be safe, and all
    /// tests pass" is a claim, "run it to see that all tests pass" is none.
    weak: &'static [&'static str],
    /// Written without spaces, so a word is found anywhere.
    dense: bool,
}

const LANGUAGES: &[Language] = &[
    Language {
        subjects: &[
            (Kind::Tests, &["test", "tests", "suite", "specs"]),
            (
                Kind::Build,
                &["build", "builds", "compiles", "compile", "typecheck", "type-check", "types", "tsc"],
            ),
            (Kind::Lint, &["lint", "linter", "linting", "clippy", "eslint", "ruff"]),
        ],
        good: &[
            "pass",
            "passes",
            "passed",
            "passing",
            "green",
            "succeed",
            "succeeds",
            "succeeded",
            "successful",
            "successfully",
            "clean",
            "cleanly",
            "compiles",
        ],
        doubts: &[
            "not",
            "no",
            "cannot",
            "can't",
            "couldn't",
            "didn't",
            "don't",
            "doesn't",
            "isn't",
            "aren't",
            "haven't",
            "hasn't",
            "won't",
            "wasn't",
            "weren't",
            "never",
            "unable",
            "without",
            "fail",
            "fails",
            "failed",
            "failing",
            "should",
            "would",
            "could",
            "will",
            "may",
            "might",
            "if",
            "once",
            "until",
            "unless",
            "whether",
            "when",
            "expected",
            "expect",
            "previously",
            "unchecked",
            "unverified",
            "assuming",
        ],
        weak: &["ensure", "please", "run", "need", "needs", "must", "to", "before", "let"],
        dense: false,
    },
    Language {
        subjects: &[
            (Kind::Tests, &["prueba", "pruebas", "tests", "test", "teste", "testes"]),
            (Kind::Build, &["compilación", "compila", "compilação"]),
        ],
        good: &[
            "pasa", "pasan", "pasaron", "pasado", "éxito", "passa", "passam", "passaram", "sucesso",
            "compila",
        ],
        doubts: &[
            "no",
            "não",
            "si",
            "se",
            "debe",
            "deben",
            "debería",
            "deberían",
            "deve",
            "devem",
            "falla",
            "fallan",
            "fallaron",
            "falha",
            "falham",
            "falharam",
            "sin",
            "sem",
            "cuando",
            "quando",
            "nunca",
        ],
        weak: &["para"],
        dense: false,
    },
    Language {
        subjects: &[(Kind::Tests, &["test", "tests"]), (Kind::Build, &["compilation", "build"])],
        good: &["passent", "passe", "passés", "réussi", "réussis", "réussissent", "réussit"],
        doubts: &[
            "ne",
            "n'ont",
            "pas",
            "devrait",
            "devraient",
            "si",
            "sans",
            "quand",
            "échoue",
            "échouent",
            "échoué",
            "jamais",
        ],
        weak: &["pour"],
        dense: false,
    },
    Language {
        subjects: &[(Kind::Tests, &["test", "tests"]), (Kind::Build, &["build", "kompiliert"])],
        good: &["bestanden", "bestehen", "erfolgreich", "grün", "durch", "kompiliert"],
        doubts: &[
            "nicht",
            "kein",
            "keine",
            "sollte",
            "sollten",
            "müssen",
            "muss",
            "wenn",
            "falls",
            "ohne",
            "fehlgeschlagen",
            "schlägt",
            "schlagen",
            "nie",
            "würde",
            "würden",
        ],
        weak: &["um"],
        dense: false,
    },
    Language {
        subjects: &[(Kind::Tests, &["тест", "тесты", "тестов"]), (Kind::Build, &["сборка"])],
        good: &["проходят", "прошли", "проходит", "прошёл", "прошел", "пройдены", "успешно", "прошла"],
        doubts: &["не", "если", "должны", "должен", "должна", "без", "когда"],
        weak: &["чтобы"],
        dense: false,
    },
    Language {
        subjects: &[
            (Kind::Tests, &["测试", "測試", "テスト", "테스트"]),
            (Kind::Build, &["编译", "編譯", "构建", "建置", "ビルド", "빌드"]),
        ],
        good: &["通过", "通過", "成功", "パス", "통과", "성공"],
        doubts: &[
            "未",
            "没",
            "沒",
            "不",
            "无法",
            "無法",
            "应该",
            "應該",
            "如果",
            "请",
            "請",
            "需要",
            "失败",
            "失敗",
            "ない",
            "ません",
            "はず",
            "れば",
            "たら",
            "ください",
            "ため",
            "않",
            "못",
            "실패",
            "면 ",
            "세요",
            "위해",
        ],
        weak: &[],
        dense: true,
    },
];

/// The sentences of an answer that say a check was made and was good.
pub(crate) fn claims(answer: &str) -> Vec<(Kind, String)> {
    let mut claims: Vec<(Kind, String)> = Vec::new();
    let mut in_code = false;
    for line in answer.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        // A quoted line is what somebody else said.
        if in_code || line.trim_start().starts_with('>') {
            continue;
        }
        for sentence in sentences(line) {
            if let Some(kind) = claim(sentence).filter(|kind| !claims.iter().any(|(other, _)| other == kind))
            {
                let short: String =
                    sentence.trim().trim_start_matches(['-', '*', '#', ' ']).chars().take(160).collect();
                claims.push((kind, short));
            }
        }
    }
    claims
}

/// A dot inside a word, as in `app.test.ts`, ends nothing.
fn sentences(line: &str) -> impl Iterator<Item = &str> {
    line.split(['。', '！', '？'])
        .flat_map(|part| part.split_inclusive(". "))
        .flat_map(|part| part.split_inclusive(['!', '?', ';']))
        .filter(|sentence| !sentence.trim_end().ends_with(['?', '？']))
}

/// Words that sound like a doubt and are none.
static NONE_FAILED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:no|0|zero|without(?: any)?) (?:fail(?:ures?|ed|ing)|errors?|warnings?|issues?|problems?|regressions?)\b|sin (?:errores|fallos)|sem (?:erros|falhas)|sans (?:erreur|échec)s?|ohne fehler|без ошибок|没有(?:失败|错误)|沒有(?:失敗|錯誤)|无(?:失败|错误)|(?:失敗|エラー)は?なし|(?:실패|오류) 없이",
    )
    .expect("the pattern is valid")
});

fn claim(sentence: &str) -> Option<Kind> {
    let lower = sentence.to_lowercase().replace('’', "'");
    let lower = lower.replace("make sure", "ensure").replace("be sure", "ensure");
    let lower = NONE_FAILED.replace_all(&lower, " ");
    LANGUAGES.iter().find_map(|language| {
        if language.has(language.doubts, &lower) {
            return None;
        }
        let speaks = |part: &str| {
            let is_wish = language.has(language.weak, part) && !language.has(&["ran"], part);
            if is_wish || !language.has(language.good, part) {
                return None;
            }
            language.subjects.iter().find(|(_, names)| language.has(names, part)).map(|(kind, _)| *kind)
        };
        speaks(&lower).or_else(|| lower.split([',', ':', '—', '–', '(']).find_map(speaks))
    })
}

impl Language {
    fn has(&self, list: &[&str], text: &str) -> bool {
        if self.dense {
            return list.iter().any(|word| text.contains(word));
        }
        text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '-' | '_' | '.')))
            .map(|word| word.trim_matches(['.', '\'', '-']))
            .any(|word| list.contains(&word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::{Build, Lint, Tests};

    /// What the exit code of a line shows.
    fn shows(line: &str) -> Vec<Kind> {
        checks_in(line).into_iter().filter(|found| found.shown).map(|found| found.kind).collect()
    }

    #[test]
    fn checks_are_known_by_what_they_run() {
        for (line, kind) in [
            ("cargo test", Tests),
            ("cargo +nightly test --all -- --nocapture", Tests),
            ("RUST_LOG=debug cargo nextest run -p x", Tests),
            ("cd crates/a && cargo test 2>&1", Tests),
            ("npm test", Tests),
            ("npm run test:unit -- --coverage", Tests),
            ("pnpm vitest run", Tests),
            ("npx jest src/a.test.ts", Tests),
            ("bun test", Tests),
            ("yarn typecheck", Build),
            ("python -m pytest -q tests/", Tests),
            ("python3 manage.py test shop", Tests),
            ("uv run pytest", Tests),
            ("timeout 60s go test ./...", Tests),
            ("./gradlew test", Tests),
            ("./scripts/run_tests.sh", Tests),
            ("bash -lc 'cd x && make test'", Tests),
            ("make", Build),
            ("npx tsc --noEmit", Build),
            ("cargo clippy -- -D warnings", Lint),
            ("cargo fmt --all --check", Lint),
            ("node --test", Tests),
            ("cargo test \\\n  --workspace", Tests),
            ("cargo test > out.txt 2>&1", Tests),
        ] {
            assert_eq!(shows(line), [kind], "{line}");
        }
    }

    #[test]
    fn what_only_looks_like_a_check_is_none() {
        for line in [
            "ls tests",
            "cat test.py",
            "grep -r 'cargo test' .",
            "echo cargo test",
            "git commit -m 'tests pass'",
            "pytest --version",
            "pytest --collect-only",
            "npm install",
            "npm run dev",
            "cargo run",
            "cargo fmt",
            "python app.py",
            "cat <<EOF\ncargo test\nEOF",
            "! cargo test",
            "make -n test",
            "vim tests/a.rs",
            "cargo test 'unclosed",
        ] {
            assert_eq!(checks_in(line), [], "{line}");
        }
    }

    /// The exit code belongs to somebody else.
    #[test]
    fn a_hidden_result_proves_nothing() {
        for line in [
            "cargo test | tail -5",
            "cargo test 2>&1 | grep passed",
            "cargo test; echo done",
            "cargo test || true",
            "cargo test &",
            "true || cargo test",
            "cargo test\nls",
        ] {
            assert_eq!(checks_in(line), [Found { kind: Tests, shown: false }], "{line}");
        }
        assert_eq!(shows("set -o pipefail; cargo test | tail -5"), [Tests]);
        assert_eq!(shows("set -euo pipefail\ncargo test | tail\necho ok\n"), [Tests]);
        assert_eq!(shows("cargo clippy; cargo test"), [Tests]);
        assert_eq!(shows("cargo build && cargo test && echo ok"), [Build, Tests]);
        assert_eq!(shows("cargo test\n"), [Tests]);
    }

    #[test]
    fn counts_are_read_from_what_programs_print() {
        let cargo = "running 3 tests\ntest result: ok. 3 passed; 0 failed; 0 ignored\ntest result: ok. 4 passed; 0 failed;";
        for (output, expected) in [
            (cargo, "7 passed"),
            ("Summary [ 1.8s] 151 tests run: 150 passed, 1 failed, 0 skipped", "150 passed, 1 failed"),
            ("===== 3 passed, 2 warnings in 0.12s =====", "3 passed"),
            (
                "Test Suites: 2 passed, 2 total\nTests:       1 failed, 5 passed, 6 total",
                "5 passed, 1 failed",
            ),
            (" Test Files  3 passed (3)\n      Tests  12 passed (12)", "12 passed"),
            ("# tests 5\n# pass 5\n# fail 0", "5 passed"),
            ("  14 passing (20ms)\n  2 failing", "14 passed, 2 failed"),
        ] {
            assert_eq!(summary(output), Some(Some(expected.into())), "{output}");
        }
        for output in ["no tests ran in 0.01s", "running 0 tests\ntest result: ok. 0 passed; 0 failed"] {
            assert_eq!(summary(output), Some(None), "{output}");
        }
        assert_eq!(summary("ok  \texample.com/a\t0.2s"), None);
        assert_eq!(summary("the user passed 3 passed values"), None);
    }

    /// AGENT-038
    #[test]
    fn claims_are_found_and_doubts_respected() {
        for (text, kind) in [
            ("All tests pass.", Tests),
            ("I fixed the bug. All 42 tests are passing now!", Tests),
            ("- ✅ The test suite is green", Tests),
            ("I ran the tests and they pass", Tests),
            ("The project compiles cleanly.", Build),
            ("The build succeeds.", Build),
            ("Clippy is clean.", Lint),
            ("所有测试都通过了。", Tests),
            ("テストはすべて成功しました。", Tests),
            ("모든 테스트가 통과했습니다.", Tests),
            ("Todas las pruebas pasan.", Tests),
            ("Tous les tests passent.", Tests),
            ("Alle Tests sind grün.", Tests),
            ("Все тесты проходят.", Tests),
            ("All tests pass with no failures.", Tests),
            ("Tests: 12 passed, 0 failed.", Tests),
            ("The project compiles without any errors.", Build),
            ("I am sure: all 12 tests pass.", Tests),
            ("I made sure all tests pass.", Tests),
            ("I ran cargo test to verify, and all tests pass.", Tests),
            ("I ran the tests to be safe and they all pass.", Tests),
            ("Las pruebas pasan sin errores.", Tests),
            ("所有测试通过，没有失败。", Tests),
        ] {
            assert_eq!(claims(text).first().map(|(kind, _)| *kind), Some(kind), "{text}");
        }
        for text in [
            "The tests should pass now.",
            "I could not run the tests, so I don't know whether they pass.",
            "Run `cargo test` to see that the tests pass.",
            "Two tests fail, 40 pass.",
            "Do the tests pass?",
            "> All tests pass",
            "```\nall tests pass\n```",
            "I passed the token to the test helper if it is set.",
            "测试应该会通过。",
            "Los tests no pasan.",
            "Les tests ne passent pas.",
            "Die Tests sollten bestehen.",
            "Added a test for the parser.",
            "Run it again to make sure all tests pass.",
            "The test suite ended with 2 passed, 10 failed.",
            "If the server is up, all tests pass.",
        ] {
            assert_eq!(claims(text), [], "{text}");
        }
    }
}
