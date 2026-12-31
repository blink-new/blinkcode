//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod account;
mod app_server;
mod auth;
mod company_rules;
mod completion;
mod dare;
mod debug_log;
mod doctor;
mod exit;
mod first;
mod headless;
mod host;
mod import;
mod interactive;
mod login;
mod logout;
mod models;
mod out;
mod plan_credits;
mod plugin;
mod presence;
mod provider_key;
mod purge;
mod report;
mod review;
mod secret_field;
mod servers;
mod session;
mod streams;
mod typos;
mod uninstall;
mod update;
mod usage;
mod whose_key;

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
    args_conflicts_with_subcommands = true,
    after_help = headless::args::EXIT_CODES
)]
struct Arguments {
    #[command(flatten)]
    run: RunArgs,
    #[command(flatten)]
    screen: interactive::ScreenArgs,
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
    /// Drive sessions from another program, with JSON messages over stdin and stdout
    AppServer,
    /// Let a fresh agent look at a change: what isn't committed, a branch, a commit or a pull request
    Review(Box<review::Arguments>),
    /// Print a script with which your shell completes our commands and options
    Completion(completion::Arguments),
    /// Destroy a copy of your project, and see undo bring it back
    Dare(dare::Arguments),
    /// Install, switch, update and remove plugins, and add places to get them from
    #[command(alias = "plugins")]
    Plugin(plugin::Arguments),
    /// Bring over the settings of OpenCode and Codex; it shows them first
    Import(import::Arguments),
    /// Look for a new version, install it, or go back to the one before
    #[command(alias = "upgrade")]
    Update(update::Arguments),
    /// Delete what is saved about one project: sessions, undo, notes and earlier prompts
    Purge(purge::Arguments),
    /// Report a problem: see all that would be sent, save it, or open the page with it
    Report(report::Arguments),
    /// Remove Blink Code; your sessions and settings stay unless you say so
    Uninstall(uninstall::Arguments),
    /// The same as --version
    #[command(hide = true)]
    Version,
}

/// `--version`, `--help` and `help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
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
            "There is no command {typed}. Did you mean `blinkcode {meant}`? To send the word to the agent, write \
             `blinkcode -- {typed}`."
        ));
        return Exit::Usage;
    }
    let mut arguments = Arguments::parse();
    if matches!(arguments.command, Some(Command::Version)) {
        out::line(&format!("blinkcode {VERSION}"));
        return Exit::Done;
    }
    // SAFETY: nothing has started a thread yet.
    match unsafe { session::take_from_environment(&arguments.run.secret_env) } {
        Ok(secrets) => arguments.run.secrets = secrets,
        Err(problem) => {
            out::error(&problem);
            return Exit::Usage;
        }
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
    match arguments.command {
        None if arguments.run.print => headless::main(arguments.run),
        None => interactive::run(arguments.run, &arguments.screen),
        Some(Command::Login(arguments)) => login::run(arguments),
        Some(Command::Logout(arguments)) => logout::run(arguments),
        Some(Command::Auth(arguments)) => auth::run(arguments),
        Some(Command::Usage(arguments)) => usage::run(&arguments),
        Some(Command::Doctor(arguments)) => doctor::run(&arguments),
        Some(Command::Models(own)) => models::run(&own, &arguments.run),
        Some(Command::Mcp(arguments)) => servers::command::run(arguments),
        Some(Command::AppServer) => app_server::run(),
        Some(Command::Review(arguments)) => review::run(*arguments),
        Some(Command::Completion(arguments)) => completion::run(&arguments, Arguments::command()),
        Some(Command::Dare(arguments)) => dare::run(&arguments),
        Some(Command::Plugin(arguments)) => plugin::run(arguments),
        Some(Command::Import(arguments)) => import::run(arguments),
        Some(Command::Update(arguments)) => update::run(arguments),
        Some(Command::Purge(arguments)) => purge::run(&arguments),
        Some(Command::Report(arguments)) => report::run(&arguments),
        Some(Command::Uninstall(arguments)) => uninstall::run(arguments),
        // It has answered above, before anything was read.
        Some(Command::Version) => Exit::Done,
    }
}
