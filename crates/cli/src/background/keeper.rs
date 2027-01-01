//! The process of a session without a window. It passes on what happens, takes what guests say,
//! and ends when the work is done.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_background::{Answer, Audience, Behind, Guest, detach, door::Door, serve};
use blinkcode_config::Notify;
use blinkcode_engine::{HandedOver, Session};
use blinkcode_models::Providers;
use blinkcode_protocol::{Command, Event, EventBody, Opened, PermissionMode};
use tokio::sync::mpsc;

use super::{Ready, door, first_command, limit::Ours, say_ready, set_limits, tell};
use crate::{
    exit::Exit,
    headless::{BACKGROUND, Report, args::RunArgs},
    host,
    interactive::{recorded, spent_by},
    out,
    session::{
        Assembled, BLINK, Failure, Handed, HandedBack, Request, WhoPays, assemble, settings_at,
        wanted_session,
    },
    streams::Signals,
};

/// How long it waits for an answer when the settings say nothing.
const WAITS: Duration = Duration::from_secs(24 * 60 * 60);
/// So often it looks at the clock: the computer can sleep, and that stops every timer.
const LOOK: Duration = Duration::from_secs(30);
/// How long whoever reads has at the end to read the last of it.
const GOODBYE: Duration = Duration::from_secs(2);

/// Works on the task until it is done, in a process that belongs to no terminal.
pub fn keep(run: RunArgs, task: &str, options: Vec<String>) -> Exit {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Exit::Failed;
        }
    };
    let exit = runtime.block_on(async {
        match Keeper::begin(run, task, options).await {
            Ok((keeper, first)) => keeper.work(first).await,
            Err(Failure { exit, message }) => {
                out::error(&message);
                exit
            }
        }
    });
    runtime.shutdown_background();
    exit
}

/// What comes from the guests, in the order it came.
enum Said {
    Command(Command, Guest),
    Came(Guest),
    Went(Guest),
    /// The person wants it to stop.
    End(Guest),
    /// The person wants it in their window.
    TakeBack(Guest, Answer),
}

/// The session as guests see it.
struct Shown {
    opened: Mutex<Opened>,
    /// In dollars.
    may_spend: Mutex<f64>,
    tell: mpsc::UnboundedSender<Said>,
}

impl Shown {
    fn now(&self) -> std::sync::MutexGuard<'_, Opened> {
        self.opened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whoever comes later hears what it runs on by then.
    fn follow(&self, event: &Event) {
        if event.agent_id.is_some() {
            return;
        }
        match &event.body {
            EventBody::ModelChanged { model } => self.now().model.clone_from(model),
            EventBody::EffortChanged { effort } => self.now().effort = Some(*effort),
            EventBody::PermissionModeChanged { mode } => self.now().permission_mode = *mode,
            _ => {}
        }
    }
}

impl Behind for Shown {
    fn opened(&self) -> Opened {
        self.now().clone()
    }

    fn may_spend(&self) -> f64 {
        *self.may_spend.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn recorded(&self, after: u64, upto: u64) -> Result<Vec<Event>, String> {
        let id = self.now().id.clone();
        recorded(&id, after, upto)
    }

    fn hear(&self, command: Command, from: &Guest) {
        self.tell.send(Said::Command(command, from.clone())).ok();
    }

    fn end(&self, from: &Guest) {
        self.tell.send(Said::End(from.clone())).ok();
    }

    fn take_back(&self, from: &Guest, answer: Answer) {
        self.tell.send(Said::TakeBack(from.clone(), answer)).ok();
    }

    fn came(&self, guest: &Guest) {
        self.tell.send(Said::Came(guest.clone())).ok();
    }

    fn went(&self, guest: &Guest) {
        self.tell.send(Said::Went(guest.clone())).ok();
    }
}

/// Who gets the session, and what of it only this process knows, as soon as the step at work has ended.
struct Leaving {
    answer: Answer,
    at_work: tokio::task::JoinHandle<Option<HandedOver>>,
}

struct Keeper {
    session: Arc<Session>,
    /// How it was started first.
    options: Vec<String>,
    providers: Providers,
    /// The provider of the start.
    usual: String,
    /// What the person has allowed so far until the session ends.
    given: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    leaving: Option<Leaving>,
    live: Arc<crate::session::Live>,
    shown: Arc<Shown>,
    audience: Arc<Audience>,
    said: mpsc::UnboundedReceiver<Said>,
    serving: tokio::task::JoinHandle<()>,
    guests: usize,
    report: Report,
    signals: Signals,
    /// All that it may have spent at the end, in dollars.
    budget_usd: f64,
    /// What it had spent before.
    spent: f64,
    /// Where the limit comes from, when it isn't the person's own.
    ours: Option<Ours>,
    who_pays: Arc<WhoPays>,
    /// How much of its time is left.
    left: Duration,
    /// How long it waits for an answer.
    waits: Duration,
    /// Where it works, when the person wants to be told what they don't see.
    tells_of: Option<PathBuf>,
}

impl Keeper {
    /// Puts the session together, opens its door, and lets go of whoever started us.
    async fn begin(
        mut run: RunArgs,
        task: &str,
        options: Vec<String>,
    ) -> Result<(Self, Option<Command>), Failure> {
        let folder = std::env::current_dir()
            .map_err(|error| Failure::usage(format!("This folder can't be read: {error}")))?;
        let settings = settings_at(&run, &folder)?;
        // One that was on the screen goes on with what it was doing.
        let first = match &run.handed {
            Some(_) => None,
            None => Some(first_command(&run, task)?),
        };
        let spent = match &run.handed {
            Some(handed) => handed.at_work.spent.usd,
            None => wanted_session(&run, &settings.paths().data, &folder)?.map_or(0.0, |id| spent_by(&id)),
        };
        let is_own = run.max_budget_usd.or(settings.settings().budget.session_usd).is_some();
        let (budget_usd, longest) = set_limits(&mut run, settings.settings().budget.session_usd, spent);
        let waits = settings.settings().background.wait_hours;
        let waits =
            waits.and_then(|hours| Duration::try_from_secs_f64(hours * 3_600.0).ok()).unwrap_or(WAITS);
        let signals = Signals::listen();
        // Its limits and its door come first. Without them another process goes on with it, or nobody.
        run.waits_for_word = true;
        let request = Request {
            args: &run,
            attended: true,
            has_screen: true,
            reads_first: false,
            folder: None,
            priced: &[],
            goes_on: None,
        };
        let Assembled { session, session_id, start, live, held, last_event, handles, model, .. } =
            assemble(request).await?;
        let (provider, client, there) = handles.providers.of(&model);
        // Later nobody would read that.
        if client.model(there).prices.is_none() {
            return Err(Failure::usage(format!(
                "{model} has no known price, so a limit of ${budget_usd:.2} can't be kept, and nobody watches what a \
                 session in the background costs. Write its `price` in the settings, under `models`."
            )));
        }
        let who_pays = handles.who_pays;
        let left = if provider == BLINK {
            who_pays.look(&client).await;
            who_pays.left()
        } else {
            None
        };
        let ours = if provider == BLINK { Ours::of(left) } else { Ours::with_a_key_of_their_own() };
        let ours = (!is_own).then_some(ours);
        let budget_usd = ours.map_or(budget_usd, |ours| ours.usd(who_pays.credit_usd()));
        session.lower_limit(spent + budget_usd);
        let by_credits = left.filter(|left| left.balance <= 0.0 && left.credits >= 1.0);
        let credits = by_credits.map(|left| {
            let most = ours.and_then(|ours| ours.in_credits()).unwrap_or(budget_usd / left.credit_usd);
            (most.min(left.credits), left.credits)
        });
        let notes = live.news();
        let data: PathBuf = settings.paths().data.clone();
        let failed = |what: &str, error: std::io::Error| Failure {
            exit: Exit::Failed,
            message: format!("{what}: {error}"),
        };
        let path = door(&data, &session_id);
        let door = Door::open(&path)
            .await
            .map_err(|error| failed("Nobody could connect to this session, so it doesn't start", error))?;
        let waiting = held.iter().map(|held| format!("{} {}", held.kind, held.name)).collect();
        // Whoever starts it reads them now, and whoever looks in later has them too.
        notes.iter().for_each(|note| out::note(note));
        let opened = host::opened("", session_id.clone(), &start, notes, waiting);
        let (tell, said) = mpsc::unbounded_channel();
        let shown = Arc::new(Shown { opened: Mutex::new(opened), may_spend: Mutex::new(budget_usd), tell });
        let audience = Arc::new(Audience::after(last_event));
        let serving = tokio::spawn(serve(door, Arc::clone(&audience), shown.clone()));
        let full_access = shown.now().permission_mode == PermissionMode::Bypass;
        let ready = Ready {
            id: session_id,
            budget_usd,
            is_own,
            credits,
            full_access,
            longest: longest.as_secs(),
            waits: waits.as_secs(),
        };
        say_ready(&ready).map_err(|error| failed("Whoever started this is gone", error))?;
        let logs = data.join("logs");
        std::fs::create_dir_all(&logs)
            .and_then(|()| detach::let_go(&logs.join("background.log")))
            .map_err(|error| failed("The log can't be written", error))?;
        let keeper = Self {
            session: Arc::new(session),
            options,
            usual: start["provider"].as_str().unwrap_or_default().to_owned(),
            providers: handles.providers,
            given: handles.given,
            leaving: None,
            live,
            shown,
            audience,
            said,
            serving,
            guests: 0,
            report: Report::default(),
            signals,
            budget_usd: spent + budget_usd,
            spent,
            ours,
            who_pays,
            left: longest,
            waits,
            tells_of: (settings.settings().screen.notify != Some(Notify::Off)).then_some(folder),
        };
        Ok((keeper, first))
    }

    async fn work(mut self, first: Option<Command>) -> Exit {
        self.session.begin();
        if let Some(first) = first {
            self.session.send(first).await;
        }
        let forced = self.until_done().await;
        self.session.send(Command::Shutdown).await;
        while let Some(event) = self.session.next_event().await {
            self.pass_on(event);
        }
        let is_taken = self.leaving.is_some();
        self.hand_back().await;
        self.audience.end();
        // Guests read what is left, and leave when they see the end.
        let gone = async {
            while self.guests > 0 {
                match self.said.recv().await {
                    Some(Said::Went(_)) => self.guests -= 1,
                    Some(Said::Came(_)) => self.guests += 1,
                    Some(Said::Command(..) | Said::End(_) | Said::TakeBack(..)) => {}
                    None => return,
                }
            }
        };
        tokio::time::timeout(GOODBYE, gone).await.ok();
        if forced.is_none() && !is_taken {
            let is_done = self.report.exit().is_done();
            self.tell_person(if is_done { "the work is done." } else { "the work stopped." });
        }
        // The socket goes with the task, and that has to be before the program does.
        self.serving.abort();
        self.serving.await.ok();
        forced.unwrap_or_else(|| self.report.exit())
    }

    /// Whoever wanted the session gets it, now that it has ended here.
    async fn hand_back(&mut self) {
        let Some(Leaving { answer, at_work }) = self.leaving.take() else { return };
        let Some(at_work) = at_work.await.ok().flatten() else {
            return answer(Err("The session ended before it could come back.".into()));
        };
        let id = self.shown.now().id.clone();
        let handed = Handed::new(id, (&self.usual, &self.providers), (self.given)(), at_work);
        let back = HandedBack { options: std::mem::take(&mut self.options), handed };
        answer(serde_json::to_value(back).map_err(|error| error.to_string()));
    }

    fn pass_on(&mut self, event: Event) {
        self.report.take(&event);
        self.shown.follow(&event);
        if matches!(event.body, EventBody::UsageUpdated { .. }) {
            // The answers say what a credit counts.
            let ours = self.ours.map(|ours| self.spent + ours.usd(self.who_pays.credit_usd()));
            if let Some(less) = ours.filter(|usd| *usd < self.budget_usd) {
                self.budget_usd = less;
                self.session.lower_limit(less);
            }
            let may_spend = (self.budget_usd - self.session.spent().usd).max(0.0);
            *self.shown.may_spend.lock().unwrap_or_else(PoisonError::into_inner) = may_spend;
        }
        self.audience.tell(&event);
    }

    /// Whoever looks at the session sees it there.
    fn tell_person(&self, what: &str) {
        if let Some(folder) = self.tells_of.as_ref().filter(|_| self.guests == 0) {
            tell::person(folder, what);
        }
    }

    /// Whether an agent works, or something comes by itself. Then the end of a turn is not the end.
    fn has_work(&self) -> bool {
        let report = &self.report;
        report.in_turn || report.agents > 0 || !report.schedules.is_empty()
    }

    /// Returns why it ended, when it wasn't done.
    async fn until_done(&mut self) -> Option<Exit> {
        let mut asked_since: Option<SystemTime> = None;
        let mut last_event = Instant::now();
        loop {
            // Its own time stands still while it waits for the person, and theirs while they look.
            let is_asked = self.report.questions > 0;
            match (is_asked && self.guests == 0, asked_since) {
                (true, None) => {
                    asked_since = Some(SystemTime::now());
                    self.tell_person("a question waits for you.");
                }
                (false, Some(_)) => asked_since = None,
                _ => {}
            }
            let limit = match asked_since {
                Some(since) => left_of(self.waits, since),
                None if is_asked => Duration::MAX,
                None => self.left,
            };
            let began = Instant::now();
            let may_end = self.guests == 0 && !is_asked && !self.has_work() && self.leaving.is_none();
            // Commands that the model sent to the background are waited for while they say something.
            let commands = self.report.background.len();
            let quiet = BACKGROUND.saturating_sub(last_event.elapsed());
            tokio::select! {
                biased;
                exit = self.signals.after(0) => {
                    self.session.send(Command::Interrupt).await;
                    return Some(exit);
                }
                event = self.session.next_event() => match event {
                    Some(event) => {
                        last_event = Instant::now();
                        self.pass_on(event);
                        let news = self.live.news();
                        news.into_iter().for_each(|text| self.session.tell(EventBody::Notice { text }));
                    }
                    None => return None,
                },
                said = self.said.recv() => match said? {
                    Said::Command(command, guest) => {
                        self.session.send_from(command, name(&guest)).await;
                    }
                    Said::Came(guest) => {
                        self.guests += 1;
                        let program = guest.program.as_deref().map(shown);
                        self.session.tell(EventBody::ScreenJoined { process: guest.process, program });
                    }
                    Said::Went(guest) => {
                        self.guests -= 1;
                        self.session.tell(EventBody::ScreenLeft { process: guest.process });
                    }
                    Said::TakeBack(_, answer) if is_asked || self.leaving.is_some() => {
                        answer(Err("It waits for an answer, or it is on its way already.".into()));
                    }
                    Said::TakeBack(guest, answer) => {
                        let text = format!("It goes on in the window of {}.", name(&guest));
                        self.session.tell(EventBody::Notice { text });
                        let session = Arc::clone(&self.session);
                        let at_work = tokio::spawn(async move { session.hand_over().await });
                        self.leaving = Some(Leaving { answer, at_work });
                    }
                    Said::End(guest) => {
                        let text = format!("Stopped by {}.", name(&guest));
                        self.session.tell(EventBody::Notice { text });
                        self.session.send(Command::Interrupt).await;
                        return Some(Exit::Interrupted);
                    }
                },
                () = tokio::time::sleep(quiet), if may_end && commands > 0 => {
                    let text = format!("{commands} background commands said nothing for 10 minutes and are ended.");
                    self.session.tell(EventBody::Notice { text });
                    return None;
                }
                () = self.session.idle(), if may_end && commands == 0 => {
                    // The last events may have come while we asked.
                    match self.session.try_next_event() {
                        Some(event) => self.pass_on(event),
                        None => return None,
                    }
                }
                // By the clock on the wall a day can be over much sooner than this timer knows.
                () = tokio::time::sleep(LOOK), if limit > LOOK => {}
                () = tokio::time::sleep(limit), if limit <= LOOK => {
                    let text = if is_asked {
                        "Nobody answered, so the session ends here. Whoever goes on with --resume is asked again."
                    } else {
                        "The time of this session is over. It can go on later with --resume."
                    };
                    self.session.tell(EventBody::Notice { text: text.into() });
                    if is_asked {
                        self.session.leave_open().await;
                    } else {
                        self.session.send(Command::Interrupt).await;
                    }
                    return Some(Exit::OutOfTime);
                }
            }
            if !is_asked {
                self.left = self.left.saturating_sub(began.elapsed());
            }
        }
    }
}

/// A question waits by the clock on the wall. Work is counted without the time in which the computer sleeps.
fn left_of(waits: Duration, since: SystemTime) -> Duration {
    // A clock that was set back says nothing.
    waits.saturating_sub(since.elapsed().unwrap_or_default())
}

/// `process 4242 (/usr/local/bin/blinkcode)`
fn name(guest: &Guest) -> String {
    let process = format!("process {}", guest.process);
    match &guest.program {
        Some(program) => format!("{process} ({})", shown(program)),
        None => process,
    }
}

/// Whoever made the program chose its name, and this is read on a screen.
fn shown(program: &Path) -> String {
    let clean = |letter: &char| !letter.is_control() && !('\u{202a}'..='\u{202e}').contains(letter);
    program.to_string_lossy().chars().filter(clean).take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_waits_by_the_clock_on_the_wall() {
        let day = Duration::from_secs(24 * 60 * 60);
        let hour = Duration::from_secs(60 * 60);
        let now = SystemTime::now();
        // Most of it the computer slept.
        assert_eq!(left_of(day, now - day - hour), Duration::ZERO);
        assert!(left_of(day, now - hour) > day - 2 * hour);
        assert_eq!(left_of(day, now + hour), day, "the clock was set back");
    }
}
