//! `blinkcode review`: a fresh agent looks at a change and says what is wrong with it. It changes
//! nothing and posts nothing.

use clap::Args;

use crate::{
    exit::Exit,
    headless::{self, args::RunArgs},
};

#[derive(Args)]
pub struct Arguments {
    /// What this branch has that another one hasn't
    #[arg(long, value_name = "BRANCH", conflicts_with_all = ["commit", "pr"])]
    base: Option<String>,

    /// One commit
    #[arg(long, value_name = "COMMIT", conflicts_with = "pr")]
    commit: Option<String>,

    /// A pull request, by its number or address. Needs the program gh
    #[arg(long, value_name = "NUMBER")]
    pr: Option<String>,

    #[command(flatten)]
    run: RunArgs,
}

/// Without an option it is what isn't committed yet. The prompt is for the reviewer.
pub fn run(Arguments { base, commit, pr, mut run }: Arguments) -> Exit {
    let options = [("--base", base), ("--commit", commit), ("--pr", pr)];
    let target = options.into_iter().find_map(|(option, value)| Some(format!("{option} {} ", value?)));
    let words = run.prompt.take().unwrap_or_default();
    run.prompt = Some(format!("/review {}{words}", target.unwrap_or_default()).trim_end().to_owned());
    headless::review(run)
}
