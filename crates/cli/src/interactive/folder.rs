//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_config::Paths;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, Prices, short_names};
use blinkcode_protocol::{Effort, ErrorKind};
use blinkcode_store::{
    ForkPoint, ListQuery, NewSession, SearchQuery, SessionId, SessionSummary, Store, StoreError,
};
use blinkcode_tui::{
    Choice, HeldBack, Help, Host, Model, Price, ServerOrder, SessionReply, SessionWish, SignedIn, Since,
    ThemeFile, Trusted,
    settings::{Configured, Kept},
    usage::News,
};
use ignore::WalkBuilder;

use super::{changes, ideas, look, news, paying::Paying, settings, trust::Waiting};
use crate::{models, presence, usage::spent};

/// Files are handed over in pieces of this size, so that the first ones can be shown early.
const PIECE: usize = 2_000;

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

    /// What the ignore files hide stays hidden unless the settings say otherwise, and `.git` always. Other dotfiles are shown.
    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) {
        let mut piece = Vec::new();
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
        for entry in walk.flatten() {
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
            }
            piece.push(name);
            if piece.len() == PIECE && !found(std::mem::take(&mut piece)) {
                return;
            }
        }
        found(piece);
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
        // A list that can't be read is an empty one, and the session goes on.
        find().unwrap_or_default()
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
                let new = NewSession { cwd: self.path.clone(), ..NewSession::default() };
                let copy = store.fork(&current(&store)?, ForkPoint::End, new).map_err(said)?;
                Ok(SessionReply::Go(copy.id().to_string()))
            }
            SessionWish::Rename(name) => {
                let store = store()?;
                store.rename(&current(&store)?, name).map_err(said)?;
                Ok(SessionReply::Said(format!("It is called “{name}” now")))
            }
        }
    }

    fn changes(&self, since: &Since) -> Result<String, String> {
        changes::of(&self.path, since)
    }

    fn shortcuts(&self) -> String {
        look::shortcuts().and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default()
    }

    fn save_shortcuts(&self, text: &str) -> Result<(), String> {
        let file = look::shortcuts().ok_or("your home folder isn't known")?;
        look::replace(&file, text).map_err(|error| error.to_string())
    }

    fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        self.waiting.server(name, order)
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

    fn hooks(&self) -> Vec<(String, String)> {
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
            show(choices(&catalog), true);
            for _ in 0..FIRST_MODELS.as_millis() / LOOK_AGAIN.as_millis() {
                std::thread::sleep(LOOK_AGAIN);
                catalog = read();
                if catalog.age().is_some() {
                    break;
                }
            }
        }
        show(choices(&catalog), false);
    }
}

fn choices(catalog: &Catalog) -> Vec<Choice> {
    let mut models = catalog.list();
    // The newest are what people look for.
    models.sort_by_key(|model| std::cmp::Reverse(model.released));
    // A route such as `:batch` answers hours later, and nobody means it here.
    models.retain(|model| model.tools != Some(false) && !model.id.ends_with(":batch"));
    // A short name stands there only when its model does.
    let short = short_names().filter_map(|(short, full)| {
        let known = choice(models.iter().find(|model| model.id == full)?);
        Some(Choice { value: short.to_owned(), detail: format!("{full}   {}", known.detail), ..known })
    });
    let short: Vec<Choice> = short.collect();
    short.into_iter().chain(models.iter().map(|model| choice(model))).collect()
}

/// How long the first list of models may take, and how often to look for it. After that, those that
/// the program knows by itself are all there are.
const FIRST_MODELS: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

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
        model: Some(facts(model, &Endpoint::blink())),
    }
}

/// What the page to choose a model on says about it.
fn facts(model: &ModelInfo, endpoint: &Endpoint) -> Model {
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
    let host = endpoint.base_url.split("://").last().and_then(|rest| rest.split('/').next());
    Model {
        name: if model.name.is_empty() { model.id.clone() } else { model.name.clone() },
        id: model.id.clone(),
        window: model.context_window,
        price,
        efforts,
        about: about.into(),
        host: host.unwrap_or_default().into(),
        unavailable: model.unavailable.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::ago;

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
