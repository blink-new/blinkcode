//! The folder the person works in, as the screen shows it and finds files in it.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::ErrorKind as IoError,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::holds_a_home;
use blinkcode_config::Paths;
use blinkcode_models::{Catalog, Endpoint, ModelInfo, Prices, RECOMMENDED, ZeroRetention, short_names};
use blinkcode_protocol::{Effort, ErrorKind};
/// Read from its file: no program is started before the first frame.
pub use blinkcode_store::branch;
use blinkcode_store::{ListQuery, SearchQuery, SessionSummary, Store, open_output};
use blinkcode_tools::{stay_here, stays_here};
use blinkcode_tui::{
    AllOutput, Choice, End, HeldBack, Help, HookRow, Host, LookedAt, Looks, Model, MoreServers, OtherServer,
    Others, Price, RuleOrder, RuleRow, RuleTrouble, ServerOrder, SessionReply, SessionWish, Sessions,
    SignedIn, Since, ThemeFile, Trusted, is_usual_file,
    settings::{Configured, Kept},
    usage::{Known, News},
};
use ignore::WalkBuilder;

use super::{
    changes, favorites, ideas, look,
    model_list::{self, Ordered},
    news,
    paying::Paying,
    reviews, settings,
    trust::Waiting,
};
use crate::{
    debug_log,
    headless::args::RunArgs,
    import, models, out, presence, provider_key,
    session::{
        BLINK, may_be_shown,
        offered::{Offered, SoFar, offered},
        zero_retention,
    },
    sessions,
};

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
    args: RunArgs,
}

impl Folder {
    /// The name that somebody gave this session, or how it began.
    fn title_of(&self, id: &str) -> Option<String> {
        let store = Store::open(&Paths::from_env().ok()?.data).ok()?;
        let project = Some(store.project(&self.path).ok()?.id);
        let page = store.list(&ListQuery { project, ..ListQuery::default() }).ok()?;
        page.sessions.into_iter().find(|session| session.id.to_string() == id).map(|session| session.title)
    }

    pub fn new(path: PathBuf, waiting: Waiting, paying: Paying, args: RunArgs) -> Self {
        Self { path, waiting, paying, args }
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

impl Host for Folder {
    fn in_front(&self, is_front: bool) {
        presence::TERMINAL.set(is_front);
    }

    fn comes_back(&self) {
        presence::TERMINAL.is_used_again();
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
        let mut walk = WalkBuilder::new(&self.path);
        walk.hidden(false)
            .require_git(false)
            .ignore(hides)
            .git_ignore(hides)
            .git_exclude(hides)
            .git_global(hides)
            .parents(hides)
            .filter_entry(|entry| entry.file_name() != ".git" && stays_here(entry));
        stay_here(&mut walk, &self.path);
        let walk = walk.build();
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
    fn sessions(&self, query: &str, everywhere: bool) -> Sessions {
        let find = || {
            let store = Store::open(Paths::from_env().ok()?.data).ok()?;
            let here = store.project(&self.path).ok()?.id;
            let project = (!everywhere).then(|| here.clone());
            let earlier = |session: &SessionSummary, said: Option<&str>| {
                let folder = Some(&session.project).filter(|project| **project != here);
                let folder = folder.and_then(|project| store.project_path(project));
                earlier(session, folder, said, store.is_open(&session.id))
            };
            if query.trim().is_empty() {
                let page = store.list(&ListQuery { project, ..ListQuery::default() }).ok()?;
                return Some((page.sessions.iter().map(|one| earlier(one, None)).collect(), page.is_whole));
            }
            let query = SearchQuery { text: query.trim().into(), project, ..SearchQuery::default() };
            let hits = store.search(&query).ok()?;
            Some((hits.iter().map(|hit| earlier(&hit.session, Some(&hit.snippet))).collect(), true))
        };
        // A list that can't be read isn't whole, and the session goes on.
        let (mut found, is_whole): (Vec<Choice>, bool) = find().unwrap_or_default();
        // The one on the screen is no way to anywhere.
        let current = self.waiting.session_id();
        found.retain(|session| Some(&session.value) != current.as_ref());
        Sessions { found, is_whole }
    }

    fn session(&self, wish: &SessionWish) -> Result<SessionReply, String> {
        sessions::fulfil(wish, self.waiting.session_id().as_deref(), &self.path)
    }

    fn output(&self, file: &str) -> Result<AllOutput, String> {
        let masker = self.waiting.masker();
        let hide = |text: String| match masker.mask(&text) {
            Cow::Owned(hidden) => hidden,
            Cow::Borrowed(_) => text,
        };
        let read = open_output(Path::new(file)).and_then(|file| AllOutput::read(file, &hide));
        read.map_err(|error| what_is_wrong(&error))
    }

    fn end_of(&self, file: &str, most: u64) -> Result<End, String> {
        let masker = self.waiting.masker();
        let hide = |text: String| masker.mask(&text).into_owned();
        let read = open_output(Path::new(file)).and_then(|file| End::read(file, most, &hide));
        read.map_err(|error| what_is_wrong(&error))
    }

    fn changes(&self, since: &Since) -> Result<Option<String>, String> {
        changes::of(&self.path, since, self.waiting.is_trusted())
    }

    fn others(&self, ours: &HashSet<String>) -> Others {
        changes::others(&self.path, ours, self.waiting.is_trusted())
    }

    fn reviews(&self, query: &str) -> Vec<Choice> {
        reviews::list(&self.path, query, self.waiting.is_trusted())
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
            (*name, *value) = ("Come back".to_owned(), self.args.to_come_back(value));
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
            days.then(|| scope.spawn(|| tell(News::Week(self.paying.week()))));
            self.paying.usage(sign_in, !days, tell);
        });
    }

    fn known_usage(&self) -> Option<Known> {
        self.paying.known_usage()
    }

    fn favorite(&self, model: &str, is_on: bool) -> Result<(), String> {
        favorites::mark(model, is_on)
    }

    fn hooks(&self) -> Vec<HookRow> {
        self.waiting.hooks()
    }

    fn rules(&self) -> Vec<RuleRow> {
        self.waiting.rules()
    }

    fn change_rules(&self, order: &RuleOrder) -> Result<(), RuleTrouble> {
        self.waiting.change_rules(order)?;
        self.waiting.saved();
        Ok(())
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

    fn keep_choice(&self, choices: &[(&'static str, Option<String>)]) -> Result<Option<String>, String> {
        let whole = |(key, value): &(&'static str, Option<String>)| {
            let value = value.as_ref().map(|value| match *key {
                "model" => self.waiting.name_in_a_file(value),
                _ => value.clone(),
            });
            (*key, value)
        };
        settings::keep(&look::load(&self.path)?, &choices.iter().map(whole).collect::<Vec<_>>())
    }

    fn sign_in(&self) -> Result<Option<SignedIn>, String> {
        self.paying.sign_in()
    }

    fn import(&self) {
        import::in_a_session(&self.path);
    }

    fn accept_payer(&self) {
        self.paying.accept();
    }

    fn debug(&self) -> Result<String, String> {
        debug_log::start_now()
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

    /// First those of Blink as this program knows them, at once. Then those of every provider that
    /// is set up, asked now: Blink's first, and each other one's together.
    fn models(&self, looks: &Looks, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        let cache = Paths::from_env().ok().map(|paths| paths.data.join("cache"));
        let read = || Catalog::new(&Endpoint::blink().id, cache.clone());
        let config = look::load(&self.path).ok();
        let fits = |model: &ModelInfo| {
            model.tools != Some(false) && config.as_ref().is_none_or(|config| may_be_shown(config, model))
        };
        let asks = config.as_ref().is_some_and(|config| zero_retention(config) != ZeroRetention::Off);
        let wanted = config.as_ref().map_or(&[][..], |config| &config.settings().model_picker);
        let known = |catalog: &Catalog, marks: &Marks| {
            let models = catalog.list().iter().map(|model| (**model).clone()).filter(fits).collect();
            of_blink(models, asks, marks)
        };
        let set = config.as_ref().and_then(|config| config.settings().model.clone());
        let named = self.args.model.clone().into_iter().chain(set).chain(wanted.iter().cloned());
        let mut marks = Marks { named: named.collect(), favorites: favorites::all(), ..Marks::default() };
        let mut catalog = read();
        // Nobody waits for the sessions to be looked through.
        show(chosen(wanted, known(&catalog, &marks)), true);
        marks.used = used_lately();
        let (mut pause, mut is_first) = (FIRST_PAUSE, true);
        loop {
            let mut ask = || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
                // Keys may have come and gone in other windows. The names are asked for once more, and no key twice.
                if !is_first {
                    runtime.block_on(provider_key::look_again());
                }
                let mut tell = |so_far: SoFar<'_>| {
                    // Later there is the list of the round before, and nothing goes away from it meanwhile.
                    if is_first && so_far.offered.iter().any(|one| !one.models.is_empty()) {
                        let mut list =
                            if so_far.waits_for_blink { known(&catalog, &marks) } else { Vec::new() };
                        list.extend(of_all(so_far.offered, &marks));
                        show(chosen(wanted, list), true);
                    }
                };
                Some(runtime.block_on(offered(&self.args, config.as_ref()?, &mut tell)))
            };
            let all = ask().unwrap_or_default();
            // Somebody may have marked one meanwhile.
            marks.favorites = favorites::all();
            // Without an answer of Blink there are still the models the program knows by itself.
            let has_failed = all.iter().any(|one| one.provider == BLINK && one.problem.is_some());
            let has_models = all.iter().any(|one| !one.models.is_empty());
            // Whoever has no key at all keeps the first list, to see what there is.
            let list = if has_models { of_all(&all, &marks) } else { known(&catalog, &marks) };
            show(chosen(wanted, list), false);
            // On a bad line the one of the account still comes, from here or through the session that fetches it.
            let is_whole = (has_models && !has_failed) || catalog.age().is_some();
            let asked = Instant::now();
            loop {
                match looks.wait((!is_whole).then_some(pause)) {
                    LookedAt::Over => return,
                    LookedAt::Opened if is_whole && asked.elapsed() < FRESH => {}
                    LookedAt::Opened => {
                        pause = FIRST_PAUSE;
                        break;
                    }
                    LookedAt::StillOpen => {
                        pause = (pause * 2).min(LAST_PAUSE);
                        break;
                    }
                }
            }
            is_first = false;
            // It may be hours later.
            marks.used = used_lately();
            catalog = read();
        }
    }
}

/// What is known about the person's own choices, beside what the providers say.
#[derive(Default)]
struct Marks {
    /// In the last sessions, the newest first.
    used: Vec<String>,
    favorites: Vec<String>,
    /// In a file or in the command, so they are in the list whatever they are.
    named: Vec<String>,
}

impl Marks {
    fn has(list: &[String], id: &str) -> bool {
        list.iter().any(|known| known.strip_prefix("blink:").unwrap_or(known) == id)
    }

    fn names(&self, id: &str) -> bool {
        [&self.used, &self.favorites, &self.named].into_iter().any(|list| Self::has(list, id))
    }
}

fn of_all<'a>(all: impl IntoIterator<Item = &'a Offered>, marks: &Marks) -> Vec<Choice> {
    let mut list = Vec::new();
    for one in all {
        if one.provider == BLINK {
            let models = one.models.iter().map(|(_, model)| model.clone()).collect();
            list.extend(of_blink(models, one.asks_behind, marks));
        } else {
            let place = Place {
                provider: &one.provider,
                title: &one.title,
                own: Some(&one.own),
                is_local: one.is_local,
                asks_behind: one.asks_behind,
            };
            list.extend(of_another(&one.models, &place, marks));
        }
    }
    list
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

/// Only those the person wants to see, in their order. Nobody named any: all of them.
fn chosen(wanted: &[String], all: Vec<Choice>) -> Vec<Choice> {
    if wanted.is_empty() {
        return all;
    }
    let find =
        |name: &String| all.iter().find(|one| one.value == *name.strip_prefix("blink:").unwrap_or(name));
    let mut chosen: Vec<Choice> = wanted.iter().filter_map(find).cloned().collect();
    for model in chosen.iter_mut().filter_map(|choice| choice.model.as_mut()) {
        // They chose the order as well, so nothing goes before the others.
        (model.is_known, model.is_own, model.is_older) = (false, false, false);
        (model.good_for, model.maker, model.faster_than) = Default::default();
    }
    chosen
}

const SESSIONS_TO_LOOK_AT: usize = 20;
const MOST_USED: usize = 3;

/// Maker by maker, the newest first. A short name stands before the model it is for.
fn of_blink(mut models: Vec<ModelInfo>, asks_behind: bool, marks: &Marks) -> Vec<Choice> {
    let blink = Place { provider: BLINK, title: "", own: None, is_local: false, asks_behind };
    // The model behind a name that moves has a row of its own, and nobody needs the same one twice.
    models.retain(|model| {
        !model_list::is_for_later(&model.id) && (!model_list::is_moving(&model.id) || marks.names(&model.id))
    });
    let Ordered { models, old, faster_than } = model_list::by_maker(models);
    let marked = |model: &ModelInfo| {
        let mut choice = choice(&model.id, model, &blink);
        if let Some(about) = &mut choice.model {
            let lately = marks.used.iter().position(|id| *id == model.id);
            let recommended = RECOMMENDED.iter().position(|(id, _)| *id == model.id);
            about.maker = model_list::maker_name(&model.id);
            about.is_older = old.contains(&model.id);
            about.faster_than = faster_than.get(&model.id).cloned().unwrap_or_default();
            about.is_favorite = Marks::has(&marks.favorites, &model.id);
            about.is_known = lately.is_some();
            about.place = lately.or(recommended).unwrap_or_default();
            about.good_for = recommended.map(|at| RECOMMENDED[at].1).unwrap_or_default().into();
        }
        choice
    };
    let with_short = |model: &ModelInfo| {
        let whole = marked(model);
        // The first of two with the same id is the one that is shown, so it is the short one.
        let short = short_names().find(|(_, full)| *full == model.id).map(|(short, full)| Choice {
            value: short.to_owned(),
            detail: format!("{full}   {}", whole.detail),
            ..whole.clone()
        });
        short.into_iter().chain([whole])
    };
    models.iter().flat_map(with_short).collect()
}

/// Those of another provider stand under its name: whoever gets the words and the money counts more than the maker.
fn of_another(models: &[(String, ModelInfo)], place: &Place<'_>, marks: &Marks) -> Vec<Choice> {
    let maker = model_list::provider_name(place.title);
    let marked = |(name, model): &(String, ModelInfo)| {
        let mut choice = choice(name, model, place);
        if let Some(about) = &mut choice.model {
            let lately = marks.used.iter().position(|used| used == name);
            about.maker.clone_from(&maker);
            about.is_favorite = Marks::has(&marks.favorites, name);
            (about.is_known, about.place) = (lately.is_some(), lately.unwrap_or_default());
        }
        choice
    };
    models.iter().map(marked).collect()
}

/// Somebody has the list open and it isn't whole: it is asked for again after this long, and then after twice as long
/// each time. Never while nobody looks.
const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LAST_PAUSE: Duration = Duration::from_secs(60);
/// Who opens the list again so soon gets the same one. A program may have to print a key for a new one.
const FRESH: Duration = Duration::from_secs(60);

/// The name that somebody gave this session.
pub fn given_name(id: &str) -> Option<String> {
    let store = Store::open(Paths::from_env().ok()?.data).ok()?;
    let summary = store.summary(&id.parse().ok()?).ok()?;
    summary.named.then_some(summary.title)
}

/// `2 hours ago   ~/code/orders   3 prompts`, with the folder when it is another one. One that is open in another window
/// goes on here as a copy, so that stands in place of the time.
fn earlier(session: &SessionSummary, folder: Option<PathBuf>, said: Option<&str>, is_open: bool) -> Choice {
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    let mut detail =
        if is_open { "open in another window".into() } else { ago(now.saturating_sub(session.used_at)) };
    if let Some(folder) = folder {
        detail.push_str(&format!("   {}", name(&folder)));
    }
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

/// Who has a model, for what is said about it.
struct Place<'a> {
    provider: &'a str,
    /// What the person calls it. Empty for Blink.
    title: &'a str,
    /// The models they wrote into the settings for it.
    own: Option<&'a BTreeSet<String>>,
    /// It runs on this computer, where nothing has a price.
    is_local: bool,
    /// While `zeroRetention` is on: a gateway that asks the providers behind it.
    asks_behind: bool,
}

/// `1M context   $0.25 in, $1.00 out`. The value is what `--model` takes.
fn choice(value: &str, model: &ModelInfo, place: &Place<'_>) -> Choice {
    let mut detail = Vec::new();
    detail.extend(models::window(model).map(|window| format!("{window} context")));
    detail.extend(models::price_or_place(model, place.is_local));
    if let Some(why) = &model.unavailable {
        detail.push(why.clone());
    }
    detail.extend(place.asks_behind.then(|| format!("{NOT_COVERED}; {ASKS}")));
    Choice {
        value: value.to_owned(),
        label: None,
        detail: detail.join("   "),
        is_blind: model.images == Some(false),
        model: Some(facts(value, model, place)),
    }
}

/// The end is cut off where there is no room, so what isn't covered comes first.
const NOT_COVERED: &str = "the gateway itself isn't covered";
const ASKS: &str = "asks the providers behind it to keep nothing";

/// What the page to choose a model on says about it. Two providers can call theirs the same, so its id is the
/// one with the provider.
fn facts(id: &str, model: &ModelInfo, place: &Place<'_>) -> Model {
    let word = |word: &String| match word.as_str() {
        "none" => Some(Effort::Off),
        word => serde_json::from_value(word.into()).ok(),
    };
    let mut efforts: Vec<Effort> = model.efforts.iter().flatten().filter_map(word).collect();
    efforts.sort_unstable();
    let price = model.prices.as_ref().filter(|_| !place.is_local).map(|Prices { base, .. }| Price {
        read: base.input,
        cached: base.cache_read.unwrap_or(base.input),
        written: base.output,
    });
    let is_here = place.is_local && models::is_free(model);
    let about = match (model.images, model.pdfs) {
        _ if place.asks_behind => NOT_COVERED,
        _ if is_here => "on this computer",
        (Some(true), Some(true)) => "sees pictures and PDFs",
        (Some(true), _) => "sees pictures",
        (Some(false), _) => "sees no pictures",
        (None, _) => "",
    };
    let is_blink = place.provider == BLINK;
    let is_elsewhere = !is_blink && !place.is_local;
    let is_own = place.own.is_some_and(|own| own.contains(id));
    Model {
        // Two providers have the same model, so the name of one that isn't Blink's says whose it is. The person's own
        // stand under the name of their provider.
        name: if !(is_blink || is_own) || model.name.is_empty() { id.to_owned() } else { model.name.clone() },
        id: id.to_owned(),
        window: model.context_window,
        price,
        efforts,
        about: about.into(),
        host: if is_elsewhere { place.title.to_owned() } else { String::new() },
        provider: place.title.to_owned(),
        is_own,
        unavailable: model.unavailable.clone(),
        ..Model::default()
    }
}

/// The rest of a sentence that begins with the file.
fn what_is_wrong(error: &std::io::Error) -> String {
    match error.kind() {
        IoError::NotFound => "is gone".to_owned(),
        _ => format!("can't be read: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::{ago, branch, lately};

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

    /// STATE-207: this is read after every command, and a command can put a pipe there.
    #[cfg(unix)]
    #[test]
    fn a_pipe_in_place_of_the_branch_holds_up_nobody() {
        let folder = tempfile::tempdir().unwrap();
        let head = folder.path().join(".git/HEAD");
        std::fs::create_dir(folder.path().join(".git")).unwrap();
        std::fs::write(&head, "ref: refs/heads/look/one\n").unwrap();
        assert_eq!(branch(&folder.path().join("deep/er")).as_deref(), Some("look/one"));
        std::fs::remove_file(&head).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&head).status().unwrap().success());
        let (answer, answered) = std::sync::mpsc::channel();
        let path = folder.path().to_owned();
        std::thread::spawn(move || answer.send(branch(&path)));
        assert_eq!(answered.recv_timeout(Duration::from_secs(10)), Ok(None));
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
