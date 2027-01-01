//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod account;
mod acp;
mod agents;
mod app_server;
mod auth;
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
}

/// `--version`, `--help` and `help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
    mistakes::end_cleanly();
    let words = typos::with_continue(std::env::args_os().collect());
    let given = words.get(1..).unwrap_or_default().to_vec();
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
        let last = if meant == "--resume" { ", `blinkcode --continue` for the last session," } else { "" };
        out::error(&format!(
            "Unknown command {typed}. Try `blinkcode {meant}`{last} or send the word to the agent with \
             `blinkcode -- {typed}`."
        ));
        return Exit::Usage;
    }
    let words = servers::command::with_dashes(words);
    let typed = words.get(1..).unwrap_or_default();
    let matches = help::with(Arguments::command(), typed).get_matches_from(&words);
    let mut arguments = Arguments::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    if matches!(arguments.command, Some(Command::Version)) {
        out::line(&format!("blinkcode {VERSION}"));
        return Exit::Done;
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
    }
}

/// A session with or without the screen.
fn work(mut run: RunArgs, screen: &interactive::ScreenArgs, worktree: Option<&str>) -> Exit {
    let has_screen = !run.print;
    let entered = match worktree.map(|name| worktree::enter(&mut run, name)).transpose() {
        Ok(entered) => entered,
        Err(failure) => {
            out::error(&failure.message);
            return failure.exit;
        }
    };
    let _held = entered.is_none().then(worktree::hold_here);
    let exit = if has_screen { interactive::run(run, screen) } else { headless::main(run) };
    if let Some(worktree) = entered {
        worktree.leave(has_screen);
    }
    exit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-0148: the guide and the README name no command of the shell and no option that isn't there.
    #[test]
    fn the_guide_names_what_there_is() {
        let program = Arguments::command();
        let mut count = 0;
        for page in [include_str!("../../../docs/settings.md"), include_str!("../../../README.md")] {
            for line in page.split('`').filter_map(|name| name.strip_prefix("blinkcode ")) {
                let words: Vec<&str> = line.split_whitespace().take_while(|word| *word != "--").collect();
                let mut command = &program;
                for word in &words {
                    if let Some(option) = word.strip_prefix("--") {
                        let has = |command: &clap::Command| {
                            command.get_arguments().any(|argument| argument.get_long() == Some(option))
                        };
                        assert!(has(command), "{word} in {line}");
                    } else if let Some(next) = command.find_subcommand(word) {
                        command = next;
                    }
                    count += 1;
                }
                let first = words.first().is_some_and(|word| word.starts_with('-'));
                assert!(first || !std::ptr::eq(command, &program), "{line}");
            }
        }
        assert!(count > 20, "only {count} words");
    }
}
