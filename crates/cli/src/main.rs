//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod account;
mod auth;
mod completion;
mod debug_log;
mod doctor;
mod exit;
mod headless;
mod interactive;
mod login;
mod logout;
mod mistakes;
mod models;
mod out;
mod plugin;
mod provider_key;
mod purge;
mod report;
mod review;
mod secret_field;
mod servers;
mod session;
mod typos;
mod uninstall;
mod update;
mod usage;
mod worktree;

use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};
use exit::Exit;
use headless::args::RunArgs;

/// The first releases are an early preview, and say so.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (early preview)");

/// An open-source coding agent for your terminal.
#[derive(Parser)]
#[command(
    name = "blinkcode",
    version = VERSION,
    disable_help_subcommand = true,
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
    /// Sign in with your browser, or with a key
    Login(login::Arguments),
    /// Forget a sign-in on this computer
    Logout(logout::Arguments),
    /// Show, list and switch sign-ins
    Auth(auth::Arguments),
    /// Show your plan, balance and limits, and what was spent
    Usage(usage::Arguments),
    /// Check the installation, settings, network and sign-in; it changes nothing
    Doctor(doctor::Arguments),
    /// List the models you can use, each with its window and price
    Models(models::Arguments),
    /// Add, list and sign in to MCP servers, which give the agent more tools
    Mcp(servers::command::Arguments),
    /// Let a fresh agent look at a change: what isn't committed, a branch, a commit or a pull request
    Review(Box<review::Arguments>),
    /// Print a script with which your shell completes our commands and options
    Completion(completion::Arguments),
    /// Install, switch, update and remove plugins, and add places to get them from
    #[command(alias = "plugins")]
    Plugin(plugin::Arguments),
    /// Look for a new version, install it, or go back to the one before
    #[command(alias = "upgrade")]
    Update(update::Arguments),
    /// Delete what is saved about one project: sessions, undo, notes and earlier prompts
    Purge(purge::Arguments),
    /// Report a problem: see all that would be sent, save it, or open the page with it
    Report(report::Arguments),
    /// Remove Blink Code; your sessions and settings stay unless you say so
    Uninstall(uninstall::Arguments),
    /// List the worktrees made with --worktree, or delete one
    Worktree(worktree::command::Arguments),
}

/// `--version` and `--help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
    mistakes::write_them_down();
    let given: Vec<_> = std::env::args_os().skip(1).collect();
    let is_plain = given.first().is_some_and(|first| !first.to_string_lossy().starts_with('-'));
    if is_plain
        && let command = Arguments::command()
        && let Some((typed, meant)) = typos::meant(
            &given,
            command.get_subcommands().flat_map(clap::Command::get_name_and_visible_aliases),
        )
    {
        out::error(&format!(
            "There is no command {typed}. Did you mean `blinkcode {meant}`? To send the word to the agent, write \
             `blinkcode -- {typed}`."
        ));
        return Exit::Usage;
    }
    let arguments = Arguments::parse();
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
    match arguments.command {
        None => work(arguments.run, &arguments.screen, arguments.worktree.as_deref()),
        Some(Command::Login(arguments)) => login::run(arguments),
        Some(Command::Logout(arguments)) => logout::run(arguments),
        Some(Command::Auth(arguments)) => auth::run(arguments),
        Some(Command::Usage(arguments)) => usage::run(&arguments),
        Some(Command::Doctor(arguments)) => doctor::run(&arguments),
        Some(Command::Models(own)) => models::run(&own, &arguments.run),
        Some(Command::Mcp(arguments)) => servers::command::run(arguments),
        Some(Command::Review(arguments)) => review::run(*arguments),
        Some(Command::Completion(arguments)) => completion::run(&arguments, Arguments::command()),
        Some(Command::Plugin(arguments)) => plugin::run(arguments),
        Some(Command::Update(arguments)) => update::run(arguments),
        Some(Command::Purge(arguments)) => purge::run(&arguments),
        Some(Command::Report(arguments)) => report::run(&arguments),
        Some(Command::Uninstall(arguments)) => uninstall::run(arguments),
        Some(Command::Worktree(arguments)) => worktree::command::run(arguments),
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
