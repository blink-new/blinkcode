//! Commands with `-p`. What can answer in words does, skills and work for the agent go to it, and of everything else
//! one sentence says what to do in its place. Then nothing is sent to a model.

use std::path::{Component, Path};

use blinkcode_config::{Config, Extensions, Skill, State};
use blinkcode_mcp::ServerStatus;
use blinkcode_permissions::has_a_say;
use blinkcode_protocol::Command;
use blinkcode_tui::{Asked, BUILTINS, CustomCommand, INIT, REVIEW, SessionReply, SessionWish, read_command};

use super::{args::RunArgs, own_command};
use crate::{
    interactive::{hooks, news, rules_page, settings, status},
    servers::{Servers, show},
    session::PATIENCE,
    sessions,
};

/// What becomes of the words of a task.
#[derive(Debug, PartialEq)]
pub enum Does {
    /// They are for the model, as they are.
    Prompt,
    /// The same, and it plans first.
    Plan(String),
    /// The engine does it, or has the answer.
    Engine(Command),
    /// Made here from what the session has at hand.
    Says(Page),
    /// Why it isn't done, and what to do in its place.
    Not(String),
}

#[derive(Debug, PartialEq)]
pub enum Page {
    Help,
    Skills,
    Status,
    Hooks,
    Rules,
    Agents,
    Changelog,
    /// All of them, or the one with this name.
    Servers(String),
    /// Nothing, a key, or `key=value`.
    Config(String),
    Session(SessionWish),
}

/// Commands of ours that need somebody at a screen, each with what to do without one. `None` when it works here.
fn needs_a_screen(name: &str) -> Option<String> {
    let of_the_screen = || format!("/{name} is about the screen, and a run with -p has none.");
    Some(match name {
        "undo" | "redo" | "rewind" => {
            format!(
                "/{name} changes files back, and asks first. Run `blinkcode --continue` and type it there."
            )
        }
        "trust" => "/trust asks you about this project. Run `blinkcode` in this folder to answer.".into(),
        "login" | "logout" => format!("Run `blinkcode {name}` in your shell."),
        "doctor" => "Run `blinkcode doctor` in your shell. It checks more than a session can.".into(),
        // The words can be from somebody else, and the option can't.
        "mode" => "Add --permission-mode to your command line in place of /mode.".into(),
        "debug" => "Add --debug to your command line.".into(),
        "diff" => "/diff needs the screen. `git diff` shows what changed.".into(),
        "search" => "Run `blinkcode sessions list` with the words behind it in your shell.".into(),
        "tasks" => "A new run has nothing in the background. `blinkcode agents` shows what is open.".into(),
        "new" => "Every run with -p is a new session, unless you add --continue or --resume.".into(),
        "fork" => "Add --fork-session to --continue or --resume in place of /fork.".into(),
        "resume" => "Add --resume and the name of the session to your prompt in place of /resume.".into(),
        "exit" => "A run with -p ends by itself.".into(),
        "steps" | "view" | "theme" | "statusline" | "keys" | "copy" => of_the_screen(),
        _ => return None,
    })
}

/// The name behind the slash, when these words begin with one.
fn name_in(task: &str) -> Option<&str> {
    task.trim_start().strip_prefix('/')?.split_whitespace().next()
}

/// Whoever asks for it isn't signed in yet, so there is no session that could say it.
pub fn refused_at_once(task: &str) -> Option<String> {
    name_in(task).filter(|name| matches!(*name, "login" | "logout")).and_then(needs_a_screen)
}

/// Those that the engine has always answered here. A skill with any other name of ours goes first: somebody's script may
/// run it.
const OURS_FIRST: [&str; 8] = ["compact", "context", "usage", "cost", "btw", "goal", "loop", "schedule"];

/// What the words of the command line do. `task` has what came through a pipe as well, and only what is for the agent
/// takes that along.
pub fn read(task: &str, here: &Here<'_>, args: &RunArgs) -> Does {
    let Some(typed) = args.prompt.as_deref().filter(|words| *words != "-") else {
        // Somebody else may have written it. So it does no more than it always did.
        return own_command(task).map_or(Does::Prompt, Does::Engine);
    };
    match read_typed(typed, here, args) {
        Does::Plan(_)
        | Does::Engine(
            Command::Beside { .. }
            | Command::Goal { .. }
            | Command::Loop { .. }
            | Command::Schedule { .. }
            | Command::Compact { .. },
        ) => read_typed(task, here, args),
        does => does,
    }
}

fn read_typed(task: &str, here: &Here<'_>, args: &RunArgs) -> Does {
    let Some(name) = name_in(task) else { return Does::Prompt };
    if !OURS_FIRST.contains(&name) && (name == INIT || name == REVIEW || here.found.skill(name).is_some()) {
        return Does::Prompt;
    }
    let is_it =
        |skill: &&Skill| skill.entry.name.eq_ignore_ascii_case(name) && skill.entry.state == State::Held;
    if here.found.skills().iter().any(|skill| is_it(&skill)) {
        return Does::Not(format!(
            "/{name} is off until you trust this project. Run `blinkcode` here to decide."
        ));
    }
    let builtin = BUILTINS.iter().find(|builtin| builtin.name == name || builtin.also.contains(&name));
    if let Some(why) = builtin.and_then(|builtin| needs_a_screen(builtin.name)) {
        return Does::Not(why);
    }
    let goes_on = args.continue_last || args.resume.is_some();
    match read_command(task) {
        Asked::Unknown => unknown(name, here.skills),
        Asked::Elsewhere(why) => {
            // On the screen a key stands a little apart from the words before it.
            Does::Not(format!("There is no command /{name} here. {}.", why.replace("    ", ", ")))
        }
        Asked::Mention(_) => Does::Not("Name the file in your prompt with @, such as @README.md.".into()),
        Asked::Import => Does::Not("Run `blinkcode import` in your shell.".into()),
        Asked::Wrong(_) if builtin.is_some_and(|builtin| builtin.name == "model") => {
            Does::Not("Which model? `blinkcode models` lists them.".into())
        }
        Asked::Wrong(why) => Does::Not(format!("{}.", why.trim_end_matches(['.', '?']))),
        Asked::Engine(Command::SetModel { .. }) if !goes_on => for_one_session(name, "--model"),
        Asked::Engine(Command::SetEffort { .. }) if !goes_on => for_one_session(name, "--effort"),
        // `/permissions plan` is another way to say `/mode plan`.
        Asked::Engine(Command::SetPermissionMode { .. }) => {
            Does::Not(format!("Add --permission-mode to your command line in place of /{name}."))
        }
        Asked::Engine(command) => Does::Engine(command),
        Asked::Usage => Does::Engine(Command::Usage),
        Asked::Goal => Does::Engine(Command::Goal { words: String::new() }),
        Asked::Planned { .. } => Does::Engine(Command::Schedule { words: String::new() }),
        Asked::Beside(question) if question.is_empty() => {
            Does::Not("Ask something, such as: /btw why is this file here?".into())
        }
        Asked::Beside(question) => Does::Engine(Command::Beside { question }),
        Asked::Plan(what) if what.is_empty() => {
            Does::Not("Say what to plan, such as: /plan move the prices into one file".into())
        }
        Asked::Plan(what) => Does::Plan(what),
        Asked::Help => Does::Says(Page::Help),
        Asked::Skills => Does::Says(Page::Skills),
        Asked::Status => Does::Says(Page::Status),
        Asked::Hooks => Does::Says(Page::Hooks),
        Asked::Rules => Does::Says(Page::Rules),
        Asked::Kinds => Does::Says(Page::Agents),
        Asked::Changelog => Does::Says(Page::Changelog),
        Asked::Server(name) => Does::Says(Page::Servers(name)),
        Asked::Config(words) => Does::Says(Page::Config(words)),
        Asked::Session(wish) => Does::Says(Page::Session(wish)),
        // Each of them has its sentence above.
        Asked::Doctor
        | Asked::Login
        | Asked::Logout
        | Asked::Trust
        | Asked::Theme(_)
        | Asked::Changes(_)
        | Asked::Line(_)
        | Asked::Keys(_)
        | Asked::ResetKeys
        | Asked::New
        | Asked::Copy(_)
        | Asked::Search(_)
        | Asked::Exit
        | Asked::Redo
        | Asked::Rewind
        | Asked::Debug
        | Asked::Agents
        | Asked::Steps
        | Asked::View(_) => Does::Not(format!("/{name} needs the screen.")),
    }
}

/// A path, a comment of some language or the like is no command that somebody has mistyped.
fn unknown(name: &str, skills: &[CustomCommand]) -> Does {
    let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_' | ':');
    if !name.chars().all(is_name) || !name.starts_with(char::is_alphabetic) {
        return Does::Prompt;
    }
    let others = skills.iter().map(|skill| skill.name.as_str());
    let meant = blinkcode_tui::nearest_command(name, others);
    let meant = meant.map(|name| format!(" Did you mean {name}?")).unwrap_or_default();
    Does::Not(format!("Unknown command /{name}.{meant} To send it as a message, begin with another word."))
}

fn for_one_session(name: &str, option: &str) -> Does {
    Does::Not(format!(
        "/{name} changes a session that goes on. Add --continue, or use {option} for a new one."
    ))
}

/// What a page is made from.
pub struct Here<'a> {
    pub about: status::About,
    pub config: &'a Config,
    pub skills: &'a [CustomCommand],
    pub found: &'a Extensions,
    pub servers: Option<&'a Servers>,
}

/// The page in words, or why there is none.
pub async fn words(page: Page, here: &Here<'_>) -> Result<String, String> {
    let lines = match page {
        Page::Help => help(),
        Page::Skills => {
            here.skills.iter().map(|skill| line(&skill.name, &skill.argument, &skill.description)).collect()
        }
        Page::Status => status_rows(here),
        Page::Hooks => {
            let rows = hooks::rows(here.config, here.about.is_bare);
            or(rows.iter().map(|row| row.in_words()).collect(), "No hooks are set up.")
        }
        Page::Rules => {
            let rows = here.about.rules.as_ref().map(|rules| rules_page::rows(here.config, rules));
            or(rows.unwrap_or_default().iter().map(|row| row.in_words()).collect(), "No rules yet.")
        }
        Page::Agents => {
            here.about.kinds.iter().flatten().map(|(name, about)| format!("{name}: {about}")).collect()
        }
        Page::Changelog => vec![news::all()],
        Page::Servers(name) => servers(here.servers, &name).await?,
        Page::Config(words) if words.is_empty() => {
            let kept = settings::kept(here.config);
            let now = kept.switches.iter().map(|switch| format!("{}: {}", switch.key, switch.value));
            let how = format!("All others are in {}.", kept.file);
            now.chain([how]).collect()
        }
        Page::Config(words) => {
            if let Some((key, _)) = words.split_once('=') {
                may_be_set(key.trim())?;
            }
            vec![settings::configure(here.config, &words)?.said]
        }
        Page::Session(wish) => {
            let id = here.about.start["session_id"].as_str();
            let folder = &here.config.project().cwd;
            if let SessionWish::Export(file) = &wish {
                may_be_saved(file, folder)?;
            }
            match sessions::fulfil(&wish, id, folder)? {
                SessionReply::Named(name) => vec![format!("It is called “{name}” now.")],
                SessionReply::Said(words) => vec![format!("{words}.")],
                SessionReply::Go(id) => vec![id],
            }
        }
    };
    Ok(here.about.masker.mask(&lines.join("\n")).into_owned())
}

/// The words of a run can come from somebody else, such as the title of an issue. They change how things look, and never
/// what is allowed or what later sessions cost.
fn may_be_set(key: &str) -> Result<(), String> {
    let option = match key {
        _ if key.starts_with("screen.") => return Ok(()),
        "model" => "Use --model for this run, or /config at the screen.",
        "effort" => "Use --effort for this run, or /config at the screen.",
        _ => "Use /config at the screen.",
    };
    Err(format!("A run with -p doesn't change {key}, which counts for every later session. {option}"))
}

/// For the same reason a session is saved only as a new file below the folder of the run. Whether the file is there
/// already is found out when it is made.
fn may_be_saved(file: &str, folder: &Path) -> Result<(), String> {
    let path = folder.join(file);
    let inside = path.strip_prefix(folder).ok().filter(|inside| {
        inside.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    });
    let is_link = |path: &Path| path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink());
    let goes_through_a_link = |inside: &Path| {
        inside.ancestors().filter(|part| !part.as_os_str().is_empty()).any(|part| is_link(&folder.join(part)))
    };
    let why = match inside {
        None => "only in its own folder",
        Some(inside) if goes_through_a_link(inside) => "never through a link",
        Some(inside) if has_a_say(inside) => {
            "never as a file that decides what runs or what an agent is told"
        }
        Some(_) => return Ok(()),
    };
    Err(format!(
        "A run with -p saves a session {why}. Use `blinkcode sessions export` in your shell for {file}."
    ))
}

fn or(lines: Vec<String>, none: &str) -> Vec<String> {
    if lines.is_empty() { vec![none.to_owned()] } else { lines }
}

fn line(name: &str, argument: &str, description: &str) -> String {
    let argument = if argument.is_empty() { String::new() } else { format!(" {argument}") };
    format!("/{name}{argument}: {description}")
}

/// Only what works here. The keys of the screen are of no use to anybody who reads this.
fn help() -> Vec<String> {
    let here = BUILTINS.iter().filter(|builtin| needs_a_screen(builtin.name).is_none());
    let mut lines = vec!["These commands work with -p, and so do your skills:".to_owned()];
    lines.extend(here.map(|builtin| line(builtin.name, builtin.argument, builtin.description)));
    lines.push("`blinkcode --help` shows the options.".to_owned());
    lines
}

fn status_rows(here: &Here<'_>) -> Vec<String> {
    let start = |name: &str, key: &str| {
        (name.to_owned(), here.about.start[key].as_str().unwrap_or_default().to_owned())
    };
    let own =
        [start("Model", "model"), start("Thinking", "effort"), start("Folder", "cwd"), start("Mode", "mode")];
    let rows = own.into_iter().chain(status::rows(&here.about, here.config, None));
    // What is wrong is said beside the answer of every run.
    let is_shown =
        |(name, value): &(String, String)| !value.is_empty() && !matches!(&**name, "Note" | "Problem");
    rows.filter(is_shown).map(|(name, value)| format!("{name}: {value}")).collect()
}

async fn servers(servers: Option<&Servers>, name: &str) -> Result<Vec<String>, String> {
    let none = "There are no MCP servers. `blinkcode mcp add --help` says how to add one.";
    let mut shown: Vec<String> = Vec::new();
    if let Some(servers) = servers {
        // They have only begun to start.
        servers.mcp.settled(PATIENCE).await;
        let is_wanted = |server: &&ServerStatus| name.is_empty() || server.name == name;
        shown = servers.list().iter().filter(is_wanted).map(show::in_a_line).collect();
    }
    if shown.is_empty() && !name.is_empty() {
        return Err(format!("There is no MCP server {name} here."));
    }
    Ok(or(shown, none))
}
