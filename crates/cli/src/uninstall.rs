//! `blinkcode uninstall`: shows what goes and what stays, asks, and removes it.
//!
//! It works with broken settings and without a network: somebody who wants to get rid of the
//! program must not have to repair it first.

use std::{
    fs, io,
    io::IsTerminal,
    path::{Path, PathBuf},
};

use blinkcode_account::{Environment, Hosts, Profiles, SecretPlace};
use blinkcode_config::Paths;
use blinkcode_update::Installation;

use crate::{account::Failure, exit::Exit, out, provider_key, session::swarm_homes};

/// What we write in the two folders. Only these names are ever deleted, never a whole folder:
/// `BLINKCODE_HOME` can be a folder with other things in it. A name that is missing here fails the
/// test `nothing_of_ours_is_left_after_real_work`.
const SETTINGS: [&str; 10] = [
    "settings.json",
    // Where it was before it moved to the data folder.
    provider_key::FILE,
    "AGENTS.md",
    "CLAUDE.md",
    "rules",
    "skills",
    "commands",
    "agents",
    "output-styles",
    ".blinkcode.lock",
];
const DATA: [&str; 28] = [
    "sessions",
    "changes",
    "outputs",
    "cache",
    "logs",
    "history.jsonl",
    "seen-settings.json",
    "skills-used.json",
    "spending.json",
    "company-rules.json",
    "memory",
    "plugins",
    "secrets",
    "locks",
    "mcp",
    "trust.json",
    "takeovers.json",
    // Written by versions before 0.1.2.
    "setup-told.json",
    "told-plan-credits",
    "told-skill-hooks.json",
    ".takeovers.lock",
    "dare",
    // What was said yes to, to show what changed since.
    "trusted",
    // Which worktrees are ours. They stay, and Git knows them.
    "worktrees",
    // The base branch, while a pull request is built.
    "base",
    // The doors of sessions in the background.
    "run",
    "profile",
    ".blinkcode.lock",
];

/// What the sandbox keeps in its cache folder. With `BLINKCODE_HOME` that is in the data folder.
const CACHE: [&str; 2] = ["sandbox", "locks"];

#[derive(clap::Args)]
pub struct Arguments {
    /// Also delete your settings, skills, agents, commands and saved provider keys
    #[arg(long)]
    settings: bool,
    /// Also delete sessions, undo history, notes and plugins
    #[arg(long)]
    data: bool,
    /// Remove settings and data
    #[arg(long)]
    all: bool,
    /// Preview what Blink Code would remove and keep
    #[arg(long)]
    dry_run: bool,
    /// Remove without asking
    #[arg(long, short = 'y', conflicts_with = "dry_run")]
    yes: bool,
}

struct Plan {
    installation: Installation,
    /// What it is, and the paths of it that exist.
    settings: Vec<PathBuf>,
    data: Vec<PathBuf>,
    cache: Option<PathBuf>,
    paths: Paths,
    update: PathBuf,
    secrets: SecretPlace,
}

pub fn run(arguments: Arguments) -> Exit {
    uninstall(&arguments).unwrap_or_else(|failure| {
        out::error(&failure.words);
        failure.exit
    })
}

fn uninstall(arguments: &Arguments) -> Result<Exit, Failure> {
    let (settings, data) = (arguments.settings || arguments.all, arguments.data || arguments.all);
    let plan = Plan::make()?;
    plan.show(settings, data)?;
    let managed = plan.installation.how().removal();
    if arguments.dry_run {
        return Ok(Exit::Done);
    }
    if managed.is_some() && !settings && !data {
        return Ok(Exit::Done);
    }
    if !arguments.yes && !agreed()? {
        out::note("Nothing was removed. `--yes` removes without asking.");
        return Ok(Exit::Done);
    }

    // Everything that can be known to fail is asked before the first file goes.
    if managed.is_none() {
        plan.installation.check()?;
    }
    // It would go on without the program, and nobody could look in or stop it.
    #[cfg(unix)]
    if crate::background::any_runs(&plan.paths.data) {
        let why = "A session is at work in the background. `blinkcode agents` lists it, and `blinkcode agents stop \
                   <id>` stops it. Nothing was removed.";
        return Err(Failure::new(why, Exit::Failed));
    }
    if data && session_is_open(&plan.paths.data.join("sessions")) {
        return Err(Failure::new("A session is open. End it first. Nothing was removed.", Exit::Failed));
    }
    // The program goes last: as long as something is left, it can be asked again.
    if data {
        // First, because their names are in the folder.
        forget_secrets(&plan.secrets)?;
        remove_all(&plan.data, &plan.paths.data)?;
        plan.cache.iter().for_each(|cache| remove_if_empty(cache));
    }
    if settings {
        remove_all(&plan.settings, &plan.paths.config)?;
    }
    if managed.is_none() {
        plan.installation.remove()?;
        remove_if_empty(&plan.paths.data);
        if settings {
            // `BLINKCODE_HOME` holds the data folder too, so it is empty only now.
            remove_if_empty(&plan.paths.config);
        }
        out::line("Blink Code is removed.");
    }
    Ok(Exit::Done)
}

impl Plan {
    fn make() -> Result<Self, Failure> {
        let paths = Paths::from_env()?;
        let update = paths.data.join("update");
        let search: Vec<PathBuf> =
            std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
        let installation = Installation::find(std::env::current_exe()?, &update, search);
        let there = |folder: &Path, names: &[&str]| {
            let found = names.iter().map(|name| folder.join(name));
            // A link that leads nowhere is there too.
            found.filter(|path| path.symlink_metadata().is_ok()).collect::<Vec<_>>()
        };
        let (mut settings, mut data) = (there(&paths.config, &SETTINGS), there(&paths.data, &DATA));
        // They belong to what a person has set up, wherever they lie.
        settings.extend(there(&paths.data, &[provider_key::FILE]));
        settings.dedup();
        // Copies that a swarm worked in, with work in them that may be nowhere else.
        data.extend(Some(swarm_homes(&paths.data, None)).filter(|homes| homes.symlink_metadata().is_ok()));
        let cache = cache_folder().filter(|cache| !cache.starts_with(&paths.data));
        data.extend(cache.iter().flat_map(|cache| there(cache, &CACHE)));
        let secrets = SecretPlace::of_this_computer(&paths.data);
        Ok(Self { installation, settings, data, cache, paths, update, secrets })
    }

    fn show(&self, settings: bool, data: bool) -> Result<(), Failure> {
        let mut goes = Vec::new();
        let mut stays = Vec::new();
        match self.installation.how().removal() {
            Some((name, command)) => {
                stays.push(format!("The program, installed with {name}. Remove it with: {command}"));
            }
            None => {
                goes.push(format!("The program: {}", self.installation.program().display()));
                goes.extend(
                    self.installation.links().iter().map(|link| format!("A link to it: {}", link.display())),
                );
                if self.update.exists() {
                    goes.push(format!("Its version before: {}", self.update.display()));
                }
            }
        }
        let sessions = count_sessions(&self.paths.data.join("sessions"));
        let parts = [
            (settings, "Your settings", &self.settings, String::new()),
            (
                data,
                "Your data",
                &self.data,
                format!(" ({sessions} session{})", if sessions == 1 { "" } else { "s" }),
            ),
        ];
        for (chosen, what, found, more) in parts {
            if !found.is_empty() {
                let list: String = found.iter().map(|path| format!("\n      {}", path.display())).collect();
                if chosen { &mut goes } else { &mut stays }.push(format!("{what}{more}:{list}"));
            }
        }
        if !self.secrets.names().is_empty() {
            let words =
                "In the system keychain: sign-ins and keys of MCP servers, and secrets you gave the agent"
                    .to_owned();
            if data { &mut goes } else { &mut stays }.push(words);
        }
        if let Ok(shared) = Profiles::of_this_person()
            && shared.path().exists()
        {
            let file = shared.path().display();
            stays.push(format!("The sign-in you share with the blink CLI: {file}"));
            if let Ok(hosts) = Hosts::from_environment(&Environment::of_this_process()) {
                stays.push(format!("Your Blink keys, until you delete them: {}", hosts.keys_page()));
            }
        }
        stays.push(
            "Keys of other providers in the system keychain: `blinkcode logout <provider>` forgets one"
                .into(),
        );

        if !goes.is_empty() {
            out::line("This goes:");
            goes.iter().for_each(|item| out::line(&format!("  - {item}")));
        }
        out::line("This stays:");
        stays.iter().for_each(|item| out::line(&format!("  - {item}")));
        if (!settings && !self.settings.is_empty()) || (!data && !self.data.is_empty()) {
            out::line("To remove more: --settings, --data, or --all for both.");
        }
        Ok(())
    }
}

fn forget_secrets(secrets: &SecretPlace) -> Result<(), Failure> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let all = async {
        for name in secrets.names() {
            secrets.forget(&name).await?;
        }
        Ok(())
    };
    runtime.block_on(all).map_err(|reason: String| {
        let words = format!(
            "A sign-in or key is still in the system keychain: {reason}\nThe program and your data \
             are still there: try again."
        );
        Failure::new(words, Exit::Failed)
    })
}

/// What the sandbox keeps for all projects. There is none on Windows.
#[cfg(unix)]
pub fn cache_folder() -> Option<PathBuf> {
    Some(blinkcode_sandbox::cache_folder())
}

#[cfg(not(unix))]
pub fn cache_folder() -> Option<PathBuf> {
    None
}

/// Only a clear yes counts, and only from a person.
fn agreed() -> io::Result<bool> {
    if !io::stdin().is_terminal() {
        return Ok(false);
    }
    out::ask("Remove it? [y/N] ")
}

/// Goes on after a failure, so that one locked file doesn't keep the rest, and says what is left.
fn remove_all(found: &[PathBuf], folder: &Path) -> Result<(), Failure> {
    let failed: Vec<String> = found
        .iter()
        .filter_map(|path| Some(format!("{}: {}", path.display(), remove(path).err()?)))
        .collect();
    if !failed.is_empty() {
        let words =
            format!("Could not remove:\n  {}\nThe program is still there: try again.", failed.join("\n  "));
        return Err(Failure::new(words, Exit::Failed));
    }
    remove_if_empty(folder);
    Ok(())
}

/// A link into a dotfiles folder is removed, and what it leads to stays.
fn remove(path: &Path) -> io::Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    if kind.is_dir() {
        fs::remove_dir_all(path)
    } else {
        // Windows wants to be asked differently about a link to a folder.
        fs::remove_file(path)
            .or_else(|error| if kind.is_symlink() { fs::remove_dir(path) } else { Err(error) })
    }
}

fn remove_if_empty(folder: &Path) {
    // Something else is in it, or it is gone already: both are fine. A link stays.
    if !folder.is_symlink() {
        let _ = fs::remove_dir(folder);
    }
}

fn files_of_sessions(folder: &Path, ending: &str) -> impl Iterator<Item = PathBuf> {
    let projects = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = projects.flat_map(|project| fs::read_dir(project.path()).into_iter().flatten().flatten());
    files.map(|file| file.path()).filter(move |path| path.to_string_lossy().ends_with(ending))
}

fn count_sessions(folder: &Path) -> usize {
    files_of_sessions(folder, ".jsonl").count()
}

/// The program that writes a session holds a lock on its file.
fn session_is_open(folder: &Path) -> bool {
    files_of_sessions(folder, ".lock").any(|path| {
        let file = fs::File::options().read(true).write(true).open(path);
        file.is_ok_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)))
    })
}
