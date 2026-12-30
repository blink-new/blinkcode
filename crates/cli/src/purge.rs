//! `blinkcode purge`: deletes what is saved about one project, after showing it.

use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, MemoryScope, Options, Paths, Trust};
use blinkcode_store::{ProjectId, Store};
use blinkcode_tui::{count_prompts, forget_prompts};

use crate::{account::Failure, exit::Exit, interactive::folder::name_of, out};

#[derive(clap::Args)]
pub struct Arguments {
    /// The folder of the project. Without one it is the folder you are in. It may be gone already
    #[arg(value_name = "FOLDER")]
    project: Option<PathBuf>,
    /// Only show what would go
    #[arg(long)]
    dry_run: bool,
    /// Delete without asking
    #[arg(long, short = 'y', conflicts_with = "dry_run")]
    yes: bool,
}

struct Saved {
    paths: Paths,
    /// The main folder of the project. Notes and trust belong to it.
    main: PathBuf,
    store: Store,
    /// The folders sessions were started in: the project's own and those inside it.
    places: Vec<(ProjectId, PathBuf)>,
    notes: Option<PathBuf>,
    is_trusted: bool,
}

pub fn run(arguments: &Arguments) -> Exit {
    purge(arguments).unwrap_or_else(|failure| {
        out::error(&failure.words);
        failure.exit
    })
}

fn purge(arguments: &Arguments) -> Result<Exit, Failure> {
    let folder = match &arguments.project {
        Some(folder) => std::path::absolute(folder)?,
        None => std::env::current_dir()?,
    };
    let saved = Saved::find(&folder)?;
    let list = saved.list();
    if list.is_empty() {
        out::line(&format!("Nothing is saved about {}.", saved.main.display()));
        return Ok(Exit::Done);
    }
    out::line(&format!("This is saved about {}:", saved.main.display()));
    list.iter().for_each(|item| out::line(&format!("  - {item}")));
    out::line("The files of the project itself stay as they are.");
    if arguments.dry_run {
        return Ok(Exit::Done);
    }
    if !arguments.yes && !(io::stdin().is_terminal() && out::ask("Delete it for good? [y/N] ")?) {
        out::note("Nothing was deleted. `--yes` deletes without asking.");
        return Ok(Exit::Done);
    }
    saved.delete()?;
    out::line("Deleted.");
    Ok(Exit::Done)
}

fn main_of(paths: &Paths, folder: &Path) -> Option<PathBuf> {
    // A folder that is gone was a project of its own, as far as anybody can tell.
    let there = folder.canonicalize().ok()?;
    Some(Config::load(Options::new(paths.clone(), there)).ok()?.project().main.clone())
}

impl Saved {
    fn find(folder: &Path) -> Result<Self, Failure> {
        let paths = Paths::from_env()?;
        let config = Config::load(Options::new(paths.clone(), folder))?;
        let main = main_of(&paths, folder).unwrap_or_else(|| folder.to_owned());
        let store = Store::open(&paths.data)?;
        let mut places = store.projects();
        let is_repository = main.join(".git").exists();
        // Another repository inside of this one is another project. A folder that is gone can only
        // be told apart in a repository.
        places.retain(|(_, place)| {
            place == &main
                || place.starts_with(&main)
                    && main_of(&paths, place).map_or(is_repository, |of_place| of_place == main)
        });
        places.sort_by(|a, b| a.1.cmp(&b.1));
        let notes =
            Some(config.memory(MemoryScope::Project).folder().to_owned()).filter(|notes| notes.exists());
        let is_trusted = config.trust().is_kept();
        Ok(Self { paths, main, store, places, notes, is_trusted })
    }

    fn history(&self) -> PathBuf {
        self.paths.data.join("history.jsonl")
    }

    /// How the history names these folders.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.places.iter().map(|(_, place)| name_of(place)).collect();
        names.push(name_of(&self.main));
        names
    }

    fn list(&self) -> Vec<String> {
        let mut list = Vec::new();
        for (id, place) in &self.places {
            let count = self.store.sessions_of(id).len();
            list.push(format!("Sessions started in {}, with what undo knows: {count}", place.display()));
        }
        list.extend(self.notes.as_ref().map(|notes| format!("Notes: {}", notes.display())));
        let prompts = count_prompts(&self.history(), &self.names());
        if prompts > 0 {
            list.push(format!("Earlier prompts: {prompts}"));
        }
        if self.is_trusted {
            list.push("Your yes to what the project may run".into());
        }
        list
    }

    fn delete(&self) -> Result<(), Failure> {
        // A session that is open stops it here, before anything of that folder is gone.
        for (id, _) in &self.places {
            self.store.erase_project(id)?;
        }
        if let Some(notes) = &self.notes {
            std::fs::remove_dir_all(notes)?;
        }
        forget_prompts(&self.history(), &self.names())?;
        if self.is_trusted {
            Trust::forget(&self.paths, &self.main)?;
        }
        Ok(())
    }
}
