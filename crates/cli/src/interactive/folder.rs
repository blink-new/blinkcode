//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_config::Paths;
use blinkcode_engine::StoppedCall;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, short_names};
use blinkcode_protocol::Access;
use blinkcode_store::{ListQuery, SearchQuery, SessionSummary, Store};
use blinkcode_tui::{Choice, Host, Since, Trusted};
use ignore::WalkBuilder;

use super::{changes, look, trust::Waiting};
use crate::{models, presence};

/// Files are handed over in pieces of this size, so that the first ones can be shown early.
const PIECE: usize = 2_000;

pub struct Folder {
    path: PathBuf,
    waiting: Waiting,
}

impl Folder {
    pub fn new(path: PathBuf, waiting: Waiting) -> Self {
        Self { path, waiting }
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

    fn stopped(&self, query: &str) -> Vec<Choice> {
        let words = query.to_lowercase();
        let row = |stopped: StoppedCall| Choice {
            value: stopped.event.to_string(),
            label: Some(in_a_line(&stopped)),
            detail: stopped.why,
            is_blind: false,
        };
        let fits = |choice: &Choice| {
            let text =
                format!("{} {}", choice.label.as_deref().unwrap_or_default(), choice.detail).to_lowercase();
            words.split_whitespace().all(|word| text.contains(word))
        };
        self.waiting.stopped_calls().into_iter().map(row).filter(fits).collect()
    }

    fn shortcuts(&self) -> String {
        look::shortcuts().and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default()
    }

    fn save_shortcuts(&self, text: &str) -> Result<(), String> {
        let file = look::shortcuts().ok_or("your home folder isn't known")?;
        look::replace(&file, text).map_err(|error| error.to_string())
    }

    fn status(&self) -> Vec<(String, String)> {
        self.waiting.status()
    }

    fn save(&self, key: &str, value: &str) -> Result<(), String> {
        look::save(&self.path, key, value)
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
    let short = short_names().map(|(short, full)| {
        let Choice { detail, .. } = choice(&catalog.get(full));
        let detail = format!("{full}   {detail}");
        Choice { value: short.to_owned(), label: None, detail, is_blind: false }
    });
    short.chain(models.iter().filter(|model| model.tools != Some(false)).map(|model| choice(model))).collect()
}

/// How long the first list of models may take, and how often to look for it. After that, those that
/// the program knows by itself are all there are.
const FIRST_MODELS: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// A call as the list shows it: enough to know it again. All of it stands in the question.
fn in_a_line(stopped: &StoppedCall) -> String {
    match &stopped.access {
        Access::Execute { command, .. } => command.clone(),
        _ => format!("{} {}", stopped.call.name, stopped.call.arguments),
    }
}

/// `Retry payments that time out   2 hours ago   $0.41`
fn earlier(session: &SessionSummary, said: Option<&str>) -> Choice {
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    let mut detail = ago(now.saturating_sub(session.used_at));
    match said.filter(|said| !said.trim().is_empty()) {
        Some(said) => detail.push_str(&format!("   {said}")),
        None if session.usd > 0.0 => detail.push_str(&format!("   ${:.2}", session.usd)),
        None => {}
    }
    Choice { value: session.id.to_string(), label: Some(session.title.clone()), detail, is_blind: false }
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
