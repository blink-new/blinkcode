//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod account;
mod acp;
mod agents;
mod app_server;
mod auth;
#[cfg(unix)]
mod background;
mod blink_key;
mod company_rules;
mod completion;
mod dare;
mod debug_log;
mod doctor;
mod exit;
mod first;
mod headless;
mod help;
mod host;
mod import;
mod interactive;
mod login;
mod logout;
mod mistakes;
mod models;
mod out;
mod plan_credits;
mod plugin;
mod presence;
mod provider_check;
mod provider_key;
mod purge;
mod report;
mod review;
mod secret_field;
mod servers;
mod session;
mod sessions;
mod streams;
mod swarm;
mod typos;
mod uninstall;
mod update;
mod usage;
mod whose_key;
mod without_blink;
mod worktree;

use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use exit::Exit;
use headless::args::RunArgs;
use interactive::Left;

/// The first releases are an early preview, and say so.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (early preview)");

/// An open-source coding agent for your terminal.
#[derive(Parser)]
#[command(
    name = "blinkcode",
    version = VERSION,
    args_conflicts_with_subcommands = true,
    after_help = headless::args::EXIT_CODES
)]
struct Arguments {
    #[command(flatten)]
    run: RunArgs,
    #[command(flatten)]
    screen: interactive::ScreenArgs,
    /// Work in a new Git worktree on a branch of its own, or go back into the one with this name.
    /// `#12` starts from a pull request
    #[arg(short = 'w', long, value_name = "NAME", num_args = 0..=1, default_missing_value = "")]
    worktree: Option<String>,
    /// Work on the task in the background, also when this terminal is closed. `--resume` with the
    /// id it prints looks in
    #[arg(long, visible_alias = "bg", conflicts_with_all = ["print", "output_format", "input_format", "attended",
        "output_schema", "output_last_message", "include_partial_messages", "include_hook_events",
        "replay_user_messages", "no_session_persistence", "verbose", "plain", "inline"])]
    background: bool,
    /// Work in this folder instead of the one you are in
    #[arg(short = 'C', long = "cd", value_name = "FOLDER", global = true)]
    folder: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

/// One line for each command. Its arguments are defined in its own file.
#[derive(Subcommand)]
enum Command {
    /// Sign in with a browser or API key
    Login(login::Arguments),
    /// Remove a saved sign-in from this computer
    Logout(logout::Arguments),
    /// View and switch saved sign-ins
    Auth(auth::Arguments),
    /// Show your plan, AI balance, limits and spending
    Usage(usage::Arguments),
    /// Check your installation, settings, network and sign-in without changing anything
    Doctor(doctor::Arguments),
    /// List available models, context windows and prices
    Models(models::Arguments),
    /// Manage MCP servers and their tools
    Mcp(servers::command::Arguments),
    /// Control sessions with JSON messages over stdin and stdout
    AppServer,
    /// Connect Zed and other editors that use the Agent Client Protocol
    Acp(acp::Arguments),
    /// Ask a new agent to review uncommitted changes, a branch, a commit or a pull request
    Review(Box<review::Arguments>),
    /// Generate a shell completion script
    Completion(completion::Arguments),
    /// Split a large job between several agents, and get one checked result
    Swarm(swarm::Arguments),
    /// Try undo by deleting and restoring a copy of your project
    Dare(dare::Arguments),
    /// Manage plugins and marketplaces
    #[command(alias = "plugins")]
    Plugin(plugin::Arguments),
    /// List, find, name, export, import, archive and delete sessions
    Sessions(sessions::Arguments),
    /// Show what is open in every window and script, and what it waits for
    Agents(agents::Arguments),
    /// Preview and import settings from OpenCode and Codex
    Import(import::Arguments),
    /// Check for updates, install a version or restore the previous one
    #[command(alias = "upgrade")]
    Update(update::Arguments),
    /// Delete a project's saved sessions, undo history, notes and prompts
    Purge(purge::Arguments),
    /// Preview a bug report, save it or open it in your browser
    Report(report::Arguments),
    /// Uninstall Blink Code and keep sessions and settings by default
    Uninstall(uninstall::Arguments),
    /// List the worktrees made with --worktree, or delete one
    Worktree(worktree::command::Arguments),
    /// Show the version
    #[command(hide = true)]
    Version,
    /// The process of a session in the background. We start it ourselves
    #[cfg(unix)]
    #[command(name = background::COMMAND, hide = true)]
    BackgroundSession,
}

/// `--version`, `--help` and `help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
    mistakes::end_cleanly();
    let given: Vec<_> = std::env::args_os().skip(1).collect();
    let is_plain = given.first().is_some_and(|first| !first.to_string_lossy().starts_with('-'));
    if is_plain
        && let command = Arguments::command()
        && let Some((typed, meant)) = typos::meant(
            &given,
            command
                .get_subcommands()
                .filter(|command| !command.is_hide_set())
                .flat_map(clap::Command::get_name_and_visible_aliases)
                .chain(["help"]),
        )
    {
        out::error(&format!(
            "Unknown command {typed}. Try `blinkcode {meant}` or send the word to the agent with \
             `blinkcode -- {typed}`."
        ));
        return Exit::Usage;
    }
    let words = servers::command::with_dashes(std::env::args_os().collect());
    let typed = words.get(1..).unwrap_or_default();
    let matches = help::with(Arguments::command(), typed).get_matches_from(&words);
    let mut arguments = Arguments::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    if matches!(arguments.command, Some(Command::Version)) {
        out::line(&format!("blinkcode {VERSION}"));
        return Exit::Done;
    }
    #[cfg(unix)]
    if matches!(arguments.command, Some(Command::BackgroundSession)) {
        return in_background();
    }
    arguments.screen.word_waits = typos::is_one_word(&given);
    if let Some(folder) = &arguments.folder
        && let Err(error) = std::env::set_current_dir(folder)
    {
        out::error(&format!("Blink Code can't work in {}: {error}", folder.display()));
        return Exit::Usage;
    }
    if let Err(problem) = debug_log::start_if_asked(&arguments.run) {
        out::error(&format!("--debug: {problem}"));
        return Exit::Usage;
    }
    if !matches!(arguments.command, Some(Command::Completion(_) | Command::Uninstall(_))) {
        company_rules::keep_fresh();
    }
    mistakes::break_for_a_test("start");
    match arguments.command {
        None if arguments.background => to_background(&arguments.run, given),
        None => work(arguments.run, &arguments.screen, arguments.worktree.as_deref()),
        Some(Command::Login(arguments)) => login::run(arguments),
        Some(Command::Logout(arguments)) => logout::run(arguments),
        Some(Command::Auth(arguments)) => auth::run(arguments),
        Some(Command::Usage(arguments)) => usage::run(&arguments),
        Some(Command::Doctor(arguments)) => doctor::run(&arguments),
        Some(Command::Models(own)) => models::run(&own, &arguments.run),
        Some(Command::Mcp(arguments)) => servers::command::run(arguments),
        Some(Command::AppServer) => app_server::run(),
        Some(Command::Acp(arguments)) => acp::run(&arguments),
        Some(Command::Review(arguments)) => review::run(*arguments),
        Some(Command::Completion(arguments)) => completion::run(&arguments, Arguments::command()),
        Some(Command::Swarm(arguments)) => swarm::run(arguments),
        Some(Command::Dare(arguments)) => dare::run(&arguments),
        Some(Command::Plugin(arguments)) => plugin::run(arguments),
        Some(Command::Sessions(arguments)) => sessions::run(arguments),
        Some(Command::Agents(arguments)) => agents::run(arguments),
        Some(Command::Import(arguments)) => import::run(arguments),
        Some(Command::Update(arguments)) => update::run(arguments),
        Some(Command::Purge(arguments)) => purge::run(&arguments),
        Some(Command::Report(arguments)) => report::run(&arguments),
        Some(Command::Uninstall(arguments)) => uninstall::run(arguments),
        Some(Command::Worktree(arguments)) => worktree::command::run(arguments),
        // It has answered above, before anything was read.
        Some(Command::Version) => Exit::Done,
        #[cfg(unix)]
        Some(Command::BackgroundSession) => Exit::Usage,
    }
}

#[cfg(unix)]
fn to_background(run: &RunArgs, given: Vec<std::ffi::OsString>) -> Exit {
    background::start(run, given)
}

#[cfg(not(unix))]
fn to_background(_: &RunArgs, _: Vec<std::ffi::OsString>) -> Exit {
    out::error("Sessions in the background don't work on Windows yet.");
    Exit::Usage
}

/// What [`to_background`] starts. Whoever did hears of a failure through the pipes.
#[cfg(unix)]
fn in_background() -> Exit {
    let (options, task, handed) = match background::orders() {
        Ok(orders) => orders,
        Err(failure) => {
            out::error(&failure.message);
            return failure.exit;
        }
    };
    // They were read once already, in the folder we are in now.
    let arguments = of_options(&options);
    let mut run = arguments.run;
    if let Err(problem) = debug_log::start_if_asked(&run) {
        out::error(&format!("--debug: {problem}"));
        return Exit::Usage;
    }
    if let Some(handed) = handed {
        handed.go_on(&mut run);
    }
    let ended = in_folder(&run, arguments.worktree.as_deref(), false, |run| {
        Left::Exit(background::keep(run, &task, options.clone()))
    });
    ended.unwrap_or(Exit::Failed)
}

/// Options that were read once already.
fn of_options(options: &[String]) -> Arguments {
    Arguments::parse_from(std::iter::once("blinkcode").chain(options.iter().map(String::as_str)))
}

/// A session with or without the screen.
fn work(run: RunArgs, screen: &interactive::ScreenArgs, worktree: Option<&str>) -> Exit {
    let has_screen = !run.print;
    let mut ended = in_folder(&run, worktree, has_screen, |run| {
        if has_screen { interactive::run(run, screen) } else { Left::Exit(headless::main(run)) }
    });
    // A session that ran in the background goes on in this window, with the options it was started with.
    while let Err(back) = ended {
        let arguments = of_options(&back.options);
        let mut run = arguments.run;
        back.handed.go_on(&mut run);
        let worktree = arguments.worktree.as_deref();
        ended = in_folder(&run, worktree, true, |run| interactive::run(run, screen));
    }
    ended.unwrap_or(Exit::Failed)
}

/// In the worktree, if one is wanted, and out of it again. A session that goes on in the background
/// leaves both to the next process, and comes back here when that one doesn't start. `Err` is a session of another
/// process that goes on in this window.
fn in_folder(
    given: &RunArgs,
    worktree: Option<&str>,
    has_screen: bool,
    mut work: impl FnMut(RunArgs) -> Left,
) -> Result<Exit, Box<session::HandedBack>> {
    let mut given = given.clone();
    loop {
        let mut run = given.clone();
        let entered = match worktree.map(|name| worktree::enter(&mut run, name)).transpose() {
            Ok(entered) => entered,
            Err(failure) => {
                out::error(&failure.message);
                return Ok(failure.exit);
            }
        };
        let held = entered.is_none().then(worktree::hold_here);
        let handed = match work(run) {
            Left::Exit(exit) => {
                if let Some(worktree) = entered {
                    worktree.leave(has_screen);
                }
                return Ok(exit);
            }
            Left::ToWindow(back) => {
                if let Some(worktree) = entered {
                    worktree.leave(false);
                }
                return Err(back);
            }
            Left::ToBackground(handed) => handed,
        };
        if let Some(worktree) = entered {
            worktree.let_go();
        }
        drop(held);
        match go_on_in_background(&handed) {
            Ok(()) => return Ok(Exit::Done),
            Err(failure) => {
                handed.go_on(&mut given);
                given.began = vec![format!(
                    "It couldn't go to the background, so it goes on here. {}",
                    failure.message
                )];
            }
        }
    }
}

#[cfg(unix)]
fn go_on_in_background(handed: &session::Handed) -> Result<(), session::Failure> {
    background::go_on(std::env::args_os().skip(1).collect(), handed.clone())
}

#[cfg(not(unix))]
fn go_on_in_background(_: &session::Handed) -> Result<(), session::Failure> {
    Err(session::Failure::usage("That doesn't work on Windows yet."))
}
