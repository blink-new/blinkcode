//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::Paths;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, short_names};
use blinkcode_protocol::{Keep, Secret};
use blinkcode_store::{ListQuery, LiveList, LiveSession, SearchQuery, SessionState, SessionSummary, Store};
use blinkcode_tui::{
    Beside, Choice, Group, Host, ServerOrder, SessionReply, SessionWish, Since, Spent, ThemeFile, Trusted,
    Who, dollars,
};
use ignore::WalkBuilder;

use super::{changes, look, trust::Waiting};
use crate::{models, presence, sessions};

/// Files are handed over in pieces of this size, so that the first ones can be shown early.
const PIECE: usize = 2_000;

/// So many sessions the list shows, those of other windows included.
const LISTED: usize = 30;

pub struct Folder {
    path: PathBuf,
    waiting: Waiting,
    /// What was read of the other sessions, so that each look reads only what is new.
    live: Mutex<Option<LiveList>>,
}

impl Folder {
    pub fn new(path: PathBuf, waiting: Waiting) -> Self {
        Self { path, waiting, live: Mutex::default() }
    }

    /// `~/code/orders`
    pub fn name(&self) -> String {
        let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
        match home.and_then(|home| Some(self.path.strip_prefix(home).ok()?.to_path_buf())) {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
            None => self.path.display().to_string(),
        }
    }

    pub fn branch(&self) -> Option<String> {
        branch(&self.path)
    }

    fn open_live(&self) -> Option<LiveList> {
        let store = Store::open(Paths::from_env().ok()?.data).ok()?;
        let project = store.project(&self.path).ok()?.id;
        Some(store.live(Some(project)))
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

    /// What the ignore files hide stays hidden, and so does `.git`. Other dotfiles are shown.
    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) {
        let mut piece = Vec::new();
        let walk = WalkBuilder::new(&self.path)
            .hidden(false)
            .require_git(false)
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

    fn stored(&self) -> Vec<Beside> {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        if live.is_none() {
            *live = self.open_live();
        }
        // A list that can't be read is an empty one, and the session goes on.
        let sessions = live.as_mut().and_then(|live| live.look(LISTED).ok()).unwrap_or_default();
        sessions.into_iter().filter(|session| !session.summary.title.is_empty()).map(beside).collect()
    }

    fn session(&self, wish: &SessionWish) -> Result<SessionReply, String> {
        sessions::fulfil(wish, self.waiting.session_id().as_deref(), &self.path)
    }

    fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        self.waiting.server(name, order)
    }

    fn status(&self) -> Vec<(String, String)> {
        self.waiting.status()
    }

    fn give_secret(&self, request_id: &str, given: Option<(Secret, Keep)>) -> Result<(), String> {
        self.waiting.give_secret(request_id, given)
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

    fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        self.waiting.trust(which)
    }

    /// The models of the Blink gateway as this program knows them, without asking anybody.
    fn models(&self) -> Vec<Choice> {
        let cache = Paths::from_env().ok().map(|paths| paths.data.join("cache"));
        let mut catalog = Catalog::new(&Endpoint::blink().id, cache.clone());
        // In the first session of all, the session fetches them while the person looks around.
        for _ in 0..FIRST_MODELS.as_millis() / LOOK_AGAIN.as_millis() {
            if catalog.age().is_some() {
                break;
            }
            std::thread::sleep(LOOK_AGAIN);
            catalog = Catalog::new(&Endpoint::blink().id, cache.clone());
        }
        let mut models = catalog.list();
        // The newest are what people look for.
        models.sort_by_key(|model| std::cmp::Reverse(model.released));
        let short = short_names().map(|(short, full)| {
            let Choice { detail, .. } = choice(&catalog.get(full));
            let detail = format!("{full}   {detail}");
            Choice { value: short.to_owned(), label: None, detail, is_blind: false }
        });
        let all = models.iter().filter(|model| model.tools != Some(false)).map(|model| choice(model));
        short.chain(all).collect()
    }
}

/// How long the first list of models may take, and how often to look for it. Without it there are
/// those that the program knows by itself.
const FIRST_MODELS: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// `Retry payments that time out   2 hours ago   $0.41`
fn beside(session: LiveSession) -> Beside {
    let LiveSession { summary, state, line, since, is_open, .. } = session;
    Beside {
        who: Who::Stored(summary.id.to_string()),
        title: summary.title,
        state: match state {
            SessionState::NeedsYou if is_open => Group::NeedsYou,
            SessionState::Works if is_open => Group::Working,
            SessionState::Stopped if is_open => Group::Failed,
            _ if is_open => Group::Done,
            _ => Group::Earlier,
        },
        line,
        since: since.filter(|_| is_open).unwrap_or(summary.used_at),
        spent: Spent { usd: summary.usd, has_unknown: false },
        is_new: false,
        is_elsewhere: is_open,
    }
}

fn earlier(session: &SessionSummary, said: Option<&str>) -> Choice {
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    let mut detail = ago(now.saturating_sub(session.used_at));
    match said.filter(|said| !said.trim().is_empty()) {
        Some(said) => detail.push_str(&format!("   {said}")),
        None if session.usd > 0.0 => detail.push_str(&format!("   {}", dollars(session.usd))),
        None => {}
    }
    Choice { value: session.id.to_string(), label: Some(session.title.clone()), detail, is_blind: false }
}

pub fn ago(ms: u64) -> String {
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
