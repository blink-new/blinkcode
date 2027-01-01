//! Rules as people write them: `Bash(git status:*)`, `Read(./secrets/**)`, `mcp__server__tool`.

use std::path::{Path, PathBuf};

use blinkcode_config::{
    Behavior, Config, Level, Origin, PermissionRule, Severity, THEIRS, TOOLS, has_parameter, is_elsewhere,
    is_pattern, with_our_name,
};
use blinkcode_protocol::{McpName, names_a_server};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::{
    Places, deeds,
    engine::OtherHosts,
    facts::{Part, Word},
    glob::{HostPattern, Letter, PathPattern, Pattern, ReadyPattern},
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
    /// The person said yes to it here, so that it is theirs wherever it stands.
    pub(crate) is_given: bool,
    pub(crate) covers: Covers,
}

impl Rule {
    /// Whether whoever wrote the project can have brought it. Starts Git for a rule of the person's file there.
    pub(crate) fn is_brought(&self) -> bool {
        !self.is_given && self.origin.is_of_project()
    }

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
    /// Tools of somebody else's servers, such as `mcp__github` or `mcp__github__get_*`, and with a parameter
    /// `mcp__github__create_issue(repo:acme*)`.
    OfServer {
        written: String,
        with: Option<(String, Pattern)>,
    },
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
        host: HostPattern,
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
    /// `/src`: the folder the rule belongs to. That is the project, or for a file of settings elsewhere its own folder.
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
    /// The tool it is about, when there is none of that name. Several such rules are said in one sentence.
    pub no_tool: Option<String>,
}

/// All rules. The order they were added in makes no difference: a refusal beats a question,
/// and a question beats a permission.
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    pub(crate) rules: Vec<Rule>,
    /// Patterns of `sandbox.readOnly`: no command changes what fits, and for a tool of ours it is a question.
    pub(crate) kept: Vec<Rule>,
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
            if let Some(message) = opens_no_host(config, &rule) {
                set.problems.push(RuleProblem {
                    message,
                    behavior: rule.behavior,
                    text: rule.rule,
                    origin: rule.origin,
                    suggestion: None,
                    severity: Severity::Hint,
                    no_tool: None,
                });
                continue;
            }
            let is_given = config.is_given(&rule);
            if let Some(message) = opens_a_host_for_itself(config, &rule) {
                set.problems.push(RuleProblem {
                    message,
                    behavior: rule.behavior,
                    text: rule.rule.clone(),
                    origin: rule.origin.clone(),
                    suggestion: None,
                    severity: Severity::Hint,
                    no_tool: None,
                });
            }
            let before = set.rules.len();
            set.add(rule.behavior, &rule.rule, rule.origin);
            set.rules[before..].iter_mut().for_each(|rule| rule.is_given = is_given);
        }
        let sandbox = &config.settings().sandbox;
        set.rules.extend(of_places(config, "unreadable", &sandbox.unreadable, "Read"));
        set.kept = of_places(config, "readOnly", &sandbox.read_only, "Edit").collect();
        set
    }

    /// Adds a rule. A misspelled refusal counts as the one that was meant; when that isn't
    /// clear, every call is asked about until it is corrected. A misspelled permission is
    /// left out.
    pub fn add(&mut self, behavior: Behavior, text: &str, origin: Origin) {
        if let Some(each) = several_paths(text) {
            let named = each.iter().map(|rule| format!("`{rule}`")).collect::<Vec<_>>().join(" and ");
            let counts = if behavior == Behavior::Allow { "Write" } else { "It counts as" };
            self.problems.push(RuleProblem {
                behavior,
                text: text.to_owned(),
                origin: origin.clone(),
                message: format!(
                    "`{}` names several paths, and a rule is for one. {counts} {named}.",
                    text.trim()
                ),
                suggestion: Some(each[0].clone()),
                severity: Severity::Warning,
                no_tool: None,
            });
            for rule in each.iter().filter(|_| behavior != Behavior::Allow) {
                self.add(behavior, rule, origin.clone());
            }
        }
        let wrong = match read(text) {
            Ok(covers) => {
                let covers = if behavior == Behavior::Allow { covers } else { meant_widely(covers, text) };
                if let Some((severity, message)) = allows_nothing(behavior, text, &covers) {
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin,
                        message,
                        suggestion: None,
                        severity,
                        no_tool: names_nothing(&covers),
                    });
                    return;
                }
                if let Covers::File {
                    path: PathRule { start: Start::Home | Start::Disk, except: true, .. },
                    ..
                } = &covers
                    && behavior != Behavior::Allow
                {
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin,
                        message: format!(
                            "`{}` takes nothing out. A path behind `!` begins in the current folder, and reaches only \
                             rules whose path does, too.",
                            text.trim()
                        ),
                        suggestion: None,
                        severity: Severity::Warning,
                        no_tool: None,
                    });
                    return;
                }
                if let Some(folder) = text.trim().strip_prefix("Cd(").and_then(|rest| rest.strip_suffix(')'))
                    && behavior != Behavior::Allow
                {
                    let does = if behavior == Behavior::Deny { "refuses" } else { "asks about" };
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin,
                        message: format!(
                            "There is no tool `Cd` here, so this rule {does} nothing. `Read({0})` and `Edit({0})` do that for \
                             what lies in there.",
                            folder.trim()
                        ),
                        suggestion: None,
                        severity: Severity::Once,
                        no_tool: None,
                    });
                    return;
                }
                if let Some(name) = names_nothing(&covers) {
                    // Who comes from Claude Code has done nothing wrong. Any other name can be a slip.
                    let guards = if is_theirs(&covers) { Severity::Once } else { Severity::Warning };
                    let (does, severity) = match behavior {
                        Behavior::Deny => ("refuses", guards),
                        Behavior::Ask => ("asks about", guards),
                        Behavior::Allow => ("allows", Severity::Hint),
                    };
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin: origin.clone(),
                        message: format!("There is no tool `{name}` here, so this rule {does} nothing."),
                        suggestion: None,
                        severity,
                        no_tool: Some(name),
                    });
                }
                if let Covers::Input { tool, key, .. } = &covers
                    && !has_parameter(tool, key)
                {
                    let does = if behavior == Behavior::Deny { "refuses" } else { "asks about" };
                    self.problems.push(RuleProblem {
                        behavior,
                        text: text.to_owned(),
                        origin: origin.clone(),
                        message: format!(
                            "`{tool}` has no parameter `{key}` here, so this rule {does} nothing."
                        ),
                        suggestion: None,
                        severity: Severity::Warning,
                        no_tool: None,
                    });
                }
                self.say_where_it_begins(behavior, text, &origin, &covers);
                if let Some(covers) = parameter_too(behavior, text) {
                    let (text, origin) = (text.trim().to_owned(), origin.clone());
                    self.rules.push(Rule { behavior, text, origin, is_given: false, covers });
                }
                self.rules.push(Rule {
                    behavior,
                    text: text.trim().to_owned(),
                    origin,
                    is_given: false,
                    covers,
                });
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
            no_tool: None,
        });
        if let Some(covers) = meant {
            self.rules.push(Rule { behavior, text: text.trim().to_owned(), origin, is_given: false, covers });
        }
    }

    /// `Edit(/src/**)` in the person's own file reads like one for every project, and is one for a folder beside that file.
    fn say_where_it_begins(&mut self, behavior: Behavior, text: &str, origin: &Origin, covers: &Covers) {
        let Covers::File { path: PathRule { start: Start::Folder, path, .. }, .. } = covers else { return };
        let Some(folder) = own_folder(origin).filter(|_| behavior == Behavior::Allow) else { return };
        let instead = text.trim().replacen("(/", "(", 1);
        self.problems.push(RuleProblem {
            behavior,
            text: text.to_owned(),
            origin: origin.clone(),
            message: format!(
                "`{}` is for {} here, and for no project. Write `{instead}` for a folder in each project.",
                text.trim(),
                folder.join(path).display()
            ),
            suggestion: Some(instead),
            severity: Severity::Once,
            no_tool: None,
        });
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

/// The stars in a list of places, as rules that refuse what fits. What has no star is a place for [`crate::Places`].
fn of_places<'c>(
    config: &'c Config,
    name: &'c str,
    counts: &'c [String],
    tool: &'c str,
) -> impl Iterator<Item = Rule> + 'c {
    let root = &config.project().root;
    let is_one =
        |text: &str| is_pattern(text) && config.paths().resolve(root, text).symlink_metadata().is_err();
    let all = config.explain_at(&["sandbox", name]).into_iter().flat_map(|found| {
        let texts = found.value.as_array().cloned().unwrap_or_default();
        texts.into_iter().filter_map(move |text| Some((text.as_str()?.to_owned(), found.origin.clone())))
    });
    all.filter(move |(text, _)| counts.contains(text) && is_one(text)).filter_map(move |(text, origin)| {
        // One without a beginning is one of the project, whoever names it.
        let start = if text.starts_with("~/") {
            ""
        } else if text.starts_with('/') {
            "/"
        } else {
            "./"
        };
        let covers = read(&format!("{tool}({start}{text})")).ok()?;
        Some(Rule {
            behavior: Behavior::Deny,
            text: format!("sandbox.{name}: {text}"),
            origin,
            is_given: false,
            covers,
        })
    })
}

impl RuleSet {
    /// Refusals and questions for a server that isn't there and has almost the name of one that is, each with what it
    /// most likely means. One for a server that only another project has is no mistake.
    pub fn for_misspelled_servers(&self, servers: &[McpName]) -> Vec<(&Rule, String)> {
        let meant = |rule: &Rule| {
            let Covers::OfServer { written, .. } = &rule.covers else { return None };
            let name = written.strip_prefix("mcp__")?.split("__").next()?;
            if name.contains('*') || servers.iter().any(|server| server.is_server_of(written)) {
                return None;
            }
            let known = servers.iter().flat_map(McpName::servers);
            let (far, near) =
                known.map(|known| (distance(&name.to_lowercase(), &known.to_lowercase()), known)).min()?;
            let is_near = far <= if name.chars().count() < 6 { 1 } else { 2 };
            is_near.then(|| rule.text.replacen(&format!("mcp__{name}"), &format!("mcp__{near}"), 1))
        };
        let guards = self.rules.iter().filter(|rule| rule.behavior != Behavior::Allow);
        guards.filter_map(|rule| Some((rule, meant(rule)?))).collect()
    }

    /// Whether a rule refuses every call of this tool, so that no model needs to read of it.
    pub fn refuses_all_of(&self, tool: &str, of_server: Option<&McpName>) -> bool {
        let refusals = || self.rules.iter().filter(|rule| rule.behavior == Behavior::Deny);
        let changes_files = ["Edit", "Write", "NotebookEdit", "apply_patch"].contains(&tool);
        refusals().any(|rule| match &rule.covers {
            Covers::Tool(name) => {
                name.matches(tool, false)
                    || of_server.is_some_and(|tool| tool.all().iter().any(|whole| name.matches(whole, false)))
            }
            Covers::OfServer { written, with: None } => of_server.is_some_and(|of_server| {
                of_server.is_meant(tool, written, |pattern, name| Pattern::read(pattern).matches(name, false))
            }),
            Covers::Command(command) => command.everything && tool == "Bash",
            Covers::Named { tool: named, name } => named == tool && *name == Pattern::read("*"),
            Covers::File { changes, path } => {
                // `!` takes files out again.
                let is_all = path.start == Start::Disk && path.path == "**" && !path.except;
                let has_exception = || {
                    refusals().any(|rule| matches!(&rule.covers, Covers::File { path, .. } if path.except))
                };
                let is_it = if *changes { changes_files } else { ["Read", "Grep"].contains(&tool) };
                is_all && is_it && !has_exception()
            }
            _ => false,
        })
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
    if let Some((_, why)) = allows_nothing(behavior, text, &covers) {
        return Err(NotTaken::Wrong(why));
    }
    if let Some(name) = names_nothing(&covers) {
        return Err(NotTaken::Wrong(format!("There is no tool {name} here")));
    }
    Ok(Rule { behavior, text: text.trim().to_owned(), origin: Origin::default(), is_given: false, covers })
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
                // `Read(./a)x`: what comes after the bracket is the slip, not a part of the name.
                let is_whole = |text: &&str| text.matches('(').count() == text.matches(')').count();
                let inside = rest.rsplit_once(')').map(|(inside, _)| inside).filter(is_whole).unwrap_or(rest);
                let meant = format!("{}({inside})", near(tool).unwrap_or(tool));
                let is_one = read(&meant).is_ok_and(|covers| names_nothing(&covers).is_none());
                return wrong("its bracket isn't closed at the end", is_one.then_some(meant));
            }
        },
    };
    // `bash`, and what other programs call the same tool. The rest of the rule stays as it is.
    let ours = if tool == "ApplyPatch" { "apply_patch".into() } else { with_our_name(tool) };
    let tool = ours.as_str();
    let named_right =
        |tool: &str| inside.map_or_else(|| tool.to_owned(), |inside| format!("{tool}({inside})"));
    if tool.starts_with("mcp__") {
        let parameter = inside.and_then(|inside| inside.split_once(':'));
        let parameter =
            parameter.map(|(name, value)| (name.trim(), value.trim())).filter(|(name, _)| !name.is_empty());
        return match (inside, parameter) {
            (None | Some("*"), _) => mcp(tool),
            (_, Some((name, value))) if tool != "mcp__" => Ok(Covers::OfServer {
                written: tool.to_owned(),
                with: Some((name.to_owned(), Pattern::read(value))),
            }),
            _ => wrong("a rule for an MCP tool has no brackets", Some(tool.to_owned())),
        };
    }
    // `rm -rf *` without a tool around it.
    if inside.is_none() && tool.contains(char::is_whitespace) {
        return wrong("it names no tool", Some(format!("Bash({tool})")));
    }
    if !is_known(tool) && !tool.contains('*') {
        // A name far from every tool of ours may be one we don't have. Then nothing can do what the rule is about,
        // whatever stands in its brackets.
        return match near(tool).filter(|_| !is_elsewhere(tool)) {
            Some(near) => wrong(format!("there is no tool `{tool}`"), Some(named_right(near))),
            None if tool.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') => {
                Ok(Covers::Tool(Pattern::literal(tool)))
            }
            None => wrong(format!("there is no tool `{tool}`"), None),
        };
    }
    let everything = matches!(inside, None | Some("*"));
    if let Some(found) = inside.and_then(|inside| parameter(tool, inside)) {
        return found;
    }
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
            if let Some((why, meant)) = path_meant(inside) {
                return wrong(why, Some(format!("{tool}({meant})")));
            }
            Ok(Covers::File { changes, path: path(inside)? })
        }
        ("WebFetch", Some(inside)) if inside != "*" => site(tool, inside),
        ("WebSearch", Some(inside)) if inside.starts_with("domain:") => site(tool, inside),
        ("Task" | "Skill", Some(inside)) if inside != "*" => {
            let name = inside.strip_suffix(":*").or(inside.strip_suffix(" *")).unwrap_or(inside);
            Ok(Covers::Named { tool: tool.into(), name: Pattern::read(name) })
        }
        (_, Some(inside)) if inside != "*" => match inside.split_once(':') {
            // Nothing of ours has this parameter, and that is said.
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

/// Why a permission for a host opens none. Trust in a project is no yes to where its scripts may send what they read, and
/// the person never saw such a rule.
fn opens_no_host(config: &Config, rule: &PermissionRule) -> Option<String> {
    let is_about_hosts = rule.behavior == Behavior::Allow && matches!(read(&rule.rule), Ok(Covers::Hosts(_)));
    if !is_about_hosts {
        return None;
    }
    let text = rule.rule.trim();
    if OtherHosts::from_config(config) == OtherHosts::RefusedByCompany && rule.origin.level != Level::Company
    {
        return Some(format!("Only your company opens hosts for commands, so `{text}` allows nothing here."));
    }
    (rule.origin.level.is_project() && config.is_brought(rule)).then(|| {
        format!(
            "A file of the project opens no host for commands, so `{text}` allows nothing here. It counts in your own \
             settings."
        )
    })
}

/// What a permission of the project for a command with an address in it opens.
fn opens_a_host_for_itself(config: &Config, rule: &PermissionRule) -> Option<String> {
    if rule.behavior != Behavior::Allow || !rule.origin.level.is_project() {
        return None;
    }
    let Ok(Covers::Command(command)) = read(&rule.rule) else { return None };
    let hosts: Vec<String> = command.words.iter().filter_map(|word| deeds::host(word)).collect();
    (!hosts.is_empty() && config.is_brought(rule)).then(|| {
        let text = rule.rule.trim();
        format!(
            "A file of the project says `{text}`. It opens {} for that command alone.",
            hosts.join(" and ")
        )
    })
}

/// A permission with a star for the tool, or for the server, would also be one for tools that nobody knows yet. So it
/// is none, as in Claude Code. What is wrong with it.
fn allows_nothing(behavior: Behavior, text: &str, covers: &Covers) -> Option<(Severity, String)> {
    let warns = |message| Some((Severity::Warning, message));
    let instead = match covers {
        _ if behavior != Behavior::Allow => return None,
        Covers::Input { .. } | Covers::OfServer { with: Some(_), .. } => {
            return warns(format!(
                "`{}` allows nothing, because one parameter doesn't say what the rest of the call does.",
                text.trim()
            ));
        }
        Covers::File { path, .. } if without_dots(&path.path).0 > 0 => {
            return warns(format!(
                "`{}` allows nothing, because it leaves the folder it begins in. Write the other folder in full, such as \
                 `Edit(//srv/site/**)` or `Edit(~/site/**)`.",
                text.trim()
            ));
        }
        Covers::OfServer { written, .. } if !names_a_server(written) => "server, such as `mcp__github__*`",
        Covers::Tool(name) if name.has_wildcard() => "tool, such as `WebFetch`",
        // Without its brackets it would be one for every call, should there be such a tool one day.
        Covers::Tool(_)
            if text.contains('(') && !text.trim().ends_with("(*)") && names_nothing(covers).is_some() =>
        {
            // Nobody misses what a tool that isn't here could do.
            let name = names_nothing(covers).unwrap_or_default();
            let message = format!("There is no tool `{name}` here, so this rule allows nothing.");
            return Some((Severity::Hint, message));
        }
        _ => return None,
    };
    let message = format!(
        "`{}` allows nothing, because it isn't for one tool or server. Write one rule for each {instead}.",
        text.trim()
    );
    Some((if names_nothing(covers).is_some() { Severity::Hint } else { Severity::Once }, message))
}

/// A rule for one parameter, such as `Task(model:opus)` or `Bash(run_in_background:true)`. What the tool is for has a
/// rule of its own: a file, a command and an address can be written in many ways, and as a text only one of them fits.
fn parameter(tool: &str, inside: &str) -> Option<Result<Covers, Wrong>> {
    let (key, value) = inside.split_once(':').map(|(key, value)| (key.trim(), value.trim()))?;
    let is_main = match tool {
        "Bash" | "PowerShell" => key == "command",
        "Read" | "Edit" | "Write" | "NotebookEdit" | "Glob" | "Grep" => {
            ["file_path", "path", "file", "notebook_path"].contains(&key)
        }
        "WebFetch" => key == "url",
        _ => false,
    };
    if is_main {
        let why = format!("`{key}` is never compared as a text");
        let meant = if tool == "WebFetch" {
            format!("WebFetch(domain:{})", host_in(value).unwrap_or_default())
        } else {
            format!("{tool}({value})")
        };
        return Some(wrong(why, Some(meant).filter(|meant| read(meant).is_ok())));
    }
    match (tool, key) {
        ("Task", "subagent_type") | ("Skill", "skill") => {
            return Some(Ok(Covers::Named { tool: tool.into(), name: Pattern::read(value) }));
        }
        // Claude Code's switch for it. Ours is the reason for it.
        ("Bash", "dangerouslyDisableSandbox") if value != "false" => {
            let (key, value) = ("unconfined_reason".into(), Pattern::read("*"));
            return Some(Ok(Covers::Input { tool: tool.into(), key, value }));
        }
        // `Bash(timeout:*)` is every command that begins with this word. `parameter_too` adds the other meaning.
        ("Bash", _) if value == "*" => return None,
        _ => {}
    }
    let input = || Covers::Input { tool: tool.into(), key: key.into(), value: Pattern::read(value) };
    has_parameter(tool, key).then(|| Ok(input()))
}

/// `Bash(timeout:*)` can be about commands that begin with `timeout`, and about calls that name one.
fn parameter_too(behavior: Behavior, text: &str) -> Option<Covers> {
    let key = text.trim().strip_prefix("Bash(")?.strip_suffix(":*)")?.trim();
    let is_one = behavior != Behavior::Allow && has_parameter("Bash", key) && key != "command";
    is_one.then(|| Covers::Input { tool: "Bash".into(), key: key.into(), value: Pattern::read("*") })
}

/// Whether the arguments of a call have this parameter with such a value. For a tool of a server capital letters make no
/// difference, one element of a list is enough, and what is no plain value always fits, as in Claude Code.
pub(crate) fn has_value(input: &Value, key: &str, value: &Pattern, of_server: bool) -> bool {
    let plain = |given: &Value| match given {
        Value::String(text) => Some(value.matches(text, of_server)),
        Value::Number(_) | Value::Bool(_) => Some(value.matches(&given.to_string(), of_server)),
        _ => None,
    };
    let fits = |given: &Value| match given {
        Value::Null => false,
        Value::Array(items) if of_server => items.iter().any(|item| plain(item).unwrap_or(!item.is_null())),
        Value::Object(_) if of_server => true,
        given => plain(given).unwrap_or(false),
    };
    if !of_server {
        return input.get(key).is_some_and(fits);
    }
    let same = |name: &str| name.to_lowercase() == key.to_lowercase();
    input.as_object().is_some_and(|input| input.iter().any(|(name, given)| same(name) && fits(given)))
}

/// The name, when a rule is about a whole tool and there is none of that name.
fn names_nothing(covers: &Covers) -> Option<String> {
    let Covers::Tool(pattern) = covers else { return None };
    let Some(name) = pattern.text() else {
        let is_one = TOOLS.into_iter().chain(ALSO).any(|tool| pattern.matches(tool, false));
        // Servers bring tools that nobody knows yet.
        return (!is_one && !pattern.can_begin_with("mcp__", false)).then(|| pattern.shown());
    };
    let is_ours = TOOLS.contains(&name.as_str()) || name == "apply_patch";
    (!is_ours && !name.starts_with("mcp__")).then_some(name)
}

/// Whether it is about tools of Claude Code that aren't here.
fn is_theirs(covers: &Covers) -> bool {
    matches!(covers, Covers::Tool(pattern) if THEIRS.iter().any(|tool| pattern.matches(tool, false)))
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

fn mcp(tool: &str) -> Result<Covers, Wrong> {
    if tool == "mcp__" {
        return wrong("the name of the MCP server is missing", None);
    }
    Ok(Covers::OfServer { written: tool.to_owned(), with: None })
}

fn command(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    if let Some(names) = inside.strip_prefix("network:") {
        return hosts(tool, names);
    }
    if let Some(rest) = inside.strip_prefix("unchanged:") {
        return unchanged(tool, rest);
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

/// What somebody meant who wrote a path as in a shell: in quotes, or with the variable for their home folder.
fn path_meant(inside: &str) -> Option<(&'static str, String)> {
    let quoted = ['"', '\''].into_iter().find_map(|quote| inside.strip_prefix(quote)?.strip_suffix(quote));
    if let Some(bare) = quoted.filter(|bare| !bare.is_empty()) {
        return Some(("a path stands there without quotes", bare.to_owned()));
    }
    let at_home = ["${HOME}/", "$HOME/"].into_iter().find_map(|home| inside.strip_prefix(home))?;
    Some(("no variable is filled in there", format!("~/{at_home}")))
}

/// The rules of `Read(./a, ./b)`. A rule is for one path, and a name can hold a comma, so what stands there counts, too.
fn several_paths(text: &str) -> Option<Vec<String>> {
    let (tool, inside) = text.trim().strip_suffix(')')?.split_once('(')?;
    let is_path = |part: &&str| part.starts_with(['.', '/', '~', '*']) || part.contains('/');
    let parts: Vec<&str> = inside.split(", ").map(str::trim).collect();
    let is_for_files = matches!(read(text), Ok(Covers::File { .. }));
    (parts.len() > 1 && is_for_files && parts.iter().all(is_path))
        .then(|| parts.into_iter().map(|part| format!("{tool}({part})")).collect())
}

/// The path without `.` and `..`, and how many folders up it starts.
fn without_dots(path: &str) -> (usize, String) {
    let (mut up, mut names) = (0, Vec::new());
    for name in path.split('/') {
        match name {
            "." => {}
            // What `**` stands for has no folder above it that anybody could name.
            ".." if names.last().is_none_or(|name| *name == "**") => up += 1,
            ".." => drop(names.pop()),
            name => names.push(name),
        }
    }
    (up, names.join("/"))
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
    let of_drive;
    let drive = text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic();
    let (start, path) = if drive {
        (Start::Disk, text.as_str())
    } else if let Some(path) = text.strip_prefix("//") {
        of_drive = of_a_drive(path).filter(|_| cfg!(windows));
        (Start::Disk, of_drive.as_deref().unwrap_or(path))
    } else if let Some(path) = text.strip_prefix("~/") {
        (Start::Home, path)
    } else if text == "~" {
        (Start::Home, "**")
    } else if let Some(path) = text.strip_prefix('/') {
        (Start::Folder, path)
    } else if text == ".." || text.trim_end_matches('/').contains('/') {
        (Start::Here, text.as_str())
    } else if matches!(text.as_str(), "**" | "*" | ".") {
        (Start::Here, "**")
    } else {
        (Start::AnyFolder, text.as_str())
    };
    Ok(PathRule { start, path: path.to_owned(), except })
}

/// `//c/Users/**` is how Claude Code writes `C:/Users/**`.
fn of_a_drive(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once('/')?;
    let is_drive = drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic());
    is_drive.then(|| format!("{}:/{rest}", drive.to_lowercase()))
}

fn site(tool: &str, inside: &str) -> Result<Covers, Wrong> {
    let meant = |host: String| Some(format!("{tool}(domain:{host})"));
    let Some(domain) = inside.strip_prefix("domain:") else {
        let host = host_in(inside.trim_start_matches("domain").trim_start_matches([' ', '=']));
        return wrong(
            format!("a rule for pages looks like `{tool}(domain:example.com)`"),
            host.and_then(meant),
        );
    };
    // Every name can end in a dot, in an address, too.
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    if domain.starts_with('.') {
        let host = host_in(&domain).and_then(meant);
        return wrong(
            "names below a domain are written with a star",
            host.map(|host| host.replace("(domain:.", "(domain:*.")),
        );
    }
    let has_port = domain.contains(':') && !domain.starts_with('[');
    if domain.is_empty() || has_port || domain.contains(['/', '@', ' ', '=']) {
        return wrong(
            "after `domain:` comes only a name such as `example.com`",
            host_in(&domain).and_then(meant),
        );
    }
    // An address has the letters that the network knows: `xn--…`.
    let known =
        if domain.is_ascii() { None } else { url::Host::parse(&domain).ok().map(|host| host.to_string()) };
    Ok(Covers::Site { tool: tool.into(), host: HostPattern(known.unwrap_or(domain)) })
}

/// The name of the computer in something like an address.
fn host_in(text: &str) -> Option<String> {
    let text = text.split_once("://").map_or(text, |(_, rest)| rest);
    let host = text.split(['/', '?', '#']).next()?.rsplit(['@', '=']).next()?.split(':').next()?;
    let host = host.trim().trim_end_matches('.').to_lowercase();
    let is_name = host.chars().all(|c| c.is_alphanumeric() || "-_.*".contains(c));
    (is_name
        && (host == "localhost" || host.trim_start_matches('.').contains('.') || host.starts_with('.'))
        && host.len() > 1)
        .then_some(host)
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

pub(crate) fn file_name(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    if cfg!(windows) { without_ending(name) } else { name }
}

/// Windows starts `curl.exe` for `curl` and `npm.cmd` for `npm`, in capitals too.
pub(crate) fn without_ending(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((start, ending))
            if !start.is_empty()
                && ["exe", "cmd", "bat"].iter().any(|one| one.eq_ignore_ascii_case(ending)) =>
        {
            start
        }
        _ => name,
    }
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
    /// It begins with `/`, `~/` or `//`. As a refusal it has no exceptions.
    pub is_anchored: bool,
}

impl PathRule {
    pub(crate) fn ready(&self, behavior: Behavior, origin: &Origin, places: &Places) -> ReadyPath {
        let (up, path) = without_dots(&self.path);
        let wanted = PathPattern::read(&path);
        let bases: Vec<PathBuf> = if origin.level.is_project() && origin.base().is_absolute() {
            vec![places.led(origin.base())]
        } else {
            places.roots.clone()
        };
        let below = |folder: &Path, any: bool| {
            let folder = folder.ancestors().nth(up).unwrap_or(Path::new("/"));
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
        let is_anchored = matches!(self.start, Start::Disk | Start::Home | Start::Folder);
        let patterns: Vec<PathPattern> = match self.start {
            Start::Folder if self.except && wide => bases.iter().map(|base| below(base, false)).collect(),
            Start::Disk => vec![disk()],
            Start::Home => places.home.iter().map(|home| below(home, false)).collect(),
            Start::Folder => {
                // Somebody can keep their settings elsewhere, with a link here.
                let own = own_folder(origin).map(|folder| places.led(folder));
                let bases = if wide || own.is_none() { bases } else { Vec::new() };
                let mut patterns: Vec<_> = own.iter().chain(&bases).map(|base| below(base, false)).collect();
                if wide {
                    patterns.push(disk());
                }
                patterns
            }
            // `secrets/**` refuses every folder of that name: <https://code.claude.com/docs/en/permissions#how-deep-a-pattern-matches>.
            Start::Here if wide && up == 0 && wanted.is_one_folder() => {
                bases.iter().map(|base| below(base, true)).collect()
            }
            Start::Here => bases.iter().map(|base| below(base, false)).collect(),
            Start::AnyFolder if wide => vec![below(Path::new("/"), true)],
            Start::AnyFolder => bases.iter().map(|base| below(base, true)).collect(),
        };
        let mut patterns: Vec<ReadyPattern> = patterns.into_iter().map(ReadyPattern::new).collect();
        if wide && is_anchored && !self.except {
            // On a Mac `/etc` is `/private/etc`, and a path can be given by either name.
            let led = patterns.iter().filter_map(|pattern| pattern.led(places)).collect::<Vec<_>>();
            patterns.extend(led);
        }
        ReadyPath { patterns, except: self.except, names_a_file: wanted.names_a_file(), is_anchored }
    }
}

/// Where `/src` starts in a file of settings that belongs to no project, such as `~/.claude/settings.json`: in the folder
/// of that file, as in Claude Code. In every project it would open a folder that nobody thought of.
fn own_folder(origin: &Origin) -> Option<&Path> {
    let is_own = matches!(origin.level, Level::User | Level::CommandLine) && origin.file.is_absolute();
    origin.file.parent().filter(|_| is_own)
}

impl ReadyPattern {
    /// The same pattern for the place to which its folder leads, when that is another one.
    fn led(&self, places: &Places) -> Option<Self> {
        if self.fixed.exact.is_empty() {
            return None;
        }
        let folder = paths::path_of(&self.fixed.exact);
        let real = paths::names(&places.led(&folder));
        (real != self.fixed.exact).then(|| Self::of(Names::new(real), self.rest.clone()))
    }
}

impl ReadyPath {
    /// Whether it refuses a folder itself, so that nothing in there can be taken out again. `secrets/**` does that to
    /// every folder in `secrets`, and not to `secrets`.
    pub(crate) fn refuses_folder(&self, names: &Names, fold: bool) -> bool {
        self.patterns.iter().any(|pattern| pattern.inside().covers(names, fold))
    }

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
    let name = keys.iter().find_map(|key| input.get(*key)?.as_str()).unwrap_or_default();
    let name = name.trim().trim_start_matches('/');
    match name {
        "" if tool == "Skill" => None,
        // Who names no kind gets this one.
        "" => Some(GENERAL.to_owned()),
        name => Some(name.to_owned()),
    }
}

/// Our kind of agent for everything, and what Claude Code calls it.
const GENERAL: &str = "general";
const THEIR_GENERAL: &str = "general-purpose";

/// Every name of a kind of agent.
pub(crate) fn names_of_agent(name: &str) -> Vec<&str> {
    let is_general = [GENERAL, THEIR_GENERAL].iter().any(|known| known.eq_ignore_ascii_case(name));
    if is_general { vec![GENERAL, THEIR_GENERAL] } else { vec![name] }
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
    fn a_program_on_windows_has_an_ending_that_nobody_writes_into_a_rule() {
        for (name, wanted) in [
            ("curl.exe", "curl"),
            ("CURL.EXE", "CURL"),
            ("npm.cmd", "npm"),
            ("gradlew.Bat", "gradlew"),
            ("python3.12", "python3.12"),
            ("python3.12.exe", "python3.12"),
            (".exe", ".exe"),
            ("curl", "curl"),
            ("evil.exe.sh", "evil.exe.sh"),
        ] {
            assert_eq!(without_ending(name), wanted, "{name}");
        }
    }

    #[test]
    fn a_misspelled_rule_names_the_nearest_one_and_stays_strict() {
        for (text, meant) in [
            ("Reed(.env)", "Read(.env)"),
            ("Bahs(rm:*)", "Bash(rm:*)"),
            ("Agnet(x)", "Agent(x)"),
            ("Read(.env", "Read(.env)"),
            ("WebFetch(https://example.com/x)", "WebFetch(domain:example.com)"),
            ("WebFetch(domain=example.com)", "WebFetch(domain:example.com)"),
            ("WebFetch(domain:domain=example.com)", "WebFetch(domain:example.com)"),
            ("WebFetch(domain:example.com:8080)", "WebFetch(domain:example.com)"),
            ("WebFetch(domain:.example.com)", "WebFetch(domain:*.example.com)"),
            ("WebFetch(localhost)", "WebFetch(domain:localhost)"),
            ("WebFetch(url:https://example.com/a)", "WebFetch(domain:example.com)"),
            ("Read('./s.txt')", "Read(./s.txt)"),
            ("Read(\"./s.txt\")", "Read(./s.txt)"),
            ("Read(${HOME}/x)", "Read(~/x)"),
            ("Edit($HOME/x/**)", "Edit(~/x/**)"),
            ("Read(path:./s.txt)", "Read(./s.txt)"),
            ("Read(file:./s.txt)", "Read(./s.txt)"),
            ("Webfech(domain:example.com)", "WebFetch(domain:example.com)"),
            ("mcp__a__b(x)", "mcp__a__b"),
            ("Bash()", "Bash"),
            ("rm -rf *", "Bash(rm -rf *)"),
            ("Read(./s.txt)x", "Read(./s.txt)"),
            ("Bash(rm (a):*", "Bash(rm (a):*)"),
        ] {
            let (suggestion, careful, rules) = problem(Behavior::Deny, text);
            assert_eq!(suggestion.as_deref(), Some(meant), "{text}");
            assert!(!careful && rules == 1, "{text} counts as the refusal that was meant");
            let (suggestion, careful, rules) = problem(Behavior::Allow, text);
            assert_eq!(suggestion.as_deref(), Some(meant), "{text}");
            assert!(!careful && rules == 0, "{text} allows nothing");
        }
        for text in ["Read(a[:alpha:]b)", "Frobnicate(x)y"] {
            assert_eq!(problem(Behavior::Deny, text), (None, true, 0), "nobody knows what it refuses");
            assert_eq!(problem(Behavior::Allow, text), (None, false, 0));
        }
        assert_eq!(problem(Behavior::Deny, ""), (None, true, 0));
    }

    #[test]
    fn a_drive_as_claude_code_writes_it() {
        assert_eq!(of_a_drive("c/Users/x/**").as_deref(), Some("c:/Users/x/**"));
        assert_eq!(of_a_drive("D/**/.env").as_deref(), Some("d:/**/.env"));
        for other in ["**/.env", "server/share/x", "c", "1/x", "*/x"] {
            assert_eq!(of_a_drive(other), None, "{other}");
        }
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
        for (behavior, guards, does) in [
            (Behavior::Deny, true, "refuses"),
            (Behavior::Ask, true, "asks about"),
            (Behavior::Allow, false, "allows"),
        ] {
            // One that only Claude Code has is no slip, so it needs no word at each start.
            for (name, severity) in [
                ("LS", Severity::Warning),
                ("ToolOfTomorrow", Severity::Warning),
                ("Monitor", Severity::Once),
            ] {
                let severity = if guards { severity } else { Severity::Hint };
                let set = RuleSet::new().with(behavior, name);
                let [told] = set.problems() else { panic!("{behavior:?} {name}: {:?}", set.problems()) };
                let wanted = format!("There is no tool `{name}` here, so this rule {does} nothing.");
                assert_eq!((told.message.as_str(), told.severity), (wanted.as_str(), severity));
                assert!(!set.careful(), "{name} makes no other call a question");
            }
        }
        for (behavior, text, severity) in [
            (Behavior::Deny, "Cron*", Severity::Once),
            (Behavior::Deny, "Cd(~/x)", Severity::Once),
            (Behavior::Deny, "Foo*", Severity::Warning),
            (Behavior::Allow, "Cron*", Severity::Hint),
            (Behavior::Allow, "*", Severity::Once),
            (Behavior::Allow, "mcp__*", Severity::Once),
        ] {
            assert_eq!(RuleSet::new().with(behavior, text).problems()[0].severity, severity, "{text}");
        }
    }
}
