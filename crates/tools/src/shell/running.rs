//! Commands that run, each driven by a task of its own.

use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use blinkcode_api::{CommandOutput, LetGo, RunningCommand, SessionHost, Unreached};
use blinkcode_protocol::{MaskStream, Masker, Secret};
use memchr::memmem::Finder;
use regex::Regex;
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, MissedTickBehavior},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use super::{
    STEP,
    beside::{Beside, Place},
    clean::{Cleaner, Found},
    output::{Gap, Output},
};
use crate::tool::{floor, lock};

/// How long a command gets to end by itself when it is stopped.
const GRACE: Duration = Duration::from_secs(2);
/// Until it is told how a stopped command ended, at worst: the time it gets, the time in which the
/// system ends one that refuses, another look for one that is stuck there, and its last words.
pub const STOPPED_WITHIN: Duration = Duration::from_secs(3 * GRACE.as_secs() + 2);
/// Output that arrives this long after the shell has ended belongs to something it left behind.
const LAST_WORDS: Duration = Duration::from_millis(150);
/// More than a pipe and the queue behind it can hold.
const MOST_UNDERWAY: usize = 8 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(50);
/// Live text for the screen beyond this in one tick is dropped: nobody can read it.
const LIVE_PER_TICK: usize = 16 * 1024;
/// Matching lines this close together wake the model once.
const TOGETHER: Duration = Duration::from_millis(500);
/// A chatty command wakes the model this many times, then only every 20 seconds.
const PROMPT_NOTES: u32 = 10;
const BETWEEN_MATCHES: Duration = Duration::from_secs(20);
const MATCHES_IN_A_NOTE: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    /// The shell ended with this code, and something it started goes on.
    LeftRunning(i32),
    Ended(i32),
}

impl Phase {
    pub fn code(self) -> Option<i32> {
        match self {
            Self::Running => None,
            Self::LeftRunning(code) | Self::Ended(code) => Some(code),
        }
    }
}

/// When the model wants to hear from a command, besides its end.
#[derive(Default)]
pub struct Wake {
    pub on: Option<Regex>,
    pub after: Option<Duration>,
}

pub struct Running {
    pub id: String,
    pub command: String,
    /// A person, or the model, can type into it.
    pub terminal: bool,
    pub is_confined: bool,
    /// Another command ran when it began.
    pub is_beside_others: bool,
    pub lost: Vec<String>,
    /// The names of those it has.
    pub secrets: Vec<String>,
    pub started: Instant,
    phase: watch::Sender<Phase>,
    /// Counts output, so that a reader can wait for more.
    heard: watch::Sender<u64>,
    output: Mutex<Output>,
    facts: Mutex<Facts>,
    stop: CancellationToken,
    /// The session is over, and this one goes on.
    leave: CancellationToken,
    input: mpsc::Sender<Vec<u8>>,
}

/// A command, or something it started, that goes on when the session is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftRunning {
    pub id: String,
    pub command: String,
    /// The number of its process group, as long as it is in one of ours.
    pub group: Option<u32>,
    /// Where its output goes. Without one it is lost from here on.
    pub file: Option<PathBuf>,
}

#[derive(Default)]
struct Facts {
    /// Output since the model last looked.
    fresh: String,
    fresh_cut: bool,
    open_line: String,
    last_output: Option<Instant>,
    folder: Option<PathBuf>,
    missed: Missed,
    steps: Vec<Vec<i32>>,
    /// Someone returns the end of this command as a result, so no note is needed.
    watched: usize,
    host: Option<Arc<dyn SessionHost>>,
    wake: Wake,
    stopped_because: Option<String>,
    /// The model sent it to the background itself.
    wanted: bool,
    left: Option<LeftRunning>,
    /// The files with the outputs go with the session.
    files_go: bool,
}

pub struct Start {
    pub id: String,
    pub command: String,
    pub terminal: bool,
    pub output: Output,
    pub live: Option<mpsc::UnboundedSender<String>>,
    /// What the shell writes in front of the folder it ended in.
    pub folder_mark: Vec<u8>,
    /// The command writes here instead of to us, so that it can outlive us.
    pub log: Option<(PathBuf, File)>,
    pub is_confined: bool,
    /// Variables it would have had in the sandbox.
    pub lost: Vec<String>,
    pub limit: Option<Duration>,
    pub keep_running: bool,
    pub secrets: Vec<String>,
    /// Takes them out of all it prints, before anything is shown or saved.
    pub hidden: Vec<Masker>,
    pub way_out: WayOut,
    pub is_beside_others: bool,
    pub place: Place,
}

/// The password with which a command goes through our proxy. Nearly every command has one, and prints
/// a lot, so its lines are only searched for the few forms in which it stands in the variables.
pub struct WayOut {
    forms: Vec<Finder<'static>>,
    hidden: MaskStream,
}

impl WayOut {
    pub fn new(secrets: Vec<Secret>) -> Self {
        let forms = secrets.iter().map(|secret| Finder::new(secret.expose()).into_owned()).collect();
        Self { forms, hidden: Masker::new(secrets).stream() }
    }

    fn hide(&mut self, item: &mut Found) {
        // A line without one is as it was. The parts of a very long one can cut through one.
        if let Found::Line(line) = &*item
            && self.hidden.is_empty()
            && !self.is_in(line)
        {
            return;
        }
        if !self.forms.is_empty() {
            hide(&mut self.hidden, item);
        }
    }

    fn is_in(&self, text: &str) -> bool {
        self.forms.iter().any(|form| form.find(text.as_bytes()).is_some())
    }
}

/// The hosts a command didn't reach, and why. It chose their names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Missed {
    /// Those that were refused, and that a person can be asked about.
    pub hosts: Vec<String>,
    /// With what only the model hears: a name with a secret in it, hidden there, or one too many.
    refused: Vec<String>,
    /// A line for each other reason. No yes changes these.
    others: Vec<String>,
}

impl Missed {
    /// More than these nobody reads in a question.
    const MOST: usize = 5;

    fn new(command: &dyn RunningCommand, hidden: &[Masker]) -> Self {
        let names = command.refused_hosts();
        let refused = Self::shown(&names, hidden);
        // To open only some of what it needs would run it again for nothing.
        let hosts = if refused == names { names } else { Vec::new() };
        let unreached = command.unreached_hosts();
        let others = [
            (Unreached::Private, "led to this computer or a private network, which the sandbox never allows"),
            (Unreached::NotFound, "could not be found"),
            (Unreached::NoAnswer, "was found and did not answer"),
        ];
        let others = others.into_iter().filter_map(|(why, words)| {
            let names = unreached.iter().filter(|(_, reason)| *reason == why).map(|(name, _)| name.clone());
            let names = Self::shown(&names.collect::<Vec<_>>(), hidden);
            (!names.is_empty()).then(|| format!("{}: {words}.", names.join(", ")))
        });
        Self { hosts, refused, others: others.collect() }
    }

    /// As the model may read them.
    fn shown(names: &[String], hidden: &[Masker]) -> Vec<String> {
        // The longest name that DNS knows, and what a name or an address is made of.
        let is_name = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
        let names = names.iter().filter(|name| (1..=253).contains(&name.len()) && name.chars().all(is_name));
        let mask =
            |name: &String| hidden.iter().fold(name.clone(), |name, masker| masker.mask(&name).into_owned());
        let mut shown: Vec<String> = names.map(mask).take(Self::MOST + 1).collect();
        if shown.len() > Self::MOST {
            shown[Self::MOST] = "others".into();
        }
        shown
    }

    pub fn is_empty(&self) -> bool {
        self.refused.is_empty() && self.others.is_empty()
    }

    /// What the model reads: programs show only a number, or blame the server. The first line can be
    /// left to whoever asks a person about it.
    pub fn told(&self, with_refused: bool, has_failed: bool) -> Vec<String> {
        let refused = (with_refused && !self.refused.is_empty()).then(|| {
            format!("The sandbox, not the server, kept it from reaching {}.", self.refused.join(", "))
        });
        let others = self.others.iter().filter(|_| has_failed).cloned();
        refused.into_iter().chain(others).collect()
    }
}

/// Keep fresh text for a reader small: what is older is in the file.
const FRESH: usize = 256 * 1024;

impl Running {
    pub fn start(command: Box<dyn RunningCommand>, start: Start, shells: &Shells) -> Arc<Self> {
        let (input, input_of) = mpsc::channel(16);
        let running = Arc::new(Self {
            id: start.id,
            command: start.command,
            terminal: start.terminal,
            is_confined: start.is_confined,
            is_beside_others: start.is_beside_others,
            lost: start.lost,
            secrets: start.secrets,
            started: Instant::now(),
            phase: watch::Sender::new(Phase::Running),
            heard: watch::Sender::new(0),
            output: Mutex::new(start.output),
            facts: Mutex::default(),
            stop: shells.stop.child_token(),
            leave: CancellationToken::new(),
            input,
        });
        let driver = Driver {
            running: Arc::clone(&running),
            command: Some(command),
            cleaner: Cleaner::default(),
            hidden: start.hidden.iter().map(Hider::new).collect(),
            way_out: start.way_out,
            live: start.live,
            live_text: String::new(),
            folder_mark: start.folder_mark,
            matches: Vec::new(),
            next_note: None,
            notes: 0,
            log_path: start.log.as_ref().map(|(path, _)| path.clone()),
            log: start.log.map(|(_, file)| file),
            limit: start.limit,
            keep_running: start.keep_running,
            place: Some(start.place),
        };
        shells.drivers.spawn(driver.drive(input_of));
        running
    }

    pub fn phase(&self) -> Phase {
        *self.phase.borrow()
    }

    fn has_ended(&self) -> bool {
        matches!(self.phase(), Phase::Ended(_))
    }

    /// Until the shell itself has ended.
    pub async fn shell_ended(&self) -> i32 {
        let mut phase = self.phase.subscribe();
        loop {
            if let Some(code) = phase.borrow_and_update().code() {
                return code;
            }
            if phase.changed().await.is_err() {
                return -1;
            }
        }
    }

    pub async fn all_ended(&self) {
        let mut phase = self.phase.subscribe();
        while !matches!(*phase.borrow_and_update(), Phase::Ended(_)) {
            if phase.changed().await.is_err() {
                return;
            }
        }
    }

    pub fn heard(&self) -> watch::Receiver<u64> {
        self.heard.subscribe()
    }

    /// The whole output so far, limited, and what is missing in it.
    pub fn text(&self) -> (String, Option<Gap>) {
        let (mut text, gap) = lock(&self.output).text();
        text.push_str(&lock(&self.facts).open_line);
        (text, gap)
    }

    pub fn file(&self) -> Option<PathBuf> {
        let mut output = lock(&self.output);
        output.flush();
        output.file().map(Path::to_owned)
    }

    /// How many bytes that file has, and whether they are all there were.
    pub fn saved(&self) -> (u64, bool) {
        lock(&self.output).saved()
    }

    /// What came since the last call, and whether its start is missing.
    pub fn take_fresh(&self) -> (String, bool) {
        let mut facts = lock(&self.facts);
        (std::mem::take(&mut facts.fresh), std::mem::take(&mut facts.fresh_cut))
    }

    pub fn peek_fresh(&self) -> String {
        lock(&self.facts).fresh.clone()
    }

    /// The folder the shell was in when it ended.
    pub fn folder(&self) -> Option<PathBuf> {
        lock(&self.facts).folder.clone()
    }

    /// Known when the shell has ended.
    pub fn missed(&self) -> Missed {
        lock(&self.facts).missed.clone()
    }

    /// How each step of the line ended, see [`ToolOutput::steps`](blinkcode_api::ToolOutput::steps).
    pub fn steps(&self) -> Vec<Vec<i32>> {
        lock(&self.facts).steps.clone()
    }

    /// How long nothing has come, and the unfinished line at the end.
    pub fn quiet(&self) -> (Duration, String) {
        let facts = lock(&self.facts);
        (facts.last_output.unwrap_or(self.started).elapsed(), facts.open_line.clone())
    }

    /// From here on nobody waits for this command, so its host hears about it. Gives the exit
    /// code instead when it has just ended.
    ///
    /// `wanted` is false when its time was up, or when only something it started goes on.
    pub fn to_background(&self, host: Arc<dyn SessionHost>, wake: Wake, wanted: bool) -> Option<i32> {
        lock(&self.output).save();
        let mut facts = lock(&self.facts);
        // The end is announced under the same lock, so it can't slip in between.
        if let Phase::Ended(code) = self.phase() {
            return Some(code);
        }
        if wanted {
            host.background_started(&self.id, short(&self.command));
        } else {
            host.background_left(&self.id, short(&self.command));
        }
        facts.host = Some(host);
        facts.wanted = wanted;
        facts.wake = wake;
        None
    }

    pub fn watch(self: &Arc<Self>) -> Watching {
        lock(&self.facts).watched += 1;
        Watching(Arc::clone(self))
    }

    pub async fn write(&self, input: Vec<u8>) -> bool {
        self.input.send(input).await.is_ok()
    }

    /// The end of its terminal ends what runs in one, and nothing that has a secret of the person goes on
    /// without us.
    pub fn can_stay(&self) -> bool {
        !self.terminal && self.secrets.is_empty()
    }

    /// Whether it stays when the session is over: something that a finished command left behind, as a
    /// shell would leave it, and with `wanted` also what the model sent to the background.
    fn stays(&self, wanted: bool) -> bool {
        match self.phase() {
            Phase::LeftRunning(_) => self.can_stay(),
            Phase::Running => wanted && lock(&self.facts).wanted && self.can_stay(),
            Phase::Ended(_) => false,
        }
    }

    pub fn was_stopped(&self) -> bool {
        lock(&self.facts).stopped_because.is_some()
    }

    pub fn stop(&self, because: &str) {
        lock(&self.facts).stopped_because.get_or_insert_with(|| because.to_owned());
        self.stop.cancel();
    }
}

/// While this lives, the end of the command is told by whoever holds it.
pub struct Watching(Arc<Running>);

impl Watching {
    /// Stop watching. If the command has not ended by now, its host will hear of the end.
    pub fn done(self) -> Phase {
        let running = Arc::clone(&self.0);
        drop(self);
        let _facts = lock(&running.facts);
        running.phase()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        lock(&self.0.facts).watched -= 1;
    }
}

fn hide(hidden: &mut MaskStream, item: &mut Found) {
    match item {
        Found::Line(line) => *line = hide_line(hidden, line),
        Found::Piece(piece) => *piece = hidden.push(piece),
        // Of these only the folder it ended in is read, see `hear`.
        Found::Command(_) => {}
    }
}

fn hide_line(hidden: &mut MaskStream, line: &str) -> String {
    let fresh = hidden.masker().stream();
    let start = hidden.push(line);
    start + &std::mem::replace(hidden, fresh).finish()
}

/// Takes what a command was given out of its lines. A value can have several of them, so they aren't looked at
/// one by one: a line of it waits for the next.
struct Hider {
    stream: MaskStream,
    /// The beginning of a line whose end isn't there yet.
    line: String,
}

impl Hider {
    fn new(masker: &Masker) -> Self {
        Self { stream: masker.stream(), line: String::new() }
    }

    /// Until there is something to hide, nothing has to be searched.
    fn is_needed(&self) -> bool {
        self.stream.masker().knows_of_commands()
    }

    fn pass(&mut self, found: Vec<Found>) -> Vec<Found> {
        let mut out = Vec::with_capacity(found.len());
        for item in found {
            match item {
                Found::Line(line) => {
                    let text = self.stream.push(&(line + "\n"));
                    self.lines(&text, &mut out);
                }
                Found::Piece(piece) => {
                    let text = self.stream.push(&piece);
                    self.lines(&text, &mut out);
                    let begun = std::mem::take(&mut self.line);
                    out.extend((!begun.is_empty()).then_some(Found::Piece(begun)));
                }
                // Of these only the folder it ended in is read, see `hear`.
                Found::Command(body) => out.push(Found::Command(body)),
            }
        }
        out
    }

    fn lines(&mut self, text: &str, out: &mut Vec<Found>) {
        for line in text.split_inclusive('\n') {
            self.line.push_str(line);
            if self.line.ends_with('\n') {
                self.line.pop();
                out.push(Found::Line(std::mem::take(&mut self.line)));
            }
        }
    }

    /// What it has held back. Nothing comes after it.
    fn finish(&mut self, out: &mut Vec<Found>) {
        let fresh = self.stream.masker().stream();
        let text = std::mem::replace(&mut self.stream, fresh).finish();
        self.lines(&text, out);
        let last = std::mem::take(&mut self.line);
        out.extend((!last.is_empty()).then_some(Found::Line(last)));
    }

    /// The open line as it can be shown now. What may be the beginning of a secret is left out until more of it is
    /// there.
    fn open_line(&self, line: &str) -> String {
        let text = self.line.clone() + &self.stream.clone().push(line);
        text.rsplit('\n').next().unwrap_or_default().to_owned()
    }
}

struct Driver {
    running: Arc<Running>,
    /// Gone when it has ended.
    command: Option<Box<dyn RunningCommand>>,
    cleaner: Cleaner,
    /// Go over everything before anybody has it.
    hidden: Vec<Hider>,
    way_out: WayOut,
    live: Option<mpsc::UnboundedSender<String>>,
    live_text: String,
    folder_mark: Vec<u8>,
    matches: Vec<String>,
    next_note: Option<Instant>,
    notes: u32,
    /// The file the command writes to by itself. Held open, so that nobody can swap it.
    log: Option<File>,
    log_path: Option<PathBuf>,
    limit: Option<Duration>,
    keep_running: bool,
    /// Among the commands that run.
    place: Option<Place>,
}

impl Drop for Driver {
    /// The program ends while the command runs.
    fn drop(&mut self) {
        if let Some(command) = self.command.take()
            && self.keep_running
            && lock(&self.running.facts).host.is_some()
        {
            command.detach();
        }
    }
}

impl Driver {
    async fn drive(mut self, mut input: mpsc::Receiver<Vec<u8>>) {
        let Some(command) = &mut self.command else { return };
        // Taken out, so that output can be read while we wait for the end.
        let mut output = std::mem::replace(command.output(), mpsc::channel(1).1);
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (stop, leave) = (self.running.stop.clone(), self.running.leave.clone());
        let mut open = true;
        let code = loop {
            let Some(command) = &mut self.command else { return };
            // What arrives is taken before the end is looked at.
            let next = tokio::select! {
                biased;
                () = stop.cancelled() => Next::Stop,
                chunk = output.recv(), if open => Next::Output(chunk),
                Some(bytes) = input.recv() => {
                    // A program that closed its input still runs, and its output says why.
                    let _ = command.write(&bytes).await;
                    Next::Tick
                }
                () = leave.cancelled() => return self.let_go(output).await,
                code = command.wait() => Next::End(code.unwrap_or(-1)),
                _ = tick.tick() => Next::Tick,
            };
            match next {
                Next::Stop => {
                    self.end_now().await;
                    break match &mut self.command {
                        Some(command) => match tokio::time::timeout(GRACE, command.wait()).await {
                            Ok(code) => code.unwrap_or(-1),
                            // Stuck in the system. It can't be ended, but we can go on.
                            Err(_) => -1,
                        },
                        None => -1,
                    };
                }
                Next::Output(Some(chunk)) => self.hear(&chunk.bytes),
                Next::Output(None) => open = false,
                Next::End(code) => break code,
                Next::Tick => self.tick(),
            }
        };
        self.last_words(&mut output, &mut open).await;
        self.settle();
        self.note_missed();
        if !stop.is_cancelled() && (open || self.left_something().await) {
            self.running.phase.send_replace(Phase::LeftRunning(code));
            let Some(output) = self.follow_the_rest(output, open).await else { return };
            drop(output);
            self.settle();
        }
        self.note_missed();
        // Before anyone hears of the end: whoever does may ask for the port or the lock.
        drop((self.command.take(), self.place.take()));
        let told = {
            let facts = lock(&self.running.facts);
            self.running.phase.send_replace(Phase::Ended(code));
            facts.host.clone().map(|host| (host, self.last_note(&facts, code)))
        };
        if let Some((host, note)) = told {
            host.background_event(&self.running.id, note, true);
        }
    }

    fn note_missed(&self) {
        let Some(command) = &self.command else { return };
        let hidden = self.hidden.iter().map(|hider| &hider.stream).chain([&self.way_out.hidden]);
        let hidden: Vec<Masker> = hidden.map(|hidden| hidden.masker().clone()).collect();
        lock(&self.running.facts).missed = Missed::new(&**command, &hidden);
    }

    fn is_alive(&mut self) -> bool {
        self.command.as_mut().is_some_and(|command| command.is_alive())
    }

    /// A child that is just ending is not a server that stays.
    async fn left_something(&mut self) -> bool {
        for _ in 0..4 {
            if !self.is_alive() {
                return false;
            }
            tokio::time::sleep(TICK).await;
        }
        self.is_alive()
    }

    /// What was printed before the end is still on its way, and all of it counts. Something
    /// that was left behind and keeps talking must not hold up the result, though.
    async fn last_words(&mut self, output: &mut mpsc::Receiver<CommandOutput>, open: &mut bool) {
        let until = Instant::now() + 3 * LAST_WORDS;
        let mut read = 0;
        while *open && read < MOST_UNDERWAY {
            let next = match output.try_recv() {
                Ok(chunk) => Some(chunk),
                Err(mpsc::error::TryRecvError::Empty) if Instant::now() < until => {
                    match tokio::time::timeout(LAST_WORDS, output.recv()).await {
                        Ok(next) => next,
                        Err(_) => return,
                    }
                }
                Err(mpsc::error::TryRecvError::Empty) => return,
                Err(mpsc::error::TryRecvError::Disconnected) => None,
            };
            match next {
                Some(chunk) => {
                    read += chunk.bytes.len();
                    self.hear(&chunk.bytes);
                }
                None => *open = false,
            }
        }
    }

    /// The shell is gone, a server it started is not.
    async fn follow_the_rest(
        &mut self,
        mut output: mpsc::Receiver<CommandOutput>,
        mut open: bool,
    ) -> Option<mpsc::Receiver<CommandOutput>> {
        let mut look = tokio::time::interval(Duration::from_millis(500));
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (stop, leave) = (self.running.stop.clone(), self.running.leave.clone());
        loop {
            tokio::select! {
                () = stop.cancelled() => {
                    self.end_now().await;
                    return Some(output);
                }
                () = leave.cancelled() => {
                    self.let_go(output).await;
                    return None;
                }
                chunk = output.recv(), if open => match chunk {
                    Some(chunk) => self.hear(&chunk.bytes),
                    None => open = false,
                },
                _ = look.tick() => {
                    self.tick();
                    // One that left our process group may still print to us.
                    if !self.is_alive() && !open {
                        while let Ok(chunk) = output.try_recv() {
                            self.hear(&chunk.bytes);
                        }
                        return Some(output);
                    }
                }
            }
        }
    }

    /// The session is over. What it still prints goes to the file with its output.
    async fn let_go(&mut self, output: mpsc::Receiver<CommandOutput>) {
        let left = self.try_to_let_go(output).await;
        lock(&self.running.facts).left = left;
        self.running.phase.send_replace(Phase::Ended(0));
    }

    async fn try_to_let_go(&mut self, output: mpsc::Receiver<CommandOutput>) -> Option<LeftRunning> {
        let mut command = self.command.take()?;
        *command.output() = output;
        let LetGo { group, unread, print_to } = command.let_go().await?;
        unread.iter().for_each(|chunk| self.hear(&chunk.bytes));
        let own_log = self.log_path.take();
        lock(&self.running.output).save();
        self.settle();
        let files_go = lock(&self.running.facts).files_go;
        let kept = lock(&self.running.output).hand_on().filter(|_| !files_go);
        let is_kept = kept.is_some();
        // Without a reader it would get a broken pipe with its next word, so what can't be kept is thrown away.
        let end = kept.or_else(|| File::options().write(true).open("/dev/null").ok());
        let is_read = end.is_some_and(|end| print_to(end).is_ok());
        let file = own_log.or_else(|| self.running.file().filter(|_| is_kept && is_read));
        let running = &self.running;
        let file = file.filter(|_| !files_go);
        Some(LeftRunning { id: running.id.clone(), command: running.command.clone(), group, file })
    }

    async fn end_now(&mut self) {
        if let Some(command) = &mut self.command
            && let Err(error) = command.stop(GRACE).await
        {
            lock(&self.running.output).line(&format!("[couldn't stop the command: {error}]"));
        }
    }

    fn hear(&mut self, bytes: &[u8]) {
        let mut found = Vec::new();
        self.cleaner.push(bytes, &mut found);
        found.iter_mut().for_each(|item| self.way_out.hide(item));
        for hider in self.hidden.iter_mut().filter(|hider| hider.is_needed()) {
            found = hider.pass(found);
        }
        let mut output = lock(&self.running.output);
        let mut facts = lock(&self.running.facts);
        for item in found {
            match item {
                Found::Line(line) => {
                    output.line(&line);
                    if facts.wake.on.as_ref().is_some_and(|on| on.is_match(&line)) {
                        self.matches.push(line.clone());
                    }
                    self.live_text.push_str(&line);
                    self.live_text.push('\n');
                    fresh(&mut facts, &line, "\n");
                }
                Found::Piece(piece) => {
                    output.piece(&piece);
                    self.live_text.push_str(&piece);
                    fresh(&mut facts, &piece, "");
                }
                Found::Command(body) => {
                    if let Some(said) = body.strip_prefix(&*self.folder_mark) {
                        let said = String::from_utf8_lossy(said);
                        // A folder can have a secret for its name, and then nobody follows there.
                        let is_plain = |hider: &Hider| hider.stream.masker().mask(&said) == said;
                        if let Some(codes) = said.strip_prefix(STEP) {
                            let codes = codes.split(' ').filter_map(|code| code.parse().ok());
                            facts.steps.push(codes.collect());
                        } else if self.hidden.iter().all(is_plain) {
                            facts.folder = Some(PathBuf::from(said.into_owned()));
                        }
                    }
                }
            }
        }
        facts.open_line = self.cleaner.open_line();
        if !self.way_out.forms.is_empty() {
            facts.open_line = self.way_out.hidden.clone().push(&facts.open_line);
        }
        for hider in self.hidden.iter().filter(|hider| hider.is_needed()) {
            facts.open_line = hider.open_line(&facts.open_line);
        }
        facts.last_output = Some(Instant::now());
        drop((output, facts));
        self.running.heard.send_modify(|count| *count += 1);
        if self.live_text.len() > LIVE_PER_TICK {
            let from = floor(&self.live_text, self.live_text.len() - LIVE_PER_TICK / 2);
            self.live_text.drain(..from);
        }
    }

    fn settle(&mut self) {
        self.follow_file();
        let mut found: Vec<Found> = self.cleaner.finish().map(Found::Line).into_iter().collect();
        let is_open = !found.is_empty();
        found.iter_mut().for_each(|item| self.way_out.hide(item));
        for hider in self.hidden.iter_mut().filter(|hider| hider.is_needed()) {
            found = hider.pass(found);
            hider.finish(&mut found);
        }
        let last = found.len();
        for (at, item) in found.into_iter().enumerate() {
            let Found::Line(line) = item else { continue };
            let mut facts = lock(&self.running.facts);
            facts.open_line.clear();
            lock(&self.running.output).line(&line);
            fresh(&mut facts, &line, "\n");
            self.live_text.push_str(&line);
            if at + 1 < last || !is_open {
                self.live_text.push('\n');
            }
        }
        self.tick();
        lock(&self.running.output).flush();
    }

    fn tick(&mut self) {
        self.follow_file();
        if !self.live_text.is_empty() {
            let text = std::mem::take(&mut self.live_text);
            lock(&self.running.output).flush();
            if let Some(live) = &self.live {
                // The screen may be gone; the command goes on.
                let _ = live.send(text);
            }
        }
        if self.limit.is_some_and(|limit| self.running.started.elapsed() > limit)
            && lock(&self.running.facts).host.is_some()
        {
            self.running.stop("it reached the time limit for background commands");
        }
        self.wake();
    }

    /// Read what the command has added to its own file. A little at a time, so that a flood
    /// can't stop us from seeing an interrupt.
    fn follow_file(&mut self) {
        let Some(log) = &mut self.log else { return };
        let mut bytes = Vec::new();
        if log.take(4 << 20).read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
            self.hear(&bytes);
        }
    }

    /// Tell the model about a matching line, or that its time is up.
    fn wake(&mut self) {
        let mut facts = lock(&self.running.facts);
        let Some(host) = facts.host.clone() else { return };
        if facts.watched > 0 {
            self.matches.clear();
            return;
        }
        let mut notes = Vec::new();
        if !self.matches.is_empty() && self.next_note.is_none_or(|at| at <= Instant::now()) {
            let all = std::mem::take(&mut self.matches);
            let last = &all[all.len().saturating_sub(MATCHES_IN_A_NOTE)..];
            let last: Vec<&str> = last.iter().map(|line| short(line)).collect();
            notes.push(format!("{} printed:\n{}", self.running.id, last.join("\n")));
            self.notes += 1;
            let pause = if self.notes < PROMPT_NOTES { TOGETHER } else { BETWEEN_MATCHES };
            self.next_note = Some(Instant::now() + pause);
        }
        if facts.wake.after.is_some_and(|after| self.running.started.elapsed() >= after) {
            let after = facts.wake.after.take().unwrap_or_default();
            notes.push(format!(
                "{} still runs after {} s. Its last lines:\n{}",
                self.running.id,
                after.as_secs(),
                last_lines(&facts.fresh, &facts.open_line)
            ));
        }
        drop(facts);
        for note in notes {
            host.background_event(&self.running.id, note, false);
        }
    }

    /// Empty when the model knows already, or will from the result it waits for.
    fn last_note(&self, facts: &Facts, code: i32) -> String {
        if facts.watched > 0 || facts.stopped_because.as_deref() == Some(BY_THE_MODEL) {
            return String::new();
        }
        let why = match &facts.stopped_because {
            Some(why) => format!("was stopped: {why}"),
            None => {
                format!("ended with exit code {code} after {} s", self.running.started.elapsed().as_secs())
            }
        };
        let missed: String =
            facts.missed.told(true, code != 0).iter().map(|told| format!(" {told}")).collect();
        format!(
            "{} ({}) {why}.{missed} Its last lines:\n{}",
            self.running.id,
            short(&self.running.command),
            last_lines(&facts.fresh, "")
        )
    }
}

enum Next {
    Stop,
    Output(Option<CommandOutput>),
    End(i32),
    Tick,
}

pub const BY_THE_MODEL: &str = "KillShell";

fn fresh(facts: &mut Facts, text: &str, end: &str) {
    facts.fresh.push_str(text);
    facts.fresh.push_str(end);
    if facts.fresh.len() > 2 * FRESH {
        let from = floor(&facts.fresh, facts.fresh.len() - FRESH);
        facts.fresh.drain(..from);
        facts.fresh_cut = true;
    }
}

fn last_lines(text: &str, open_line: &str) -> String {
    let lines: Vec<&str> = text.lines().chain((!open_line.is_empty()).then_some(open_line)).collect();
    let last: Vec<&str> = lines[lines.len().saturating_sub(15)..].iter().map(|line| short(line)).collect();
    if last.is_empty() { "(no new output)".to_owned() } else { last.join("\n") }
}

pub fn short(line: &str) -> &str {
    let line = line.lines().next().unwrap_or_default();
    &line[..floor(line, 300)]
}

/// How many commands may run at once in a session, and how many ended ones are remembered.
const MOST_ALIVE: usize = 64;
const MOST_ENDED: usize = 50;

/// All background commands of a session.
pub struct Shells {
    all: Mutex<HashMap<String, Arc<Running>>>,
    next: OnceLock<AtomicU64>,
    stop: CancellationToken,
    /// Whoever drives a command, until that has ended.
    drivers: TaskTracker,
    pub keep_running: bool,
    pub beside: Beside,
}

impl Drop for Shells {
    fn drop(&mut self) {
        if !self.keep_running {
            self.stop.cancel();
        }
    }
}

impl Shells {
    /// The commands that `background` speaks for from now on.
    pub fn new(keep_running: bool, background: &Background) -> Arc<Self> {
        let (stop, drivers) = (background.0.stop.clone(), background.0.drivers.clone());
        let shells = Self {
            all: Mutex::default(),
            next: OnceLock::new(),
            stop,
            drivers,
            keep_running,
            beside: Beside::default(),
        };
        let shells = Arc::new(shells);
        // One session has one set of tools.
        background.0.shells.set((Arc::downgrade(&shells), keep_running)).ok();
        shells
    }

    /// Numbers go on where an earlier run of this session stopped: its outputs are still there.
    pub fn next_id(&self, folder: &Path) -> String {
        let next = self.next.get_or_init(|| {
            let numbers = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| {
                let name = entry.file_name();
                let number = name.to_str()?.strip_prefix("shell_")?;
                number[..number.find(|c: char| !c.is_ascii_digit())?].parse::<u64>().ok()
            });
            // A command can put any name there.
            AtomicU64::new(numbers.filter(|number| *number < 1_000_000_000).max().unwrap_or(0) + 1)
        });
        format!("shell_{}", next.fetch_add(1, Ordering::Relaxed))
    }

    pub fn keep(&self, running: Arc<Running>) {
        let mut all = lock(&self.all);
        let mut ended: Vec<(Instant, String)> =
            all.values().filter(|r| r.has_ended()).map(|r| (r.started, r.id.clone())).collect();
        ended.sort_unstable();
        for (_, id) in ended.iter().rev().skip(MOST_ENDED) {
            all.remove(id);
        }
        all.insert(running.id.clone(), running);
    }

    /// The session is over: lets go of what stays, and says what that is. The rest ends with it.
    async fn leave(&self, wanted: bool, files_go: bool) -> Vec<LeftRunning> {
        let staying: Vec<_> = self.alive().into_iter().filter(|running| running.stays(wanted)).collect();
        for running in &staying {
            lock(&running.facts).files_go = files_go;
            running.leave.cancel();
        }
        let mut left = Vec::new();
        for running in staying {
            running.all_ended().await;
            left.extend(lock(&running.facts).left.take());
        }
        left
    }

    pub fn is_full(&self) -> bool {
        self.alive().len() >= MOST_ALIVE
    }

    pub fn get(&self, id: &str) -> Option<Arc<Running>> {
        let all = lock(&self.all);
        // Models shorten `shell_3` to `3`.
        all.get(id.trim()).or_else(|| all.get(&format!("shell_{}", id.trim()))).cloned()
    }

    pub fn alive(&self) -> Vec<Arc<Running>> {
        let mut alive: Vec<_> = lock(&self.all).values().filter(|r| !r.has_ended()).cloned().collect();
        alive.sort_by_key(|running| running.started);
        alive
    }
}

/// The commands of a session, for whoever ends it.
#[derive(Clone, Default)]
pub struct Background(Arc<Commands>);

#[derive(Default)]
struct Commands {
    /// And whether they are to go on without us.
    shells: OnceLock<(Weak<Shells>, bool)>,
    stop: CancellationToken,
    drivers: TaskTracker,
}

impl Background {
    /// The program ends now. Whatever [`leave`](Self::leave) didn't let go of is gone when this returns: once we
    /// have ended ourselves, nobody would end it any more.
    pub async fn over(&self) {
        if self.0.shells.get().is_none_or(|(_, keep_running)| *keep_running) {
            return;
        }
        self.0.stop.cancel();
        self.0.drivers.close();
        // Stuck in the system. It can't be ended, but we can go.
        tokio::time::timeout(GRACE * 3, self.0.drivers.wait()).await.ok();
    }

    /// Lets go of what a shell would leave running: whatever a finished command left behind. With `wanted`
    /// also of what the model sent to the background. Everything else ends with the session. `files_go` says
    /// that the files with the outputs do so too: nothing is written on into one that nobody can open.
    pub async fn leave(&self, wanted: bool, files_go: bool) -> Vec<LeftRunning> {
        match self.0.shells.get().and_then(|(shells, _)| shells.upgrade()) {
            Some(shells) => shells.leave(wanted, files_go).await,
            None => Vec::new(),
        }
    }
}
