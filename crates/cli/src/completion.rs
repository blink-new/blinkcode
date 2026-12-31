//! `blinkcode completion <shell>`: a script that lets a shell complete our commands and options.

use clap::Args;
use clap_complete::Shell;

use crate::exit::Exit;

#[derive(Args)]
pub struct Arguments {
    /// The shell the script is for
    shell: Shell,
}

pub fn run(arguments: &Arguments, mut command: clap::Command) -> Exit {
    let name = command.get_name().to_owned();
    // In one piece, because a reader such as `head` may go away in the middle.
    let mut script = Vec::new();
    clap_complete::generate(arguments.shell, &mut command, name, &mut script);
    match std::io::Write::write_all(&mut std::io::stdout(), &script) {
        Ok(()) => Exit::Done,
        Err(_) => Exit::ReaderGone,
    }
}
