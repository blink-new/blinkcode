//! A crew without models: each agent does what the test wrote for it, in the real copy it got.

#![allow(clippy::unwrap_used, reason = "only tests use this")]
#![allow(dead_code, reason = "each test uses its own part")]

use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use blinkcode_api::{
    AgentRequest, CommandError, CommandRequest, CommandRunner, Confinement, FileChange, FileJournal,
    RunningCommand, SessionHost, Tool, ToolContext, ToolError, ToolOutput,
};
use blinkcode_protocol::{
    Event, EventBody, Question, Swarm, SwarmOrder, SwarmStep, Todo, ToolSpec, TurnOutcome,
    swarm::{SwarmOptions, SwarmPhase},
};
use blinkcode_swarm::{Crew, Delivered, Done, Hire, Kept, Place, Price, Ran, Role, Settings, Words, Working};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    sync::{Notify, mpsc},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

/// Only ends a broken test. Git alone takes seconds on a busy Windows machine.
const HANGS: Duration = Duration::from_secs(60);

/// What an agent finds when its work begins.
#[derive(Clone)]
pub struct Scene {
    pub agent: String,
    pub words: String,
    /// What it is shown at the start, named from its copy.
    pub shows: Vec<String>,
    pub place: Option<Place>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub stop: CancellationToken,
    pub crew: Arc<Inner>,
}

impl Scene {
    pub fn write(&self, name: &str, text: &str) {
        write(&self.place.as_ref().unwrap().root, name, text);
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.place.as_ref().unwrap().root.join(name)).unwrap_or_default()
    }

    pub fn delete(&self, name: &str) {
        fs::remove_file(self.place.as_ref().unwrap().root.join(name)).unwrap();
    }

    pub async fn call(&self, tool: &str, input: Value) -> Result<ToolOutput, ToolError> {
        let tool = self.tools.iter().find(|known| known.spec().name == tool).unwrap();
        tool.run(tool.prepare(input)?, context()).await
    }
}

pub type Act = Box<dyn FnOnce(Scene) -> Pin<Box<dyn Future<Output = Done> + Send>> + Send>;

/// Something an agent does, and then it is done.
pub fn act<F: Future<Output = ()> + Send + 'static>(work: impl FnOnce(Scene) -> F + Send + 'static) -> Act {
    Box::new(|scene| {
        Box::pin(async move {
            let stop = scene.stop.clone();
            tokio::select! {
                () = work(scene) => done(TurnOutcome::Done),
                () = stop.cancelled() => done(TurnOutcome::Interrupted),
            }
        })
    })
}

/// Writes one file.
pub fn writes(name: &'static str, text: &'static str) -> Act {
    act(move |scene| async move { scene.write(name, text) })
}

pub fn ends(outcome: TurnOutcome) -> Act {
    Box::new(move |_| Box::pin(async move { done(outcome) }))
}

/// Works until it is stopped.
pub fn never_ends() -> Act {
    act(|_| std::future::pending())
}

pub fn done(outcome: TurnOutcome) -> Done {
    let error = (outcome == TurnOutcome::Failed).then(|| "the provider is gone".to_owned());
    Done { outcome, words: "I am done.".into(), error, needs_person: false, by_person: false }
}

pub fn proposes(plan: Value) -> Act {
    act(move |scene| async move {
        scene.call("ProposePlan", plan).await.ok();
    })
}

/// A review that finds this.
pub fn finds(findings: &'static [(&'static str, &'static str)]) -> Act {
    act(move |scene| async move {
        let list: Vec<Value> =
            findings.iter().map(|(place, problem)| json!({"place": place, "problem": problem})).collect();
        scene.call("ReportFindings", json!({"findings": list, "summary": "Read it all."})).await.unwrap();
    })
}

pub struct Inner {
    /// What each agent does, by the name of its task. The last one is done again and again.
    acts: Mutex<BTreeMap<String, VecDeque<Act>>>,
    pub events: Mutex<Vec<Event>>,
    pub said: Mutex<Vec<String>>,
    pub told: Mutex<Vec<(String, String)>>,
    /// Everybody who was hired, or went on: title, model, first words.
    pub hired: Mutex<Vec<(String, String, String)>>,
    agents: Mutex<BTreeMap<String, Scene>>,
    names: Mutex<BTreeMap<String, String>>,
    last: AtomicUsize,
    pub busy: AtomicUsize,
    pub busiest: AtomicUsize,
    pub checks: Mutex<Vec<String>>,
    pub spent: Mutex<f64>,
    pub limit: Mutex<f64>,
    /// Calls that the provider didn't take.
    pub refusals: AtomicU64,
    changed: Notify,
    pub runs_nothing: AtomicBool,
    /// A file that a rule closes in the person's folder.
    pub closed: Mutex<Option<String>>,
    /// What the person writes in their folder while they are asked about the result.
    pub while_asked: Mutex<Option<(PathBuf, String)>>,
    project: PathBuf,
}

/// The crew as the run sees it.
struct Fake(Arc<Inner>);

impl Inner {
    /// Waits for something that others of the crew do.
    pub async fn until(&self, fits: impl Fn(&Self) -> bool) {
        while !fits(self) {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn work(self: &Arc<Self>, title: &str, scene: Scene) -> Working {
        let act = self.acts.lock().unwrap().get_mut(title).and_then(VecDeque::pop_front);
        let act = act.unwrap_or_else(|| panic!("nobody said what {title} does now"));
        let inner = Arc::clone(self);
        Box::pin(async move {
            let now = inner.busy.fetch_add(1, Ordering::SeqCst) + 1;
            inner.busiest.fetch_max(now, Ordering::SeqCst);
            let _rests = Rests(Arc::clone(&inner));
            act(scene).await
        })
    }
}

struct Rests(Arc<Inner>);

impl Drop for Rests {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl Crew for Fake {
    fn hire(&self, order: Hire) -> Result<(String, Working), String> {
        let agent = format!("a{}", self.0.last.fetch_add(1, Ordering::SeqCst) + 1);
        let title = if order.role == Role::Lead { "lead".into() } else { order.title.clone() };
        self.0.hired.lock().unwrap().push((title.clone(), order.model, order.words.clone()));
        let named = |path: &PathBuf| {
            let root = &order.place.as_ref().unwrap().root;
            path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")
        };
        let shows = order.shows.iter().map(named).collect();
        let scene = Scene {
            agent: agent.clone(),
            words: order.words,
            shows,
            place: order.place,
            tools: order.tools,
            stop: order.stop,
            crew: Arc::clone(&self.0),
        };
        self.0.agents.lock().unwrap().insert(agent.clone(), scene.clone());
        self.0.names.lock().unwrap().insert(agent.clone(), title.clone());
        let work = self.0.work(&title, scene);
        let heard = order.heard;
        Ok((
            agent,
            Box::pin(async move {
                // Its first answer begins a moment after it started.
                tokio::time::sleep(Duration::from_millis(5)).await;
                heard.inspect(|heard| heard.notify_one());
                work.await
            }),
        ))
    }

    fn go_on(&self, agent: &str, words: &str, stop: &CancellationToken) -> Result<Working, String> {
        let known = self.0.agents.lock().unwrap().get(agent).cloned();
        let mut scene = known.ok_or("it is gone")?;
        (scene.words, scene.stop) = (words.to_owned(), stop.clone());
        let title = self.0.names.lock().unwrap()[agent].clone();
        self.0.hired.lock().unwrap().push((title.clone(), format!("{agent} again"), words.to_owned()));
        Ok(self.0.work(&title, scene))
    }

    fn tell(&self, agent: &str, words: Words) {
        let (Words::Note(text) | Words::Person(text)) = words;
        self.0.told.lock().unwrap().push((self.0.names.lock().unwrap()[agent].clone(), text));
        self.0.changed.notify_waiters();
    }

    /// Commands of the tests: `has <file> <text>`, `lacks <file>`, `calls <file> <api>`, which wants
    /// the last word of a file in another one, `serves`, which wants a port that anybody at work has,
    /// `serves twice`, which never gets one, `hangs` and `nonsense`.
    async fn run(&self, command: &str, place: &Place, stop: &CancellationToken) -> Result<Ran, String> {
        self.0.checks.lock().unwrap().push(command.to_owned());
        let ran = |code: i32, output: String| Ok(Ran { exit_code: Some(code), output });
        for part in command.split(" && ") {
            let part = part.trim_start_matches('(').trim_end_matches(')');
            let words: Vec<&str> = part.splitn(3, ' ').collect();
            match words[..] {
                ["has", file, text] => {
                    let content = fs::read_to_string(place.cwd.join(file)).unwrap_or_default();
                    // What a check leaves behind must not stay.
                    fs::write(place.cwd.join("left-by-check"), "x").unwrap();
                    if !content.contains(text) {
                        return ran(1, format!("expected {text} in {file}, found {content:?}"));
                    }
                }
                ["calls", file, api] => {
                    let read = |name| fs::read_to_string(place.cwd.join(name)).unwrap_or_default();
                    let (caller, api) = (read(file), read(api));
                    let called = caller.split_whitespace().last().unwrap_or("nothing");
                    if !api.contains(called) {
                        return ran(1, format!("{called} isn't defined"));
                    }
                }
                ["lacks", file] if place.cwd.join(file).exists() => {
                    return ran(1, format!("{file} is there"));
                }
                ["lacks", _] => {}
                ["serves"] if self.0.busy.load(Ordering::SeqCst) == 0 => {}
                ["serves", ..] => {
                    return ran(1, "Error: listen EADDRINUSE: address already in use :::3000".into());
                }
                ["hangs"] => {
                    stop.cancelled().await;
                    return Ok(Ran { exit_code: None, output: String::new() });
                }
                _ => return ran(127, format!("{part}: command not found")),
            }
        }
        ran(0, "fine".into())
    }

    fn forbids(&self, command: &str) -> Option<String> {
        if self.0.runs_nothing.load(Ordering::SeqCst) {
            return Some("there is no sandbox".into());
        }
        command.contains("rm -rf").then(|| "a rule of yours says no".into())
    }

    fn record(&self, step: SwarmStep) -> Event {
        // Every step has to survive the session file.
        let mut events = self.0.events.lock().unwrap();
        let event =
            Event { seq: events.len() as u64 + 1, at: 0, agent_id: None, body: EventBody::Swarm(step) };
        let line = serde_json::to_string(&event).unwrap();
        events.push(serde_json::from_str(&line).unwrap());
        drop(events);
        self.0.changed.notify_waiters();
        event
    }

    fn say(&self, text: String) {
        self.0.said.lock().unwrap().push(text);
        self.0.changed.notify_waiters();
    }

    fn refuse(&self, why: String) {
        self.say(why);
    }

    fn model(&self, name: &str) -> Result<String, String> {
        if name == "unknown" { Err("There is no model unknown.".into()) } else { Ok(name.to_owned()) }
    }

    fn price(&self, model: &str) -> Option<Price> {
        (model != "free").then_some(Price { input: 1.0, cached_input: 0.1, output: 2.0 })
    }

    fn open_purse(&self, limit_usd: f64, spent_usd: f64) {
        (*self.0.limit.lock().unwrap(), *self.0.spent.lock().unwrap()) = (limit_usd, spent_usd);
    }

    fn raise_limit(&self, limit_usd: f64) {
        assert!(*self.0.limit.lock().unwrap() > 0.0, "there is no purse to raise the limit of");
        *self.0.limit.lock().unwrap() = limit_usd;
    }

    fn spent(&self) -> f64 {
        *self.0.spent.lock().unwrap()
    }

    fn refusals(&self) -> u64 {
        self.0.refusals.load(Ordering::SeqCst)
    }

    fn is_at_limit(&self) -> bool {
        self.spent() >= *self.0.limit.lock().unwrap()
    }

    async fn may_deliver(&self, files: &[Delivered]) -> Result<(), Kept> {
        let meanwhile = self.0.while_asked.lock().unwrap().take();
        meanwhile.iter().for_each(|(path, text)| fs::write(path, text).unwrap());
        match &*self.0.closed.lock().unwrap() {
            Some(name) if files.iter().any(|file| file.name == *name) => {
                Err(Kept { reason: "A rule closes them.".into(), files: vec![name.clone()] })
            }
            _ => Ok(()),
        }
    }

    async fn deliver(&self, files: Vec<Delivered>) -> Result<(), String> {
        for file in files {
            match file.content {
                Some(content) => {
                    fs::create_dir_all(file.path.parent().unwrap()).unwrap();
                    fs::write(&file.path, content).unwrap();
                }
                None => fs::remove_file(&file.path).unwrap(),
            }
        }
        Ok(())
    }
}

/// A project, a crew and a running swarm.
pub struct Stage {
    all: TempDir,
    pub project: PathBuf,
    pub crew: Arc<Inner>,
    orders: Option<mpsc::UnboundedSender<SwarmOrder>>,
    task: Option<JoinHandle<()>>,
}

impl Stage {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let all = tempfile::tempdir().unwrap();
        let project = all.path().join("project");
        fs::create_dir(&project).unwrap();
        // On a Mac the folder for temporary files is behind a link.
        let project = fs::canonicalize(project).unwrap();
        files.iter().for_each(|(name, text)| write(&project, name, text));
        let crew = Arc::new(Inner {
            acts: Mutex::default(),
            events: Mutex::default(),
            said: Mutex::default(),
            told: Mutex::default(),
            hired: Mutex::default(),
            agents: Mutex::default(),
            names: Mutex::default(),
            last: AtomicUsize::new(0),
            busy: AtomicUsize::new(0),
            busiest: AtomicUsize::new(0),
            checks: Mutex::default(),
            closed: Mutex::default(),
            while_asked: Mutex::default(),
            spent: Mutex::new(0.0),
            limit: Mutex::new(0.0),
            refusals: AtomicU64::new(0),
            changed: Notify::new(),
            runs_nothing: AtomicBool::new(false),
            project: project.clone(),
        });
        let mut stage = Self { all, project, crew, orders: None, task: None };
        stage.open();
        stage
    }

    /// Starts the program, with what the session file has.
    pub fn open(&mut self) {
        let mut settings = Settings::new(
            self.all.path().join("homes"),
            "session".into(),
            self.project.clone(),
            "large".into(),
            "small".into(),
        );
        // Whatever computer the test runs on.
        settings.writers = 4;
        let earlier = self.state();
        let (orders, received) = mpsc::unbounded_channel();
        let crew: Arc<dyn Crew> = Arc::new(Fake(Arc::clone(&self.crew)));
        self.task = Some(tokio::spawn(blinkcode_swarm::run(crew, settings, earlier, received)));
        self.orders = Some(orders);
    }

    /// The program is killed. `lost` steps at the end didn't get into the session file.
    pub async fn kill(&mut self, lost: usize) {
        let task = self.task.take().unwrap();
        task.abort();
        task.await.ok();
        // Its agents die with it.
        self.crew.agents.lock().unwrap().clear();
        let mut events = self.crew.events.lock().unwrap();
        let left = events.len() - lost;
        events.truncate(left);
    }

    pub fn does(&self, title: &str, acts: impl IntoIterator<Item = Act>) {
        self.crew.acts.lock().unwrap().entry(title.into()).or_default().extend(acts);
    }

    pub fn order(&self, order: SwarmOrder) {
        self.orders.as_ref().unwrap().send(order).unwrap();
    }

    pub fn state(&self) -> Option<Swarm> {
        Swarm::from_events(self.crew.events.lock().unwrap().iter())
    }

    /// Asks for a plan with these parts, and says yes to it.
    pub async fn start(&self, plan: Value) {
        self.plan(plan).await;
        self.say_yes();
        self.until("the start", |swarm| swarm.phase != SwarmPhase::Proposed).await;
    }

    pub async fn plan(&self, plan: Value) {
        self.does("lead", [proposes(plan)]);
        let plans = || self.tries("lead").len();
        let before = plans();
        self.order(SwarmOrder::Plan { job: "the job".into(), options: SwarmOptions::default() });
        self.until("a plan", |swarm| plans() > before && swarm.phase != SwarmPhase::Planning).await;
    }

    pub fn say_yes(&self) {
        self.order(SwarmOrder::Start { plan: self.state().unwrap().plan });
    }

    pub async fn until(&self, what: &str, fits: impl Fn(&Swarm) -> bool) -> Swarm {
        let wait = async {
            loop {
                let changed = self.crew.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if let Some(state) = self.state().filter(|state| fits(state)) {
                    return state;
                }
                changed.await;
            }
        };
        tokio::time::timeout(HANGS, wait).await.unwrap_or_else(|_| {
            let said = self.crew.said.lock().unwrap().join("\n");
            panic!("waited for {what} in vain.\nSaid: {said}\nSteps: {:#?}", self.steps())
        })
    }

    pub async fn finished(&self) -> Swarm {
        self.until("the end", |swarm| swarm.phase == SwarmPhase::Finished).await
    }

    pub async fn until_said(&self, words: &str) -> String {
        let wait = async {
            loop {
                let changed = self.crew.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if let Some(text) =
                    self.crew.said.lock().unwrap().iter().rev().find(|text| text.contains(words))
                {
                    return text.clone();
                }
                changed.await;
            }
        };
        tokio::time::timeout(HANGS, wait)
            .await
            .unwrap_or_else(|_| panic!("nobody said {words}: {:?}", self.crew.said.lock().unwrap()))
    }

    pub fn steps(&self) -> Vec<SwarmStep> {
        let events = self.crew.events.lock().unwrap();
        events
            .iter()
            .filter_map(|event| match &event.body {
                EventBody::Swarm(step) => Some(step.clone()),
                _ => None,
            })
            .collect()
    }

    /// How often somebody worked on a task.
    pub fn tries(&self, title: &str) -> Vec<String> {
        let hired = self.crew.hired.lock().unwrap();
        hired.iter().filter(|(name, ..)| name == title).map(|(_, model, _)| model.clone()).collect()
    }

    pub fn first_words(&self, title: &str, at: usize) -> String {
        let hired = self.crew.hired.lock().unwrap();
        hired.iter().filter(|(name, ..)| name == title).nth(at).unwrap().2.clone()
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.project.join(name)).unwrap_or_default()
    }

    pub fn homes(&self) -> usize {
        fs::read_dir(self.all.path().join("homes")).map_or(0, |homes| homes.count())
    }
}

pub fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Parts without a shared file: each writes `<name>.txt`, and its check looks for `ok` there.
pub fn parts(names: &[(&str, &[&str])]) -> Value {
    let tasks: Vec<Value> = names
        .iter()
        .map(|(name, after)| {
            json!({
                "name": name, "goal": format!("Write {name}."), "files": [format!("{name}.txt")],
                "check": format!("has {name}.txt ok"), "after": after,
            })
        })
        .collect();
    json!({"tasks": tasks})
}

/// None of the tools of a swarm uses anything of this.
fn context() -> ToolContext {
    let (live, _) = mpsc::unbounded_channel();
    // An agent that is ended hears of it in its last call.
    let cancel = CancellationToken::new();
    cancel.cancel();
    ToolContext {
        call_id: "c1".into(),
        agent_id: None,
        cwd: PathBuf::new(),
        cancel,
        live,
        commands: Arc::new(Nobody),
        confinement: Confinement::None,
        files: Arc::new(Nobody),
        session: Arc::new(Nobody),
        notes_steps: false,
    }
}

struct Nobody;

fn no<T>() -> Result<T, ToolError> {
    Err(ToolError::Failed("not here".into()))
}

#[async_trait::async_trait]
impl CommandRunner for Nobody {
    async fn start(&self, _: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Err(CommandError::Start("not here".into()))
    }
    fn can_confine(&self) -> bool {
        false
    }
}

impl FileJournal for Nobody {
    fn read(&self, _: &Path, _: &fs::File) -> Result<Vec<u8>, ToolError> {
        no()
    }
    fn apply(&self, _: &str, _: Vec<FileChange>) -> Result<(), ToolError> {
        no()
    }
}

#[async_trait::async_trait]
impl SessionHost for Nobody {
    async fn ask(&self, _: Vec<Question>) -> Result<Vec<String>, ToolError> {
        no()
    }
    fn set_todos(&self, _: Vec<Todo>) {}
    async fn propose_plan(&self, _: String) -> Result<ToolOutput, ToolError> {
        no()
    }
    async fn run_agent(&self, _: AgentRequest) -> Result<ToolOutput, ToolError> {
        no()
    }
    async fn load_skill(&self, _: &str, _: &str) -> Result<ToolOutput, ToolError> {
        no()
    }
    fn find_tools(&self, _: &str) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn is_listed(&self, _: &str) -> bool {
        false
    }
    fn background_started(&self, _: &str, _: &str) {}
    fn background_event(&self, _: &str, _: String, _: bool) {}
}
