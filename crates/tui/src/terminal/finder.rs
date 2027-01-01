//! Finds files for the list after `@`, away from the drawing thread.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use blinkcode_protocol::ErrorKind;

use super::inbox::{Inbox, Message};
use crate::{
    all_output::{AllOutput, End},
    app::RESULTS,
    changes::{Others, Since},
    commands::{Choice, SessionReply, SessionWish},
    fuzzy,
    hooks::HookRow,
    names,
    own_theme::ThemeFile,
    payer::{Help, SignedIn},
    rules_page::{RuleOrder, RuleRow, RuleTrouble},
    servers::{MoreServers, OtherServer, ServerOrder},
    settings::{Configured, Kept},
    trust::{HeldBack, Trusted},
    usage::{Known, News},
};

/// What the screen asks the rest of the program for. Calls come from background threads.
pub trait Host: Send + Sync {
    /// The files of the project, folders ending in `/`, as paths a person would type. Hand
    /// them over in pieces, and stop when `found` returns false. Gives back those that somebody
    /// has worked on lately, the newest first.
    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) -> Vec<String> {
        found(Vec::new());
        Vec::new()
    }

    /// What lies right in this folder, whose name ends in `/`, for somebody who typed it. Empty where
    /// [`Self::files`] has told of it already: only a home folder is never gone through.
    fn inside(&self, _folder: &str) -> Vec<String> {
        Vec::new()
    }

    /// The models to choose from, and what to say about each. Asked once, after the first frame.
    /// `show` takes what is known at once, with true when better ones are on their way, and then those.
    fn models(&self, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        show(Vec::new(), false);
    }

    /// Earlier sessions with these words in them, the last used first: those of this folder, or all. Its value
    /// names a session.
    fn sessions(&self, _query: &str, _everywhere: bool) -> Vec<Choice> {
        Vec::new()
    }

    /// What can be reviewed, each with how much it is. Its value is what stands behind `/review` for it, and
    /// one that ends with a space opens the next list.
    fn reviews(&self, _query: &str) -> Vec<Choice> {
        Vec::new()
    }

    /// Something about the session on the screen as a whole. The error is for the person.
    fn session(&self, _wish: &SessionWish) -> Result<SessionReply, String> {
        Err("There are no sessions here".into())
    }

    /// Show these parts in the line under the prompt, from now on.
    fn save_line(&self, _parts: &[String]) -> Result<(), String> {
        Err("There are no settings here".into())
    }

    /// What to tell the model, so that it writes a line like this.
    fn write_line(&self, _wish: &str) -> Result<String, String> {
        Err("There are no settings here".into())
    }

    /// The themes that lie in files, the person's before those of the project.
    fn themes(&self) -> Vec<ThemeFile> {
        Vec::new()
    }

    /// Names and values for `/status` that the screen doesn't know itself. Must not wait for
    /// the network.
    fn status(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Tell who pays and what the account says, and with `days` what was spent in the last ones. Each part as
    /// soon as it is known. It may wait for the network.
    fn usage(&self, _days: bool, _tell: &(dyn Fn(News) + Sync)) {}

    /// What was known the last time, for the first frame of that page. It is asked each time the page opens, and must
    /// not wait for anything.
    fn known_usage(&self) -> Option<Known> {
        None
    }

    /// Mark a model as one to have at hand, or no longer. `model` is the value of its choice.
    fn favorite(&self, _model: &str, _is_on: bool) -> Result<(), String> {
        Err("There are no settings here".into())
    }

    /// The settings of the page, as the files have them now.
    fn settings(&self) -> Kept {
        Kept::default()
    }

    /// Write `key=value` to the person's own file, or say why not.
    fn configure(&self, _change: &str) -> Result<Configured, String> {
        Err("There are no settings here".into())
    }

    /// The terminal came to the front, or went behind another window. Not every terminal says so.
    fn in_front(&self, _is_front: bool) {}

    /// The hooks as they are now, for `/hooks`.
    fn hooks(&self) -> Vec<HookRow> {
        Vec::new()
    }

    /// The rules as they count now, for `/permissions`.
    fn rules(&self) -> Vec<RuleRow> {
        Vec::new()
    }

    /// Add one, take one away or put it back, or say why not.
    fn change_rules(&self, _order: &RuleOrder) -> Result<(), RuleTrouble> {
        Err(RuleTrouble::Said("There are no rules here".into()))
    }

    /// The kinds of agents with what they are for: those of the person, and those that are always there.
    fn kinds(&self) -> [Vec<(String, String)>; 2] {
        Default::default()
    }

    /// All that a command printed, from its file and without keys. The error says what is wrong with the file, as in
    /// `is gone`.
    fn output(&self, _file: &str) -> Result<AllOutput, String> {
        Err("can't be read here".into())
    }

    /// The last bytes of the file that a command still writes to, without keys. The error says the same as above.
    fn end_of(&self, _file: &str, _most: u64) -> Result<End, String> {
        Err("can't be read here".into())
    }

    /// What changed in the folder, as Git writes it. `None` without Git. Never asked about a turn.
    fn changes(&self, _since: &Since) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// What there is beside the files of these names, which the session changed.
    fn others(&self, _ours: &HashSet<String>) -> Others {
        Others::Files(0)
    }

    /// The file with the person's own keys. Empty when there is none.
    fn shortcuts(&self) -> String {
        String::new()
    }

    /// The same of Claude Code. Only the keys that send count from it.
    fn keys_elsewhere(&self) -> String {
        String::new()
    }

    /// Keep that file.
    fn save_shortcuts(&self, _text: &str) -> Result<(), String> {
        Err("there is no place for them here".into())
    }

    /// Begin that file anew. Says where the old one is kept.
    fn reset_shortcuts(&self) -> Result<String, String> {
        Err("there is no place for them here".into())
    }

    /// Do this with a server of the session. Says what came of it.
    fn server(&self, _name: &str, _order: ServerOrder) -> Result<String, String> {
        Err("There are no servers here".into())
    }

    /// The servers of other tools, and some to begin with. Reads files and never the network. Ask again
    /// whenever the page opens.
    fn more_servers(&self) -> MoreServers {
        MoreServers::default()
    }

    /// Take these, as the person saw them: one that has changed since is refused by its name. Says what
    /// came of it, in both cases.
    fn take_servers(&self, _which: &[OtherServer]) -> Result<String, String> {
        Err("There are no servers here".into())
    }

    /// Keep what somebody chose for this session for new ones, too, or take it out of their settings. Gives a sentence about who decides for them
    /// when that is somebody else.
    fn keep_choice(&self, _choices: &[(&'static str, Option<String>)]) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// Keep a setting of the screen, such as `screen.theme`, for every session from now on.
    fn save(&self, _key: &str, _value: &str) -> Result<(), String> {
        Err("there are no settings here".into())
    }

    /// Sign in to Blink with the terminal that is given back meanwhile. `None` when the person
    /// cancelled. When another workspace would pay, nothing changes before
    /// [`Host::accept_payer`].
    fn sign_in(&self) -> Result<Option<SignedIn>, String> {
        Err("There is no sign-in here".into())
    }

    /// Show what other programs are set up with here and bring it over after a yes, in the terminal that is given back
    /// meanwhile.
    fn import(&self) {}

    /// Let the workspace pay that [`Host::sign_in`] named. Must not wait for the network.
    fn accept_payer(&self) {}

    /// Write from now on what the program does into a file. Gives words for the person, with its name.
    fn debug(&self) -> Result<String, String> {
        Err("There is no log here".into())
    }

    /// Forget the sign-in on this computer. No request goes out after it. Gives words for the
    /// person.
    fn sign_out(&self) -> Result<String, String> {
        Err("There is no sign-in here".into())
    }

    /// What helps after this error of a turn. `None` when nothing here can.
    fn help(&self, _kind: ErrorKind, _page: Option<String>) -> Option<Help> {
        None
    }

    /// Wait until there is more money than when the turn stopped. The error says why nobody waits
    /// any more; `None` means that [`Host::stop_waiting`] was called.
    fn await_money(&self) -> Option<Result<(), String>> {
        None
    }

    fn stop_waiting(&self) {}

    /// Ask whether the service answers by now. `None` when all is well.
    fn look_again(&self) -> Option<Help> {
        None
    }

    /// Let the person choose a model of another provider or one on this computer, with the terminal
    /// that is given back meanwhile. `true` when the session has to begin again with it.
    fn other_model(&self, _is_local: bool) -> Result<bool, String> {
        Err("There is no other model here".into())
    }

    /// What the empty prompt can suggest at the start. It may take a moment.
    fn idea(&self) -> Option<String> {
        None
    }

    /// What is known about tips from earlier sessions, and that one more has begun. `None` when nobody wants any. It
    /// may take a moment.
    fn tips(&self) -> Option<crate::tips::Known> {
        None
    }

    fn keep_tip(&self, _news: &crate::tips::News) {}

    /// Whether the one tip that asks for a star may come now. Only one window ever hears a yes, once.
    fn may_ask_for_star(&self) -> bool {
        false
    }

    /// How many guesses of the next prompt were not taken, one after the other, when a program ran here last.
    fn unwanted(&self) -> u32 {
        0
    }

    fn keep_unwanted(&self, _count: u32) {}

    /// For `/changelog`, in Markdown.
    fn changelog(&self) -> String {
        String::new()
    }

    /// What of the project waits for a yes right now. `None` when nothing new is known.
    fn held(&self) -> Option<HeldBack> {
        None
    }

    /// The person said yes to these, by their place in what [`super::Inbox::hold`] or [`Host::held`] gave.
    fn trust(&self, _which: &[usize]) -> Result<Trusted, String> {
        Err("Nothing can be trusted here".into())
    }
}

/// A list older than this is made again when the next one is opened.
const FRESH: Duration = Duration::from_secs(3);
/// While files are still being found, the list is searched again this often.
const AGAIN: Duration = Duration::from_millis(80);

pub struct Finder {
    host: Arc<dyn Host>,
    inbox: Inbox,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    files: Mutex<Files>,
    /// The newest question. Work for an older one stops.
    asked: AtomicU64,
    query: Mutex<String>,
}

#[derive(Default)]
struct Files {
    pieces: Vec<Arc<Vec<String>>>,
    /// Those that are offered only to somebody who asks for them.
    others: Vec<Arc<Vec<String>>>,
    lately: Vec<String>,
    is_reading: bool,
    read_at: Option<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Finder {
    pub fn new(host: Arc<dyn Host>, inbox: &Inbox) -> Self {
        Self { host, inbox: inbox.clone(), shared: Arc::default() }
    }

    pub fn ask(&self, asked: u64, query: String) {
        (*lock(&self.shared.query)).clone_from(&query);
        self.shared.asked.store(asked, Ordering::SeqCst);
        let mut files = lock(&self.shared.files);
        let is_old = files.read_at.is_none_or(|at| query.is_empty() && at.elapsed() > FRESH);
        if is_old && !files.is_reading {
            files.is_reading = true;
            let (host, inbox, shared) =
                (Arc::clone(&self.host), self.inbox.clone(), Arc::clone(&self.shared));
            spawn(move || read(&*host, &inbox, &shared));
        }
        // With nothing read yet, the reader gives the first answer.
        if files.read_at.is_some() || !files.pieces.is_empty() {
            let (host, inbox, shared) =
                (Arc::clone(&self.host), self.inbox.clone(), Arc::clone(&self.shared));
            drop(files);
            spawn(move || shared.search(&*host, &inbox, true));
        }
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    // Without a thread there is no list, and everything else goes on.
    let _ = thread::Builder::new().name("finder".into()).spawn(work);
}

fn read(host: &dyn Host, inbox: &Inbox, shared: &Shared) {
    let is_first_time = lock(&shared.files).read_at.is_none();
    let (mut pieces, mut others) = (Vec::new(), Vec::new());
    let mut searched = Instant::now();
    let lately = host.files(&mut |found| {
        let (usual, asked): (Vec<_>, Vec<_>) = found.into_iter().partition(|name| names::is_usual(name));
        pieces.push(Arc::new(usual));
        others.push(Arc::new(asked));
        if is_first_time && searched.elapsed() > AGAIN {
            let mut files = lock(&shared.files);
            files.pieces.clone_from(&pieces);
            files.others.clone_from(&others);
            drop(files);
            shared.search(host, inbox, false);
            searched = Instant::now();
        }
        true
    });
    *lock(&shared.files) = Files { pieces, others, lately, is_reading: false, read_at: Some(Instant::now()) };
    shared.search(host, inbox, false);
}

impl Shared {
    fn search(&self, host: &dyn Host, inbox: &Inbox, is_first: bool) {
        let asked = self.asked.load(Ordering::SeqCst);
        let query = lock(&self.query).clone();
        let (mut pieces, others, lately) = {
            let files = lock(&self.files);
            (files.pieces.clone(), files.others.clone(), files.lately.clone())
        };
        let is_stale = || self.asked.load(Ordering::SeqCst) != asked;
        if query.is_empty() {
            let all = pieces.iter().flat_map(|piece| piece.iter().map(String::as_str));
            let Some(files) = names::in_order(&lately, all, RESULTS, is_stale) else { return };
            return inbox.system(Message::Found { asked, files, is_first });
        }
        let folder = query.rfind('/').map(|end| host.inside(&query[..=end]));
        let mut inside = folder.unwrap_or_default();
        inside.retain(|name| names::is_usual(name) || names::is_asked_for(name, &query));
        if query.ends_with('/') && !inside.is_empty() {
            let all = inside.iter().map(String::as_str);
            let Some(files) = names::in_order(&[], all, RESULTS, is_stale) else { return };
            return inbox.system(Message::Found { asked, files, is_first });
        }
        pieces.push(Arc::new(inside));
        let usual = pieces.len();
        pieces.extend(others);
        // A dot alone means the names that begin with one, right there.
        if let Some(folder) = query.strip_suffix('.').filter(|to| to.is_empty() || to.ends_with('/')) {
            let begins = |name: &&str| name.strip_prefix(folder).is_some_and(|rest| rest.starts_with('.'));
            let is_offered = |name: &&str| names::is_usual(name) || names::is_asked_for(name, &query);
            let all = pieces.iter().flat_map(|piece| piece.iter().map(String::as_str));
            let all = all.filter(|name| begins(name) && is_offered(name));
            let Some(files) = names::in_order(&[], all, RESULTS, is_stale) else { return };
            if !files.is_empty() {
                return inbox.system(Message::Found { asked, files, is_first });
            }
        }
        let find = |only_dots: bool| {
            let files = pieces.iter().enumerate().flat_map(|(piece, names)| {
                // Nothing fits an empty name, and each keeps its number.
                let (is_usual, query) = (piece < usual, &query);
                let offered = move |name: &String| {
                    (is_usual || names::is_asked_for(name, query)) && (!only_dots || names::has_dot(name))
                };
                names.iter().map(move |name| if offered(name) { name.as_str() } else { "" })
            });
            fuzzy::best_files(&query, files, RESULTS, is_stale)
        };
        // With more after the dot they go first, too. Else it is the end of a name, such as `.ts`.
        let dots = if names::has_dot(&query) { find(true) } else { Some(Vec::new()) };
        let Some(found) = dots.and_then(|dots| if dots.is_empty() { find(false) } else { Some(dots) }) else {
            return;
        };
        let mut starts = Vec::new();
        let mut start = 0;
        for piece in &pieces {
            starts.push(start);
            start += piece.len();
        }
        let file = |index: usize| {
            let piece = starts.partition_point(|start| *start <= index) - 1;
            pieces[piece][index - starts[piece]].clone()
        };
        let files = found.into_iter().map(file).collect();
        inbox.system(Message::Found { asked, files, is_first });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Slow;

    impl Host for Slow {
        fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) -> Vec<String> {
            for piece in 0..20 {
                thread::sleep(Duration::from_millis(10));
                found((0..1_000).map(|n| format!("p{piece}/f{n}.rs")).collect());
            }
            Vec::new()
        }
    }

    /// TUI-241, TUI-323: answers come while files are still being found, and an older
    /// question never overwrites a newer one.
    #[test]
    fn results_come_early_and_in_order() {
        let inbox = Inbox::new();
        let finder = Finder::new(Arc::new(Slow), &inbox);
        finder.ask(1, "p".into());
        finder.ask(2, "p19/f999".into());
        let mut answers = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            for message in inbox.take(Some(Duration::from_millis(50)), false).system {
                if let Message::Found { asked, files, .. } = message {
                    answers.push((asked, files));
                }
            }
            if answers
                .last()
                .is_some_and(|(_, files)| files.first().is_some_and(|file| file == "p19/f999.rs"))
            {
                break;
            }
        }
        assert!(answers.len() > 1, "an answer before the last file was found");
        assert!(answers.iter().all(|(asked, _)| *asked == 2));
        assert_eq!(answers.last().unwrap().1[0], "p19/f999.rs");
    }
}
