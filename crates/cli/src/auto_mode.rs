//! `blinkcode auto-mode defaults`: the rules by which the judge of `auto` decides, word for word.

use blinkcode_judge::{RUNS, Rule, STOPS, YES};
use serde_json::{Map, json};

use crate::{exit::Exit, out};

#[derive(clap::Args)]
pub struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Print the rules that come with the program; add your own under `autoMode` in the settings
    Defaults {
        /// For scripts: one JSON object
        #[arg(long)]
        json: bool,
    },
}

pub fn run(arguments: &Arguments) -> Exit {
    let Command::Defaults { json } = arguments.command;
    if json {
        let by_name = |rules: &[Rule]| -> Map<String, _> {
            rules.iter().map(|rule| (rule.name.to_owned(), rule.text.into())).collect()
        };
        out::line(&json!({"stops": by_name(STOPS), "runs": by_name(RUNS), "yes": YES}).to_string());
        return Exit::Done;
    }
    let list = |title: &str, rules: &[Rule]| {
        out::line(title);
        rules.iter().for_each(|rule| out::line(&format!("  {}: {}", rule.name, rule.text)));
        out::line("");
    };
    list("Stops, unless you named exactly this:", STOPS);
    list("Runs, when it serves what you asked for:", RUNS);
    out::line("What counts as your yes:");
    out::line(&format!("  {YES}"));
    Exit::Done
}
