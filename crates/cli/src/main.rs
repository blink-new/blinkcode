//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod account;
mod auth;
mod debug_log;
mod exit;
mod headless;
mod interactive;
mod login;
mod logout;
mod out;
mod provider_key;
mod secret_field;
mod servers;
mod session;
mod uninstall;
mod update;

use clap::{Parser, Subcommand};
use exit::Exit;
use headless::args::RunArgs;

/// An open-source coding agent for your terminal.
#[derive(Parser)]
#[command(
    name = "blinkcode",
    version,
    disable_help_subcommand = true,
    args_conflicts_with_subcommands = true,
    after_help = headless::args::EXIT_CODES
)]
struct Arguments {
    #[command(flatten)]
    run: RunArgs,
    #[command(flatten)]
    screen: interactive::ScreenArgs,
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
    /// Add, list and sign in to MCP servers, which give the agent more tools
    Mcp(servers::command::Arguments),
    /// Look for a new version, install it, or go back to the one before
    #[command(alias = "upgrade")]
    Update(update::Arguments),
    /// Remove Blink Code; your sessions and settings stay unless you say so
    Uninstall(uninstall::Arguments),
}

/// `--version` and `--help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
    let arguments = Arguments::parse();
    if arguments.run.debug.is_some() || arguments.run.debug_file.is_some() {
        let wanted = arguments.run.debug.clone().unwrap_or_default();
        match debug_log::start(wanted, arguments.run.debug_file.as_deref()) {
            Ok(file) => out::note(&format!("What happens is written to {}", file.display())),
            Err(problem) => {
                out::error(&format!("--debug: {problem}"));
                return Exit::Usage;
            }
        }
    }
    match arguments.command {
        None if arguments.run.print => headless::main(arguments.run),
        None => interactive::run(arguments.run, &arguments.screen),
        Some(Command::Login(arguments)) => login::run(arguments),
        Some(Command::Logout(arguments)) => logout::run(arguments),
        Some(Command::Auth(arguments)) => auth::run(arguments),
        Some(Command::Mcp(arguments)) => servers::command::run(arguments),
        Some(Command::Update(arguments)) => update::run(arguments),
        Some(Command::Uninstall(arguments)) => uninstall::run(arguments),
    }
}
