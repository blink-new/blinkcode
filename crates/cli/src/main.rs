//! The program `blinkcode`. This file reads the command line and hands over: each command lives
//! in a file or folder of its own, and starts what it needs itself.

mod exit;
mod headless;
mod interactive;
mod out;
mod session;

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
    #[command(subcommand)]
    command: Option<Command>,
}

/// One line for each command. Its arguments are defined in its own file.
#[derive(Subcommand)]
enum Command {}

/// `--version` and `--help` end inside `parse`: before a runtime, a file or a socket is opened.
fn main() -> Exit {
    let arguments = Arguments::parse();
    match arguments.command {
        None if arguments.run.print => headless::main(arguments.run),
        None => interactive::run(),
        Some(command) => match command {},
    }
}
