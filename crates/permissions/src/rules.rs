//! Rules as people write them: `Bash(git status:*)`, `Read(./secrets/**)`, `mcp__server__tool`.

use std::path::{Path, PathBuf};

use blinkcode_config::{Behavior, Config, Level, Origin, Severity, TOOLS, with_our_name};
use serde_json::Value;

use crate::{
    Places,
    facts::Word,
    glob::{PathPattern, Pattern, ReadyPattern},
    judge::Judged,
    paths::{self, Names},
    syntax::{Node, Piece, parse},
};

/// One rule, with the file and line it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub behavior: Behavior,
    /// As it was written.
    pub text: String,
    pub origin: Origin,
    pub(crate) covers: Covers,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Covers {
    /// A whole tool, or several with a star.
    Tool(Pattern),
    Command(CommandRule),
    /// Files for reading, or for changing.
    File {
        changes: bool,
        path: PathRule,
    },
    /// Other computers that commands may reach, and ports of this one: `Bash(network:example.com)`.
    Hosts(Vec<String>),
    /// A command, as long as the files that decide what it starts are the same:
    /// `Bash(unchanged:compose.yaml=1a2b… docker compose up:*)`.
    Unchanged {
        files: Vec<Unchanged>,
        command: CommandRule,
    },
    /// Web pages by domain.
    Site {
        tool: String,
        host: Pattern,
    },
    /// Agents and skills by name.
    Named {
        tool: String,
        name: Pattern,
    },
    /// A tool with a certain argument, such as `Bash(run_in_background:true)`.
    Input {
        tool: String,
        key: String,
        value: Pattern,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandRule {
    /// `Bash` or `Bash(*)`
    pub everything: bool,
    pub variables: Vec<(String, String)>,
    pub words: Vec<String>,
    /// More words may follow.
    pub more: bool,
    /// For a star that isn't at the end.
    pub pattern: Option<Pattern>,
}

/// A file and the sum it had when somebody said yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unchanged {
    /// From the project, or in full for one outside.
    pub name: String,
    pub sum: String,
}

/// The rule that lasts as long as these files are the same.
pub(crate) fn while_unchanged(files: &[Unchanged], command: &str) -> String {
    let files: Vec<String> = files.iter().map(|file| format!("{}={}", file.name, file.sum)).collect();
    format!("Bash(unchanged:{} {command})", files.join(","))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathRule {
    pub start: Start,
    pub path: String,
    /// `!`: takes files out of the rules before it in the same file.
    pub except: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    /// `//etc/hosts`
    Disk,
    /// `~/notes`
    Home,
    /// `/src`: the folder the rule belongs to.
    Folder,
    /// `./src` and `src/x`: the same.
    Here,
    /// `.env`: a name in any folder.
    AnyFolder,
}

/// A rule that can't be read as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleProblem {
    pub behavior: Behavior,
    pub text: String,
    pub origin: Origin,
    /// What is wrong, what was done about it, and the nearest correct rule.
    pub message: String,
    pub suggestion: Option<String>,
    /// `Unsafe` when every call is asked about because of it.
    pub severity: Severity,
}

/// All rules. The order they were added in makes no difference: a refusal beats a question,
/// and a question beats a permission.
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    pub(crate) rules: Vec<Rule>,
    problems: Vec<RuleProblem>,
    careful: bool,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// The rules of all settings files, each with its file and line.
    pub fn from_config(config: &Config) -> Self {
        let mut set = Self { careful: config.cautious(), ..Self::default() };
        for rule in config.permission_rules() {
            set.add(rule.behavior, &rule.rule, rule.origin);
        }
        set
    }

    /// Adds a rule. A misspelled refusal counts as the one that was meant; when that isn't
    /// clear, every call is asked about until it is corrected. A misspelled permission is
    /// left out.
    pub fn add(&mut self, behavior: Behavior, text: &str, origin: Origin) {
        let wrong = match read(text) {
            Ok(covers) => {
                if let Some(name) = names_nothing(&covers) {
                    let (does, severity) = match behavior {
                        Behavior::Deny => ("refuses", Severity::Warning),
                        Behavior::Ask => ("asks about", Severity::Warning),
                        Behavior::Allow => ("allows", Severity::Hint),
                    };
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin: origin.clone(),
                        message: format!("There is no tool `{name}` here, so this rule {does} nothing."),
                        suggestion: None,
                        severity,
                    });
                }
                self.rules.push(Rule { behavior, text: text.trim().to_owned(), origin, covers });
                return;
            }
            Err(wrong) => wrong,
        };
        let meant =
            wrong.meant.as_deref().filter(|_| behavior != Behavior::Allow).and_then(|meant| read(meant).ok());
        let instead =
            wrong.meant.as_ref().map(|meant| format!(" Did you mean `{meant}`?")).unwrap_or_default();
        let done = match (behavior, &meant) {
            (Behavior::Allow, _) => "It allows nothing until it is corrected.",
            (_, Some(_)) => "It counts as that one.",
            (_, None) => "Every call is asked about until it is corrected.",
        };
        let is_unsafe = meant.is_none() && behavior != Behavior::Allow;
        self.careful |= is_unsafe;
        self.problems.push(RuleProblem {
            behavior,
            text: text.to_owned(),
            origin: origin.clone(),
            message: format!("The rule `{}` can't be read: {}.{instead} {done}", text.trim(), wrong.why),
            suggestion: wrong.meant,
            severity: if is_unsafe { Severity::Unsafe } else { Severity::Warning },
        });
        if let Some(covers) = meant {
            self.rules.push(Rule { behavior, text: text.trim().to_owned(), origin, covers });
        }
    }

    /// Short for a rule of the person, as for one run.
    #[must_use]
    pub fn with(mut self, behavior: Behavior, text: &str) -> Self {
        self.add(behavior, text, Origin { level: Level::CommandLine, ..Origin::default() });
        self
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Rules that can't be read or that do nothing, to show at the start.
    pub fn problems(&self) -> &[RuleProblem] {
        &self.problems
    }

    /// Something that protects the person can't be honoured, so every call is asked about.
    pub fn careful(&self) -> bool {
        self.careful
    }
}

struct Wrong {
    why: String,
    meant: Option<String>,
}

fn wrong<T>(why: impl Into<String>, meant: Option<String>) -> Result<T, Wrong> {
    Err(Wrong { why: why.into(), meant })
}

/// Names that a rule can have beside those of our tools. What two of them read, `Read` reads here.
const ALSO: [&str; 4] = ["LS", "NotebookRead", "PowerShell", "apply_patch"];

fn is_known(tool: &str) -> bool {
    TOOLS.contains(&tool) || ALSO.contains(&tool)
}

fn read(text: &str) -> Result<Covers, Wrong> {
    let text = text.trim();
    if text.is_empty() {
        return wrong("it is empty", None);
    }
    let (tool, inside) = match text.split_once('(') {
        None => (text, None),
        Some((tool, rest)) => match rest.strip_suffix(')') {
            Some(inside) => (tool.trim_end(), Some(inside.trim())),
            None => {
                let meant = format!("{}({})", near(tool).unwrap_or(tool), rest.trim_end_matches(')'));
                return wrong("its bracket isn't closed at the end", read(&meant).ok().map(|_| meant));
            }
        },
    };
    // `bash`, and what other programs call the same tool. The rest of the rule stays as it is.
    let ours = if tool == "ApplyPatch" { "apply_patch".into() } else { with_our_name(tool) };
    let tool = ours.as_str();
    let named_right =
        |tool: &str| inside.map_or_else(|| tool.to_owned(), |inside| format!("{tool}({inside})"));
    if tool.starts_with("mcp__") {
        return match inside {
            None | Some("*") => mcp(tool),
            Some(_) => wrong("a rule for an MCP tool has no brackets", Some(tool.to_owned())),
        };
    }
    if !is_known(tool) && !tool.contains('*') {
        // A name far from every tool of ours may be one we don't have. It harms nobody alone.
        return match near(tool) {
            Some(near) => wrong(format!("there is no tool `{tool}`"), Some(named_right(near))),
            None if inside.is_none() && tool.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') => {
                Ok(Covers::Tool(Pattern::literal(tool)))
            }
            None => wrong(format!("there is no tool `{tool}`"), None),
        };
    }
    let everything = matches!(inside, None | Some("*"));
    match (tool, inside) {
        (_, Some("")) => wrong("there is nothing between its brackets", Some(tool.to_owned())),
        ("Bash" | "PowerShell", _) if everything => Ok(Covers::Command(CommandRule {
            everything: true,
            variables: Vec::new(),
            words: Vec::new(),
            more: true,
            pattern: None,
        })),
        ("Bash" | "PowerShell", Some(inside)) => command(tool, inside),
        ("Read" | "Edit", None) => Ok(Covers::File {
            changes: tool == "Edit",
            path: PathRule { start: Start::Disk, path: "**".into(), except: false },
        }),
        (
            "Read" | "Edit" | "Write" | "NotebookEdit" | "apply_patch" | "Glob" | "Grep" | "LS"
            | "NotebookRead",
            Some(inside),
        ) => {
            let changes = matches!(tool, "Edit" | "Write" | "NotebookEdit" | "apply_patch");
            Ok(Covers::File { changes, path: path(inside)? })
        }
        ("WebFetch" | "WebSearch", Some(inside)) if inside != "*" => site(tool, inside),
        ("Task" | "Skill", Some(inside)) if inside != "*" => {
            let name = inside.strip_suffix(":*").or(inside.strip_suffix(" *")).unwrap_or(inside);
            Ok(Covers::Named { tool: tool.into(), name: Pattern::read(name) })
        }
        (_, Some(inside)) if inside != "*" => match inside.split_once(':') {
            Some((key, value)) if crate::facts::is_name(key.trim()) => Ok(Covers::Input {
                tool: tool.into(),
                key: key.trim().into(),
                value: Pattern::read(value.trim()),
            }),
            _ => wrong(format!("`{tool}` takes no such rule"), Some(tool.to_owned())),
        },
        _ => Ok(Covers::Tool(Pattern::read(tool))),
    }
}

/// The name, when a rule is about a whole tool and there is none of that name.
fn names_nothing(covers: &Covers) -> Option<String> {
    let Covers::Tool(name) = covers else { return None };
    let name = name.text()?;
    let is_ours = TOOLS.contains(&name.as_str()) || name == "apply_patch";
    (!is_ours && !name.starts_with("mcp__")).then_some(name)
}

fn mcp(tool: &str) -> Result<Covers, Wrong> {
    let rest = &tool["mcp__".len()..];
    if rest.is_empty() || tool.contains(char::is_whitespace) {
        return wrong("the name of the MCP server is missing", None);
    }
    // `mcp__server` stands for all of its tools.
    let whole =
        if rest.contains("__") || rest.contains('*') { tool.to_owned() } else { format!("{tool}__*") };
    Ok(Covers::Tool(Pattern::read(&whole)))
}

/// `registry.npmjs.org`, `*.example.com`, `localhost:5432`, or several of them.
fn hosts(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    let names: Vec<String> = inside
        .split([' ', ','])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_lowercase)
        .collect();
    let is_right =
        |name: &String| name == "*" || crate::ways::is_host(name.strip_prefix("*.").unwrap_or(name));
    if let Some(name) = names.iter().find(|name| !is_right(name)) {
        let host = name
            .split_once("://")
            .map_or(name.as_str(), |(_, rest)| rest)
            .split('/')
            .next()
            .unwrap_or_default();
        let meant = host.contains('.').then(|| format!("{tool}(network:{host})"));
        return wrong(
            "after `network:` comes a host such as `registry.npmjs.org`, or a port as in `localhost:5432`",
            meant,
        );
    }
    if names.is_empty() {
        return wrong("after `network:` comes a host such as `registry.npmjs.org`", None);
    }
    Ok(Covers::Hosts(names))
}

/// `compose.yaml=1a2b…,.env=3c4d… docker compose up:*`
fn unchanged(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    let read = |file: &str| {
        let (name, sum) = file.split_once('=')?;
        let is_sum = sum.len() == 32 && sum.chars().all(|c| c.is_ascii_hexdigit());
        (is_sum && !name.is_empty()).then(|| Unchanged { name: name.to_owned(), sum: sum.to_owned() })
    };
    let found = inside.split_once(' ').and_then(|(files, line)| {
        let files: Option<Vec<Unchanged>> = files.split(',').map(read).collect();
        match command(tool, line).ok()? {
            Covers::Command(command) if !command.everything && command.pattern.is_none() => {
                Some(Covers::Unchanged { files: files?, command })
            }
            _ => None,
        }
    });
    let why = "after `unchanged:` come files with their sums and a command. We write such rules ourselves";
    found.map_or_else(|| wrong(why, None), Ok)
}

fn command(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    if let Some(names) = inside.strip_prefix("network:") {
        return hosts(tool, names);
    }
    if let Some(rest) = inside.strip_prefix("unchanged:") {
        return unchanged(tool, rest);
    }
    if let Some((key, value)) = inside.split_once(':')
        && matches!(
            key,
            "run_in_background"
                | "tty"
                | "timeout"
                | "unconfined_reason"
                | "wake_on"
                | "wake_after"
                | "description"
        )
        && value != "*"
    {
        return Ok(Covers::Input { tool: tool.into(), key: key.into(), value: Pattern::read(value) });
    }
    let (start, more) = match inside.strip_suffix(":*").or(inside.strip_suffix(" *")) {
        Some(start) => (start.trim_end(), true),
        None => (inside, false),
    };
    // `git*` is `git` with anything after it, and never another program such as `git-evil`.
    let (start, more) = match start.strip_suffix('*') {
        Some(name) if !more && !name.is_empty() && !name.contains([' ', '*', '\\']) => (name, true),
        _ => (start, more),
    };
    let has_star = {
        let bare = start.replace("\\*", "");
        bare.contains('*')
    };
    if has_star {
        let mut pattern = Pattern::read(start);
        if more {
            pattern.0.push(crate::glob::Token::Star);
        }
        return Ok(Covers::Command(CommandRule {
            everything: false,
            variables: Vec::new(),
            words: Vec::new(),
            more,
            pattern: Some(pattern),
        }));
    }
    let start = start.replace("\\*", "*");
    let (variables, words) =
        words(&start).unwrap_or_else(|| (Vec::new(), start.split_whitespace().map(str::to_owned).collect()));
    Ok(Covers::Command(CommandRule { everything: false, variables, words, more, pattern: None }))
}

type Words = (Vec<(String, String)>, Vec<String>);

/// The words of a rule, read like a command. `None`: it isn't one plain command.
fn words(text: &str) -> Option<Words> {
    let tree = parse(text).ok()?;
    let Node::List(links) = &tree.root else { return None };
    let [link] = links.as_slice() else { return None };
    let Node::Simple(simple) = &link.node else { return None };
    if !simple.redirects.is_empty() || link.background {
        return None;
    }
    let literal = |pieces: &Vec<Piece>| {
        pieces.iter().try_fold(String::new(), |mut all, piece| match piece {
            Piece::Text { text, .. } => {
                all.push_str(text);
                Some(all)
            }
            Piece::Star => {
                all.push('*');
                Some(all)
            }
            Piece::Question => {
                all.push('?');
                Some(all)
            }
            _ => None,
        })
    };
    let variables = simple
        .assignments
        .iter()
        .map(|assignment| Some((assignment.name.clone(), literal(&assignment.value)?)))
        .collect::<Option<_>>()?;
    Some((variables, simple.words.iter().map(literal).collect::<Option<_>>()?))
}

fn path(inside: &str) -> Result<PathRule, Wrong> {
    let (inside, except) = match inside.strip_prefix('!') {
        Some(inside) => (inside, true),
        None => (inside, false),
    };
    let text = if cfg!(windows) {
        paths::without_long_form(inside).unwrap_or(inside).replace('\\', "/")
    } else {
        inside.to_owned()
    };
    if text.contains("[:") {
        return wrong("a pattern can't hold `[:`", None);
    }
    let drive = text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic();
    let (start, path) = if drive {
        (Start::Disk, text.as_str())
    } else if let Some(path) = text.strip_prefix("//") {
        (Start::Disk, path)
    } else if let Some(path) = text.strip_prefix("~/") {
        (Start::Home, path)
    } else if text == "~" {
        (Start::Home, "**")
    } else if let Some(path) = text.strip_prefix('/') {
        (Start::Folder, path)
    } else if text.trim_end_matches('/').contains('/') {
        (Start::Here, text.as_str())
    } else if matches!(text.as_str(), "**" | "*" | ".") {
        (Start::Here, "**")
    } else {
        (Start::AnyFolder, text.as_str())
    };
    Ok(PathRule { start, path: path.to_owned(), except })
}

fn site(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    let host_of = |text: &str| {
        let text = text.split_once("://").map_or(text, |(_, rest)| rest);
        let host = text.split(['/', '?', '#']).next().unwrap_or_default();
        host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default().to_lowercase()
    };
    let Some(domain) = inside.strip_prefix("domain:") else {
        let host = host_of(inside);
        let meant = host.contains('.').then(|| format!("{tool}(domain:{host})"));
        return wrong(format!("a rule for pages looks like `{tool}(domain:example.com)`"), meant);
    };
    let domain = domain.trim();
    if domain.is_empty() || domain.contains(['/', '@', ' ']) {
        let host = host_of(domain);
        let meant = host.contains('.').then(|| format!("{tool}(domain:{host})"));
        return wrong("after `domain:` comes a name such as `example.com`", meant);
    }
    Ok(Covers::Site { tool: tool.into(), host: Pattern::read(&domain.to_lowercase()) })
}

/// The tool a misspelled name most likely means.
fn near(name: &str) -> Option<&'static str> {
    let lower = name.trim().to_lowercase();
    let most = if lower.len() < 4 { 1 } else { 2 };
    TOOLS
        .into_iter()
        .chain(ALSO)
        .chain(["Agent"])
        .map(|tool| (distance(&lower, &tool.to_lowercase()), tool))
        .min()
        .filter(|(distance, _)| *distance <= most)
        .map(|(_, tool)| tool)
}

/// How many letters must change, with two swapped letters counted once.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

/// Whether a refusal or a question applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Applies {
    No,
    /// It depends on a word nobody knows yet.
    Perhaps,
    Yes,
}

/// Longer and shorter names of the same option, for refusals.
const SAME: [(&str, &str); 7] = [
    ("-f", "--force"),
    ("-r", "--recursive"),
    ("-R", "--recursive"),
    ("-R", "-r"),
    ("-d", "--delete"),
    ("-v", "--volumes"),
    ("-n", "--dry-run"),
];

impl CommandRule {
    /// For a permission: how many words of the command it covers. It holds only when each of
    /// them is known.
    pub(crate) fn allows(&self, command: &Judged, folder: Option<&Path>) -> Option<usize> {
        if self.everything {
            return Some(usize::MAX);
        }
        let set = |(name, value): &(String, Word)| {
            self.variables.iter().any(|(known, wanted)| known == name && value.literal() == Some(wanted))
        };
        if !command.variables.iter().all(set) {
            return None;
        }
        if let Some(pattern) = &self.pattern {
            let words: Vec<&str> = command.words.iter().map(Word::literal).collect::<Option<_>>()?;
            return pattern.matches(&words.join(" "), false).then_some(words.len());
        }
        let count = self.words.len();
        if count == 0 || command.words.len() < count || !self.more && command.words.len() != count {
            return None;
        }
        let same = |(index, (wanted, word)): (usize, (&String, &Word))| {
            word.literal().is_some_and(|word| {
                if index == 0 { same_program(wanted, word, folder, &command.cwds.0) } else { wanted == word }
            })
        };
        self.words.iter().zip(&command.words).enumerate().all(same).then_some(count)
    }

    /// For a refusal or a question: the order of options, and how the program is named, make
    /// no difference.
    pub(crate) fn touches(&self, command: &Judged) -> Applies {
        if self.everything {
            return Applies::Yes;
        }
        let Some(program) = command.words.first() else { return Applies::No };
        let is_unknown = |word: &Word| word.unknown().is_some_and(|unknown| !unknown.number);
        let has_unknown = command.words.iter().any(is_unknown);
        // What stands before the first word that can become another one stays, unless the program does with its
        // words what it likes. The shell makes a file name of `pu*h`.
        let known = command.words.iter().take_while(|word| word.literal().is_some()).count();
        let perhaps = |can_be: bool| {
            if has_unknown && (command.uncovered.is_some() || can_be) {
                Applies::Perhaps
            } else {
                Applies::No
            }
        };
        let base = program.literal().map(|program| file_name(program).to_owned());
        if let Some(pattern) = &self.pattern {
            let shown: Vec<String> = command.words.iter().map(Word::shown).collect();
            let mut with_base = shown.clone();
            with_base[0] = base.unwrap_or_default();
            let fits = [&shown, &with_base].iter().any(|words| {
                let text = words.join(" ");
                pattern.matches(&text, cfg!(windows))
                    || self.more && pattern.matches(&format!("{text} "), cfg!(windows))
            });
            let start =
                |words: &[String]| words[..known].iter().map(|word| format!("{word} ")).collect::<String>();
            let can_be =
                [&shown, &with_base].iter().any(|words| pattern.can_begin_with(&start(words), cfg!(windows)));
            return if fits { Applies::Yes } else { perhaps(can_be) };
        }
        let Some(wanted) = self.words.first() else { return Applies::No };
        let Some(base) = base else { return Applies::Perhaps };
        let fold = |text: &str| if cfg!(windows) { text.to_lowercase() } else { text.to_owned() };
        if fold(file_name(wanted)) != fold(&base) {
            return Applies::No;
        }
        let is_option = |word: &&str| word.starts_with('-') && word.len() > 1;
        let wanted: Vec<&str> = self.words[1..].iter().map(String::as_str).collect();
        let options: Vec<&str> = wanted.iter().copied().filter(is_option).collect();
        let names: Vec<&str> = wanted.iter().copied().filter(|word| !is_option(word)).collect();
        let given: Vec<String> = command.words[1..].iter().map(Word::shown).collect();
        let given: Vec<&str> = given.iter().map(String::as_str).collect();
        let given_names: Vec<&str> = given.iter().copied().filter(|word| !is_option(word)).collect();
        let spelled = spell(&given);
        let has_option = |option: &&str| {
            spell(&[*option])
                .iter()
                .filter(|one| one.as_str() != *option || one.len() == 2 || one.starts_with("--"))
                .all(|one| {
                    spelled.contains(one)
                        || SAME.iter().any(|(a, b)| {
                            *a == one.as_str() && spelled.iter().any(|given| given == b)
                                || *b == one.as_str() && spelled.iter().any(|given| given == a)
                        })
                })
                || given.contains(option)
        };
        let names_fit = |given: &[&str]| {
            if self.more { given.starts_with(&names) } else { given == names.as_slice() }
        };
        let path: Vec<&str> = command.path.iter().skip(1).map(String::as_str).collect();
        let fits = names_fit(&given_names) || names_fit(&path);
        let exact = self.more || spelled.len() <= spell(&options).len();
        if fits && exact && options.iter().all(has_option) {
            return Applies::Yes;
        }
        // The names come in this order, whatever options stand between them.
        let can_begin = |given: &[&str]| {
            names.iter().zip(given).all(|(wanted, name)| wanted == name)
                && (self.more || given.len() <= names.len())
        };
        let before = &command.words[..known];
        let stands_before = |name: &&str| before.iter().any(|word| word.literal() == Some(*name));
        let path: Vec<&str> = path.into_iter().take_while(stands_before).collect();
        let given: Vec<&str> = given[..known - 1].iter().copied().filter(|word| !is_option(word)).collect();
        perhaps(can_begin(&given) || can_begin(&path))
    }

    /// Whether the rule itself names what destroys something.
    pub(crate) fn as_words(&self) -> Vec<Word> {
        self.words.iter().map(Word::text).collect()
    }
}

/// `-rf` as `-rf`, `-r` and `-f`; `--force=x` as `--force`.
fn spell(words: &[&str]) -> Vec<String> {
    let mut spelled = Vec::new();
    for word in words {
        if word.starts_with("--") {
            spelled.push(word.split('=').next().unwrap_or(word).to_owned());
        } else if let Some(letters) = word.strip_prefix('-') {
            spelled.extend(letters.chars().map(|c| format!("-{c}")));
        }
    }
    spelled
}

fn file_name(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    if cfg!(windows) { name.strip_suffix(".exe").unwrap_or(name) } else { name }
}

/// Whether a rule for `wanted` means the program that `given` starts.
fn same_program(wanted: &str, given: &str, folder: Option<&Path>, cwds: &Option<Vec<PathBuf>>) -> bool {
    let is_path = |program: &str| program.contains('/') || cfg!(windows) && program.contains('\\');
    match (is_path(wanted), is_path(given)) {
        (false, false) => wanted == given || cfg!(windows) && wanted.eq_ignore_ascii_case(file_name(given)),
        // `/usr/bin/git` is `git`. A `./git` is not.
        (false, true) => {
            let system = ["/bin/", "/usr/bin/", "/sbin/", "/usr/sbin/"];
            system.iter().any(|folder| given.strip_prefix(folder) == Some(wanted))
        }
        (true, false) => false,
        // `./run` is another program in another folder.
        (true, true) => {
            let Some(cwds) = cwds else { return false };
            let from = |folder: &Path, program: &str| Some(paths::real(&paths::join(folder, program)?));
            !cwds.is_empty()
                && cwds.iter().all(|cwd| {
                    let base = folder.unwrap_or(cwd);
                    from(cwd, given).is_some_and(|given| Some(given) == from(base, wanted))
                })
        }
    }
}

/// A path rule with the folders it starts from filled in.
#[derive(Debug, Clone)]
pub(crate) struct ReadyPath {
    pub patterns: Vec<ReadyPattern>,
    pub except: bool,
    /// Its last name says which file is meant.
    pub names_a_file: bool,
}

impl PathRule {
    pub(crate) fn ready(&self, behavior: Behavior, origin: &Origin, places: &Places) -> ReadyPath {
        let wanted = PathPattern::read(&self.path);
        let bases: Vec<PathBuf> = if origin.level.is_project() && origin.base().is_absolute() {
            vec![places.led(origin.base())]
        } else {
            places.roots.clone()
        };
        let below = |folder: &Path, any: bool| {
            let mut parts: Vec<Option<Pattern>> =
                paths::names(folder).iter().map(|name| Some(Pattern::literal(name))).collect();
            if any {
                parts.push(None);
            }
            parts.extend(wanted.0.iter().cloned());
            PathPattern(parts)
        };
        let disk = || below(Path::new("/"), false);
        // Someone who refuses `/etc/x` may well mean the one on the disk.
        let wide = behavior != Behavior::Allow;
        let patterns = match self.start {
            Start::Disk => vec![disk()],
            Start::Home => places.home.iter().map(|home| below(home, false)).collect(),
            Start::Folder => {
                let mut patterns: Vec<_> = bases.iter().map(|base| below(base, false)).collect();
                if wide {
                    patterns.push(disk());
                }
                patterns
            }
            Start::Here => bases.iter().map(|base| below(base, false)).collect(),
            Start::AnyFolder if wide => vec![below(Path::new("/"), true)],
            Start::AnyFolder => bases.iter().map(|base| below(base, true)).collect(),
        };
        ReadyPath {
            patterns: patterns.into_iter().map(ReadyPattern::new).collect(),
            except: self.except,
            names_a_file: wanted.names_a_file(),
        }
    }
}

impl ReadyPath {
    pub(crate) fn covers(&self, names: &Names, fold: bool) -> bool {
        self.patterns.iter().any(|pattern| pattern.covers(names, fold))
    }
}

/// The name of an agent or a skill in the arguments of a call.
pub(crate) fn name_in(tool: &str, input: &Value) -> Option<String> {
    let keys: &[&str] = match tool {
        "Task" | "Agent" => &["subagent_type", "agent", "name"],
        "Skill" => &["skill", "command", "name"],
        _ => return None,
    };
    let name = keys.iter().find_map(|key| input.get(*key)?.as_str())?;
    Some(name.trim_start_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(behavior: Behavior, text: &str) -> (Option<String>, bool, usize) {
        let set = RuleSet::new().with(behavior, text);
        (
            set.problems().first().and_then(|problem| problem.suggestion.clone()),
            set.careful(),
            set.rules().len(),
        )
    }

    #[test]
    fn a_misspelled_rule_names_the_nearest_one_and_stays_strict() {
        for (text, meant) in [
            ("Reed(.env)", "Read(.env)"),
            ("Bahs(rm:*)", "Bash(rm:*)"),
            ("Agnet(x)", "Agent(x)"),
            ("Read(.env", "Read(.env)"),
            ("WebFetch(https://example.com/x)", "WebFetch(domain:example.com)"),
            ("Webfech(domain:example.com)", "WebFetch(domain:example.com)"),
            ("mcp__a__b(x)", "mcp__a__b"),
            ("Bash()", "Bash"),
        ] {
            let (suggestion, careful, rules) = problem(Behavior::Deny, text);
            assert_eq!(suggestion.as_deref(), Some(meant), "{text}");
            assert!(!careful && rules == 1, "{text} counts as the refusal that was meant");
            let (suggestion, careful, rules) = problem(Behavior::Allow, text);
            assert_eq!(suggestion.as_deref(), Some(meant), "{text}");
            assert!(!careful && rules == 0, "{text} allows nothing");
        }
        assert_eq!(problem(Behavior::Deny, "Frobnicate(x)"), (None, true, 0), "nobody knows what it refuses");
        assert_eq!(problem(Behavior::Allow, "Frobnicate(x)"), (None, false, 0));
        assert_eq!(problem(Behavior::Deny, ""), (None, true, 0));
    }

    #[test]
    fn rules_of_other_tools_are_read() {
        for text in [
            "Bash",
            "Bash(*)",
            "Bash(git status:*)",
            "Bash(git log *)",
            "Bash(npm run test)",
            "Bash(git * main)",
            "Read(./secrets/**)",
            "Read(~/.zshrc)",
            "Read(//etc/hosts)",
            "Edit(/src/**)",
            "Read(!sample.env)",
            "WebFetch(domain:*.example.com)",
            "WebSearch",
            "mcp__github",
            "mcp__github__*",
            "mcp__github__create_issue",
            "Task(Explore)",
            "Agent(Explore)",
            "Skill(deploy:*)",
            "Bash(run_in_background:true)",
            "TodoWrite",
            "mcp__*",
            "Bash(echo \"a b\":*)",
            "bash(rm:*)",
            "webfetch(domain:example.com)",
            "Notes",
            "ApplyPatch",
            "LS(docs/**)",
        ] {
            assert_eq!(problem(Behavior::Deny, text), (None, false, 1), "{text}");
            assert_eq!(RuleSet::new().with(Behavior::Deny, text).problems(), [], "{text}");
        }
    }

    /// A refusal that refuses nothing is said. A permission of that kind gives nothing, and harms nobody.
    #[test]
    fn a_rule_for_a_tool_that_nobody_has_is_said() {
        for (behavior, severity, does) in [
            (Behavior::Deny, Severity::Warning, "refuses"),
            (Behavior::Ask, Severity::Warning, "asks about"),
            (Behavior::Allow, Severity::Hint, "allows"),
        ] {
            for name in ["LS", "ToolOfTomorrow"] {
                let set = RuleSet::new().with(behavior, name);
                let [told] = set.problems() else { panic!("{behavior:?} {name}: {:?}", set.problems()) };
                let wanted = format!("There is no tool `{name}` here, so this rule {does} nothing.");
                assert_eq!((told.message.as_str(), told.severity), (wanted.as_str(), severity));
                assert!(!set.careful(), "{name} makes no other call a question");
            }
        }
    }
}
