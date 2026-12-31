//! Finds files for the list after `@`, away from the drawing thread.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use blinkcode_protocol::{ErrorKind, Keep, Secret};

use super::inbox::{Inbox, Message};
use crate::{
    app::RESULTS,
    changes::Since,
    commands::{Choice, SessionReply, SessionWish},
    fuzzy,
    held_secrets::HeldSecret,
    hooks::HookRow,
    keep_key::FindsKeys,
    own_theme::ThemeFile,
    payer::{Help, SignedIn},
    servers::{MoreServers, OtherServer, ServerOrder},
    settings::{Configured, Kept},
    trust::{HeldBack, Trusted},
    usage::News,
};

/// What the screen asks the rest of the program for. Calls come from background threads.
pub trait Host: Send + Sync {
    /// The files of the project, folders ending in `/`, as paths a person would type. Hand
    /// them over in pieces, and stop when `found` returns false.
    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) {
        found(Vec::new());
    }

    /// The models to choose from, and what to say about each. Asked once, after the first frame.
    /// `show` takes what is known at once, with true when better ones are on their way, and then those.
    fn models(&self, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        show(Vec::new(), false);
    }

    /// Earlier sessions with these words in them, the last used first. Its value names a session.
    fn sessions(&self, _query: &str) -> Vec<Choice> {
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

    /// The kinds of agents with what they are for: those of the person, and those that are always there.
    fn kinds(&self) -> [Vec<(String, String)>; 2] {
        Default::default()
    }

    /// What changed in the folder, as Git writes it. Never asked about a turn.
    fn changes(&self, _since: &Since) -> Result<String, String> {
        Err("There is no repository here".into())
    }

    /// The file with the person's own keys. Empty when there is none.
    fn shortcuts(&self) -> String {
        String::new()
    }

    /// Keep that file.
    fn save_shortcuts(&self, _text: &str) -> Result<(), String> {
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

    /// Let the workspace pay that [`Host::sign_in`] named. Must not wait for the network.
    fn accept_payer(&self) {}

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

    /// For `/changelog`, in Markdown.
    fn changelog(&self) -> String {
        String::new()
    }

    /// What of the project waits for a yes right now. `None` when nothing new is known.
    fn held(&self) -> Option<HeldBack> {
        None
    }

    /// What the person typed on the card of this request, and for how long, or `None` for a no. Nothing else
    /// has the value.
    fn give_secret(&self, _request_id: &str, _given: Option<(Secret, Keep)>) -> Result<(), String> {
        Err("There is nobody here to give it to".into())
    }

    /// How a key is known in a prompt.
    fn finds_keys(&self) -> FindsKeys {
        |_| Vec::new()
    }

    /// Keep a key that stood in a prompt, until the session ends. Every command that wants it is a question.
    fn add_secret(&self, _name: &str, _value: Secret) -> Result<(), String> {
        Err("There is no place here to keep it".into())
    }

    /// The secrets of this session, without their values.
    fn secrets(&self) -> Result<Vec<HeldSecret>, String> {
        Ok(Vec::new())
    }

    /// Take one away, from the keychain too.
    fn forget_secret(&self, _name: &str) -> Result<(), String> {
        Err("It isn't there any more".into())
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
            let (inbox, shared) = (self.inbox.clone(), Arc::clone(&self.shared));
            drop(files);
            spawn(move || shared.search(&inbox, true));
        }
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    // Without a thread there is no list, and everything else goes on.
    let _ = thread::Builder::new().name("finder".into()).spawn(work);
}

fn read(host: &dyn Host, inbox: &Inbox, shared: &Shared) {
    let is_first_time = lock(&shared.files).read_at.is_none();
    let mut pieces = Vec::new();
    let mut searched = Instant::now();
    host.files(&mut |found| {
        pieces.push(Arc::new(found));
        if is_first_time && searched.elapsed() > AGAIN {
            lock(&shared.files).pieces.clone_from(&pieces);
            shared.search(inbox, false);
            searched = Instant::now();
        }
        true
    });
    {
        let mut files = lock(&shared.files);
        (files.pieces, files.is_reading, files.read_at) = (pieces, false, Some(Instant::now()));
    }
    shared.search(inbox, false);
}

impl Shared {
    fn search(&self, inbox: &Inbox, is_first: bool) {
        let asked = self.asked.load(Ordering::SeqCst);
        let query = lock(&self.query).clone();
        let pieces = lock(&self.files).pieces.clone();
        let files = || pieces.iter().flat_map(|piece| piece.iter().map(String::as_str));
        let is_stale = || self.asked.load(Ordering::SeqCst) != asked;
        let Some(found) = fuzzy::best(&query, files(), RESULTS, is_stale) else { return };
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
        fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) {
            for piece in 0..20 {
                thread::sleep(Duration::from_millis(10));
                found((0..1_000).map(|n| format!("p{piece}/f{n}.rs")).collect());
            }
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
