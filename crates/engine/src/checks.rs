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

impl Kind {
    pub fn passed(self) -> &'static str {
        match self {
            Self::Tests => "the tests passed",
            Self::Build => "the build passed",
            Self::Lint => "the linter passed",
        }
    }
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
        }) && !words.first().is_some_and(|word| ASKS.contains(&word.as_str()))
            && !parts[..at].iter().any(|(_, joint)| *joint == Joint::Or);
        for inner in found_in(part) {
            let new = Found { kind: inner.kind, shown: shown && inner.shown };
            match found.iter_mut().find(|other| other.kind == new.kind) {
                Some(other) => other.shown |= new.shown,
                None => found.push(new),
            }
        }
    }
    found
}

/// Programs and words after which a line isn't a row of commands that run one after the other, each once at most, or
/// that would see how we look at it.
const NOT_STRAIGHT: [&str; 25] = [
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "select",
    "function", "{", "}", "[[", "!", "coproc", "trap", "shopt", "eval", "exec", "return", "break",
];

/// Commands with pipes between them, and what stands behind the last one.
struct Pipe {
    parts: Vec<String>,
    joint: Joint,
}

/// A line without loops, conditions and the like. `None` for any other, and for one that can't be read for sure.
fn straight(line: &str) -> Option<Vec<Pipe>> {
    // Where the shell keeps what it noted.
    if line.contains("__steps") {
        return None;
    }
    let (mut pipes, mut parts) = (Vec::new(), Vec::new());
    for (part, joint) in split(line)? {
        let part = part.trim().to_owned();
        let words = words_of(&part);
        let first = words.first()?;
        let traces = |word: &String| {
            matches!(word.as_str(), "xtrace" | "functrace")
                || word.starts_with('-') && word.contains(['x', 'T'])
        };
        // `((n++))`, and `list=(a b)`. A group of its own is one part.
        let is_odd = if part.starts_with('(') {
            part.starts_with("((")
        } else {
            part.split_whitespace().skip(1).any(|word| word.starts_with('(')) || part.contains("=(")
        };
        if joint == Joint::Background
            || NOT_STRAIGHT.contains(&first.as_str())
            || first.ends_with("()")
            || first == "set" && words.iter().any(traces)
            || is_odd
        {
            return None;
        }
        parts.push(part);
        if joint != Joint::Pipe {
            pipes.push(Pipe { parts: std::mem::take(&mut parts), joint });
        }
    }
    // The shell notes nothing before a group, so it can't be told apart from what came before it.
    let has_commands = |pipe: &Pipe| pipe.parts.iter().any(|part| !part.starts_with('('));
    (parts.is_empty() && pipes.iter().skip(1).all(has_commands)).then_some(pipes)
}

/// A line that is one part of another: `(cd a && npm test)` or `out=$(npm test)`. It ends as that line does.
fn inner_of(part: &str) -> Option<&str> {
    let part = without_redirects(part.trim());
    if let Some(rest) = part.strip_prefix('(') {
        return rest.strip_suffix(')');
    }
    let (name, value) = part.split_once('=')?;
    let is_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let value = value.strip_prefix('"').and_then(|value| value.strip_suffix('"')).unwrap_or(value);
    value.strip_prefix("$(").filter(|_| is_name)?.strip_suffix(')')
}

/// The checks in one part of a line.
fn found_in(part: &str) -> Vec<Found> {
    inner_of(part).map_or_else(|| checks_of(&words_of(part)), checks_in)
}

/// `npm test 2>&1` is `npm test`.
fn without_redirects(part: &str) -> &str {
    static REDIRECTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:\s*(?:&|\d)?[<>]{1,2}\s*(?:&\d|'[^']*'|"[^"]*"|[^\s'"`;|&<>()]+))+\s*$"#)
            .expect("the pattern is valid")
    });
    REDIRECTS.find(part).map_or(part, |found| part[..found.start()].trim_end())
}

/// Whether it may stop reading before the end. The program in front of it can die of that, however its work went.
fn stops_early(part: &str) -> bool {
    let words = words_of(part);
    let has = |letters: &[char]| words.iter().any(|word| word.starts_with('-') && word.contains(letters));
    match words.first().map(|word| program(word)) {
        Some("head" | "less" | "more") => true,
        Some("grep" | "rg") => has(&['q', 'm']),
        Some("sed") => part.contains('q'),
        Some("awk") => part.contains("exit"),
        _ => false,
    }
}

/// A check by itself, with the exit code that was its own. When that says nothing, it isn't `shown`.
#[derive(Debug, PartialEq)]
pub(crate) struct Ended {
    pub command: String,
    pub exit_code: i32,
    pub found: Vec<Found>,
}

/// Whether the shell has to say how a check in this line ended, because the end of the line doesn't.
pub(crate) fn hides_a_check(line: &str) -> bool {
    let known = checks_in(line);
    let has_check =
        |pipes: Vec<Pipe>| pipes.iter().flat_map(|pipe| &pipe.parts).any(|part| !found_in(part).is_empty());
    (known.is_empty() || known.iter().any(|found| !found.shown)) && straight(line).is_some_and(has_check)
}

/// The checks that ran in a line, each with its own exit code, by what the shell noted
/// ([`ToolOutput::steps`](blinkcode_api::ToolOutput::steps)). None when that doesn't fit the line.
pub(crate) fn ended_in(line: &str, steps: &[Vec<i32>]) -> Vec<Ended> {
    if steps.is_empty() {
        return Vec::new();
    }
    let mut folders = String::new();
    let mut ended = Vec::new();
    for (part, exit_code, is_own) in
        straight(line).and_then(|pipes| followed(pipes, steps)).unwrap_or_default()
    {
        let mut found: Vec<_> = found_in(&part).into_iter().filter(|found| found.shown).collect();
        found.iter_mut().for_each(|found| found.shown = is_own);
        if part.starts_with("cd ") {
            folders.push_str(&format!("{part} && "));
        } else if !found.is_empty() {
            let alone = without_redirects(inner_of(&part).unwrap_or(&part));
            ended.push(Ended { command: format!("{folders}{}", alone.trim()), exit_code, found });
        }
    }
    ended
}

/// Walks the line as the shell did, and gives every part that ran with its exit code, and whether that says how its own
/// work went. `None` when the shell did anything else than the line looks like.
fn followed(pipes: Vec<Pipe>, steps: &[Vec<i32>]) -> Option<Vec<(String, i32, bool)>> {
    let (mut ended, mut begun, mut runs, mut last) = (Vec::new(), 0, true, 0);
    for Pipe { parts, joint } in pipes {
        if runs {
            begun += parts.iter().filter(|part| !part.starts_with('(')).count();
            let (code, each) = steps.get(begun)?.split_first()?;
            // Nothing began after this but our own two notes at the end.
            let is_over = steps.len() == begun + 2;
            if each.len() == parts.len() {
                let stop = parts.iter().rposition(|part| stops_early(part)).unwrap_or_default();
                let own = |at: usize, code: i32| code == 0 || at >= stop;
                let parts = parts.into_iter().zip(each).enumerate();
                ended.extend(parts.map(|(at, (part, code))| (part, *code, own(at, *code))));
            } else if !(is_over && parts[0].starts_with("exit")) {
                return None;
            }
            if is_over {
                return Some(ended);
            }
            last = *code;
        }
        runs = match joint {
            Joint::And => last == 0,
            Joint::Or => last != 0,
            _ => true,
        };
    }
    None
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

/// What stands behind them only decides how the line goes on. Its exit code is never that of the line.
const ASKS: [&str; 4] = ["if", "elif", "while", "until"];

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

/// A simple command without variables and programs in front of it.
fn unwrapped(words: &[String]) -> Option<Vec<&str>> {
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    loop {
        let first = words.first()?;
        let sets_variable = first.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if sets_variable || ASKS.contains(first) || matches!(*first, "!" | "{" | "then" | "else" | "do") {
            // `! cargo test` turns the result around.
            if *first == "!" {
                return None;
            }
            words.remove(0);
            continue;
        }
        let wrapper = program(first);
        if !WRAPPERS.contains(&wrapper) {
            return Some(words);
        }
        words.remove(0);
        // Their own options, a time such as `60s`, and `run` or `exec`.
        while let Some(word) = words.first().copied().filter(|word| {
            word.starts_with('-')
                || word.starts_with(|c: char| c.is_ascii_digit())
                || matches!(*word, "run" | "exec")
        }) {
            // `command -v pytest` only says where it is.
            if wrapper == "command" && matches!(word, "-v" | "-V") {
                return None;
            }
            words.remove(0);
            // `uv run --with pytest python app.py`
            if matches!(word, "--with" | "--from" | "--package" | "--python" | "--directory" | "--project")
                && !words.is_empty()
            {
                words.remove(0);
            }
        }
    }
}

/// With one of these nothing is checked: it says something about itself or about what it would do.
const ONLY_TELLS: [&str; 20] = [
    "--version",
    "-version",
    "-V",
    "-vV",
    "--help",
    "-h",
    "--list",
    "-list",
    "--list-tests",
    "--listTests",
    "--collect-only",
    "--co",
    "--dry-run",
    "--fixtures",
    "--markers",
    "--init",
    "--showConfig",
    "--print-config",
    "--explain",
    "-showBuildSettings",
];

fn checks_of(words: &[String]) -> Vec<Found> {
    let Some(words) = unwrapped(words) else { return Vec::new() };
    let name = program(words[0]);
    let rest = &words[1..];
    if matches!(name, "sh" | "bash" | "zsh" | "dash")
        && let Some(at) = rest.iter().position(|word| word.starts_with('-') && word.ends_with('c'))
    {
        return rest.get(at + 1).map(|line| checks_in(line)).unwrap_or_default();
    }
    // `tsc -v` says its version, and `pytest -v` and `ctest -V` say more.
    let tells = |word: &&str| ONLY_TELLS.contains(word) && (name, *word) != ("ctest", "-V");
    let has_short =
        matches!(name, "tsc" | "vue-tsc" | "jest" | "vitest" | "eslint" | "gcc" | "g++" | "clang");
    if rest.iter().any(tells) || has_short && rest == ["-v"] {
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
    // `make -C tests` and `npm --prefix tests run build` only go there.
    let takes_one = |word: &str| {
        matches!(
            word,
            "-C" | "--prefix" | "--filter" | "-F" | "--dir" | "--cwd" | "--directory" | "--workspace"
        ) || word == "-f" && matches!(name, "make" | "gmake" | "just")
    };
    let plain = || {
        let follows = |at: usize| at > 0 && takes_one(rest[at - 1]);
        let words = rest.iter().enumerate().filter(move |(at, _)| !follows(*at));
        words.map(|(_, word)| *word).filter(|word| !word.starts_with(['-', '+']))
    };
    let first = plain().next().unwrap_or_default();
    // What stands behind these is a program itself. Its words are no names, and only a runner in it counts.
    let is_written_here = |word: &&str| matches!(*word, "-e" | "--eval" | "-p" | "--print" | "-pe");
    if matches!(name, "node" | "tsx" | "ts-node" | "bun" | "deno") && rest.iter().any(is_written_here) {
        return None;
    }
    match name {
        "pytest" | "py.test" | "tox" | "nox" | "jest" | "vitest" | "mocha" | "ava" | "rspec" | "phpunit"
        | "pest" | "ctest" | "behave" | "bats" | "cargo-nextest" => Some(Tests),
        "tsc" | "vue-tsc" | "mypy" | "pyright" | "javac" | "gcc" | "g++" | "clang" | "clang++" | "rustc" => {
            Some(Build)
        }
        // Of these the first word can be something else than a check.
        "ruff" | "biome" | "golangci-lint"
            if matches!(
                first,
                "rule" | "clean" | "config" | "linter" | "linters" | "version" | "help" | "init" | "cache"
            ) =>
        {
            None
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
            if let Some(at) = rest.iter().position(|word| *word == "-c") {
                return runner_in(rest.get(at + 1)?).map(|_| Tests);
            }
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
            // That looks only at how it is written.
            if has("--check") || has("-c") {
                return None;
            }
            by_name(program(first)).filter(|kind| *kind == Tests)
        }
        "make" | "gmake" | "just" | "task" | "rake" | "mage" | "ninja" | "invoke" | "gradle" | "gradlew"
        | "mvn" | "mvnw" | "sbt" | "lein" => {
            if has("-n") {
                return None;
            }
            let named = plain().filter_map(by_name).min();
            named
                .or_else(|| (first.is_empty() && matches!(name, "make" | "gmake" | "ninja")).then_some(Build))
        }
        // What comes behind the first word are names, such as `bazel build //tests:all`.
        "dotnet" | "swift" | "flutter" | "dart" | "mix" | "stack" | "cabal" | "zig" | "composer"
        | "bazel" | "bazelisk" | "buck2" => match first {
            "analyze" => Some(Lint),
            "compile" => Some(Build),
            word => by_name(word),
        },
        // Without that it only gets ready.
        "cmake" => has("--build").then_some(Build),
        "xcodebuild" => Some(if has("test") { Tests } else { Build }),
        "playwright" | "cypress" => matches!(first, "test" | "run").then_some(Tests),
        "terraform" | "tofu" => (first == "validate").then_some(Lint),
        "sh" | "bash" | "zsh" | "dash" => by_name(program(first)).filter(|_| !has("-n")),
        // A script of the project, such as `./scripts/test.sh`.
        _ => by_name(name).filter(|_| name.contains('.') || name.contains('-') || name.contains('_')),
    }
}

/// The test runner that a script in the line itself starts.
fn runner_in(script: &str) -> Option<&'static str> {
    let runners = [("doctest.test", "doctest"), ("unittest.main", "unittest"), ("pytest.main", "pytest")];
    runners.into_iter().find(|(call, _)| script.contains(call)).map(|(_, runner)| runner)
}

/// Whether a script in the line itself runs the tests. Its exit code is then what somebody made of it, and only
/// the counts of the runner say how they went.
pub(crate) fn is_script(line: &str) -> bool {
    tests_in(line).iter().any(|run| run.is_script)
}

/// A run of tests, to compare it with another one.
struct TestRun {
    runner: String,
    /// Paths and modules are written the same way. Of a script it is the whole text.
    words: Vec<String>,
    is_script: bool,
    /// Where a `cd` before it leads.
    folder: Vec<String>,
}

fn tests_in(line: &str) -> Vec<TestRun> {
    let mut folder = Vec::new();
    let mut runs = Vec::new();
    for (part, _) in split(line).unwrap_or_default() {
        let words = words_of(&part);
        let Some(words) = unwrapped(&words) else { continue };
        let (name, rest) = (program(words[0]), &words[1..]);
        if name == "cd" {
            folder.extend(rest.iter().map(|word| (*word).to_owned()));
        }
        if kind_of(name, rest) != Some(Kind::Tests) {
            continue;
        }
        let after = |option: &str| rest.iter().position(|word| *word == option).map(|at| &rest[at + 1..]);
        let is_python = matches!(name, "python" | "python3" | "py" | "pypy3");
        let script = after("-c").filter(|_| is_python);
        let (runner, words) = match (script, after("-m").filter(|_| is_python)) {
            (Some([text, ..]), _) => (runner_in(text).unwrap_or(name), &script.unwrap_or_default()[..1]),
            (_, Some([module, more @ ..])) => (*module, more),
            _ => (name, rest),
        };
        let words = words.iter().map(|word| as_module(word)).collect();
        let is_script = script.is_some();
        runs.push(TestRun { runner: runner.to_owned(), words, is_script, folder: folder.clone() });
    }
    runs
}

/// `tests/test_a.py` and `tests.test_a` are the same.
fn as_module(word: &str) -> String {
    let word = word.strip_prefix("./").unwrap_or(word);
    let word = word.strip_suffix(".py").or_else(|| word.strip_suffix('/')).unwrap_or(word);
    word.replace('/', ".")
}

/// Whether a run of `whole` has `part` in it by its name: the same, or a folder or module around it.
fn is_within(part: &str, whole: &str) -> bool {
    part.strip_prefix(whole).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', ':']))
}

/// Words that leave nothing out: how much is printed, and when to stop.
const HARMLESS: [&str; 12] = [
    "-q",
    "-qq",
    "-v",
    "-vv",
    "-s",
    "-x",
    "--verbose",
    "--quiet",
    "--tb",
    "--color",
    "--locked",
    "--no-fail-fast",
];

/// Whether `later` ran at least the tests of `failed`, only started in another way. Then its
/// result is the one that counts. When in doubt it did not, and the failure stays. `has_counts`:
/// the failed run came as far as its tests.
pub(crate) fn runs_again(later: &str, failed: &str, has_counts: bool) -> bool {
    let is_harmless = |word: &&String| HARMLESS.contains(&word.split('=').next().unwrap_or_default());
    // Anything else in the line may be what failed.
    let others = |line: &str| {
        let parts = split(line).unwrap_or_default().into_iter().map(|(part, _)| part.trim().to_owned());
        parts.filter(|part| tests_in(part).is_empty() && !part.starts_with("cd ")).collect::<Vec<_>>()
    };
    let same_beside = others(later);
    if !others(failed).iter().all(|part| same_beside.contains(part)) {
        return false;
    }
    let (later, failed) = (tests_in(later), tests_in(failed));
    // Of two runs in a line the exit code may hide how the first one ended.
    let [new] = &later[..] else { return false };
    let covers = |old: &TestRun| {
        if new.runner != old.runner || new.folder != old.folder || old.is_script {
            return false;
        }
        let names = |run: &TestRun| run.words.iter().any(|word| !word.starts_with('-'));
        if new.is_script {
            return !has_counts
                && names(old)
                && old.words.iter().all(|word| new.words[0].contains(word.as_str()));
        }
        // Without a name nobody knows which tests ran: the project's settings can leave some out. That is
        // enough only for a run that came to none of its own.
        if names(old) && !names(new) {
            return !has_counts
                && new.words.iter().all(|word| is_harmless(&word) || old.words.contains(word));
        }
        let is_name = |word: &&String| !word.starts_with('-');
        let within =
            |word: &String, wholes: &TestRun| wholes.words.iter().any(|whole| is_within(word, whole));
        let options = |some: &TestRun, others: &TestRun| {
            let mut options = some.words.iter().filter(|word| word.starts_with('-'));
            options.all(|word| is_harmless(&word) || others.words.contains(word))
        };
        let keeps_all = old.words.iter().filter(is_name).all(|word| within(word, new));
        // A name more could be one that leaves others out.
        let adds_none = new.words.iter().filter(is_name).all(|whole| {
            let mut parts = old.words.iter().filter(is_name);
            parts.any(|part| is_within(part, whole))
        });
        keeps_all && adds_none && options(new, old) && options(old, new)
    };
    !failed.is_empty() && failed.iter().all(covers)
}

/// Whether something behind the last check of a line may have changed what the check saw.
pub(crate) fn goes_on_after_checks(line: &str) -> bool {
    const ONLY_SAY: [&str; 14] = [
        "echo", "printf", "true", "false", ":", "exit", "cat", "head", "tail", "grep", "ls", "wc", "test",
        "[",
    ];
    let parts = split(line).unwrap_or_default();
    let is_check = |(part, _): &(String, Joint)| !found_in(part).is_empty();
    let Some(last) = parts.iter().rposition(is_check) else { return false };
    let may_change = |at: usize| {
        // What a check prints is often kept in a file. That is a report, and none of the work.
        if parts[last..at].iter().all(|(_, joint)| *joint == Joint::Pipe) {
            return false;
        }
        let part = parts[at].0.replace("2>&1", "").replace(">/dev/null", "").replace("> /dev/null", "");
        let part = part.replace(">&2", "");
        let words = words_of(&part);
        // `code=$?` keeps a number, and changes no file.
        if words.len() == 1
            && words[0].contains('=')
            && unwrapped(&words).is_none()
            && !part.contains(['(', '`'])
        {
            return false;
        }
        let name = unwrapped(&words).map(|words| program(words[0]).to_owned()).unwrap_or_default();
        part.contains('>') || !ONLY_SAY.contains(&name.as_str())
    };
    (last + 1..parts.len()).any(may_change)
}

/// Whether somebody waits in this line for time to pass or for something to happen: `sleep`, a loop that sleeps and looks,
/// `tail -f`. What else it does is for somebody else to say.
pub(crate) fn has_a_wait(line: &str) -> bool {
    const BEFORE: [&str; 9] = ["while", "until", "do", "if", "then", "else", "!", "time", "{"];
    let follows = |words: &[String]| {
        let is_it = |word: &String| {
            word == "--follow"
                || word.starts_with('-') && !word.starts_with("--") && word.contains(['f', 'F'])
        };
        words.iter().any(is_it)
    };
    split(line).unwrap_or_default().iter().any(|(part, _)| {
        let words = words_of(part);
        let from = words.iter().position(|word| !BEFORE.contains(&word.as_str())).unwrap_or(words.len());
        let Some((name, rest)) = words[from..].split_first() else { return false };
        match name.as_str() {
            "sleep" | "wait" | "watch" => true,
            "tail" | "journalctl" => follows(rest),
            "docker" | "podman" | "kubectl" => {
                rest.first().is_some_and(|word| word == "wait")
                    || rest.iter().any(|word| word == "logs") && follows(rest)
            }
            _ => false,
        }
    })
}

/// Whether a line only tells Git about files. A hook of the project may still change some.
pub(crate) fn only_tells_git(line: &str) -> bool {
    let parts = split(line).unwrap_or_default();
    let tells = |(part, _): &(String, Joint)| {
        let words = words_of(part);
        let words = unwrapped(&words).unwrap_or_default();
        matches!(words[..], ["git", "add" | "commit" | "push" | "fetch" | "tag", ..])
    };
    !parts.is_empty() && parts.iter().all(tells)
}

/// Whether the program that runs the tests isn't there at all.
pub(crate) fn is_missing(line: &str, output: &str) -> bool {
    tests_in(line).iter().any(|run| {
        let ends = ["No module named {}", "{}: not found", "{}: command not found"]
            .map(|words| format!(": {}", words.replace("{}", &run.runner)));
        output.lines().any(|line| ends.iter().any(|end| line.trim_end().ends_with(end)))
    })
}

/// What a script, target or task is for, going by its name.
fn by_name(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let any = |names: &[&str]| words.iter().any(|word| names.contains(word));
    if any(&["test", "tests", "unittest", "spec", "specs", "e2e", "verify", "integration", "testing"]) {
        // `setup-test-db` and `create_tests.py` run none.
        let prepares = ["setup", "seed", "prepare", "create", "generate", "reset", "clean", "teardown"];
        (!any(&prepares)).then_some(Kind::Tests)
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
    // What `doctest.testmod()` returns.
    static RESULTS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"TestResults\(failed=(\d+), attempted=(\d+)").ok());
    for counted in RESULTS.as_ref()?.captures_iter(output) {
        let number = |at: usize| counted[at].parse::<u64>().unwrap_or_default();
        (seen, failed) = (true, failed + number(1));
        passed += number(2).saturating_sub(number(1));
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

/// What an answer still claims after it was asked for proof: the claims of what was added to it, and those of the
/// first one that the addition says nothing about.
pub(crate) fn claims_after(first: &str, added: &str) -> Vec<(Kind, String)> {
    let mut claims_now = claims(added);
    let lower = added.to_lowercase();
    let speaks_of = |kind: Kind| {
        let names = |language: &&Language| {
            language.subjects.iter().any(|(of, names)| *of == kind && language.has(names, &lower))
        };
        LANGUAGES.iter().any(|language| names(&language))
    };
    let silent = claims(first).into_iter().filter(|(kind, _)| !speaks_of(*kind));
    claims_now.extend(silent);
    claims_now
}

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
            ("pytest -v", Tests),
            ("ctest -V", Tests),
            ("command pytest", Tests),
            ("uv run --with pytest pytest -q", Tests),
            ("npm --prefix web test", Tests),
            ("pnpm --filter web build", Build),
            ("make -C tests", Build),
            ("make -C web test", Tests),
            ("bazel test //shop/...", Tests),
            ("bazel build //tests:all", Build),
            ("cmake --build out", Build),
            ("ruff check .", Lint),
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
            // The word stands in a program, in a name or in a question, and nothing was tested.
            r#"node -e "console.log(require('./package.json').scripts.test)""#,
            r#"node -p "require('./package.json').scripts.test""#,
            r#"bun -e "console.log(pkg.scripts.test)""#,
            r#"deno eval "console.log(a.test)""#,
            r#"python3 -c "import json; print(json.load(open('package.json'))['scripts']['test'])""#,
            "node --check tests/a.test.js",
            "bash -n run_tests.sh",
            "command -v pytest",
            "uv run --with pytest python app.py",
            "npm --prefix tests install",
            "npm pkg get scripts.test",
            "dotnet test --list-tests",
            "npx jest --listTests",
            "npx tsc -v",
            "rustc --explain E0308",
            "xcodebuild -list",
            "cmake -B build",
            "ruff rule F401",
            "./scripts/setup-test-db.sh",
            "python make/create_tests.py",
            "npm run test:seed",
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
            "if cargo test; then echo ok; fi",
            "set -e; if cargo test; then echo ok; fi",
            "bash -c 'cargo test | tail'",
        ] {
            assert_eq!(checks_in(line), [Found { kind: Tests, shown: false }], "{line}");
        }
        assert_eq!(shows("set -o pipefail; cargo test | tail -5"), [Tests]);
        assert_eq!(shows("set -euo pipefail\ncargo test | tail\necho ok\n"), [Tests]);
        assert_eq!(shows("cargo clippy; cargo test"), [Tests]);
        assert_eq!(shows("cargo build && cargo test && echo ok"), [Build, Tests]);
        assert_eq!(shows("cargo test\n"), [Tests]);
        assert_eq!(shows("(cd a && cargo test) 2>&1"), [Tests]);
    }

    /// Each check with its own exit code, from what bash noted before each command of the line.
    #[test]
    fn a_hidden_check_is_found_by_the_steps_of_the_shell() {
        let tests = [Found { kind: Tests, shown: true }];
        let steps = |text: &str| -> Vec<Vec<i32>> {
            text.split('/').map(|step| step.split(' ').map(|code| code.parse().unwrap()).collect()).collect()
        };
        for (line, noted, command, code) in [
            ("npm test 2>&1 | tail -20", "0/0 0/0 3 0/0 3 0", "npm test", 3),
            ("npm test 2>&1 | tail -20", "0/0 0/0 0 0/0 0 0", "npm test", 0),
            (
                "npm test > /tmp/a.log 2>&1; code=$?; tail -5 /tmp/a.log; echo \"exit $code\"",
                "0/3 3/0 0/0 0/0 0/0 0",
                "npm test",
                3,
            ),
            (
                "cd web && CI=1 npm test | tee out.txt | tail -1; echo ${PIPESTATUS[0]}",
                "0/0 0/0 0/0 0/0 1 0 0/0 0/0 0",
                "cd web && CI=1 npm test",
                1,
            ),
            ("(cd web && npm test) 2>&1 | tail -1", "0/0 3 0/0 3 0", "cd web && npm test", 3),
            ("out=$(npm test 2>&1); echo \"$out\" | tail -3", "0/3 3/3 3/0 0 0/0 0 0", "npm test", 3),
            ("npm test || true", "0/3 3/0 0/0 0", "npm test", 3),
            ("source venv/bin/activate && npm test 2>&1 | tail -5", "0/0 0/0 0/0 3 0/0 3 0", "npm test", 3),
            ("npm test && echo ok || echo bad", "0/0 0/0 0/0 0", "npm test", 0),
            ("npm test | cat; exit ${PIPESTATUS[0]}", "0/0 0/0 3 0/3 3 0/3 3 0", "npm test", 3),
            ("set -e; npm test | tail -1; false; echo never", "0/0 0/0 0/0 3 0/1 1/1 1", "npm test", 3),
        ] {
            assert!(hides_a_check(line), "{line}");
            let wanted = Ended { command: command.into(), exit_code: code, found: tests.to_vec() };
            assert_eq!(ended_in(line, &steps(noted)), [wanted], "{line}");
        }
        // Whoever reads only the first lines can be the death of the tests, but nobody passes by mistake.
        for (code, shown) in [(0, true), (1, false), (141, false)] {
            let ended =
                ended_in("npm test | head -5", &[vec![0], vec![0], vec![0, code, 0], vec![0, code, 0]]);
            assert_eq!((ended.len(), ended[0].found[0].shown), (1, shown), "{code}");
        }
        // Two in a line, and the second one never ran.
        let line = "npm run build | tail && npm test | tail";
        let codes = |noted: &str| -> Vec<_> {
            let ended = ended_in(line, &steps(noted));
            ended.into_iter().map(|check| (check.command, check.exit_code)).collect()
        };
        let (build, test) = ("npm run build".to_owned(), "npm test".to_owned());
        assert_eq!(codes("0/0 0/0 2 0/0 2 0/0 1 0/0 1 0"), [(build.clone(), 2), (test, 1)]);
        assert_eq!(codes("0/0 0/1 2 1/1 2 1"), [(build, 2)]);
        // What doesn't fit the line proves nothing, and neither does a line that says so by itself.
        for noted in ["0/0 0/0 3 0", "0/0 0/3 3/3 3", "0/0 0/0 0/0 3 0/0 3 0/0 0/0 0", "0/0/0/0"] {
            assert_eq!(ended_in("npm test 2>&1 | tail -20", &steps(noted)), [], "{noted}");
        }
        for line in [
            "npm test",
            "cargo build && cargo test",
            "ls | tail",
            "npm test & wait",
            "if npm test; then echo ok; fi",
            "for i in 1 2; do npm test; done | tail",
            "set -x; npm test | tail",
            "trap 'echo bye' EXIT; npm test | tail",
            "npm test; (echo a)",
            "f() { npm test; }; f | tail",
            "! npm test | tail",
            "npm test | tail; unset __steps",
        ] {
            assert!(!hides_a_check(line), "{line}");
        }
    }

    #[test]
    fn what_an_answer_still_claims_after_it_was_asked() {
        let claims = |added: &str| -> Vec<String> {
            claims_after("Done. All tests pass.", added).into_iter().map(|(_, claim)| claim).collect()
        };
        assert_eq!(claims("I did not run the tests."), Vec::<String>::new(), "it takes that back");
        assert_eq!(claims("As I said."), ["All tests pass."]);
        assert_eq!(claims("The tests pass, really."), ["The tests pass, really."]);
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

    #[test]
    fn the_same_tests_in_another_way_are_known() {
        let script = |call: &str| format!("python3 -c \"import doctest, a.more as m; r = {call}; print(r)\"");
        let (doctests, own) = ("python3 -m doctest a/more.py", script("doctest.testmod(m)"));
        for (later, failed, has_counts) in [
            (own.as_str(), doctests, false),
            ("PYTHONPATH=src pytest tests/test_a.py", "pytest tests/test_a.py", true),
            ("python3 -m pytest -q tests/test_a.py", ".venv/bin/pytest tests/test_a.py --tb=short", true),
            ("python3 -m unittest tests.test_a", "python -m unittest tests/test_a.py", true),
            ("pytest", "pytest tests/test_a.py", false),
            ("pytest -q", "pytest", true),
            ("pytest tests/", "pytest tests/test_a.py", true),
            ("pytest tests/test_a.py", "pytest tests/test_a.py::test_sum", true),
            ("cargo test parser", "cargo test parser::nested", true),
            ("cd web && npx vitest run", "cd web && vitest run", true),
            ("cargo test --locked", "cargo test", true),
            (". env/bin/activate && X=1 pytest a.py", ". env/bin/activate && pytest a.py", true),
        ] {
            assert!(runs_again(later, failed, has_counts), "{later} after {failed}");
        }
        for (later, failed, has_counts) in [
            (own.as_str(), doctests, true),
            (own.as_str(), "python3 -m doctest a/other.py", false),
            (&script("print(m)"), doctests, false),
            ("pytest tests/test_b.py", "pytest tests/test_a.py", false),
            // The project's settings may leave it out.
            ("pytest", "pytest integration/test_x.py", true),
            ("pytest -q", "pytest tests/test_a.py", true),
            ("pytest test", "pytest tests/test_a.py", true),
            ("cargo test parser", "cargo test", true),
            ("pytest tests/test_a.py", "pytest", true),
            ("pytest -k easy tests/test_a.py", "pytest tests/test_a.py", true),
            ("pytest tests/test_a.py", "pytest tests/test_a.py tests/test_b.py", true),
            ("pytest", "./scripts/run_tests.sh", false),
            ("cd web && npm test", "npm test", false),
            ("cargo test -p a", "cargo test", true),
            ("cargo test", "cargo test && cargo clippy", true),
            ("pytest a.py", "pytest a.py && ./deploy.sh", true),
            ("pytest a.py; pytest b.py", "pytest a.py", true),
            ("cargo clippy", "cargo test", true),
            ("ls", "pytest", false),
        ] {
            assert!(!runs_again(later, failed, has_counts), "{later} after {failed}");
        }
        assert!(is_script(&own) && !is_script(doctests));
        assert_eq!(summary("TestResults(failed=0, attempted=585)"), Some(Some("585 passed".into())));
        assert_eq!(summary("TestResults(failed=2, attempted=5)"), Some(Some("3 passed, 2 failed".into())));
        assert_eq!(summary("TestResults(failed=0, attempted=0)"), Some(None));
        assert!(is_missing("pytest -q", "sh: 1: pytest: not found\n[exit code 127]"));
        assert!(is_missing("python3 -m pytest", "/usr/bin/python3: No module named pytest"));
        assert!(!is_missing("python3 -m pytest", "ModuleNotFoundError: No module named 'pytest'"));
        assert!(!is_missing("./run_tests.sh", "./run_tests.sh: line 3: coverage: command not found"));
    }

    #[test]
    fn what_comes_behind_a_check_can_change_what_it_saw() {
        for line in [
            "pytest && sed -i s/a/b/ src/x.py",
            "cargo test; ./generate.sh",
            "pytest && echo 'x = 1' > src/x.py",
            "pytest | tail -5 && mv a.py b.py",
            "(cd a && pytest) | tail -5; mv a.py b.py",
            "pytest > /tmp/a; code=$(rm -v b.py)",
        ] {
            assert!(goes_on_after_checks(line), "{line}");
        }
        for line in [
            "pytest",
            "sed -i s/a/b/ src/x.py && pytest",
            "pytest 2>&1 | tee report.txt",
            "pytest > out.txt; tail -3 out.txt",
            "cargo test 2>&1 && echo ok",
            "pytest > /tmp/a 2>&1; code=$?; tail -5 /tmp/a; echo \"exit $code\" >&2",
            "ls",
        ] {
            assert!(!goes_on_after_checks(line), "{line}");
        }
        assert!(only_tells_git("git add src/x.py && git commit -m 'It works'"));
        for line in ["git commit -m x && rm a", "git checkout main", "rm a", ""] {
            assert!(!only_tells_git(line), "{line}");
        }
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

    #[test]
    fn a_line_that_waits_is_seen() {
        for line in [
            "sleep 60",
            "until curl -s localhost:3000; do sleep 2; done",
            "for i in $(seq 9); do echo $i; sleep 1; done",
            "while ! test -e go\ndo\n  sleep 1\ndone",
            "tail -f log.txt",
            "tail -n 5 -F log.txt | grep error",
            "docker logs --follow web",
            "kubectl wait --for=condition=ready pod/web",
            "wait",
        ] {
            assert!(has_a_wait(line), "{line}");
        }
        for line in
            ["cargo test", "tail -n 50 log.txt", "echo sleep 5", "docker build -f Dockerfile .", "./sleep.sh"]
        {
            assert!(!has_a_wait(line), "{line}");
        }
    }
}
