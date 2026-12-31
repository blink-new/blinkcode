//! Words that begin with a slash.

use blinkcode_protocol::{Command, Effort, PermissionMode};

use crate::{changes::Since, look::foot::mode_name, shortcuts, theme, transcript::View};

/// A command that a file, a skill or a plugin brings. It is sent to the engine as it was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomCommand {
    /// Without the slash.
    pub name: String,
    /// What may follow, such as `[file]`. Empty when nothing does.
    pub argument: String,
    pub description: String,
}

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
    builtin("undo", &["rewind", "checkpoint"], "", "Take back the last turn, files and conversation"),
    builtin(
        "diff",
        &["changes", "review"],
        "since",
        "What changed: since the last commit, on the branch, in a turn",
    ),
    builtin("redo", &[], "", "Return to where you were before the last undo"),
    builtin(
        "agents",
        &["tasks", "subagents", "list-agents", "bashes", "ps"],
        "",
        "The kinds of agents there are, yours and ours. ctrl+t: those at work",
    ),
    builtin("steps", &["todos", "todo"], "", "The steps of the work above the prompt, or away"),
    builtin("view", &["focus", "verbose"], "how much", "How much you see: normal, verbose, focus"),
    builtin(
        "status",
        &["doctor", "checkup", "debug-config", "warnings", "pwd", "cwd"],
        "",
        "What this session runs on, and where that is set",
    ),
    builtin(
        "usage",
        &["cost", "stats", "credits", "usage-credits", "rate-limit-options", "upgrade"],
        "",
        "Where the tokens and the money went",
    ),
    builtin("context", &[], "", "What fills the window of the model, and what your own set-up adds"),
    builtin("changelog", &["release-notes", "news"], "", "What is new in this version and those before"),
    builtin("login", &["signin"], "", "Sign in to Blink again, or as somebody else"),
    builtin("logout", &["signout"], "", "Forget the sign-in to Blink on this computer"),
    builtin("model", &["models"], "name", "Go on with another model"),
    builtin("effort", &["thinking"], "level", "How long the model thinks"),
    builtin("mode", &["permissions", "allowed-tools", "approvals"], "mode", "What it may do without asking"),
    builtin("hooks", &[], "", "What runs by itself at which moment, and what the model was told by it"),
    builtin("secrets", &["secret"], "", "The keys and passwords you gave, and which commands get them"),
    builtin("skills", &["skill-doctor"], "", "Your skills and commands, and what each is for"),
    builtin("trust", &[], "", "What this project would run by itself, and whether it may"),
    builtin(
        "mcp",
        &["servers"],
        "server",
        "The servers that bring more tools: their state, on and off, sign in",
    ),
    builtin("config", &["settings"], "key=value", "What people change most, and where the rest is"),
    builtin("theme", &["themes", "colors", "color"], "name", "The colors of the screen"),
    builtin(
        "statusline",
        &["status-line"],
        "part, or words",
        "Build the line under the prompt, or have one written",
    ),
    builtin("keys", &["keybindings", "shortcuts", "keymap"], "action", "Give something another key"),
    builtin("plan", &[], "", "The plan of the agent, as you approved it"),
    builtin("goal", &[], "for 2h max $3 what", "Work on it, round after round, until a command proves it"),
    builtin("loop", &["proactive"], "5m what", "Send a prompt again and again, or stop it"),
    builtin("schedule", &[], "17:30 what", "Send a prompt later or every day, and see what is planned"),
    builtin("compact", &[], "what to keep", "Summarise the conversation to make room"),
    builtin("copy", &[], "", "Copy the last answer"),
    builtin("search", &["find"], "words", "Go through the whole conversation: search it, and copy from it"),
    builtin("resume", &["sessions", "continue"], "words", "Go on with an earlier session"),
    builtin("fork", &["branch"], "", "Go on in a copy. This session stays as it is"),
    builtin("rename", &["name"], "name", "Give this session a name"),
    builtin("new", &["clear", "reset"], "", "Begin a new session. This one is kept"),
    builtin("exit", &["quit"], "", "Leave. The session can be opened again"),
];

/// Names that people know from Claude Code and Codex and that are no command here, with what to use. One of
/// ours, or of the person's own, that has such a name goes before it. Without words there is nothing like it.
const ELSEWHERE: &[(&[&str], &str)] = &[
    (
        &["experimental", "update-config"],
        "/config opens the settings people change most, and says where the others are",
    ),
    (
        &["sandbox", "setup-default-sandbox"],
        "Commands run in the sandbox unless sandbox.enabled is false in your settings. /mode says what asks first",
    ),
    (&["vim"], "There are no vim keys yet. ctrl+g opens the prompt in your own editor"),
    (&["add-dir"], "Start with blinkcode --add-dir ../other to work in more folders"),
    (&["cd"], "Start with blinkcode -C ../other to work in another folder"),
    (
        &["memory", "memories"],
        "Say \"remember that ...\" to have it noted. AGENTS.md is for standing instructions",
    ),
    (&["init"], "Ask for it: write an AGENTS.md for this project"),
    (&["plugin", "plugins"], "Run blinkcode plugin in your shell to install, update and remove plugins"),
    (
        &["reload-plugins", "reload-skills"],
        "/new starts a session with all skills and plugins as they are now",
    ),
    (&["export"], "/copy copies the last answer, ctrl+o any other part of the conversation"),
    (&["archive", "delete"], "Run blinkcode purge in your shell to delete what is saved about a project"),
    (&["feedback", "bug", "share"], "Run blinkcode report in your shell. It shows what would be sent first"),
    (&["update", "restart"], "Run blinkcode update in your shell, then blinkcode --continue"),
    (&["import"], "Run blinkcode import in your shell to bring over your settings"),
    (&["btw", "side"], "While it works, enter adds to the work, and tab sends your question afterwards"),
    (&["background", "bg"], "ctrl+b leaves what runs to itself"),
    (&["stop", "clean"], "esc stops the work. alt+x twice stops all agents"),
    (&["ultraplan"], "shift+tab goes to plan mode"),
    (&["code-review", "ultrareview"], "/review is for that"),
    (&["fast"], "/effort low answers sooner, and /model has quicker models"),
    (&["autocompact"], "A full conversation is summarised by itself. /compact does it now"),
    (&["output-style"], "outputStyle in your settings picks a style"),
    (&["mention"], "@ and a few letters name a file or folder"),
    (&["terminal-setup"], "shift+enter, ctrl+j, or \\ and enter begin a new line"),
    (
        &["tui", "raw", "scroll-speed"],
        "Start with blinkcode --inline to keep to your terminal's own scrollback",
    ),
    (&["setup-bedrock", "setup-vertex"], "Run blinkcode login in your shell to use a key of your own"),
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
            "debug",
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
        "There is no command for that. Say in your own words what you want",
    ),
    (
        &[
            "access",
            "advisor",
            "android",
            "app",
            "approve",
            "apps",
            "artifacts",
            "buddy",
            "chrome",
            "daemon",
            "daybreak",
            "design-login",
            "desktop",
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
        "Blink Code has nothing like this",
    ),
];

/// What to use in place of a command that is none here. `None` when nobody would expect one of this name.
pub fn elsewhere(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    ELSEWHERE.iter().find(|(names, _)| names.contains(&&*name) && find(&name).is_none()).map(|(_, why)| *why)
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
    ("folder", "The folder, short"),
    ("branch", "The Git branch"),
    ("model", "The model"),
    ("effort", "How long it thinks"),
    ("mode", "What it may do without asking"),
    ("context", "How full the conversation is"),
    ("left", "How much of it is left"),
    ("cost", "What this session has cost"),
    ("tokens", "Tokens read and written"),
    ("time", "How long it has worked"),
    ("turns", "How many turns there were"),
    ("session", "The id that `--resume` takes"),
];

/// What may follow, where that is known here. Models come from outside.
pub fn choices(name: &str) -> &'static [(&'static str, &'static str)] {
    match find(name).map(|builtin| builtin.name) {
        Some("theme") => theme::THEMES,
        Some("view") => &[
            ("normal", "Each call is a row, with changes and failures open"),
            ("verbose", "The whole output of every call, and what the model thought"),
            ("focus", "Only prompts and what came of them"),
        ],
        Some("statusline") => LINE_PARTS,
        Some("diff") => &[
            ("commit", "Since the last commit, with new files"),
            ("branch", "Since the branch began, with what isn't committed"),
            ("turn", "In the last turn that changed files. A number names another one"),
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
            ("accept-edits", "Edits the project, commands run sandboxed"),
            ("plan", "Changes nothing, and ends with a plan"),
            ("auto", "Works in the sandbox, asks to leave it"),
            ("dont-ask", "Commands run sandboxed, edits need a rule"),
            // Shown only to who started with it. For anybody else the engine refuses it.
            ("bypass", "Doesn't ask, even to leave the sandbox"),
        ],
        _ => &[],
    }
}

/// The same about a mode where commands have no sandbox around them: then most of them ask as well.
pub fn without_sandbox(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "default" => "Asks before edits and commands",
        "accept-edits" | "auto" => "Edits the project, asks before commands",
        "plan" => "Only reads, and ends with a plan",
        "dont-ask" => "Only what your rules allow",
        "bypass" => "Doesn't ask, and there is no sandbox",
        _ => return None,
    })
}

/// What a person can want of the session as a whole. The program around the screen does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionWish {
    /// Go on with another one: its id, the beginning of its id, its name, or its file.
    Open(String),
    /// Go on in a copy.
    Fork,
    Rename(String),
}

/// What came of a [`SessionWish`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionReply {
    /// Leave this session for that one.
    Go(String),
    Said(String),
}

/// What a command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Help,
    Skills,
    Status,
    Changelog,
    Usage,
    Login,
    Logout,
    Trust,
    Hooks,
    Secrets,
    /// The page of settings, or change this one: `key=value`.
    Config(String),
    Theme(String),
    Changes(Since),
    /// Look at this server.
    Server(String),
    /// Show this part in the line under the prompt, or take it away; or have a line like this written.
    Line(String),
    /// The next key is for this action.
    Keys(&'static str),
    /// Leave this session for a new one.
    New,
    /// Something about this session that is done outside of it.
    Session(SessionWish),
    Copy,
    /// Look for these words in the conversation.
    Search(String),
    Exit,
    Redo,
    Plan,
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

/// Read `/name rest`.
pub fn read(line: &str) -> Asked {
    let line = line.trim().trim_start_matches('/');
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let Some(builtin) = find(name) else {
        return elsewhere(name).map_or(Asked::Unknown, Asked::Elsewhere);
    };
    match builtin.name {
        "help" => Asked::Help,
        "skills" => Asked::Skills,
        "usage" => Asked::Usage,
        "login" => Asked::Login,
        "logout" => Asked::Logout,
        "plan" => Asked::Plan,
        "status" => Asked::Status,
        "changelog" => Asked::Changelog,
        "copy" => Asked::Copy,
        "search" => Asked::Search(rest.to_owned()),
        "exit" => Asked::Exit,
        "redo" => Asked::Redo,
        "statusline" => Asked::Line(rest.to_owned()),
        "agents" if !matches!(name, "agents" | "subagents") => Asked::Agents,
        "agents" => Asked::Kinds,
        "steps" => Asked::Steps,
        // Its other names are the views themselves.
        "view" => {
            View::named(if rest.is_empty() { name } else { rest }).map_or_else(|| wrong(builtin), Asked::View)
        }
        "trust" => Asked::Trust,
        "hooks" => Asked::Hooks,
        "secrets" => Asked::Secrets,
        "config" => Asked::Config(rest.to_owned()),
        "context" => Asked::Engine(Command::Context),
        "mcp" => Asked::Server(rest.to_owned()),
        "keys" => match shortcuts::ACTIONS.iter().find(|(name, ..)| *name == rest) {
            Some((name, ..)) => Asked::Keys(name),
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
        "resume" if rest.is_empty() => Asked::Wrong("Which session? /resume and a space lists them".into()),
        "resume" => Asked::Session(SessionWish::Open(rest.to_owned())),
        "undo" => Asked::Engine(Command::PlanRewind { to_event: None }),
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
        "mode" => mode_called(rest).map_or_else(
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
        for name in DOCUMENTED.split_whitespace() {
            assert_ne!(read(&format!("/{name}")), Asked::Unknown, "/{name}");
        }
        for (names, why) in ELSEWHERE {
            // It has to fit on one row beside the name, and names no command that isn't there.
            assert!(why.chars().count() <= 105, "{why}");
            for word in why.split_whitespace().filter_map(|word| word.strip_prefix('/')) {
                let word = word.trim_end_matches([',', '.', ':']);
                assert!(word.is_empty() || find(word).is_some(), "/{word} in: {why}");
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
