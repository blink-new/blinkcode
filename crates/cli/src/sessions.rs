//! `blinkcode sessions`: what is saved, from the shell. And what `/resume`, `/fork`, `/rename` and
//! `/export` do for the screen.

use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use blinkcode_config::Paths;
use blinkcode_store::{
    ExportFormat, ExportOptions, ForkPoint, ListQuery, NewSession, SearchQuery, SessionId, SessionSummary,
    Store, StoreError,
    foreign::{Agent, ForeignSession, Homes},
};
use blinkcode_tui::{AGAIN, SessionReply, SessionWish};
use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use serde_json::{Value, json};

use crate::{elsewhere, exit::Exit, out};

#[derive(Debug, clap::Args)]
pub struct Arguments {
    #[command(subcommand)]
    what: What,
}

#[derive(Debug, clap::Subcommand)]
enum What {
    /// The sessions of this folder, the last used first
    List {
        /// Only those in which these words were said
        words: Vec<String>,
        /// Those of every folder
        #[arg(long, short)]
        all: bool,
        /// The archived ones
        #[arg(long)]
        archived: bool,
        /// The deleted ones that can still be brought back
        #[arg(long, conflicts_with = "archived")]
        deleted: bool,
        /// Those of another program. `blinkcode --resume` opens one by its id or its title
        #[arg(long, value_name = "PROGRAM", value_parser = a_program(), conflicts_with_all = ["archived", "deleted"])]
        from: Option<Agent>,
        /// So many at most
        #[arg(long, default_value_t = 50, value_parser = at_least_one())]
        limit: usize,
        /// For scripts: one JSON object. Its `missing` is only there when some sessions can't be read, and says so
        #[arg(long)]
        json: bool,
    },
    /// Print a session, or save it to a file
    Export {
        /// Its id, the beginning of its id, or its name
        session: String,
        /// The file to make. An existing one is never overwritten
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// JSON has everything, and `import` reads it. Markdown is for people
        #[arg(long, value_enum)]
        format: Option<Format>,
        /// Leave out everything that was said, read and written, to share a problem
        #[arg(long)]
        without_contents: bool,
    },
    /// Bring in a session that was exported as JSON, for this folder
    Import { file: PathBuf },
    /// Give a session a name. An empty one takes it away
    Rename { session: String, name: String },
    /// Hide a session from the lists
    Archive { session: String },
    /// Show it in the lists again
    Unarchive { session: String },
    /// Delete a session. It can be brought back for 30 days
    Delete {
        session: String,
        /// Delete without asking
        #[arg(long, short)]
        yes: bool,
        /// Remove its files now. There is no way back
        #[arg(long)]
        now: bool,
    },
    /// Bring back a deleted session
    Undelete { session: String },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Format {
    Markdown,
    Json,
}

/// Words for the person, and how the program ends.
pub type Failure = (Exit, String);

pub fn failed(error: impl ToString) -> Failure {
    (Exit::Failed, error.to_string())
}

pub fn run(arguments: Arguments) -> Exit {
    finish(open().and_then(|(store, here)| act(arguments.what, &store, &here)))
}

pub fn finish(result: Result<Exit, Failure>) -> Exit {
    result.unwrap_or_else(|(exit, words)| {
        out::error(&words);
        exit
    })
}

/// The sessions of this person, and the folder they are in.
pub fn open() -> Result<(Store, PathBuf), Failure> {
    let here = std::env::current_dir().map_err(failed)?;
    Ok((Store::open(Paths::from_env().map_err(failed)?.data).map_err(failed)?, here))
}

fn act(what: What, store: &Store, here: &Path) -> Result<Exit, Failure> {
    match what {
        What::List { words, all, from: Some(agent), limit, json, .. } => {
            show_theirs(agent, (!all).then_some(here), &words.join(" "), limit, json);
        }
        What::List { words, all, archived, deleted, from: None, limit, json } => {
            let project = if all { None } else { Some(store.project(here).map_err(failed)?.id) };
            if all || !words.is_empty() {
                // Also those whose program was killed. The list of one folder looks for them itself.
                let _ = store.refresh_index();
            }
            // One more shows whether there are more.
            let most = limit.saturating_add(1);
            let text = words.join(" ");
            let search = |archived| {
                let (text, project) = (text.clone(), project.clone());
                let query = SearchQuery { text, project, archived, deleted, limit: most };
                store.search(&query).map_err(failed)
            };
            let mut is_whole = true;
            let mut found: Vec<SessionSummary> = if words.is_empty() {
                let project = project.clone();
                let query = ListQuery { project, archived, deleted, limit: most, ..ListQuery::default() };
                let page = store.list(&query).map_err(failed)?;
                is_whole = page.is_whole;
                page.sessions
            } else {
                search((!deleted).then_some(archived))?.into_iter().map(|hit| hit.session).collect()
            };
            let has_more = found.len() > limit;
            found.truncate(limit);
            show(store, &found, (has_more, is_whole), json);
            if !words.is_empty() && !archived && !deleted && !json {
                match search(Some(true))?.len() {
                    0 => {}
                    1 => out::note("1 archived session fits too. --archived shows it."),
                    many if many > limit => {
                        out::note(&format!(
                            "More than {limit} archived sessions fit too. --archived shows them."
                        ));
                    }
                    many => out::note(&format!("{many} archived sessions fit too. --archived shows them.")),
                }
            }
        }
        What::Export { session, output, format, without_contents } => {
            let id = find(store, &session, here)?;
            let ending = output.as_deref().and_then(Path::extension).unwrap_or_default();
            let format = match format {
                Some(Format::Json) => ExportFormat::Json,
                None if ending == "json" => ExportFormat::Json,
                // Without contents Markdown has nothing to say.
                None if without_contents => ExportFormat::Json,
                _ => ExportFormat::Markdown,
            };
            let options =
                ExportOptions { format, without_content: without_contents, ..ExportOptions::default() };
            match output {
                Some(path) => {
                    save(store, &id, &options, &path).map_err(|words| (Exit::Failed, words))?;
                    out::note(&format!("Saved to {}", path.display()));
                }
                None => store.export(&id, &options, &mut io::stdout().lock()).map_err(failed)?,
            }
        }
        What::Import { file } => {
            let new = NewSession { cwd: here.to_owned(), id: None, title: None };
            let session = store.import_export(&file, new).map_err(failed)?;
            out::line(&session.id().to_string());
            out::note(&format!("To go on: blinkcode --resume {}", session.id()));
        }
        What::Rename { session, name } => {
            store.rename(&find(store, &session, here)?, &name).map_err(failed)?;
        }
        What::Archive { session } => {
            store.set_archived(&find(store, &session, here)?, true).map_err(failed)?;
        }
        What::Unarchive { session } => {
            store.set_archived(&find(store, &session, here)?, false).map_err(failed)?;
        }
        What::Delete { session, yes, now } => {
            let id = find(store, &session, here)?;
            let title = store.summary(&id).map(|one| one.title).unwrap_or_default();
            if store.is_open(&id) {
                return Err((Exit::Failed, format!("“{title}” is open in a window. Close it there first.")));
            }
            let question = if now { "Delete it for good" } else { "Delete it" };
            if !yes && !io::stdin().is_terminal() {
                return Err((Exit::Usage, "Nobody can answer here. With --yes it is deleted.".into()));
            }
            if !yes && !out::ask(&format!("“{title}”\n{question}? [y/N] ")).map_err(failed)? {
                out::note("Nothing was deleted.");
                return Ok(Exit::Failed);
            }
            if now {
                store.erase(&id).map_err(failed)?;
            } else {
                store.delete(&id).map_err(failed)?;
                out::note(&format!("Deleted. For 30 days: blinkcode sessions undelete {id}"));
            }
        }
        What::Undelete { session } => {
            store.undelete(&find(store, &session, here)?).map_err(failed)?;
        }
    }
    Ok(Exit::Done)
}

/// For `--limit`.
pub fn at_least_one() -> impl TypedValueParser<Value = usize> {
    // More than anybody has, and a number that the store can add to.
    clap::value_parser!(u32).range(1..).map(|limit| limit as usize)
}

/// For `--from`, by the names that stand in front of an ID.
fn a_program() -> impl TypedValueParser<Value = Agent> {
    let name = |one: Agent| match one {
        // As its makers write it.
        Agent::OpenCode => PossibleValue::new(one.id()).alias("opencode"),
        one => PossibleValue::new(one.id()),
    };
    let names = Agent::ALL.map(name);
    PossibleValuesParser::new(names).try_map(|name| elsewhere::program(&name).ok_or("no such program"))
}

/// The conversations of one other program, by their titles. One that is open over there isn't offered.
fn show_theirs(agent: Agent, folder: Option<&Path>, words: &str, limit: usize, as_json: bool) {
    let words = words.to_lowercase();
    let fits = |one: &ForeignSession| {
        let title = elsewhere::title(one).to_lowercase();
        words.split_whitespace().all(|word| title.contains(word))
    };
    let homes = Homes::of_this_person();
    let is_free = |one: &ForeignSession| !homes.is_being_written(one);
    let mut all = elsewhere::of(agent, folder).into_iter().filter(|one| fits(one) && is_free(one));
    let list: Vec<ForeignSession> = all.by_ref().take(limit).collect();
    let has_more = all.next().is_some();
    if as_json {
        let in_json = |one: &ForeignSession| {
            let title = elsewhere::title(one);
            json!({ "id": one.key(), "title": title, "folder": one.cwd, "used_at": one.used_at })
        };
        let list: Vec<Value> = list.iter().map(in_json).collect();
        return out::line(&json!({ "sessions": list, "more": has_more }).to_string());
    }
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    for one in &list {
        let ago = crate::interactive::ago(now.saturating_sub(one.used_at));
        out::line(&format!("{}  {:<14}  {}", one.key(), ago, elsewhere::title(one)));
    }
    if has_more {
        say_there_are_more(list.len());
    }
    match list.first() {
        Some(one) => out::note(&format!("To open one: blinkcode --resume {}", one.key())),
        None => {
            let what = if words.is_empty() { "" } else { " with these words in its title" };
            let more = if folder.is_some() { " here. --all looks in every folder" } else { "" };
            out::note(&format!("No conversation from {agent}{what}{more}."));
        }
    }
}

/// Nobody takes the beginning of a list for all of it.
pub fn say_there_are_more(limit: usize) {
    out::note(&format!(
        "There are more than these {limit}. --limit {} shows up to so many.",
        limit.saturating_mul(4)
    ));
}

fn show(store: &Store, sessions: &[SessionSummary], (has_more, is_whole): (bool, bool), as_json: bool) {
    if as_json {
        let list: Vec<Value> = sessions.iter().map(|one| in_json(store, one)).collect();
        let mut all = json!({ "sessions": list, "more": has_more });
        if !is_whole {
            all["missing"] = SOME_UNREAD.into();
        }
        return out::line(&all.to_string());
    }
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    for one in sessions {
        let ago = crate::interactive::ago(now.saturating_sub(one.used_at));
        out::line(&format!("{}  {:<14}  {}", one.id, ago, one.title));
    }
    if has_more {
        say_there_are_more(sessions.len());
    }
    if !is_whole {
        out::note(SOME_UNREAD);
    } else if sessions.is_empty() {
        out::note("No sessions here. --all shows those of every folder.");
    }
}

/// What scripts are told about a session.
pub fn in_json(store: &Store, one: &SessionSummary) -> Value {
    json!({
        "id": one.id, "title": one.title, "named": one.named, "tags": one.tags, "model": one.model,
        "folder": store.project_path(&one.project), "cost_usd": one.usd, "created_at": one.created_at,
        "used_at": one.used_at, "archived": one.archived, "deleted_at": one.deleted_at,
        "forked_from": one.forked_from, "imported_from": one.imported_from,
    })
}

/// The one session that is meant. Several that fit are listed.
pub fn find(store: &Store, text: &str, here: &Path) -> Result<SessionId, Failure> {
    // A whole id needs no search, and finds a deleted one too.
    if let Some(id) = text.parse::<SessionId>().ok().filter(|id| store.read(id).is_ok()) {
        return Ok(id);
    }
    let project = store.project(here).ok().map(|project| project.id);
    match store.find(text, project.as_ref()) {
        Ok(id) => Ok(id),
        Err(StoreError::AmbiguousName(_)) => {
            let query = ListQuery { title: Some(text.to_owned()), limit: 10, ..ListQuery::default() };
            let page = store.list(&query).map_err(failed)?;
            let fit: Vec<String> = page
                .sessions
                .iter()
                .map(|one| {
                    let folder = store.project_path(&one.project).unwrap_or_default();
                    format!("{}  {}  {}", one.id, one.title, folder.display())
                })
                .collect();
            Err((
                Exit::Usage,
                format!("More than one session fits “{text}”. Use its id:\n\n{}", fit.join("\n")),
            ))
        }
        Err(StoreError::NoSuchSession(_) | StoreError::BadSessionId(_)) => {
            Err((Exit::Usage, format!("No session is called “{text}”")))
        }
        Err(error) => Err((Exit::Usage, error.to_string())),
    }
}

/// The same for whoever wants to open it, and for nobody else: one of another program becomes one of ours then. Ours go
/// first.
pub fn find_to_open(store: &Store, text: &str, here: &Path) -> Result<SessionId, Failure> {
    let ours = find(store, text, here);
    let Err((Exit::Usage, why)) = &ours else { return ours };
    // Several of ours fit, and that is what the person hears.
    if why.contains('\n') {
        return ours;
    }
    elsewhere::bring_in(store, text, here).map_err(|why| (Exit::Usage, why))?.map_or(ours, Ok)
}

/// Said where a list isn't whole.
const SOME_UNREAD: &str = "Some sessions can't be read right now. Try again in a moment.";

/// The session that was used last in these folders, to go on with it. Another program may have a file for itself, which
/// is over in a moment, so this looks more than once. When it still can't look, that is an error for the person: to go on
/// with an earlier session or to say that there is none would be wrong. An earlier one that can't be read is in nobody's
/// way.
pub fn latest(store: &Store, folders: &[&Path]) -> Result<Option<SessionSummary>, String> {
    let latest_in = |folder: &&Path| store.latest(&store.project(folder)?.id);
    for pause in AGAIN.iter().map(Some).chain([None]) {
        let all = folders.iter().map(latest_in).collect::<Result<Vec<_>, _>>();
        let time = |one: &SessionSummary| (one.used_at, one.id.to_string());
        let latest = all.map(|all| all.into_iter().flatten().max_by_key(time));
        match (latest, pause) {
            (Ok(None), _) => return Ok(None),
            (Ok(Some(latest)), _) if !latest.is_unread() => return Ok(Some(latest)),
            (_, Some(pause)) => std::thread::sleep(*pause),
            (Ok(Some(_)), None) => break,
            (Err(error), None) => {
                return Err(format!(
                    "Your sessions can't be read right now ({error}). Try again in a moment"
                ));
            }
        }
    }
    Err("The last session can't be read right now. Try again in a moment, or choose another one with --resume"
        .to_owned())
}

/// Before the screen opens: whether there is a session to go on with in this folder.
pub fn has_last(here: &Path) -> Result<bool, String> {
    let (store, _) = open().map_err(|(_, why)| why)?;
    latest(&store, &[here]).map(|latest| latest.is_some())
}

/// Before the list opens: whether it is sure that it would be empty. What can't be read the list says itself, and the
/// others can be chosen there.
pub fn has_none(here: &Path) -> bool {
    open().is_ok_and(|(store, _)| {
        matches!(store.project(here).and_then(|project| store.latest(&project.id)), Ok(None))
    })
}

/// Before the screen opens: without this session it is of no use to anybody. Whoever opens it after this does so by the
/// ID that comes back.
pub fn look_for(text: &str, here: &Path) -> Result<SessionId, String> {
    let found = open().and_then(|(store, _)| find_to_open(&store, text, here));
    found.map_err(|(_, why)| match why.contains('\n') {
        true => why,
        false => format!("{why}. Run `blinkcode` to start a new session."),
    })
}

/// Never over a file that exists.
fn save(store: &Store, id: &SessionId, options: &ExportOptions, path: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(format!("{} exists already. Choose another name.", path.display()));
    }
    store.export_to(id, options, path).map_err(|error| error.to_string())
}

/// Does for the screen what a person wants of the session as a whole.
pub fn fulfil(wish: &SessionWish, session: Option<&str>, here: &Path) -> Result<SessionReply, String> {
    let words = |(_, words): Failure| words;
    let store = open().map_err(words)?.0;
    let current = || {
        session
            .and_then(|id| id.parse::<SessionId>().ok())
            .filter(|id| store.read(id).is_ok())
            .ok_or("Nothing was saved yet. Say something first")
    };
    match wish {
        SessionWish::Open(text) => {
            let id =
                find_to_open(&store, text, here).map_err(words).map_err(|why| match why.contains('\n') {
                    true => why,
                    false => format!("{why}. /resume and a space lists them"),
                })?;
            if session == Some(id.to_string().as_str()) {
                return Err("That is this session".into());
            }
            Ok(SessionReply::Go(id.to_string()))
        }
        SessionWish::Fork => {
            let id = current()?;
            let new = NewSession { cwd: here.to_owned(), id: None, title: store.name_of_copy(&id).ok() };
            let copy = store.fork(&id, ForkPoint::End, new).map_err(|error| error.to_string())?;
            Ok(SessionReply::Go(copy.id().to_string()))
        }
        SessionWish::Rename(name) => {
            store.rename(&current()?, name).map_err(|error| error.to_string())?;
            Ok(SessionReply::Named(name.clone()))
        }
        SessionWish::Export(file) => {
            let id = current()?;
            let title = store.summary(&id).map(|one| one.title).unwrap_or_default();
            let path = here.join(if file.is_empty() { file_name(&title) } else { file.clone() });
            let format = match path.extension() {
                Some(ending) if ending == "json" => ExportFormat::Json,
                _ => ExportFormat::Markdown,
            };
            save(&store, &id, &ExportOptions { format, ..ExportOptions::default() }, &path)?;
            // The folder is known, and with it the name would hardly fit.
            Ok(SessionReply::Said(format!("Saved to {}", path.strip_prefix(here).unwrap_or(&path).display())))
        }
    }
}

/// `Fix the login, please` becomes `fix-the-login-please.md`.
fn file_name(title: &str) -> String {
    let letters = title.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>();
    let words: Vec<String> = letters.split_whitespace().take(8).map(str::to_lowercase).collect();
    let name = if words.is_empty() { "session".to_owned() } else { words.join("-") };
    format!("{}.md", name.chars().take(60).collect::<String>())
}
