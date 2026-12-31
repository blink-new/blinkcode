//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use blinkcode_config::Paths;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, ZeroRetention, short_names};
use blinkcode_protocol::ErrorKind;
use blinkcode_store::{ListQuery, SearchQuery, SessionSummary, Store};
use blinkcode_tui::{Choice, Help, Host, ServerOrder, SignedIn, Since, ThemeFile, Trusted};
use ignore::WalkBuilder;

use super::{changes, look, paying::Paying, trust::Waiting};
use crate::{
    headless::args::RunArgs,
    models, presence,
    session::{BLINK, may_be_shown, offered::offered, zero_retention},
};

/// Files are handed over in pieces of this size, so that the first ones can be shown early.
const PIECE: usize = 2_000;

pub struct Folder {
    path: PathBuf,
    waiting: Waiting,
    paying: Paying,
    args: RunArgs,
}

impl Folder {
    pub fn new(path: PathBuf, waiting: Waiting, paying: Paying, args: RunArgs) -> Self {
        Self { path, waiting, paying, args }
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
        self.waiting.status()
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

    fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        self.waiting.trust(which)
    }

    /// First those of Blink as this program knows them, at once. Then those of every provider that
    /// is set up, asked now: Blink's first, and each other one's together.
    fn models(&self, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        let cache = Paths::from_env().ok().map(|paths| paths.data.join("cache"));
        let known = Catalog::new(&Endpoint::blink().id, cache).list();
        let known: Vec<ModelInfo> = known.iter().map(|model| (**model).clone()).collect();
        let config = look::load(&self.path).ok();
        let fits = |model: &ModelInfo| {
            model.tools != Some(false) && config.as_ref().is_none_or(|config| may_be_shown(config, model))
        };
        let asks = config.as_ref().is_some_and(|config| zero_retention(config) != ZeroRetention::Off);
        let known = of_blink(known.into_iter().filter(fits).collect(), asks);
        let wanted = config.as_ref().map_or(&[][..], |config| &config.settings().model_picker);
        show(chosen(wanted, known.clone()), true);
        let asked = || {
            let config = config.clone()?;
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
            Some(runtime.block_on(offered(&self.args, &config)))
        };
        // Whoever has no key at all keeps the first list, to see what there is.
        let Some(all) = asked().filter(|all| all.iter().any(|one| !one.models.is_empty())) else {
            return show(chosen(wanted, known), false);
        };
        let mut list = Vec::new();
        for one in all {
            if one.provider == BLINK {
                list.extend(of_blink(
                    one.models.into_iter().map(|(_, model)| model).collect(),
                    one.asks_behind,
                ));
            } else {
                let place = (one.is_local, one.asks_behind);
                list.extend(one.models.into_iter().map(|(name, model)| choice(name, &model, place)));
            }
        }
        show(chosen(wanted, list), false);
    }
}

/// Only those the person wants to see, in their order. Nobody named any: all of them.
fn chosen(wanted: &[String], all: Vec<Choice>) -> Vec<Choice> {
    if wanted.is_empty() {
        return all;
    }
    let find =
        |name: &String| all.iter().find(|one| one.value == *name.strip_prefix("blink:").unwrap_or(name));
    wanted.iter().filter_map(find).cloned().collect()
}

/// The short names first, then the newest, which is what people look for.
fn of_blink(mut models: Vec<ModelInfo>, asks_behind: bool) -> Vec<Choice> {
    let place = (false, asks_behind);
    models.sort_by_key(|model| std::cmp::Reverse(model.released));
    let short = short_names().filter_map(|(short, full)| {
        let known = choice(String::new(), models.iter().find(|m| m.id == full)?, place);
        Some(Choice { value: short.to_owned(), detail: format!("{full}   {}", known.detail), ..known })
    });
    let all = models.iter().map(|model| choice(model.id.clone(), model, place));
    short.chain(all).collect()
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
fn choice(value: String, model: &ModelInfo, (is_local, asks_behind): (bool, bool)) -> Choice {
    let mut detail = Vec::new();
    detail.extend(models::window(model).map(|window| format!("{window} context")));
    detail.extend(models::price_or_place(model, is_local));
    if let Some(why) = &model.unavailable {
        detail.push(why.clone());
    }
    // The end is cut off where there is no room, so what isn't covered comes first.
    detail.extend(asks_behind.then(|| {
        "the gateway itself isn't covered; asks the providers behind it to keep nothing".to_owned()
    }));
    Choice { value, label: None, detail: detail.join("   "), is_blind: model.images == Some(false) }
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
