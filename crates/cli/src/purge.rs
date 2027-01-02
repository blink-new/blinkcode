//! `blinkcode purge`: deletes what is saved about one project, after showing it.
//!
//! One folder has many names: with a link in it, with `~`, in the short form of Windows. All of
//! them are compared by the real one, or something would stay behind and nobody would know.

use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, MemoryScope, Options, Paths, Trust, forget_first_led, has_first_led};
use blinkcode_store::{ProjectId, Store};
use blinkcode_tui::{count_prompts, forget_prompts};

use crate::{account::Failure, exit::Exit, out};

#[derive(clap::Args)]
pub struct Arguments {
    /// Choose the project folder, even if you've deleted it. Defaults to the current folder.
    #[arg(value_name = "FOLDER")]
    project: Option<PathBuf>,
    /// Preview what would be deleted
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
    notes: PathBuf,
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
    let folder = real(&folder);
    let saved = Saved::find(&folder)?;
    let list = saved.list()?;
    if list.is_empty() {
        return if folder.exists() {
            out::line(&format!("Nothing is saved about {}.", saved.main.display()));
            Ok(Exit::Done)
        } else {
            Err(saved.no_such_folder(&folder))
        };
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
    let result = saved.delete();
    // What the disk says counts, not what was meant to happen.
    let left = saved.list()?;
    let trouble = result.err().map(|failure| format!("\n{}", failure.words)).unwrap_or_default();
    if !left.is_empty() || !trouble.is_empty() {
        let left: String = left.iter().map(|item| format!("\n  - {item}")).collect();
        let words = format!("Not everything was deleted.{trouble}\nThis is still there:{left}");
        return Err(Failure::new(words, Exit::Failed));
    }
    out::line("Deleted. Checked again: none of the listed data is left.");
    Ok(Exit::Done)
}

/// The one real name of a folder. What is gone keeps its name below the folder that is there.
fn real(folder: &Path) -> PathBuf {
    for there in folder.ancestors() {
        let Ok(found) = there.canonicalize() else { continue };
        // Windows answers with `\\?\C:\…`, which is not how anything here names a folder.
        let text = found.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
        let plain = text.filter(|text| cfg!(windows) && text.as_bytes().get(1) == Some(&b':'));
        let found = plain.map_or(found.clone(), PathBuf::from);
        return match folder.strip_prefix(there) {
            Ok(rest) if !rest.as_os_str().is_empty() => found.join(rest),
            _ => found,
        };
    }
    folder.to_owned()
}

/// The history names a folder as the screen shows it.
fn of_screen(shown: &str) -> PathBuf {
    let below_home = shown.strip_prefix('~').and_then(|rest| {
        let rest = rest.trim_start_matches(['/', std::path::MAIN_SEPARATOR]);
        Some(std::env::home_dir()?.join(rest))
    });
    real(&below_home.unwrap_or_else(|| shown.into()))
}

fn main_of(paths: &Paths, folder: &Path) -> Option<PathBuf> {
    folder
        .exists()
        .then(|| Config::load(Options::new(paths.clone(), folder)).ok())?
        .map(|config| real(&config.project().main))
}

impl Saved {
    fn find(folder: &Path) -> Result<Self, Failure> {
        let paths = Paths::from_env()?;
        let config = Config::load(Options::new(paths.clone(), folder))?;
        // A folder that is gone was a project of its own, as far as anybody can tell.
        let main = main_of(&paths, folder).unwrap_or_else(|| folder.to_owned());
        let store = Store::open(&paths.data)?;
        let mut places = store.projects();
        let is_repository = main.join(".git").exists();
        // Another repository inside of this one is another project. A folder that is gone can only
        // be told apart in a repository.
        places.retain(|(_, place)| {
            let place = real(place);
            place == main
                || place.starts_with(&main)
                    && main_of(&paths, &place).map_or(is_repository, |of_place| of_place == main)
        });
        places.sort_by(|a, b| a.1.cmp(&b.1));
        let notes = config.memory(MemoryScope::Project).folder().to_owned();
        Ok(Self { paths, main, store, places, notes })
    }

    fn history(&self) -> PathBuf {
        self.paths.data.join("history.jsonl")
    }

    fn is_ours(&self, shown: &str) -> bool {
        let folder = of_screen(shown);
        folder == self.main || self.places.iter().any(|(_, place)| real(place) == folder)
    }

    /// Everything that is there now, read from the disk each time.
    fn list(&self) -> Result<Vec<String>, Failure> {
        let mut list = Vec::new();
        for (id, place) in &self.places {
            let count = self.store.sessions_of(id).len();
            if count > 0 {
                list.push(format!("Sessions started in {}, with what undo knows: {count}", place.display()));
            } else {
                let files = self.store.files_of(id).into_iter();
                list.extend(files.map(|files| format!("Files: {}", files.display())));
            }
        }
        if self.notes.exists() {
            list.push(format!("Notes: {}", self.notes.display()));
        }
        let prompts = count_prompts(&self.history(), |folder| self.is_ours(folder));
        if prompts > 0 {
            list.push(format!("Earlier prompts: {prompts}"));
        }
        let config = Config::load(Options::new(self.paths.clone(), &self.main))?;
        if config.trust().is_kept() {
            list.push("Saved trust for this project".into());
        }
        if has_first_led(&self.paths, &self.main) {
            list.push("Where the folders led that you added to it".into());
        }
        Ok(list)
    }

    /// Goes on after a failure, so that one locked file doesn't keep the rest.
    fn delete(&self) -> Result<(), Failure> {
        let mut trouble = Vec::new();
        for (id, _) in &self.places {
            trouble.extend(self.store.erase_project(id).err().map(|error| error.to_string()));
        }
        let mut note = |result: io::Result<()>| match result {
            Err(error) if error.kind() != io::ErrorKind::NotFound => trouble.push(error.to_string()),
            _ => {}
        };
        note(std::fs::remove_dir_all(&self.notes));
        note(forget_prompts(&self.history(), |folder| self.is_ours(folder)));
        note(Trust::forget(&self.paths, &self.main));
        note(forget_first_led(&self.paths, &self.main));
        if trouble.is_empty() { Ok(()) } else { Err(Failure::new(trouble.join("\n"), Exit::Failed)) }
    }

    /// A slip of the finger must not look like "all clean".
    fn no_such_folder(&self, folder: &Path) -> Failure {
        let mut words = format!("There is no folder {}, and nothing is saved about one.", folder.display());
        let known = self.store.projects();
        let like = known.iter().filter(|(_, place)| place.file_name() == folder.file_name());
        let like: String = like.map(|(_, place)| format!("\n  {}", place.display())).collect();
        if !like.is_empty() {
            words.push_str(&format!(" Did you mean:{like}"));
        }
        Failure::new(words, Exit::Usage)
    }
}
