//! `--worktree`: the session works in a Git worktree of its own, on a branch of its own. The folder
//! the person started in stays as it is.
//!
//! [`enter`] makes one or goes back into one, before anything reads the working folder. [`leave`]
//! comes last: a worktree without any change goes, and one with work in it goes only after a yes.

pub mod command;
mod names;
mod ours;
mod repository;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    thread,
};

use blinkcode_config::{Config, Options, Paths};
use blinkcode_store::Store;
use blinkcode_swarm::{Along, bring};

use crate::{
    exit::Exit,
    headless::args::{RunArgs, WHICH_SESSION},
    out,
    session::{Failure, settings_at},
};
use ours::{Held, Note, Ours, one_at_a_time};
use repository::{Known, Repository};

/// So many names of files are said, and then how many more there are.
const NAMES: usize = 6;

/// A worktree this program works in.
pub struct Worktree {
    ours: Ours,
    repository: Repository,
    /// Where the person started.
    from: PathBuf,
    held: Held,
}

type Outcome<T> = Result<T, String>;

/// Puts the session into a worktree and changes the working folder. `name` is empty when the
/// person gave none.
pub fn enter(args: &mut RunArgs, name: &str) -> Result<Worktree, Failure> {
    let from = env::current_dir().map_err(|error| usage(format!("This folder can't be read: {error}")))?;
    // What the person named beside it is meant from where they are.
    args.name_from(&from);
    if name.contains(char::is_whitespace) {
        return Err(usage(format!(
            "The name of a worktree has no spaces. For a task, write `blinkcode --worktree -- \"{name}\"`."
        )));
    }
    let config = settings_at(args, &from)?;
    let known = Known::of(&config);
    let known = Known { trusted: known.trusted || args.trust, ..known };
    let repository = Repository::find(&from, known).map_err(usage)?.ok_or_else(|| {
        usage(format!(
            "--worktree needs a Git repository, and {} is in none. Make one with `git init` and a first commit, or leave \
             --worktree out.",
            from.display()
        ))
    })?;
    let programs = repository.programs();
    if !programs.is_empty() {
        return Err(usage(format!(
            "Making a worktree here would start what this repository's own settings name ({}), and you haven't said yes \
             to this folder. Start `blinkcode` in it once to look at it, or add --trust.",
            programs.join(", ")
        )));
    }
    let making = Making { repository, config, from };
    let entered = making.enter(args, name).map_err(usage)?;
    env::set_current_dir(entered.work_folder()).map_err(usage)?;
    args.in_worktree = true;
    let (repository, home) = (entered.repository.clone(), entered.ours.root.parent().map(Path::to_owned));
    // Each one is checked again under its lock, so this can end with the program at any time.
    thread::spawn(move || {
        ours::sweep(&repository);
        home.as_deref().map(ours::sweep_folder);
    });
    Ok(entered)
}

/// For a session that starts inside one of our worktrees, or goes on in one: others leave the folder
/// alone while the answer lives, and it also stays afterwards. `None` is any other folder.
pub fn hold_here() -> Option<impl Sized> {
    let cwd = plain(&env::current_dir().ok()?)?;
    // Without looking at the file first, every start would ask Git.
    let is_linked = cwd.ancestors().any(|folder| folder.join(".git").is_file());
    let config = if is_linked {
        Config::load(Options::new(Paths::from_env().ok()?, &cwd)).ok()?
    } else {
        return None;
    };
    let repository = Repository::find(&cwd, Known::of(&config)).ok()??;
    Ours::around(&repository, &cwd)?.hold()
}

struct Making {
    repository: Repository,
    config: Config,
    from: PathBuf,
}

/// Where a new one begins.
struct Base {
    commit: String,
    /// In words for the person.
    words: String,
    is_fetched: bool,
}

impl Making {
    fn enter(self, args: &mut RunArgs, name: &str) -> Outcome<Worktree> {
        let earlier = if name.is_empty() { self.of_session(args)? } else { None };
        let pull = pull_request(name);
        let wanted = match (&earlier, &pull) {
            (Some(earlier), _) => earlier.name.clone(),
            (None, Some(pull)) => Some(format!("pr-{}", pull.number)),
            (None, None) if name.is_empty() => None,
            (None, None) => {
                Some(names::tidy(name).ok_or_else(|| format!("{name:?} has nothing that can be a name."))?)
            }
        };
        let home = self.home()?;
        let turn = one_at_a_time(&self.repository)?;
        let known = |name: &String| Ours::all(&self.repository).into_iter().find(|ours| ours.name() == *name);
        let there = match wanted.as_ref().and_then(known) {
            Some(ours) => self.back_into(ours)?,
            None => There::Nothing,
        };
        if let There::Free(ours, held) = there {
            args.began.push(format!("Back in the worktree {}: {}", ours.name(), ours.root.display()));
            return Ok(Worktree { ours, repository: self.repository, from: self.from, held });
        }
        let base = self.base(pull.as_ref(), args)?;
        let task = args.prompt.as_deref().and_then(names::of_task);
        let name = wanted.clone().or(task).unwrap_or_else(names::of_now);
        // With its folder gone, the branch may still have the commits.
        let place = self.claim(&home, &name, earlier.is_some() || matches!(there, There::Gone))?;
        let made = self.make(&place, &base);
        if made.is_err() {
            self.undo(&place);
        }
        let ours = made?;
        let held = ours.hold().ok_or("The new worktree can't be locked.")?;
        drop(turn);
        let is_taken = matches!(there, There::InUse);
        match (&earlier, &wanted) {
            (Some(earlier), Some(name)) if is_taken => args.began.push(format!(
                "Another session works in the worktree {name}, where {} was. It goes on in a new one.",
                earlier.session
            )),
            (Some(_), Some(name)) => args
                .began
                .push(format!("The worktree {name} of this session is gone, so it goes on in a new one.")),
            (Some(earlier), None) => args.began.push(format!(
                "This session was in {}. It goes on in a new worktree.",
                earlier.folder.display()
            )),
            (None, Some(name)) if is_taken => {
                args.began
                    .push(format!("Another session works in {name}, so this worktree is {}.", ours.name()));
            }
            (None, Some(name)) if *name != ours.name() => {
                args.began.push(format!("The name {name} is taken, so this worktree is {}.", ours.name()));
            }
            _ => {}
        }
        self.tell(args, &ours, &place, &base);
        let ours = self.fill(args, ours);
        Ok(Worktree { ours, repository: self.repository, from: self.from, held })
    }

    /// Goes into one that is there.
    fn back_into(&self, ours: Ours) -> Outcome<There> {
        if ours.is_gone() {
            if ours.is_locked() || ours.may_come_back() {
                return Ok(There::Nothing);
            }
            // Only this entry. Its branch stays, and with it all commits.
            ours.remove(&self.repository, false)?;
            return Ok(There::Gone);
        }
        if !ours.is_free() {
            return Ok(There::InUse);
        }
        let held = ours.hold().ok_or("The worktree can't be locked.")?;
        Ok(There::Free(ours, held))
    }

    /// The folder for worktrees that the person chose, or the usual one.
    fn home(&self) -> Outcome<PathBuf> {
        let chosen = self.config.settings().worktree.folder.as_deref();
        let base = self.repository.main.as_deref().unwrap_or(&self.repository.common);
        let home = self
            .repository
            .home(chosen.map(|folder| self.config.paths().resolve(base, folder)).as_deref())?;
        Ok(in_real_folder(&home))
    }

    /// Takes a free name: a new folder, and a branch that isn't there. With `may_reuse`, a branch
    /// that is left of the same worktree counts as free.
    fn claim(&self, home: &Path, name: &str, may_reuse: bool) -> Outcome<Place> {
        fs::create_dir_all(home).map_err(|error| {
            format!(
                "The folder {} for worktrees can't be made: {error}. Name another one in your settings as \
                 `worktree.folder`.",
                home.display()
            )
        })?;
        let prefix = if self.repository.has_branch("blinkcode") { "blinkcode-" } else { "blinkcode/" };
        for n in 1..1_000 {
            let name = if n == 1 { name.to_owned() } else { format!("{name}-{n}") };
            let branch = format!("{prefix}{name}");
            let is_there = self.repository.has_branch(&branch);
            if is_there && !(may_reuse && n == 1) {
                continue;
            }
            let root = home.join(&name);
            // Fails when it is there, so it is nobody else's.
            match fs::create_dir(&root) {
                Ok(()) => return Ok(Place { root, branch, is_there }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("The folder {} can't be made: {error}", root.display())),
            }
        }
        Err(format!("There are too many worktrees called {name}."))
    }

    fn make(&self, place: &Place, base: &Base) -> Outcome<Ours> {
        let root = place.root.to_str().ok_or("The name of the folder isn't text.")?;
        let only = &self.config.settings().worktree.only;
        let mut args = vec!["worktree", "add", "-q"];
        if !only.is_empty() {
            args.push("--no-checkout");
        }
        if place.is_there {
            args.extend([root, &place.branch]);
        } else {
            args.extend(["--no-track", "-b", &place.branch, root, &base.commit]);
        }
        // A partial clone fetches the files that it doesn't have yet.
        self.repository.git_online(&self.repository.common, &args)?;
        let fetched = base.is_fetched.then(|| base.commit.clone());
        let note = Note { branch: place.branch.clone(), fetched, ..Note::default() };
        let ours = Ours::begin(&self.repository, &place.root, note)?;
        if !only.is_empty() {
            let only: Vec<&str> = only.iter().map(String::as_str).collect();
            self.repository.git_online(
                &place.root,
                &[&["sparse-checkout", "set", "--cone", "--"], &only[..]].concat(),
            )?;
            self.repository.git_online(&place.root, &["checkout", "-q"])?;
        }
        Ok(ours)
    }

    /// Nobody has worked in it yet.
    fn undo(&self, place: &Place) {
        fs::remove_dir_all(&place.root).ok();
        self.repository.git(&["worktree", "remove", "--force", &place.root.to_string_lossy()]).ok();
        if !place.is_there && self.repository.has_branch(&place.branch) {
            self.repository.git(&["branch", "-q", "-D", &place.branch]).ok();
        }
        place.root.parent().map(fs::remove_dir);
    }

    fn base(&self, pull: Option<&PullRequest>, args: &mut RunArgs) -> Outcome<Base> {
        if let Some(pull) = pull {
            let commit = self.fetch_pull_request(pull)?;
            return Ok(Base { commit, words: format!("pull request #{}", pull.number), is_fetched: true });
        }
        match self.config.settings().worktree.base.as_deref() {
            None | Some("head") => {}
            Some("fresh") => {
                if let Some(base) = self.fresh(args) {
                    return Ok(base);
                }
                args.began.push(
                    "There is no main branch of a remote, so the worktree starts from where you are.".into(),
                );
            }
            Some(other) => {
                return Err(format!("The setting `worktree.base` is `fresh` or `head`, not `{other}`."));
            }
        }
        let commit = self.repository.commit(&self.from, "HEAD").ok_or(
            "This repository has no commit yet, and a worktree starts from one. Make a first commit, or leave --worktree \
             out.",
        )?;
        let branch = self.repository.git_in(&self.from, &["symbolic-ref", "-q", "--short", "HEAD"]);
        Ok(Base { commit, words: branch.unwrap_or_else(|_| "where you are".into()), is_fetched: false })
    }

    /// The main branch of the remote, as new as it can be had.
    fn fresh(&self, args: &mut RunArgs) -> Option<Base> {
        let named = self.repository.git(&["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"]).ok();
        let known = |name: &String| self.repository.commit(&self.repository.common, name).is_some();
        let usual = ["origin/main", "origin/master"].map(str::to_owned);
        let name = named.into_iter().chain(usual).find(known)?;
        let branch = name.strip_prefix("origin/")?;
        let fetch = ["fetch", "-q", "--no-tags", "--no-recurse-submodules", "origin", branch];
        if self.repository.git_online(&self.repository.common, &fetch).is_err() {
            args.began.push(format!("The remote can't be reached, so {name} is as it was fetched last."));
        }
        let commit = self.repository.commit(&self.repository.common, &name)?;
        Some(Base { commit, words: name, is_fetched: false })
    }

    fn fetch_pull_request(&self, pull: &PullRequest) -> Outcome<String> {
        let remotes = self.repository.git(&["remote"])?;
        let is_it = |remote: &&str| match &pull.of {
            None => *remote == "origin",
            Some(of) => self.repository.git(&["remote", "get-url", remote]).is_ok_and(|url| {
                url.trim_end_matches('/').trim_end_matches(".git").to_lowercase().ends_with(of)
            }),
        };
        let remote = remotes.lines().find(is_it).ok_or_else(|| match &pull.of {
            None => "This repository has no remote called origin to take a pull request from.".to_owned(),
            Some(of) => format!("This repository has no remote for {}.", of.trim_start_matches('/')),
        })?;
        let head = format!("refs/pull/{}/head", pull.number);
        let fetch = ["fetch", "-q", "--no-tags", "--no-recurse-submodules", remote, &head];
        self.repository.git_online(&self.repository.common, &fetch)?;
        self.repository
            .commit(&self.repository.common, "FETCH_HEAD")
            .ok_or_else(|| "Git fetched no commit.".to_owned())
    }

    /// Says where the session is and what the new folder doesn't have.
    fn tell(&self, args: &mut RunArgs, ours: &Ours, place: &Place, base: &Base) {
        let (start, words) = if place.is_there {
            (self.repository.commit(&ours.root, "HEAD").unwrap_or_default(), "its earlier commits")
        } else {
            (base.commit.clone(), base.words.as_str())
        };
        args.began.push(format!(
            "Working in the new worktree {}: {}, on branch {} from {} ({words}).",
            ours.name(),
            ours.root.display(),
            ours.note.branch,
            start.get(..8).unwrap_or(&start),
        ));
        let status = [
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ];
        let open = self.repository.root.as_ref().and_then(|root| self.repository.git_in(root, &status).ok());
        let open: Vec<&str> =
            open.iter().flat_map(|open| open.split('\0')).filter_map(|line| line.get(3..)).collect();
        if !open.is_empty() {
            let are = if open.len() == 1 { "isn't committed and stays" } else { "aren't committed and stay" };
            args.began.push(format!("Where you started, {are} there: {}", list(&open)));
        }
    }

    /// Brings along what Git ignores and the project needs.
    fn fill(&self, args: &mut RunArgs, mut ours: Ours) -> Ours {
        let from = self
            .repository
            .main
            .as_ref()
            .or(self.repository.root.as_ref())
            .filter(|from| **from != ours.root);
        if let Some(from) = from {
            for name in &self.config.settings().worktree.link {
                match link(from, &ours.root, name) {
                    Ok(false) => {}
                    Ok(true) => ours.note.linked.push(name.trim_matches('/').to_owned()),
                    Err(why) => args.began.push(format!("{name} is not linked: {why}")),
                }
            }
            let git = |given: &[&str]| self.repository.git_in(from, given).map(String::into_bytes);
            let along = Along::find(from, git).unwrap_or_else(|why| {
                args.began.push(format!("What Git ignores was not brought along: {why}"));
                Along::default()
            });
            let own = |name: &String| ours.note.linked.contains(&name.trim_end_matches('/').to_owned());
            for name in along.names.iter().filter(|name| !own(name)) {
                if let Err(error) = bring(from, name, &ours.root) {
                    args.began.push(format!("{name} could not be copied into the worktree: {error}"));
                }
            }
            let missing: Vec<&str> = along
                .left_out
                .iter()
                .map(|line| line.split_once(": ").map_or(line.as_str(), |(name, _)| name))
                .collect();
            if !missing.is_empty() {
                args.began.push(format!(
                    "Git ignores these, so the worktree doesn't have them: {}. A file `.worktreeinclude` lists what comes \
                     along.",
                    list(&missing)
                ));
            }
        }
        let git = |given: &[&str]| self.repository.git_in(&ours.root, given).map(String::into_bytes);
        let brought = blinkcode_swarm::ignored_work(&ours.root, git).unwrap_or_default();
        ours.note.brought = brought
            .into_iter()
            .filter_map(|name| Some((name.clone(), ours::print(&ours.root.join(name))?)))
            .collect();
        if let Err(why) = ours.write(&self.repository) {
            args.began.push(why);
        }
        if ours.root.join(".gitmodules").is_file() {
            args.began
                .push("Its submodules are empty. `git submodule update --init` there fills them.".into());
        }
        ours
    }

    /// Where the session was that goes on, when it goes on without a name for the worktree.
    fn of_session(&self, args: &mut RunArgs) -> Outcome<Option<Earlier>> {
        // The list comes on the screen, and by then it is settled which worktree that is in.
        if args.wants_the_list() {
            return Err(WHICH_SESSION.to_owned());
        }
        let store = || Store::open(&self.config.paths().data).map_err(|error| error.to_string());
        let id = if let Some(text) = &args.resume {
            let store = store()?;
            let here = store.project(&self.from).map_err(|error| error.to_string())?;
            store.find(text, Some(&here.id)).map_err(|error| error.to_string())?
        } else if args.continue_last {
            let store = store()?;
            let mut last = None;
            for ours in Ours::all(&self.repository).iter().filter(|ours| !ours.is_gone()) {
                let project = store.project(&ours.root).map_err(|error| error.to_string())?;
                last = last.max(
                    store
                        .latest(&project.id)
                        .ok()
                        .flatten()
                        .map(|session| (session.used_at, session.id.to_string())),
                );
            }
            let (_, id) = last.ok_or("No session of this project is in a worktree that is still there.")?;
            id.parse().map_err(|_| "The last session can't be found.".to_owned())?
        } else {
            return Ok(None);
        };
        #[cfg(unix)]
        if crate::background::runs(&store()?, &self.config.paths().data, &id) {
            return Err(format!(
                "This session is at work in the background. To look in: blinkcode --resume {id}"
            ));
        }
        // The session is now looked for by its id, wherever it was.
        args.resume = Some(id.to_string());
        args.continue_last = false;
        let read = store()?.read(&id).and_then(|reader| reader.replay(None));
        let was = read.map_err(|error| error.to_string())?.cwd.unwrap_or_default();
        let home = self.home()?;
        let name = was.strip_prefix(&home).ok().and_then(|inside| inside.iter().next());
        let name = name.map(|name| name.to_string_lossy().into_owned());
        Ok(Some(Earlier { name, folder: was, session: id.to_string() }))
    }
}

/// Where a session was before.
struct Earlier {
    /// Its worktree, if it had one.
    name: Option<String>,
    folder: PathBuf,
    session: String,
}

/// What was found under a name.
enum There {
    Nothing,
    /// Nobody works in it, and now it is held for us.
    Free(Ours, Held),
    InUse,
    /// The folder was deleted by hand.
    Gone,
}

/// A folder and a branch that are ours to fill.
struct Place {
    root: PathBuf,
    branch: String,
    /// The branch is there from before.
    is_there: bool,
}

struct PullRequest {
    /// `/owner/name` in small letters, when the person gave an address.
    of: Option<String>,
    number: u64,
}

/// `#12`, or the address of a pull request on GitHub.
fn pull_request(name: &str) -> Option<PullRequest> {
    if let Some(number) = name.strip_prefix('#') {
        return Some(PullRequest { of: None, number: number.parse().ok()? });
    }
    let (before, after) = name.strip_prefix("https://")?.split_once("/pull/")?;
    let number = after.split(['/', '?', '#']).next()?.parse().ok()?;
    let (_, of) = before.split_once('/')?;
    Some(PullRequest { of: Some(format!("/{of}").to_lowercase()), number })
}

impl Worktree {
    /// The folder in it that matches where the person started, if there is one.
    fn work_folder(&self) -> PathBuf {
        let started = plain(&self.from).unwrap_or_else(|| self.from.clone());
        let root = self.repository.root.as_deref().and_then(plain);
        let inside = root.and_then(|root| started.strip_prefix(root).ok().map(Path::to_owned));
        inside
            .map(|inside| self.ours.root.join(inside))
            .filter(|folder| folder.is_dir())
            .unwrap_or(self.ours.root.clone())
    }

    /// Another process goes on in it. It stays as it is, and can be entered again.
    pub fn let_go(self) {
        env::set_current_dir(&self.from).ok();
        drop(self.held);
    }

    /// The end of the program: a worktree without changes goes, any other stays unless the person
    /// says so.
    pub fn leave(self, may_ask: bool) {
        let Self { ours, repository, from, held } = self;
        // A folder that somebody stands in can't go on Windows.
        env::set_current_dir(&from).ok();
        let name = ours.name();
        let Ok(_turn) = one_at_a_time(&repository) else { return };
        drop(held);
        if ours.is_gone() {
            return;
        }
        if !ours.is_free() {
            return out::note(&format!("The worktree {name} stays: another session works in it."));
        }
        if ours.is_locked() {
            return out::note(&format!(
                "The worktree {name} stays, because it is locked with `git worktree lock`."
            ));
        }
        let work = match ours.work(&repository) {
            Ok(work) => work,
            Err(why) => return out::note(&format!("The worktree {name} stays: {why}")),
        };
        if work.is_none() {
            return match ours.remove(&repository, true) {
                Ok(()) => out::note(&format!("Nothing changed in the worktree {name}, so it is gone again.")),
                Err(why) => out::note(&format!("The worktree {name} stays: {why}")),
            };
        }
        out::note(&format!("The worktree {name} has {}: {}", work.in_words(), ours.root.display()));
        if may_ask && command::ask_and_remove(&ours, &repository, &work) {
            return;
        }
        out::note(&format!(
            "It stays, on branch {}. To go on: blinkcode --worktree {name} --continue\nTo delete it: blinkcode worktree \
             remove {name}",
            ours.note.branch
        ));
    }
}

/// Leads a folder of the worktree into the main one. `false` when there is nothing to lead to.
fn link(from: &Path, root: &Path, name: &str) -> Outcome<bool> {
    let name = name.trim_matches('/');
    let is_plain = Path::new(name).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if name.is_empty() || !is_plain {
        return Err("it is no folder of the project".into());
    }
    let (to, at) = (from.join(name), root.join(name));
    if !to.is_dir() || at.symlink_metadata().is_ok() {
        return Ok(false);
    }
    at.parent().map(fs::create_dir_all).transpose().map_err(|error| error.to_string())?;
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&to, &at);
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(&to, &at);
    linked.map(|()| true).map_err(|error| error.to_string())
}

fn list(names: &[&str]) -> String {
    let shown = names.iter().take(NAMES).copied().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(NAMES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The same for a folder that may not be there yet.
fn in_real_folder(path: &Path) -> PathBuf {
    let there = path.ancestors().find_map(|part| Some((plain(part)?, path.strip_prefix(part).ok()?)));
    there.map_or_else(|| path.to_owned(), |(real, rest)| real.join(rest))
}

/// The one true name of a folder, as Git writes it too.
fn plain(path: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(path).ok()?;
    let short =
        real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| !text.starts_with("UNC"));
    Some(short.map(PathBuf::from).unwrap_or(real))
}

fn usage(message: impl ToString) -> Failure {
    Failure { exit: Exit::Usage, message: message.to_string() }
}
