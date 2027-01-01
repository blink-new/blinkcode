//! Rules as people write them: `Bash(git status:*)`, `Read(./secrets/**)`, `mcp__server__tool`.

use std::path::{Path, PathBuf};

use blinkcode_config::{Behavior, Config, Level, Origin, Severity, TOOLS, with_our_name};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::{
    Places,
    facts::{Part, Word},
    glob::{Letter, PathPattern, Pattern, ReadyPattern},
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

impl Rule {
    /// Whether it is about commands, or about reading or changing files.
    pub fn is_about_files_or_commands(&self) -> bool {
        match &self.covers {
            Covers::Command(_) | Covers::File { .. } => true,
            Covers::Tool(name) => ["Bash", "Read", "Edit"].iter().any(|tool| name.matches(tool, false)),
            _ => false,
        }
    }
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
    /// For a refusal or a question: the same, whatever the order of its options.
    pub asks_for: Option<AsksFor>,
    /// The command that has to stand before it, as in `curl * | bash*`.
    pub before: Option<Box<Before>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Before {
    pub rule: CommandRule,
    /// It has to be in the same pipe.
    pub is_piped: bool,
}

/// What a star right behind the name of a program stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glued {
    Nothing,
    /// In a pipe `python*` is `python3`, and `sh*` no `shasum`, which many write behind `curl`.
    Versions,
    /// `mkfs*` is `mkfs.ext4`, and every other name that begins so:
    /// <https://code.claude.com/docs/en/permissions#wildcard-patterns>.
    Anything,
}

/// The words of a rule, sorted by what makes a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AsksFor {
    program: String,
    glued: Glued,
    options: Vec<String>,
    /// `of=/dev/*`, which has no place of its own either.
    settings: Vec<Pattern>,
    names: Vec<String>,
    /// More words may follow.
    more: bool,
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
    /// It is something of the company that can't be honoured.
    company_is_careful: bool,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// The rules of all settings files, each with its file and line.
    pub fn from_config(config: &Config) -> Self {
        let is_of_company = |problem: &blinkcode_config::Problem| {
            problem.severity == Severity::Unsafe && problem.origin.level == Level::Company
        };
        let company_is_careful = config.problems().iter().any(is_of_company);
        let mut set = Self { careful: config.cautious(), company_is_careful, ..Self::default() };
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
                let covers = if behavior == Behavior::Allow { covers } else { meant_widely(covers, text) };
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
        let meant = wrong
            .meant
            .as_deref()
            .filter(|_| behavior != Behavior::Allow)
            .and_then(|meant| read(meant).ok().map(|covers| meant_widely(covers, meant)));
        let instead =
            wrong.meant.as_ref().map(|meant| format!(" Did you mean `{meant}`?")).unwrap_or_default();
        let done = match (behavior, &meant) {
            (Behavior::Allow, _) => "It allows nothing until it is corrected.",
            (_, Some(_)) => "It counts as that one.",
            (_, None) => "Until it is corrected every call is asked about, except with full access.",
        };
        let is_unsafe = meant.is_none() && behavior != Behavior::Allow;
        self.careful |= is_unsafe;
        self.company_is_careful |= is_unsafe && origin.level == Level::Company;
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

    pub(crate) fn company_is_careful(&self) -> bool {
        self.company_is_careful
    }
}

struct Wrong {
    why: String,
    meant: Option<String>,
}

fn wrong<T>(why: impl Into<String>, meant: Option<String>) -> Result<T, Wrong> {
    Err(Wrong { why: why.into(), meant })
}

/// Why a rule that somebody writes now isn't taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// It can't be read, or is about nothing that is there.
    Wrong(String),
    /// A permission that lets anything run, or any file be changed, so nobody would be asked about anything any more.
    TooWide,
}

/// A rule that can be written into a file of settings as it stands. What is in one already is read with more patience:
/// there a misspelled refusal counts as the one that was meant.
pub(crate) fn new_rule(behavior: Behavior, text: &str) -> Result<Rule, NotTaken> {
    let covers = read(text).map_err(|wrong| {
        let meant = wrong.meant.map(|meant| format!(" Did you mean {meant}?")).unwrap_or_default();
        NotTaken::Wrong(format!("This rule can't be read: {}.{meant}", wrong.why))
    })?;
    if let Some(name) = names_nothing(&covers) {
        return Err(NotTaken::Wrong(format!("There is no tool {name} here")));
    }
    Ok(Rule { behavior, text: text.trim().to_owned(), origin: Origin::default(), covers })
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
            asks_for: None,
            before: None,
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

fn command(tool: &str, inside: &str) -> Result<Covers, Wrong> {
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
            asks_for: None,
            before: None,
        }));
    }
    let start = start.replace("\\*", "*");
    let (variables, words) =
        words(&start).unwrap_or_else(|| (Vec::new(), start.split_whitespace().map(str::to_owned).collect()));
    Ok(Covers::Command(CommandRule {
        everything: false,
        variables,
        words,
        more,
        pattern: None,
        asks_for: None,
        before: None,
    }))
}

/// A refusal or a question is for whatever does what it says, and not only for the same words. A permission isn't.
fn meant_widely(covers: Covers, text: &str) -> Covers {
    let Covers::Command(rule) = covers else { return covers };
    let inside = text.split_once('(').and_then(|(_, rest)| rest.trim_end().strip_suffix(')'));
    let Some(inside) = inside.filter(|_| !rule.everything) else { return Covers::Command(rule) };
    let mut all: Option<CommandRule> = None;
    let parts = parts_of(inside);
    let is_alone = parts.len() == 1;
    for (is_piped, part) in parts {
        // In `git push origin :*` the colon belongs to the last word. `git push:*` is the one with more behind it.
        let part = match part.trim().strip_suffix(" :*") {
            Some(start) => format!("{start} :**"),
            None => part.trim().to_owned(),
        };
        let Ok(Covers::Command(mut rule)) = command("Bash", &part) else {
            return Covers::Command(rule);
        };
        rule.asks_for = AsksFor::read(&part, is_alone);
        rule.before = all.take().map(|rule| Box::new(Before { rule, is_piped }));
        all = Some(rule);
    }
    Covers::Command(all.unwrap_or(rule))
}

/// The commands of a rule such as `curl * | bash*`, each with whether a pipe leads to it.
fn parts_of(text: &str) -> Vec<(bool, &str)> {
    let mut parts = Vec::new();
    let (mut from, mut quote, mut is_piped, mut is_escaped) = (0, None, false, false);
    let mut letters = text.char_indices().peekable();
    while let Some((at, c)) = letters.next() {
        match c {
            _ if std::mem::take(&mut is_escaped) => {}
            '\\' if quote != Some('\'') => is_escaped = true,
            _ if quote == Some(c) => quote = None,
            _ if quote.is_some() => {}
            '\'' | '"' => quote = Some(c),
            '|' | ';' | '&' => {
                let is_double = letters.next_if(|(_, next)| *next == c).is_some();
                parts.push((is_piped, &text[from..at]));
                is_piped = c == '|' && !is_double;
                from = at + 1 + usize::from(is_double);
            }
            _ => {}
        }
    }
    parts.push((is_piped, &text[from..]));
    // `2>&1` and the like: then it is one command that is written strangely.
    if parts.iter().any(|(_, part)| part.trim().is_empty()) { vec![(false, text)] } else { parts }
}

impl AsksFor {
    fn read(text: &str, is_alone: bool) -> Option<Self> {
        let (start, more) = match text.strip_suffix(":*").or(text.strip_suffix(" *")) {
            Some(start) => (start.trim_end(), true),
            None => (text, false),
        };
        let bare: String = start.chars().filter(|c| !matches!(c, '"' | '\'')).collect();
        let mut words = bare.split_whitespace();
        let program = words.next()?;
        let (program, glued) = match program.strip_suffix('*') {
            Some(program) if !more && words.clone().next().is_none() => {
                (program, if is_alone { Glued::Anything } else { Glued::Versions })
            }
            _ => (program, Glued::Nothing),
        };
        if program.is_empty() || program.contains(['*', '$', '=']) {
            return None;
        }
        let (options, others): (Vec<&str>, Vec<&str>) =
            words.partition(|word| word.starts_with('-') && word.len() > 1);
        let (settings, names): (Vec<&str>, Vec<&str>) = others.into_iter().partition(|word| is_setting(word));
        Some(Self {
            program: file_name(program).to_owned(),
            glued,
            options: options.into_iter().map(str::to_owned).collect(),
            settings: settings.into_iter().map(Pattern::read).collect(),
            names: names.into_iter().map(str::to_owned).collect(),
            more: more || glued != Glued::Nothing,
        })
    }

    fn is_program(&self, given: &str) -> bool {
        let fold = |text: &str| if cfg!(windows) { text.to_lowercase() } else { text.to_owned() };
        let base = fold(file_name(given));
        let Some(rest) = base.strip_prefix(&*fold(&self.program)) else { return false };
        // `./mkfs-notes` is a script of somebody.
        let is_version = rest.starts_with(|c: char| c == '.' || c.is_ascii_digit());
        rest.is_empty()
            || self.glued != Glued::Nothing && is_version
            || self.glued == Glued::Anything && !given.contains('/')
    }

    fn touches(&self, command: &Judged, home: Option<&Path>) -> Applies {
        let Some(program) = command.words.first() else { return Applies::No };
        // `$X evil` can be anything.
        let Some(program) = program.literal() else { return Applies::Perhaps };
        if !self.is_program(program) {
            return Applies::No;
        }
        let words: Vec<Shape> = command.words[1..].iter().map(|word| Shape::of(word, home)).collect();
        // What is unknown can also bring the options.
        let brings = words
            .iter()
            .any(|word| !word.is_known && matches!(word.text.first(), Some(Letter::Word | Letter::Anything)));
        let spelled =
            spell(&words.iter().filter(|word| word.is_option()).map(|word| &*word.shown).collect::<Vec<_>>());
        let has = |option: &String| has_option(option, &spelled, &words);
        let options = match self.options.iter().all(has) {
            true => Applies::Yes,
            false if brings => Applies::Perhaps,
            false => return Applies::No,
        };
        let fold = cfg!(windows);
        let setting = |wanted: &Pattern| {
            let all = words.iter().map(|word| match () {
                () if word.is_known && wanted.matches(&word.shown, fold) => Applies::Yes,
                () if !word.is_known && wanted.can_match(&word.text, fold) => Applies::Perhaps,
                () => Applies::No,
            });
            all.max().unwrap_or(Applies::No)
        };
        let settings = self.settings.iter().map(setting).min().unwrap_or(Applies::Yes);
        let names = self.names_fit(command, &words, home);
        let is_exact = self.more
            || self.names.last().or(self.options.last()).is_some_and(|last| last.ends_with('*'))
            || {
                // `-C x` stands before the command of the program, and is no option of that.
                let sub = command.path.get(1);
                let from = words.iter().position(|word| Some(&word.shown) == sub).unwrap_or(0);
                let later = words[from..].iter().filter(|word| word.is_option()).map(|word| &*word.shown);
                let wanted: Vec<&str> = self.options.iter().map(String::as_str).collect();
                spell(&later.collect::<Vec<_>>()).len() <= spell(&wanted).len()
            };
        if is_exact { options.min(settings).min(names) } else { Applies::No }
    }

    /// The names in their order. Once as they stand, and once from the command of the program on, as in
    /// `git -C x push`.
    fn names_fit(&self, command: &Judged, words: &[Shape], home: Option<&Path>) -> Applies {
        let wanted = self.names.iter().map(|name| at_home(name, home)).collect::<Vec<_>>().join(" ");
        let wanted = match (self.more, wanted.is_empty()) {
            (true, true) => return Applies::Yes,
            (true, false) => vec![Pattern::read(&wanted), Pattern::read(&format!("{wanted} *"))],
            _ => vec![Pattern::read(&wanted)],
        };
        let plain: Vec<&Shape> = words
            .iter()
            .filter(|word| !word.is_option() && (self.settings.is_empty() || !is_setting(&word.shown)))
            .collect();
        let sub = command
            .path
            .get(1)
            .and_then(|sub| plain.iter().position(|word| word.is_known && word.shown == *sub));
        let fold = cfg!(windows);
        let check = |words: &[&Shape]| {
            let text = joined(words);
            let is_known = words.iter().all(|word| word.is_known);
            let fits = |pattern: &Pattern| {
                // What is unknown stands for itself here, so only a star can take it.
                let shown: String = text
                    .iter()
                    .map(|piece| if let Letter::Char(c) = piece { *c } else { '\u{fffd}' })
                    .collect();
                if pattern.matches(&shown, fold) {
                    Applies::Yes
                } else if !is_known && pattern.can_match(&text, fold) {
                    Applies::Perhaps
                } else {
                    Applies::No
                }
            };
            wanted.iter().map(fits).max().unwrap_or(Applies::No)
        };
        // A word nobody knows can be an option, or nothing at all.
        let surely: Vec<&Shape> =
            plain.iter().copied().filter(|word| word.is_known || word.text.len() > 1).collect();
        let with_less = |from: usize| {
            let (all, less) = (
                check(&plain[from..]),
                check(
                    &surely
                        .iter()
                        .copied()
                        .filter(|word| plain[from..].iter().any(|one| std::ptr::eq(*one, *word)))
                        .collect::<Vec<_>>(),
                ),
            );
            all.max(less.min(Applies::Perhaps))
        };
        match sub {
            // The table knows which word is the command of the program, so nothing before it is one.
            Some(from) if command.hidden.is_none() && plain[..from].iter().all(|word| word.stays_one()) => {
                with_less(from)
            }
            Some(from) => with_less(0).max(with_less(from)),
            None => with_less(0),
        }
    }
}

/// `of=/dev/sda`
fn is_setting(word: &str) -> bool {
    word.split_once('=')
        .is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase()))
}

/// The home folder has one name here, and a folder ends without a `/`.
fn at_home(name: &str, home: Option<&Path>) -> String {
    let starts = ["$HOME", "${HOME}"]
        .into_iter()
        .map(str::to_owned)
        .chain(home.map(|home| home.display().to_string()));
    let rest = starts.into_iter().find_map(|start| {
        let rest = name.strip_prefix(&*start)?;
        (rest.is_empty() || rest.starts_with(['/', '*'])).then(|| format!("~{rest}"))
    });
    let name = rest.unwrap_or_else(|| name.to_owned());
    match name.strip_suffix('/') {
        Some(short) if !short.is_empty() => short.to_owned(),
        _ => name,
    }
}

/// A word of a command, as far as it is known.
struct Shape {
    shown: String,
    text: Vec<Letter>,
    is_known: bool,
}

impl Shape {
    fn of(word: &Word, home: Option<&Path>) -> Self {
        if let Some(text) = word.literal() {
            let shown = at_home(text, home);
            return Self { text: shown.nfc().map(Letter::Char).collect(), shown, is_known: true };
        }
        let mut text = Vec::new();
        for part in &word.parts {
            match part {
                Part::Text(known) => text.extend(known.nfc().map(Letter::Char)),
                Part::Unknown(unknown) if unknown.number => text.extend("0".chars().map(Letter::Char)),
                Part::Unknown(unknown) if !unknown.splits => text.push(Letter::Word),
                _ => text.push(Letter::Anything),
            }
        }
        Self { shown: word.shown(), text, is_known: false }
    }

    fn is_option(&self) -> bool {
        self.text.first() == Some(&Letter::Char('-')) && self.text.len() > 1
    }

    fn stays_one(&self) -> bool {
        !self.text.contains(&Letter::Anything)
    }
}

fn joined(words: &[&Shape]) -> Vec<Letter> {
    let mut text = Vec::new();
    for word in words {
        if !text.is_empty() {
            text.push(Letter::Char(' '));
        }
        text.extend_from_slice(&word.text);
    }
    text
}

/// Whether an option of a rule is there, under any of its names: `-rf` is `-r --force`.
fn has_option(option: &str, spelled: &[String], words: &[Shape]) -> bool {
    let wanted = option.trim_end_matches('*');
    if wanted.starts_with("--") && wanted != option {
        return words.iter().any(|word| word.shown.starts_with(wanted));
    }
    let all = spell(&[wanted]);
    let has = |one: &String| {
        spelled.contains(one)
            || SAME.iter().any(|(a, b)| {
                a == one && spelled.iter().any(|given| given == b)
                    || b == one && spelled.iter().any(|given| given == a)
            })
    };
    // `-X` of curl can have its value behind it, and `-D` of git is no `-d`.
    !all.is_empty() && all.iter().all(has) || words.iter().any(|word| word.shown == wanted)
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
    pub(crate) fn touches(&self, command: &Judged, home: Option<&Path>) -> Applies {
        let written = self.touches_as_written(command);
        match &self.asks_for {
            Some(asks_for) if written != Applies::Yes => {
                // `sh -c "$X"` does with its words what it likes.
                let can_be_all = written == Applies::Perhaps && command.uncovered.is_some();
                asks_for.touches(command, home).max(if can_be_all { Applies::Perhaps } else { Applies::No })
            }
            _ => written,
        }
    }

    /// Whether a text has the name of the program that this rule is about, as a word. One without such a name can be
    /// about any text.
    pub(crate) fn may_be_in(&self, text: &str) -> bool {
        let Some(asks_for) = &self.asks_for else { return true };
        let ends = |c: char| c.is_whitespace() || "\"'$<>=\\".contains(c);
        text.split(ends).any(|word| {
            let name = file_name(word);
            let (start, rest) = match name.split_at_checked(asks_for.program.len()) {
                Some(parts) => parts,
                None => return false,
            };
            (rest.is_empty() || asks_for.glued != Glued::Nothing)
                && if cfg!(windows) {
                    start.eq_ignore_ascii_case(&asks_for.program)
                } else {
                    start == asks_for.program
                }
        })
    }

    fn touches_as_written(&self, command: &Judged) -> Applies {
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
            // `"$main"` holds no `main`. Only a rule that says `$` itself means the name.
            let says_names = pattern.0.contains(&crate::glob::Token::Char('$'));
            let shown = |word: &Word| match word.literal() {
                None if !says_names => word.shown_as("\u{fffd}"),
                _ => word.shown(),
            };
            let shown: Vec<String> = command.words.iter().map(shown).collect();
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
