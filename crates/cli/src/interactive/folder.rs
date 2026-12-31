//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    io::ErrorKind as IoError,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::holds_a_home;
use blinkcode_config::Paths;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, Prices, RECOMMENDED, short_names};
use blinkcode_protocol::{Effort, ErrorKind};
use blinkcode_store::{
    ForkPoint, ListQuery, NewSession, SearchQuery, SessionId, SessionSummary, Store, StoreError, open_output,
};
use blinkcode_tui::{
    AllOutput, Choice, HeldBack, Help, HookRow, Host, Model, MoreServers, OtherServer, Price, ServerOrder,
    SessionReply, SessionWish, SignedIn, Since, ThemeFile, Trusted, is_usual_file,
    settings::{Configured, Kept},
    usage::News,
};
use ignore::WalkBuilder;

use super::{changes, ideas, look, news, paying::Paying, settings, trust::Waiting};
use crate::{models, out, presence, usage::spent};

/// Files are handed over in pieces of this size, so that the first ones can be shown early.
const PIECE: usize = 2_000;
/// In a very large project only so many files are asked when they were changed.
const MOST_DATES: usize = 5_000;
/// A list that takes longer than this has enough to choose from.
const LONGEST_WALK: Duration = Duration::from_secs(10);

pub struct Folder {
    path: PathBuf,
    waiting: Waiting,
    paying: Paying,
}

impl Folder {
    /// The name that somebody gave this session, or how it began.
    fn title_of(&self, id: &str) -> Option<String> {
        let store = Store::open(&Paths::from_env().ok()?.data).ok()?;
        let project = Some(store.project(&self.path).ok()?.id);
        let page = store.list(&ListQuery { project, ..ListQuery::default() }).ok()?;
        page.sessions.into_iter().find(|session| session.id.to_string() == id).map(|session| session.title)
    }

    pub fn new(path: PathBuf, waiting: Waiting, paying: Paying) -> Self {
        Self { path, waiting, paying }
    }
}

/// What lies right in a folder, with `under` in front of each name. Nothing in it is opened or asked for: on a Mac
/// the system would bring up a question for the documents, the downloads and the like.
fn listed(folder: &Path, under: &str) -> Vec<(String, fs::DirEntry)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let name = |entry: fs::DirEntry| {
        let end = if entry.file_type().is_ok_and(|kind| kind.is_dir()) { "/" } else { "" };
        (format!("{under}{}{end}", entry.file_name().to_string_lossy()), entry)
    };
    entries.filter(|entry| entry.file_name() != ".git").map(name).collect()
}

/// The files that were changed last, the newest first, and then their folders. Many of one second came with a
/// checkout, and nobody has worked on those.
fn lately(mut changed: Vec<(SystemTime, String)>) -> Vec<String> {
    const TOGETHER: usize = 5;
    const MOST: usize = 3;
    let second =
        |at: &SystemTime| at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let mut count: HashMap<u64, usize> = HashMap::new();
    changed.iter().for_each(|(at, _)| *count.entry(second(at)).or_default() += 1);
    changed.retain(|(at, _)| count.get(&second(at)).is_some_and(|count| *count <= TOGETHER));
    changed.sort_unstable_by(|(one, first), (other, last)| other.cmp(one).then_with(|| first.cmp(last)));
    let mut names: Vec<String> = changed.into_iter().take(MOST).map(|(_, name)| name).collect();
    for at in 0..names.len() {
        let folder = names[at].rsplit_once('/').map(|(folder, _)| format!("{folder}/"));
        names.extend(folder.filter(|folder| !names.contains(folder)));
    }
    names
}

/// `~/code/orders`
pub fn name(path: &Path) -> String {
    let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
    match home.and_then(|home| Some(path.strip_prefix(home).ok()?.to_path_buf())) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

/// The Git branch, read from its file: no program is started before the first frame.
pub fn branch(path: &Path) -> Option<String> {
    let git = path.ancestors().map(|folder| folder.join(".git")).find(|git| git.exists())?;
    // In a worktree `.git` is a file that names the real folder.
    let git = match fs::read_to_string(&git) {
        Ok(text) => git.parent()?.join(text.strip_prefix("gitdir:")?.trim()),
        Err(_) => git,
    };
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    Some(head.strip_prefix("ref: refs/heads/").map_or_else(|| head.chars().take(8).collect(), str::to_owned))
}

impl Host for Folder {
    fn in_front(&self, is_front: bool) {
        presence::TERMINAL.set(is_front);
    }

    /// What the ignore files hide stays hidden unless the settings say otherwise, and `.git` always. The screen
    /// decides about other dotfiles.
    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) -> Vec<String> {
        if holds_a_home(&self.path) {
            let all = listed(&self.path, "");
            let ours = all.iter().filter(|(name, _)| !name.ends_with('/') && is_usual_file(name));
            let date = |(name, entry): &(String, fs::DirEntry)| {
                Some((entry.metadata().ok()?.modified().ok()?, name.clone()))
            };
            let changed = ours.take(MOST_DATES).filter_map(date).collect();
            found(all.into_iter().map(|(name, _)| name).collect());
            return lately(changed);
        }
        let mut piece = Vec::new();
        let mut changed = Vec::new();
        let began = Instant::now();
        let settings = look::load(&self.path).ok();
        let hides = settings.is_none_or(|all| all.settings().screen.respect_gitignore != Some(false));
        let walk = WalkBuilder::new(&self.path)
            .hidden(false)
            .require_git(false)
            .ignore(hides)
            .git_ignore(hides)
            .git_exclude(hides)
            .git_global(hides)
            .parents(hides)
            .filter_entry(|entry| entry.file_name() != ".git")
            .build();
        // A folder that can't be read has no files to offer.
        for entry in walk.flatten().take_while(|_| began.elapsed() < LONGEST_WALK) {
            let Ok(path) = entry.path().strip_prefix(&self.path) else { continue };
            if path.as_os_str().is_empty() {
                continue;
            }
            let mut name = path.display().to_string();
            if cfg!(windows) {
                name = name.replace('\\', "/");
            }
            if entry.file_type().is_some_and(|kind| kind.is_dir()) {
                name.push('/');
            } else if changed.len() < MOST_DATES
                && is_usual_file(&name)
                && let Some(at) = entry.metadata().ok().and_then(|about| about.modified().ok())
            {
                changed.push((at, name.clone()));
            }
            piece.push(name);
            if piece.len() == PIECE && !found(std::mem::take(&mut piece)) {
                return Vec::new();
            }
        }
        found(piece);
        lately(changed)
    }

    fn inside(&self, folder: &str) -> Vec<String> {
        let is_below = Path::new(folder).components().all(|part| matches!(part, Component::Normal(_)));
        if !is_below || !holds_a_home(&self.path) {
            return Vec::new();
        }
        listed(&self.path.join(folder), folder).into_iter().map(|(name, _)| name).collect()
    }

    /// Without words the last used ones, with words those in which they were said.
    fn sessions(&self, query: &str) -> Vec<Choice> {
        let find = || {
            let store = Store::open(Paths::from_env().ok()?.data).ok()?;
            let project = Some(store.project(&self.path).ok()?.id);
            if query.trim().is_empty() {
                let page = store.list(&ListQuery { project, ..ListQuery::default() }).ok()?;
                return Some(page.sessions.iter().map(|session| earlier(session, None)).collect());
            }
            let query = SearchQuery { text: query.trim().into(), project, limit: 0 };
            let hits = store.search(&query).ok()?;
            Some(hits.iter().map(|hit| earlier(&hit.session, Some(&hit.snippet))).collect())
        };
        // A list that can't be read is an empty one, and the session goes on. The one on the screen is no way
        // to anywhere.
        let mut found: Vec<Choice> = find().unwrap_or_default();
        let current = self.waiting.session_id();
        found.retain(|session| Some(&session.value) != current.as_ref());
        found
    }

    fn session(&self, wish: &SessionWish) -> Result<SessionReply, String> {
        let store = || Store::open(Paths::from_env().map_err(|error| error.to_string())?.data).map_err(said);
        let current = |store: &Store| {
            let id = self.waiting.session_id().and_then(|id| id.parse::<SessionId>().ok());
            id.filter(|id| store.read(id).is_ok()).ok_or("Nothing was saved yet. Say something first")
        };
        match wish {
            SessionWish::Open(text) => session_named(text, &self.path)
                .map(SessionReply::Go)
                .map_err(|why| format!("{why}. /resume and a space lists them")),
            SessionWish::Fork => {
                let store = store()?;
                let id = current(&store)?;
                let title = store.name_of_copy(&id).ok();
                let new = NewSession { cwd: self.path.clone(), title, ..NewSession::default() };
                let copy = store.fork(&id, ForkPoint::End, new).map_err(said)?;
                Ok(SessionReply::Go(copy.id().to_string()))
            }
            SessionWish::Rename(name) => {
                let store = store()?;
                store.rename(&current(&store)?, name).map_err(said)?;
                Ok(SessionReply::Said(format!("It is called “{name}” now")))
            }
        }
    }

    fn output(&self, file: &str) -> Result<AllOutput, String> {
        let masker = self.waiting.masker();
        let hide = |text: String| match masker.mask(&text) {
            Cow::Owned(hidden) => hidden,
            Cow::Borrowed(_) => text,
        };
        let read = open_output(Path::new(file)).and_then(|file| AllOutput::read(file, &hide));
        read.map_err(|error| match error.kind() {
            IoError::NotFound => "is gone".to_owned(),
            _ => format!("can't be read: {error}"),
        })
    }

    fn changes(&self, since: &Since) -> Result<Option<String>, String> {
        changes::of(&self.path, since)
    }

    fn shortcuts(&self) -> String {
        look::shortcuts().and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default()
    }

    fn save_shortcuts(&self, text: &str) -> Result<(), String> {
        let file = look::shortcuts().ok_or("your home folder isn't known")?;
        look::replace(&file, text).map_err(|error| error.to_string())
    }

    fn reset_shortcuts(&self) -> Result<String, String> {
        let file = look::shortcuts().ok_or("your home folder isn't known")?;
        let old = file.with_file_name("keys.old.json");
        let text = fs::read_to_string(&file).map_err(|error| error.to_string())?;
        look::replace(&old, &text)
            .and_then(|()| look::replace(&file, "{}\n"))
            .map_err(|error| error.to_string())?;
        Ok(out::short(&old.display().to_string()))
    }

    fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        self.waiting.desk()?.do_this(name, order)
    }

    fn more_servers(&self) -> MoreServers {
        self.waiting.desk().map(|desk| desk.more()).unwrap_or_default()
    }

    fn take_servers(&self, which: &[OtherServer]) -> Result<String, String> {
        self.waiting.desk()?.take(which)
    }

    fn status(&self) -> Vec<(String, String)> {
        let mut rows = self.waiting.status();
        let title = rows.iter().find(|(name, _)| name == "Session").and_then(|(_, id)| self.title_of(id));
        // The id is what one types to come back, so it stands in the command that does it.
        for (name, value) in rows.iter_mut().filter(|(name, _)| name == "Session") {
            (*name, *value) = ("Come back".to_owned(), format!("blinkcode --resume {value}"));
        }
        rows.splice(0..0, title.map(|title| ("Session".to_owned(), title)));
        rows
    }

    /// The files are on this computer, so nobody waits for the network to see them.
    fn usage(&self, days: bool, tell: &(dyn Fn(News) + Sync)) {
        let sign_in = || {
            let known = self.waiting.status().into_iter().find(|(name, _)| name == "Sign-in");
            known.map(|(_, value)| value).unwrap_or_default()
        };
        std::thread::scope(|scope| {
            days.then(|| scope.spawn(|| tell(News::Week(spent::week()))));
            self.paying.usage(sign_in, tell);
        });
    }

    fn hooks(&self) -> Vec<HookRow> {
        self.waiting.hooks()
    }

    fn settings(&self) -> Kept {
        look::load(&self.path).map(|config| settings::kept(&config)).unwrap_or_default()
    }

    fn configure(&self, change: &str) -> Result<Configured, String> {
        let done = settings::configure(&look::load(&self.path)?, change)?;
        self.waiting.saved();
        Ok(done)
    }

    fn kinds(&self) -> [Vec<(String, String)>; 2] {
        self.waiting.kinds()
    }

    fn save_line(&self, parts: &[String]) -> Result<(), String> {
        look::save_line(&self.path, parts)?;
        self.waiting.saved();
        Ok(())
    }

    fn write_line(&self, wish: &str) -> Result<String, String> {
        look::line_prompt(&self.path, wish)
    }

    fn themes(&self) -> Vec<ThemeFile> {
        look::load(&self.path).map(|config| look::themes(&config)).unwrap_or_default()
    }

    fn save(&self, key: &str, value: &str) -> Result<(), String> {
        look::save(&self.path, key, value)
    }

    fn keep_choice(&self, choices: &[(&'static str, String)]) -> Result<Option<String>, String> {
        settings::keep(&look::load(&self.path)?, &self.waiting.provider(), choices)
    }

    fn sign_in(&self) -> Result<Option<SignedIn>, String> {
        self.paying.sign_in()
    }

    fn accept_payer(&self) {
        self.paying.accept();
    }

    fn sign_out(&self) -> Result<String, String> {
        self.paying.sign_out()
    }

    fn help(&self, kind: ErrorKind, page: Option<String>) -> Option<Help> {
        self.paying.help(kind, page)
    }

    fn await_money(&self) -> Option<Result<(), String>> {
        self.paying.money()
    }

    fn stop_waiting(&self) {
        self.paying.stop_waiting();
    }

    fn look_again(&self) -> Option<Help> {
        self.paying.look_again()
    }

    fn other_model(&self, is_local: bool) -> Result<bool, String> {
        self.paying.other_model(is_local)
    }

    fn idea(&self) -> Option<String> {
        Some(ideas::about(&self.path))
    }

    fn changelog(&self) -> String {
        news::all()
    }

    fn held(&self) -> Option<HeldBack> {
        self.waiting.now()
    }

    fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        self.waiting.trust(which)
    }

    /// The models of the Blink gateway as this program knows them, without asking anybody.
    fn models(&self, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        let cache = Paths::from_env().ok().map(|paths| paths.data.join("cache"));
        let read = || Catalog::new(&Endpoint::blink().id, cache.clone());
        let mut catalog = read();
        if catalog.age().is_none() {
            // In the first session of all, the session fetches them while the person looks around.
            show(choices(&catalog, &[]), true);
            let begun = Instant::now();
            let mut pause = LOOK_AGAIN;
            while catalog.age().is_none() && begun.elapsed() < LAST_LOOK {
                std::thread::sleep(pause);
                if pause == LOOK_AGAIN && begun.elapsed() > FIRST_MODELS {
                    // Nobody is told to wait any more. On a slow line they still come.
                    show(choices(&catalog, &used_lately()), false);
                    pause = LOOK_LATER;
                }
                catalog = read();
            }
        }
        // Nobody waits for the sessions to be looked through.
        show(choices(&catalog, &[]), false);
        show(choices(&catalog, &used_lately()), false);
    }
}

/// The models of the last sessions, the newest first, each once. In every folder.
fn used_lately() -> Vec<String> {
    let find = || {
        let store = Store::open(Paths::from_env().ok()?.data).ok()?;
        Some(store.list(&ListQuery { limit: SESSIONS_TO_LOOK_AT, ..ListQuery::default() }).ok()?.sessions)
    };
    let mut used: Vec<String> = Vec::new();
    for model in find().unwrap_or_default().into_iter().filter_map(|session| session.model) {
        if used.len() < MOST_USED && !used.contains(&model) {
            used.push(model);
        }
    }
    used
}

const SESSIONS_TO_LOOK_AT: usize = 20;
const MOST_USED: usize = 3;

/// First those used lately, then the recommended ones in their order, then all others, the newest first.
fn choices(catalog: &Catalog, used: &[String]) -> Vec<Choice> {
    let mut models = catalog.list();
    let place = |id: &str| RECOMMENDED.iter().position(|(known, _)| *known == id).unwrap_or(usize::MAX);
    // Dearer ones that answer faster, and names that move, such as `~zai/glm-latest`, stand behind the others.
    let is_other_name = |id: &str| id.contains(':') || id.ends_with("-fast") || id.starts_with('~');
    models.sort_by_key(|model| {
        let lately = used.iter().position(|id| *id == model.id).unwrap_or(usize::MAX);
        let is_other = is_other_name(&model.id);
        (lately, place(&model.id), is_other, std::cmp::Reverse(model.released))
    });
    // One such as `:batch` answers hours later, and nobody means it here.
    let is_for_later = |id: &str| id.ends_with(":batch") || id.ends_with("-batch");
    models.retain(|model| model.tools != Some(false) && !is_for_later(&model.id));
    // A short name stands there only when its model does.
    let short = short_names().filter_map(|(short, full)| {
        let known = choice(models.iter().find(|model| model.id == full)?);
        Some(Choice { value: short.to_owned(), detail: format!("{full}   {}", known.detail), ..known })
    });
    let short: Vec<Choice> = short.collect();
    let named =
        |model: &ModelInfo| short.iter().find(|short| short.model.as_ref().is_some_and(|m| m.id == model.id));
    // The first of two with the same id is the one that is shown, so it is the short one.
    let mut all: Vec<Choice> =
        models.iter().flat_map(|model| named(model).cloned().into_iter().chain([choice(model)])).collect();
    for model in all.iter_mut().filter_map(|choice| choice.model.as_mut()) {
        model.is_known = used.contains(&model.id);
        let good_for = RECOMMENDED.iter().find(|(id, _)| *id == model.id).map(|(_, what)| *what);
        model.good_for = good_for.unwrap_or_default().into();
    }
    all
}

/// So long the screen says that the first list of models is still coming, and so often somebody looks for it.
/// After that they look less often, and in the end no more: a session asks for the list once and gives up after 20
/// seconds, and each session on the screen has a search of its own.
const FIRST_MODELS: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
const LOOK_LATER: Duration = Duration::from_secs(2);
const LAST_LOOK: Duration = Duration::from_secs(2 * 60);

/// `Retry payments that time out   2 hours ago   $0.41`
fn said(error: StoreError) -> String {
    format!("It didn't work: {error}")
}

/// The id of the session that a person means.
pub fn session_named(text: &str, here: &Path) -> Result<String, String> {
    let data = Paths::from_env().map_err(|error| error.to_string())?.data;
    let found = Store::open(data).and_then(|store| {
        let project = store.project(here)?.id;
        store.find(text, Some(&project))
    });
    found.map(|id| id.to_string()).map_err(|error| match error {
        StoreError::NoSuchSession(_) | StoreError::BadSessionId(_) => {
            format!("No session is called “{text}”")
        }
        StoreError::AmbiguousName(_) => format!("More than one session is called “{text}”"),
        error => format!("It can't be opened: {error}"),
    })
}

/// Whether there is a session to go on with in this folder.
pub fn has_sessions(here: &Path) -> bool {
    let latest = || {
        let store = Store::open(Paths::from_env().ok()?.data).ok()?;
        store.latest(&store.project(here).ok()?.id).ok()
    };
    // What can't be read is told by whoever opens it.
    latest().is_none_or(|latest| latest.is_some())
}

fn earlier(session: &SessionSummary, said: Option<&str>) -> Choice {
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    let mut detail = ago(now.saturating_sub(session.used_at));
    if let Some(said) = said.filter(|said| !said.trim().is_empty()) {
        detail.push_str(&format!("   {said}"));
    } else if session.prompts > 0 {
        detail.push_str(&format!(
            "   {} prompt{}",
            session.prompts,
            if session.prompts == 1 { "" } else { "s" }
        ));
    }
    Choice { value: session.id.to_string(), label: Some(session.title.clone()), detail, ..Choice::default() }
}

fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (count, what) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1_440 => (minutes / 60, "hour"),
        _ => (minutes / 1_440, "day"),
    };
    format!("{count} {what}{} ago", if count == 1 { "" } else { "s" })
}

/// `1M context   $0.25 in, $1.00 out`
fn choice(model: &ModelInfo) -> Choice {
    let mut detail = Vec::new();
    detail.extend(models::window(model).map(|window| format!("{window} context")));
    detail.extend(models::price(model));
    if let Some(why) = &model.unavailable {
        detail.push(why.clone());
    }
    Choice {
        value: model.id.clone(),
        label: None,
        detail: detail.join("   "),
        is_blind: model.images == Some(false),
        model: Some(facts(model)),
    }
}

/// What the page to choose a model on says about it.
fn facts(model: &ModelInfo) -> Model {
    let word = |word: &String| match word.as_str() {
        "none" => Some(Effort::Off),
        word => serde_json::from_value(word.into()).ok(),
    };
    let mut efforts: Vec<Effort> = model.efforts.iter().flatten().filter_map(word).collect();
    efforts.sort_unstable();
    let price = model.prices.as_ref().map(|Prices { base, .. }| Price {
        read: base.input,
        cached: base.cache_read.unwrap_or(base.input),
        written: base.output,
    });
    let about = match (model.images, model.pdfs) {
        (Some(true), Some(true)) => "sees pictures and PDFs",
        (Some(true), _) => "sees pictures",
        (Some(false), _) => "sees no pictures",
        (None, _) => "",
    };
    Model {
        name: if model.name.is_empty() { model.id.clone() } else { model.name.clone() },
        id: model.id.clone(),
        window: model.context_window,
        price,
        efforts,
        about: about.into(),
        unavailable: model.unavailable.clone(),
        ..Model::default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::{ago, lately};

    /// 2F11
    #[test]
    fn what_was_worked_on_last_is_known_by_its_date() {
        let at = |seconds: u64, name: &str| {
            (SystemTime::UNIX_EPOCH + Duration::from_secs(seconds), name.to_owned())
        };
        let mut files: Vec<_> = (0..40).map(|n| at(500, &format!("lib/{n}.js"))).collect();
        assert!(lately(files.clone()).is_empty(), "a checkout is nobody's work");
        files.extend([
            at(90, "old.md"),
            at(600, "test/a/x.js"),
            at(700, "lib/new.js"),
            at(650, "test/a/y.js"),
        ]);
        assert_eq!(lately(files), ["lib/new.js", "test/a/y.js", "test/a/x.js", "lib/", "test/a/"]);
        assert_eq!(lately(vec![at(1, "a.txt")]), ["a.txt"]);
    }

    #[test]
    fn time_is_said_in_words() {
        let minute = 60_000;
        let cases = [
            (0, "just now"),
            (minute, "1 minute ago"),
            (59 * minute, "59 minutes ago"),
            (60 * minute, "1 hour ago"),
            (47 * 60 * minute, "1 day ago"),
            (48 * 60 * minute, "2 days ago"),
        ];
        for (ms, said) in cases {
            assert_eq!(ago(ms), said);
        }
    }
}
