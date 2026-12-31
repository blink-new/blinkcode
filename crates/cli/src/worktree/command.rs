//! `blinkcode worktree`: which ones there are, and removing one.

use std::{env, fs, io, io::IsTerminal, path::Path};

use blinkcode_config::{Config, Options, Paths};
use clap::Subcommand;

use super::{
    ours::{Ours, Work, one_at_a_time},
    repository::{Known, Repository},
};
use crate::{exit::Exit, out};

#[derive(clap::Args)]
pub struct Arguments {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// List the worktrees Blink Code made of this project, and what is in them
    List,
    /// Delete one. Its commits stay on their branch
    Remove {
        name: String,
        /// Also delete files without a commit, without a question
        #[arg(long)]
        yes: bool,
    },
}

pub fn run(arguments: Arguments) -> Exit {
    let done = match arguments.action.unwrap_or(Action::List) {
        Action::List => list(),
        Action::Remove { name, yes } => remove(&name, yes),
    };
    match done {
        Ok(exit) => exit,
        Err(why) => {
            out::error(&why);
            Exit::Failed
        }
    }
}

fn repository() -> Result<Repository, String> {
    let cwd = env::current_dir().map_err(|error| format!("This folder can't be read: {error}"))?;
    let paths = Paths::from_env().map_err(|error| error.to_string())?;
    let config = Config::load(Options::new(paths, &cwd)).map_err(|error| error.to_string())?;
    let repository = Repository::find(&cwd, Known::of(&config))?;
    repository.ok_or_else(|| format!("{} is in no Git repository, so it has no worktrees.", cwd.display()))
}

fn list() -> Result<Exit, String> {
    let repository = repository()?;
    let all = Ours::all(&repository);
    if all.is_empty() {
        out::note("There are none. `blinkcode --worktree NAME` makes one.");
    }
    for ours in all {
        out::line(&format!("{}  {}", ours.name(), state(&ours, &repository)));
        out::line(&format!("  {}, branch {}", ours.root.display(), ours.note.branch));
    }
    Ok(Exit::Done)
}

fn state(ours: &Ours, repository: &Repository) -> String {
    if ours.is_gone() {
        return "its folder is gone".into();
    }
    let work = match ours.work(repository) {
        Ok(work) if work.is_none() => "no changes".into(),
        Ok(work) => work.in_words(),
        Err(why) => why,
    };
    let in_use = if ours.is_free() { "" } else { ", a session works in it" };
    format!("{work}{in_use}, {} MB", size(&ours.root).div_ceil(1_000_000))
}

/// The size of all files. Links count as themselves.
fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(about) if about.is_dir() => size(&entry.path()),
            Ok(about) => about.len(),
            Err(_) => 0,
        })
        .sum()
}

fn remove(name: &str, yes: bool) -> Result<Exit, String> {
    let repository = repository()?;
    let ours = Ours::all(&repository).into_iter().find(|ours| ours.name() == name);
    let ours = ours.ok_or_else(|| {
        format!("Blink Code made no worktree called {name} here. `blinkcode worktree list` shows them.")
    })?;
    let _turn = one_at_a_time(&repository)?;
    if !ours.is_free() {
        return Err(format!("A session works in {name}. End it first."));
    }
    if ours.is_locked() {
        return Err(format!("{name} is locked. `git worktree unlock {}` opens it.", ours.root.display()));
    }
    let work = if ours.is_gone() {
        Work { commits: ours.commits(&repository)?, ..Work::default() }
    } else {
        ours.work(&repository)?
    };
    if work.loose > 0 {
        return Err(format!(
            "{name} has {}, which would be lost. Give them one first: git -C {} switch -c NAME",
            Work { loose: work.loose, ..Work::default() }.in_words(),
            ours.root.display()
        ));
    }
    if !(yes || would_lose_nothing(&work)) {
        if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
            return Err(format!("{name} has {}. To delete that too, add --yes.", work.in_words()));
        }
        if !ask(&work) {
            return Ok(Exit::Done);
        }
    }
    delete(&ours, &repository, &work)?;
    Ok(Exit::Done)
}

/// After a session. `false` when the worktree stays.
pub fn ask_and_remove(ours: &Ours, repository: &Repository, work: &Work) -> bool {
    // Commits without a branch need a name first, and a question can't give one.
    if work.loose > 0 || !(io::stdin().is_terminal() && io::stderr().is_terminal()) || !ask(work) {
        return false;
    }
    delete(ours, repository, work).map_err(|why| out::error(&why)).is_ok()
}

fn would_lose_nothing(work: &Work) -> bool {
    work.files.is_empty() && !work.has_submodules
}

fn ask(work: &Work) -> bool {
    let what = if would_lose_nothing(work) {
        "Delete its folder? The commits stay on their branch.".to_owned()
    } else {
        let names: Vec<&str> = work.files.iter().map(String::as_str).collect();
        let commits = if work.commits > 0 { " The commits stay on their branch." } else { "" };
        format!("Delete it with these files: {}?{commits}", super::list(&names))
    };
    out::ask(&format!("{what} [y/N] ")).unwrap_or(false)
}

fn delete(ours: &Ours, repository: &Repository, work: &Work) -> Result<(), String> {
    ours.remove(repository, work.commits == 0)?;
    out::note(&match work.commits {
        0 => format!("The worktree {} is gone.", ours.name()),
        _ => format!(
            "The worktree {} is gone. Its commits are on the branch {}.",
            ours.name(),
            ours.note.branch
        ),
    });
    Ok(())
}
