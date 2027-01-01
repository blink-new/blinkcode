//! Words that begin with a slash.

use blinkcode_protocol::{Command, Effort, PermissionMode};

use crate::{
    app::key_name, changes::Since, fuzzy, look::foot::mode_name, menu::Fit, shortcuts, text, theme,
    transcript::View,
};

/// A command that a file, a skill or a plugin brings. It is sent to the engine as it was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomCommand {
    /// Without the slash.
    pub name: String,
    /// Other names it is found by, such as the one in its head when its folder has another.
    pub also: Vec<String>,
    /// What may follow, such as `[file]`. Empty when nothing does.
    pub argument: String,
    pub description: String,
    /// What can follow comes from outside, as for our review: [`crate::Effect::FindReviews`].
    pub finds: bool,
}

impl CustomCommand {
    pub fn is_called(&self, name: &str) -> bool {
        std::iter::once(&self.name).chain(&self.also).any(|own| own.eq_ignore_ascii_case(name))
    }
}

/// The engine knows this one, unless the person has a skill with this name. So it comes with the skills.
pub const REVIEW: &str = "review";
/// As the one for a review.
pub const INIT: &str = "init";
/// Behind it the commits are listed.
pub const COMMIT: &str = "--commit ";

/// After `/keys`, in place of an action.
pub const RESET_KEYS: &str = "reset";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    pub name: &'static str,
    /// Other names people know it by. The list shows one of them to whoever types it.
    pub also: &'static [&'static str],
    /// What may follow, as it is shown.
    pub argument: &'static str,
    pub description: &'static str,
}

const fn builtin(
    name: &'static str,
    also: &'static [&'static str],
    argument: &'static str,
    description: &'static str,
) -> Builtin {
    Builtin { name, also, argument, description }
}

pub const BUILTINS: &[Builtin] = &[
    builtin("help", &["?"], "", "Keys and commands"),
    builtin("undo", &[], "", "Undo the last turn, including file changes"),
    builtin("rewind", &["checkpoint"], "", "Go back to an earlier prompt"),
    builtin("diff", &["changes"], "since", "Show what this session changed"),
    builtin("redo", &[], "", "Redo the last undo"),
    builtin("tasks", &["bashes", "ps", "list-agents"], "", "Show what runs, and stop it    ctrl+t"),
    builtin("agents", &["subagents"], "", "List available agents"),
    builtin("steps", &["todos", "todo"], "", "Show or hide steps"),
    builtin("view", &["focus", "verbose"], "how much", "Choose how much detail to show"),
    builtin("status", &["pwd", "cwd"], "", "Show session settings and where they come from"),
    builtin(
        "doctor",
        &["checkup", "debug-config", "warnings"],
        "",
        "Show what doesn't work and how to repair it",
    ),
    builtin(
        "usage",
        &["cost", "stats", "credits", "usage-credits", "rate-limit-options", "upgrade"],
        "",
        "Show token usage and costs",
    ),
    builtin("context", &[], "", "See what uses context and how much your setup adds"),
    builtin("changelog", &["release-notes", "news"], "", "Read release notes"),
    builtin("login", &["signin"], "", "Sign in again or switch Blink accounts"),
    builtin("logout", &["signout"], "", "Sign out of Blink on this computer"),
    builtin("model", &["models"], "name", "Switch models"),
    builtin("effort", &["thinking"], "level", "Change thinking effort"),
    builtin("mode", &["approvals"], "mode", "Choose when Blink Code asks for approval"),
    builtin("permissions", &["allowed-tools", "rules"], "", "Show the rules and what needs approval"),
    builtin("hooks", &[], "", "Show when hooks run and what they tell the model"),
    builtin("skills", &["skill-doctor"], "", "List skills and commands"),
    builtin("trust", &[], "", "Review project settings that need your trust"),
    builtin("mcp", &["servers"], "", "Manage MCP servers and import them from elsewhere"),
    builtin("config", &["settings"], "key=value", "Change settings or find the settings file"),
    builtin("theme", &["themes", "colors", "color"], "name", "Change the color theme"),
    builtin("statusline", &["status-line"], "part, or words", "Customize the status line under the prompt"),
    builtin("keys", &["keybindings", "shortcuts", "keymap"], "action", "Change a keyboard shortcut"),
    builtin("plan", &[], "what", "Plan first, or show the last plan"),
    builtin("btw", &["side"], "question", "Ask something beside the work"),
    builtin("goal", &[], "for 2h max $3 what", "Work toward a goal and verify it with a command"),
    builtin("loop", &["proactive"], "5m what", "Repeat a prompt at an interval or stop a loop"),
    builtin("schedule", &[], "17:30 what", "Schedule a prompt once or daily, or list them"),
    builtin("compact", &[], "what to keep", "Summarize the conversation to free up context"),
    builtin("debug", &[], "", "Write what the program does from now on into a log file"),
    builtin("copy", &[], "", "Copy the last answer    /copy 2 the one before"),
    builtin("search", &["find"], "words", "Search and copy from the conversation"),
    builtin("resume", &["sessions", "continue"], "words", "Resume a session"),
    builtin("fork", &["branch"], "", "Continue in a copy of this session"),
    builtin("rename", &["name"], "name", "Rename this session"),
    builtin("export", &["save"], "file.md", "Save the conversation as Markdown or JSON"),
    builtin("new", &["clear", "reset"], "", "Start a new session and keep this one"),
    builtin("exit", &["quit"], "", "Exit and keep this session for later"),
];

const IN_WORDS: &str = "Describe the task in your own words";
const MISSING: &str = "Blink Code doesn't support this command";

/// Names that people know from Claude Code and Codex and that are no command here, with what to use. One of
/// ours, or of the person's own, that has such a name goes before it. Without words there is nothing like it.
/// Two of them do something here as well, and are only for whoever knows them.
pub const ELSEWHERE: &[(&[&str], &str)] = &[
    (&["experimental", "update-config"], "Use /config to change settings"),
    (&["sandbox", "setup-default-sandbox"], "See it in /status, change it in /config"),
    (&["vim"], "Vim shortcuts aren't available    ctrl+g open editor"),
    (&["add-dir"], "Start with blinkcode --add-dir ../other"),
    (&["cd"], "Start with blinkcode -C ../other to work in another folder"),
    (&["memory", "memories"], "Say \"remember that ...\", or write it to AGENTS.md"),
    (&["plugin", "plugins"], "Run blinkcode plugin in your shell to manage plugins"),
    (&["reload-plugins", "reload-skills"], "Use /new to load them again in a new session"),
    (&["archive", "delete"], "Run blinkcode sessions in your shell for that"),
    (&["feedback", "bug", "share"], "Run blinkcode report in your shell to preview one"),
    (&["update", "restart"], "Run blinkcode update in your shell, then blinkcode -c"),
    (&["import"], "Bring over what OpenCode and Codex are set up with"),
    (&["background", "bg"], "ctrl+b run in background"),
    (&["stop", "clean"], "esc stop    alt+x twice stop all agents"),
    (&["ultraplan"], "shift+tab switch to Plan mode"),
    (&["code-review", "ultrareview"], "Use /review"),
    (&["fast"], "/effort low answers sooner, /model has quicker models"),
    (&["autocompact"], "Long conversations are summarized automatically"),
    (&["output-style"], "Set outputStyle in your settings"),
    (&["mention"], "Name a file or folder, as @ does"),
    (&["app", "desktop"], "Blink Code has no desktop app"),
    (&["terminal-setup"], "shift+enter or ctrl+j begins a new line"),
    (&["tui", "raw", "scroll-speed"], "Start with blinkcode --inline to use scrollback"),
    (&["setup-bedrock", "setup-vertex"], "Run blinkcode login in your shell to use a key"),
    // Skills of theirs. Words do the same.
    (
        &[
            "artifact-capabilities",
            "artifact-diagramming",
            "auto-mode-setup",
            "autofix-pr",
            "batch",
            "big-bets",
            "claude-api",
            "claude-approvals",
            "claude-in-chrome",
            "dataviz",
            "deep-research",
            "design",
            "design-sync",
            "eval-builder",
            "fewer-permission-prompts",
            "insights",
            "motion",
            "plugin-authoring",
            "pr-comments",
            "recap",
            "run",
            "run-skill-generator",
            "security-review",
            "ship",
            "simplify",
            "slides",
            "steward",
            "subtask",
            "team-onboarding",
            "verify",
            "whiteboard",
            "workflow-authoring",
        ],
        IN_WORDS,
    ),
    (
        &[
            "access",
            "advisor",
            "android",
            "approve",
            "apps",
            "artifacts",
            "buddy",
            "chrome",
            "daemon",
            "daybreak",
            "design-login",
            "heapdump",
            "ide",
            "install-github-app",
            "install-slack-app",
            "ios",
            "mobile",
            "notifications",
            "passes",
            "pet",
            "pets",
            "powerup",
            "presets",
            "privacy-settings",
            "project",
            "radio",
            "rc",
            "remote-control",
            "remote-env",
            "stickers",
            "tags",
            "teleport",
            "title",
            "tp",
            "voice",
            "web-setup",
            "workflows",
            "worktree",
        ],
        MISSING,
    ),
];

/// What to use in place of a command that is none here. `None` when nobody would expect one of this name.
pub fn elsewhere(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    ELSEWHERE.iter().find(|(names, _)| names.contains(&&*name) && find(&name).is_none()).map(|(_, why)| *why)
}

/// How well a command that is none here fits whoever typed the whole of its name, by what it does or says.
pub fn fit_of_elsewhere(name: &str) -> Fit {
    match read(name) {
        Asked::Elsewhere(IN_WORDS | MISSING) => Fit::Missing,
        Asked::Elsewhere(_) => Fit::Elsewhere,
        _ => Fit::Whole,
    }
}

/// A choice that may follow a command.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choice {
    pub value: String,
    /// What the person reads, when that isn't the value itself.
    pub label: Option<String>,
    pub detail: String,
    /// A model that can't be shown pictures. False also when nobody says.
    pub is_blind: bool,
    /// What it is, when it is a model.
    pub model: Option<Model>,
}

/// What is known about a model, for the page to choose one on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    /// `Kimi K3.2 Flash`
    pub name: String,
    /// What requests call it. A short name may stand for it.
    pub id: String,
    pub window: Option<u64>,
    pub price: Option<Price>,
    /// The levels it knows, the lowest first.
    pub efforts: Vec<Effort>,
    /// In a few words, such as what it can look at.
    pub about: String,
    /// Who else gets what is sent to it. Empty for Blink.
    pub host: String,
    /// In a word or two. Only the recommended ones have it.
    pub good_for: String,
    /// It was used in one of the last sessions.
    pub is_known: bool,
    /// What the person calls its provider. Empty for Blink.
    pub provider: String,
    /// They wrote it into the settings themselves, for a provider of their own.
    pub is_own: bool,
    /// Who made it, as people call them: `Anthropic`. Empty when nobody says. The models of one maker come one after the
    /// other, the newest first.
    pub maker: String,
    /// Its place among those used lately, or else among the recommended ones. The first has 0.
    pub place: usize,
    /// It stands folded at the end of its maker.
    pub is_older: bool,
    /// For a faster and dearer way to the same model: the id of that model. Empty for the model itself.
    pub faster_than: String,
    /// The person has marked it.
    pub is_favorite: bool,
    /// Why it can't be used right now.
    pub unavailable: Option<String>,
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Price {
    pub read: f64,
    /// For what it has read before.
    pub cached: f64,
    pub written: f64,
}

/// The ready parts of the line under the prompt.
pub const LINE_PARTS: &[(&str, &str)] = &[
    ("folder", "Short folder path"),
    ("branch", "The Git branch"),
    ("model", "The model"),
    ("effort", "Thinking effort"),
    ("mode", "The permission mode"),
    ("context", "Context used"),
    ("left", "Context remaining"),
    ("cost", "Session cost"),
    ("tokens", "Tokens read and written"),
    ("time", "Elapsed time"),
    ("turns", "Turn count"),
    ("session", "Session ID for `--resume`"),
];

/// What may follow, where that is known here. Models come from outside.
pub fn choices(name: &str) -> &'static [(&'static str, &'static str)] {
    match find(name).map(|builtin| builtin.name) {
        Some("theme") => theme::THEMES,
        Some("view") => &[
            ("normal", "Show one row per call and expand changes and failures"),
            ("verbose", "Show full tool output and model reasoning"),
            ("focus", "Show only prompts and answers"),
        ],
        Some("statusline") => LINE_PARTS,
        Some("diff") => &[
            ("commit", "Since the last commit, including new files"),
            ("branch", "On this branch, including uncommitted changes"),
            ("turn", "Show the last edit or specify a turn number"),
        ],
        Some("effort") => &[
            ("off", "Answers at once"),
            ("minimal", "A moment"),
            ("low", "Quick and cheap"),
            ("medium", "For most work"),
            ("high", "For hard problems"),
            ("xhigh", "Longer, and it costs more"),
            ("max", "As long as it takes"),
        ],
        Some("mode") => &[
            ("default", "Asks before edits, commands run sandboxed"),
            ("accept-edits", "Edits the project, asks to edit elsewhere"),
            ("plan", "Proposes a plan without making changes"),
            ("auto", "Edits the project, may read elsewhere"),
            ("dont-ask", "Commands run sandboxed, edits need a rule"),
            // Shown only to who started with it. For anybody else the engine refuses it.
            ("bypass", "Doesn't ask, even to leave the sandbox"),
        ],
        _ => &[],
    }
}

/// What a mode does by itself.
pub fn about_mode(mode: PermissionMode, has_sandbox: bool) -> String {
    let is_it = |name: &str| mode_called(name) == Some(mode);
    let known = choices("mode").iter().find(|(name, _)| is_it(name));
    let (name, does) = known.copied().unwrap_or_default();
    if !has_sandbox {
        return without_sandbox(name).unwrap_or(does).to_owned();
    }
    let elsewhere = match mode {
        PermissionMode::AcceptEdits => "Asks before it changes files elsewhere, except temporary files",
        PermissionMode::Auto => {
            "Commands may read outside the project, except where keys and logins are kept"
        }
        _ => return does.to_owned(),
    };
    format!("Edits project files and runs commands in the sandbox. {elsewhere}")
}

/// The same about a mode where commands have no sandbox around them: then most of them ask as well.
pub fn without_sandbox(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "default" => "Asks before edits and commands",
        "accept-edits" | "auto" => "Edits project files and asks before commands",
        "plan" => "Proposes a plan without making changes",
        "dont-ask" => "Only what your rules allow",
        "bypass" => "Runs without approval or a sandbox",
        _ => return None,
    })
}

/// It only opens a page, or leaves, so nobody looks for it among the earlier prompts.
pub fn only_shows(text: &str) -> bool {
    match read(text) {
        Asked::Help
        | Asked::Skills
        | Asked::Status
        | Asked::Doctor
        | Asked::Changelog
        | Asked::Usage
        | Asked::Hooks
        | Asked::Rules
        | Asked::Changes(_)
        | Asked::Server(_)
        | Asked::Mention(_)
        | Asked::Agents
        | Asked::Kinds
        | Asked::Goal
        | Asked::Planned { .. }
        | Asked::Exit
        | Asked::Engine(Command::Context) => true,
        Asked::Config(words) | Asked::Search(words) | Asked::Plan(words) | Asked::Beside(words) => {
            words.is_empty()
        }
        _ => false,
    }
}

/// What a person can want of the session as a whole. The program around the screen does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionWish {
    /// Go on with another one: its id, the beginning of its id, its name, or its file.
    Open(String),
    /// Go on in a copy.
    Fork,
    Rename(String),
    /// The file, or nothing for a name of our own.
    Export(String),
}

/// What came of a [`SessionWish`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionReply {
    /// Leave this session for that one.
    Go(String),
    /// It has this name now.
    Named(String),
    /// It is done, and this is what to say.
    Said(String),
}

/// What a command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Help,
    Skills,
    Status,
    /// What doesn't work.
    Doctor,
    Changelog,
    Usage,
    Login,
    Logout,
    Trust,
    Hooks,
    Rules,
    /// The page of settings, or change this one: `key=value`.
    Config(String),
    /// A question beside the work, or nothing for the last one again.
    Beside(String),
    Theme(String),
    Changes(Since),
    /// Look at this server.
    Server(String),
    /// Show this part in the line under the prompt, or take it away; or have a line like this written.
    Line(String),
    /// The next key is for this action.
    Keys(&'static str),
    /// All keys as they were at first.
    ResetKeys,
    /// Leave this session for a new one.
    New,
    /// Something about this session that is done outside of it.
    Session(SessionWish),
    /// The answer that is so many from the end, and the last one is 1.
    Copy(usize),
    /// Look for these words in the conversation.
    Search(String),
    Exit,
    Redo,
    /// The list of prompts to go back to.
    Rewind,
    /// Plan this first. Without words: the last plan, or a new one.
    Plan(String),
    /// Look for a file to name, beginning with these letters.
    Mention(String),
    /// Bring over what other programs are set up with.
    Import,
    Debug,
    Agents,
    /// The kinds of agents that can be started.
    Kinds,
    Steps,
    View(View),
    /// How far the goal is.
    Goal,
    /// What will come by itself.
    Planned {
        only_loops: bool,
    },
    Engine(Command),
    /// Known, but it can't be done like this. Says what to do instead.
    Wrong(String),
    /// Known from other agents and no command here, unless the person has made one. Says what to use.
    Elsewhere(&'static str),
    /// Not a command of ours.
    Unknown,
}

/// One of ours by its real name. Our other names give way to a command the person made.
pub fn is_builtin(name: &str) -> bool {
    BUILTINS.iter().any(|builtin| builtin.name == name)
}

pub fn find(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|builtin| builtin.name == name || builtin.also.contains(&name))
}

/// The command that was meant by a name that is none, among ours and these.
pub fn nearest<'a>(name: &str, others: impl Iterator<Item = &'a str>) -> Option<String> {
    let ours = BUILTINS.iter().flat_map(|builtin| [&builtin.name].into_iter().chain(builtin.also));
    let all = ours.copied().chain(others);
    let near = all.map(|other| (fuzzy::distance(name, other), other)).min_by_key(|(far, _)| *far);
    // Of a short name nearly every other one is only a few letters away.
    near.filter(|(far, _)| far * 3 <= name.chars().count()).map(|(_, name)| format!("/{}", text::exact(name)))
}

/// Read `/name rest`.
pub fn read(line: &str) -> Asked {
    let line = line.trim().trim_start_matches('/');
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let Some(builtin) = find(name) else {
        return match &*name.to_ascii_lowercase() {
            "mention" => Asked::Mention(rest.to_owned()),
            "import" => Asked::Import,
            name => elsewhere(name).map_or(Asked::Unknown, Asked::Elsewhere),
        };
    };
    match builtin.name {
        "help" => Asked::Help,
        "skills" => Asked::Skills,
        "usage" => Asked::Usage,
        "login" => Asked::Login,
        "logout" => Asked::Logout,
        "plan" => Asked::Plan(rest.to_owned()),
        "status" => Asked::Status,
        "doctor" => Asked::Doctor,
        "changelog" => Asked::Changelog,
        "debug" => Asked::Debug,
        "copy" if rest.is_empty() => Asked::Copy(1),
        "copy" => match rest.parse() {
            Ok(count @ 1..) => Asked::Copy(count),
            _ => Asked::Wrong("Which answer? /copy 1 is the last one, /copy 2 the one before".into()),
        },
        "search" => Asked::Search(rest.to_owned()),
        "exit" => Asked::Exit,
        "redo" => Asked::Redo,
        "rewind" => Asked::Rewind,
        "statusline" => Asked::Line(rest.to_owned()),
        "tasks" => Asked::Agents,
        "agents" => Asked::Kinds,
        "steps" => Asked::Steps,
        // Its other names are the views themselves.
        "view" => {
            View::named(if rest.is_empty() { name } else { rest }).map_or_else(|| wrong(builtin), Asked::View)
        }
        "trust" => Asked::Trust,
        "hooks" => Asked::Hooks,
        "config" => Asked::Config(rest.to_owned()),
        "context" => Asked::Engine(Command::Context),
        "mcp" => Asked::Server(rest.to_owned()),
        "keys" if rest == RESET_KEYS => Asked::ResetKeys,
        "keys" => match shortcuts::ACTIONS.iter().find(|(name, _)| *name == rest || key_name(name) == rest) {
            Some((name, _)) => Asked::Keys(name),
            None => Asked::Wrong("A key for what? /keys and a space lists it".into()),
        },
        "diff" => Since::read(rest).map_or_else(
            || Asked::Wrong("Changed since when? /diff commit, branch, turn, or turn 3".into()),
            Asked::Changes,
        ),
        // Whether there is one of this name only the files can say.
        "theme" if !rest.is_empty() => Asked::Theme(rest.to_owned()),
        "theme" => {
            let names: Vec<_> = theme::THEMES.iter().map(|(name, _)| *name).collect();
            Asked::Wrong(format!("Which theme? {}", names.join(", ")))
        }
        "new" => Asked::New,
        "fork" => Asked::Session(SessionWish::Fork),
        "rename" if rest.is_empty() => Asked::Wrong("Which name? /rename the refund bug".into()),
        "rename" => Asked::Session(SessionWish::Rename(rest.to_owned())),
        "export" => Asked::Session(SessionWish::Export(rest.to_owned())),
        "resume" if rest.is_empty() => Asked::Wrong("Which session? /resume and a space lists them".into()),
        "resume" => Asked::Session(SessionWish::Open(rest.to_owned())),
        "undo" => Asked::Engine(Command::PlanRewind { to_event: None }),
        "btw" => Asked::Beside(rest.to_owned()),
        "goal" if rest.is_empty() => Asked::Goal,
        "goal" => Asked::Engine(Command::Goal { words: rest.to_owned() }),
        "loop" | "schedule" if rest.is_empty() => Asked::Planned { only_loops: builtin.name == "loop" },
        "loop" => Asked::Engine(Command::Loop { words: rest.to_owned() }),
        "schedule" => Asked::Engine(Command::Schedule { words: rest.to_owned() }),
        "compact" => {
            Asked::Engine(Command::Compact { instructions: (!rest.is_empty()).then(|| rest.to_owned()) })
        }
        "model" if rest.is_empty() => Asked::Wrong("Which model? /model and a space lists them".into()),
        "model" => Asked::Engine(Command::SetModel { model: rest.to_owned() }),
        "effort" => read_word::<Effort>(rest)
            .map_or_else(|| wrong(builtin), |effort| Asked::Engine(Command::SetEffort { effort })),
        "permissions" if rest.is_empty() => Asked::Rules,
        "mode" | "permissions" => mode_called(rest).map_or_else(
            || Asked::Wrong(format!("Which mode? {}", mode_names().collect::<Vec<_>>().join(", "))),
            |mode| Asked::Engine(Command::SetPermissionMode { mode }),
        ),
        _ => Asked::Unknown,
    }
}

/// By the name on the screen, or by the word of the settings.
fn mode_called(name: &str) -> Option<PermissionMode> {
    let all = choices("mode").iter().filter_map(|(word, _)| read_word::<PermissionMode>(word));
    let is_it = |mode: &PermissionMode| mode_name(*mode).eq_ignore_ascii_case(name);
    all.into_iter().find(is_it).or_else(|| read_word(name))
}

/// Without the one that isn't there for everybody.
fn mode_names() -> impl Iterator<Item = &'static str> {
    let words = choices("mode").iter().filter_map(|(word, _)| read_word(word));
    words.filter(|mode| *mode != PermissionMode::Bypass).map(mode_name)
}

fn wrong(builtin: &Builtin) -> Asked {
    Asked::Wrong(format!("/{} {}: {}", builtin.name, builtin.argument, builtin.description))
}

fn read_word<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_lowercase())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_is_read() {
        assert_eq!(read("/quit"), Asked::Exit);
        assert_eq!(
            read("/compact keep the plan"),
            Asked::Engine(Command::Compact { instructions: Some("keep the plan".into()) })
        );
        assert_eq!(read("/effort High"), Asked::Engine(Command::SetEffort { effort: Effort::High }));
        assert_eq!(
            read("/mode accept-edits"),
            Asked::Engine(Command::SetPermissionMode { mode: PermissionMode::AcceptEdits })
        );
        // By the name that stands on the screen too, and that is what is said when nobody knows it.
        assert_eq!(read("/mode Ask first"), read("/mode default"));
        assert_eq!(read("/mode full access"), read("/mode bypass"));
        let names = "Which mode? Ask first, Accept edits, Plan mode, Auto mode, Allowed only";
        assert_eq!(read("/mode yolo"), Asked::Wrong(names.into()));
        assert!(matches!(read("/effort"), Asked::Wrong(_)));
        assert_eq!(read("/etc/hosts is wrong"), Asked::Unknown, "TUI-240");
    }

    /// The words go to the engine as they are typed, so they mean the same as with `-p`.
    #[test]
    fn goals_loops_and_plans_are_read_by_the_engine() {
        let goal = |words: &str| Asked::Engine(Command::Goal { words: words.into() });
        assert_eq!(read("/goal for 2h max $3 all  tests pass"), goal("for 2h max $3 all  tests pass"));
        assert_eq!((read("/goal"), read("/goal stop")), (Asked::Goal, goal("stop")));
        assert_eq!(read("/loop 5m look"), Asked::Engine(Command::Loop { words: "5m look".into() }));
        assert_eq!(read("/schedule"), Asked::Planned { only_loops: false });
        assert_eq!(read("/loop"), Asked::Planned { only_loops: true });
    }

    #[test]
    fn every_choice_in_a_list_is_understood() {
        for name in ["effort", "mode"] {
            for (value, _) in choices(name) {
                assert!(matches!(read(&format!("/{name} {value}")), Asked::Engine(_)), "/{name} {value}");
            }
        }
    }

    /// Every command in the public documentation of Claude Code and of Codex, on 31 December 2026:
    /// code.claude.com/docs/en/commands and learn.chatgpt.com/docs/developer-commands.
    const DOCUMENTED: &str = "access add-dir advisor agents artifact-capabilities artifact-diagramming artifacts \
        auto-mode-setup autocompact autofix-pr background bg batch big-bets branch btw buddy bug share cd changelog \
        release-notes chrome claude-api claude-approvals claude-in-chrome clear reset new code-review review color \
        compact config settings context copy cost dataviz debug deep-research design design-login design-sync desktop \
        app diff doctor checkup effort eval-builder exit quit export fast feedback fewer-permission-prompts focus fork \
        heapdump help hooks ide import init insights install-github-app install-slack-app keybindings list-agents \
        login logout mcp memory mobile ios android model motion notifications output-style passes permissions \
        allowed-tools plan plugin plugin-authoring powerup pr-comments privacy-settings project radio \
        rate-limit-options recap reload-plugins reload-skills remote-control rc remote-env rename restart update \
        resume continue rewind checkpoint undo run run-skill-generator sandbox scroll-speed security-review \
        setup-bedrock setup-vertex ship simplify skill-doctor skills slides stats status statusline steward stickers \
        stop subtask tags tasks bashes team-onboarding teleport tp terminal-setup theme tui ultraplan ultrareview \
        update-config upgrade usage usage-credits verify vim voice web-setup whiteboard workflow-authoring workflows \
        keymap setup-default-sandbox subagents apps plugins archive delete experimental approve memories mention \
        presets daybreak ps clean side raw debug-config title pets pet pwd cwd worktree daemon warnings";

    /// F-0589: whoever comes from there finds what they type, or hears in one line what to use.
    #[test]
    fn every_name_people_know_does_something_or_says_what_to_use() {
        for name in DOCUMENTED.split_whitespace().filter(|name| ![REVIEW, INIT].contains(name)) {
            assert_ne!(read(&format!("/{name}")), Asked::Unknown, "/{name}");
        }
        for (names, why) in ELSEWHERE {
            // It has to fit on one row beside the name, and names no command that isn't there.
            assert!(why.chars().count() <= 105, "{why}");
            for word in why.split_whitespace().filter_map(|word| word.strip_prefix('/')) {
                let word = word.trim_end_matches([',', '.', ':']);
                assert!(word.is_empty() || word == REVIEW || find(word).is_some(), "/{word} in: {why}");
            }
            for name in *names {
                assert!(DOCUMENTED.split_whitespace().any(|known| known == *name), "nobody knows /{name}");
            }
        }
        assert!(matches!(read("/Vim"), Asked::Elsewhere(why) if why.contains("ctrl+g")));
    }

    #[test]
    fn every_command_in_the_list_does_something() {
        for builtin in BUILTINS {
            assert_ne!(read(&format!("/{} x", builtin.name)), Asked::Unknown, "/{}", builtin.name);
        }
    }
}
