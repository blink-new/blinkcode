//! What a session may do without asking, and the walls around its commands. The rules of the
//! settings, as they are at this moment, are judged by the permission engine; what then holds for
//! a command comes from [`Walls`].

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_api::Confinement;
use blinkcode_config::{Behavior, Config, Edit, Extensions, Level, MemoryScope, Origin};
use blinkcode_engine::{Does, PermissionCheck, Permissions, Verdict};
use blinkcode_permissions::{
    Action, Busy, Call, Evaluation, Hold, Listeners, Made, PermissionEngine, Places, RuleSet, Variables,
};
use blinkcode_protocol::{Access, PermissionMode, RuleScope, ScriptSum};
use blinkcode_tools::{HoldHelpers, PassesOver, PathOutside};
use serde_json::json;

use super::{
    Draft, Failure, Ground, Live, Notes,
    draft::Refuses,
    extensions::variables,
    live,
    saved::Left,
    usage,
    walls::{self, Closed, Held, Refused, Walls},
};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    let (config, notes) = (&ground.config, &ground.notes);
    walls::without_effect(config).into_iter().for_each(|note| notes.take(note));
    let build = |cautious| {
        Walls::new(config, &ground.trial, &ground.cwd, &ground.outputs, cautious)
            .trusting(config, ground.waits.is_empty())
    };
    let (usual, careful) = (build(false), build(true));
    let walls = if ground.live.is_careful() { &careful } else { &usual };
    let (begins, second_look) =
        ground.cli.mode().map_or_else(|| walls.start_mode(config), |mode| (mode, None));
    if let Some(why) = walls.needs_questions().filter(|_| begins == PermissionMode::Bypass) {
        return Err(usage(why));
    }
    let goes_on_in = goes_on_in(ground, begins, walls.is_trusted());
    let mode = goes_on_in.unwrap_or(begins);
    draft.options.permission_mode = begins;
    draft.options.second_look = second_look.filter(|_| goes_on_in.is_none());
    (draft.options.goes_on_in, draft.handles.goes_on_in) = (goes_on_in, goes_on_in);
    draft.handles.begins_in = begins;
    // In another folder than before the file has to say it too, or the mode chosen there would count here next time.
    let is_told = ground.goes_on.is_some() || !is_here(ground);
    if let Some(resume) = draft.options.resume.as_mut().filter(|_| is_told) {
        resume.mode = ground.saved.left.map(|left| left.mode);
    }
    draft.tools.output_folder = walls.outputs().to_owned();
    draft.tools.language_servers = walls.language_servers(config.language_servers(&ground.found));
    draft.tools.formatters = walls.formatters(config);

    let (live, found) = (Arc::clone(&ground.live), Arc::clone(&ground.found));
    let rules = Rules::new(live, Both { usual, careful }, found, &ground.outputs);
    draft.tools.passes_over = rules.passes_over();
    draft.tools.helpers = rules.helpers();
    draft.tools.path_outside = rules.path_outside();
    draft.refuses = rules.refuses();
    let (told, attended) = (Arc::clone(&rules), ground.attended);
    draft.handles.held_by = Some(Box::new(move || told.held(mode, attended)));
    let listed = Arc::clone(&rules);
    draft.handles.rules = Some(Arc::new(move || listed.list()));
    draft.parts.permissions = rules;
    Ok(())
}

/// Whether the session goes on in the folder it worked in last.
fn is_here(ground: &Ground<'_>) -> bool {
    ground.saved.before.as_ref().is_some_and(|before| before.was_in(&ground.cwd))
}

/// The mode of a session that somebody comes back to, or goes on to, when it isn't the `usual` one of the command line
/// or the settings. It has it before anything can run: no turn begins with more than the person left it with.
fn goes_on_in(ground: &Ground<'_>, usual: PermissionMode, is_trusted: bool) -> Option<PermissionMode> {
    let is_stricter = |mode: &PermissionMode| mode.is_stricter_than(usual);
    let Some(goes_on) = ground.goes_on else {
        // Nobody reads what a script may do by itself, so it never gets more than this start gives.
        let left = ground.saved.left.filter(|_| ground.cli.mode().is_none())?;
        if left.mode == PermissionMode::Bypass && usual != PermissionMode::Bypass {
            ground.notes.speak_up(
                "This session ran without questions before. That doesn't come back by itself: \
                 --permission-mode bypass switches it on again.",
            );
        }
        return Some(left.mode).filter(is_stricter);
    };
    // One that asks less was chosen for the folder in front of the person, as long as they trust it.
    let may_ask_less = is_here(ground) && is_trusted && !ground.config.cautious();
    let comes_back = |mode: &PermissionMode| {
        may_ask_less || !matches!(mode, PermissionMode::AcceptEdits | PermissionMode::Auto)
    };
    let mode = match ground.saved.left.filter(|_| goes_on.as_left) {
        Some(Left { mode: PermissionMode::Bypass, .. }) => goes_on.shown.filter(is_stricter),
        // What nobody chose there was right for that start. It never gives more than this one.
        Some(Left { mode, was_chosen }) => {
            Some(mode).filter(|mode| is_stricter(mode) || was_chosen && comes_back(mode))
        }
        None => goes_on.chosen,
    };
    // Full access is there while the command line or the settings give it, and is never taken along.
    let mode = mode.filter(|mode| *mode != usual && *mode != PermissionMode::Bypass)?;
    match ground.live.may_use_mode(mode) {
        Ok(()) => Some(mode),
        Err(_) => (usual == PermissionMode::Bypass).then_some(PermissionMode::Default),
    }
}

/// The same for calls from another program, where no session of a person is: the permissions, and what
/// `Grep` and `Glob` leave out.
pub fn for_others(
    live: &Arc<Live>,
    found: Extensions,
    outputs: &Path,
    build: impl Fn(bool) -> Walls,
) -> (Arc<dyn Permissions>, PassesOver) {
    let walls = Both { usual: build(false), careful: build(true) };
    let rules = Rules::new(Arc::clone(live), walls, Arc::new(found), outputs);
    let passes_over = rules.passes_over();
    (rules, passes_over)
}

/// The walls of a session, and those for the time in which something that protects the person
/// can't be honoured.
struct Both {
    usual: Walls,
    careful: Walls,
}

/// The permissions of one session, shared by all who ask.
struct Rules {
    live: Arc<Live>,
    walls: Both,
    /// The model reads there what was too long for the conversation.
    outputs: PathBuf,
    /// Skills and plugins, and the folders of those that were on when the session began.
    found: Arc<Extensions>,
    brought: Vec<PathBuf>,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// The settings an engine was made from, whether the company's file could be read, and whether
    /// the careful walls hold with it.
    made_from: Option<(Arc<Config>, bool, bool)>,
    engine: Option<Arc<PermissionEngine>>,
    places: Places,
    /// What the person allowed for this session.
    given: Vec<String>,
    /// What its commands made for a while.
    made: Arc<Made>,
    /// What hooks of the person have set for commands, the last one last.
    exported: Arc<Mutex<Vec<(String, String)>>>,
}

/// A rule for whoever wants to know what counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub behavior: Behavior,
    pub rule: String,
    /// `None`: the person said it in this session.
    pub origin: Option<Origin>,
    /// Why it doesn't do what it says.
    pub problem: Option<String>,
}

/// Looks at the rules of a session.
pub type Look = Arc<dyn Fn() -> Vec<Listed> + Send + Sync>;

impl Rules {
    /// Refusals first, then questions, then permissions: that is how they win.
    fn list(&self) -> Vec<Listed> {
        let config = self.live.now();
        let read = RuleSet::from_config(&config);
        let of_files = config.permission_rules().into_iter().map(|rule| {
            let about_it = read.problems().iter().find(|problem| {
                (problem.behavior, &problem.text, &problem.origin)
                    == (rule.behavior, &rule.rule, &rule.origin)
            });
            let problem = about_it.map(|problem| problem.message.clone());
            Listed { behavior: rule.behavior, rule: rule.rule, origin: Some(rule.origin), problem }
        });
        let waits =
            config.held_back().iter().filter(|held| held.kind == "permissions" && held.name == "allow");
        let waits = waits.map(|held| Listed {
            behavior: Behavior::Allow,
            rule: held.what.clone(),
            origin: Some(held.origin.clone()),
            problem: Some("off until trusted · /trust".to_owned()),
        });
        let problem =
            config.policy().company_rules_only().then(|| "Only your company's rules count".to_owned());
        let given = self.now().given.clone();
        let given = given.into_iter().map(|rule| Listed {
            behavior: Behavior::Allow,
            rule,
            origin: None,
            problem: problem.clone(),
        });
        of_files.chain(waits).chain(given).collect()
    }

    /// Looks through the project at once for files that rules refuse, beside whatever comes next,
    /// so that the first command doesn't wait for it.
    fn new(live: Arc<Live>, walls: Both, found: Arc<Extensions>, outputs: &Path) -> Arc<Self> {
        let config = live.now();
        let brought = config.readable_folders(&found);
        let rules = Self { live, walls, outputs: outputs.to_owned(), found, brought, now: Mutex::default() };
        // Before any command runs, because one could change where these folders lead.
        rules.now().places = rules.places(&config, Places::from_config(&config));
        let rules = Arc::new(rules);
        let looks = Arc::clone(&rules);
        std::thread::spawn(move || {
            if let Some(folder) = looks.engine().refused_files().unseen {
                looks.live.tell(format!(
                    "Blink Code couldn't check every file against your rules. Starting at {}, a program \
                     in the sandbox could read a blocked file.",
                    folder.display()
                ));
            }
        });
        rules
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine for the settings as they are now. It is made again when a file has changed.
    fn engine(&self) -> Arc<PermissionEngine> {
        self.engine_for(self.live.now()).0
    }

    /// With the walls that hold now.
    fn engine_for(&self, config: Arc<Config>) -> (Arc<PermissionEngine>, &Walls) {
        let is_broken = self.live.is_broken();
        let walls = |is_careful| if is_careful { &self.walls.careful } else { &self.walls.usual };
        let mut now = self.now();
        if let (Some((from, was_broken, is_careful)), Some(engine)) = (&now.made_from, &now.engine)
            && Arc::ptr_eq(from, &config)
            && *was_broken == is_broken
        {
            return (Arc::clone(engine), walls(*is_careful));
        }
        let is_careful = is_broken || live::careful(&config);
        let walls = walls(is_careful);
        let places = self.places(&config, Places::from_config_after(&config, &now.places));
        for folder in places.left_out().iter().filter(|folder| !now.places.left_out().contains(folder)) {
            self.live.tell(format!(
                "{} is a link that a command could have made, so this session doesn't open it. The next one does.",
                folder.display()
            ));
        }
        let can_confine = walls.why_unconfined().is_none();
        let engine = PermissionEngine::from_config(&config, places.clone(), can_confine);
        let mut engine = engine.with_made(Arc::clone(&now.made));
        now.places = places;
        if is_careful {
            engine = engine.asking_about_all();
        }
        let only_company = config.policy().company_rules_only();
        for rule in now.given.iter().filter(|_| !only_company) {
            // It was read when it was given.
            let _ = engine.allow(rule, Origin::default());
        }
        let (theirs, before) = (walls.clone(), engine.clone());
        let live = Arc::clone(&self.live);
        let engine = engine.with_busy(Busy(Arc::new(move || live.is_busy())));
        let engine = engine.with_listeners(Listeners(Arc::new(move |mode, port| {
            theirs.listener(mode, port, &closed(&before))
        })));
        let engine = engine.with_variables(self.variables(&config, &now.exported));
        let engine = Arc::new(engine);
        now.made_from = Some((config, is_broken, is_careful));
        now.engine = Some(Arc::clone(&engine));
        (engine, walls)
    }

    /// What a command outside gets: the settings go before a hook, and that before what we were started with.
    fn variables(&self, config: &Config, exported: &Arc<Mutex<Vec<(String, String)>>>) -> Variables {
        // What is wrong with them was told at the start.
        let own = variables(config, &Notes::new(true)).own;
        let (exported, usual) = (Arc::clone(exported), Variables::default());
        Variables(Arc::new(move |name| {
            let of = |all: &[(String, String)]| {
                all.iter().rev().find(|(known, _)| known == name).map(|(_, value)| value.clone())
            };
            let of_a_hook = || of(&exported.lock().unwrap_or_else(PoisonError::into_inner));
            of(&own).or_else(of_a_hook).or_else(|| (usual.0)(name))
        }))
    }

    /// The mode that counts: the company can take one away while a session runs, and a screen can
    /// ask for one that isn't for this person.
    fn mode(&self, wanted: PermissionMode, config: &Config) -> PermissionMode {
        let is_refused = config.may_use_mode(wanted).is_err()
            || wanted == PermissionMode::Bypass && self.walls.usual.needs_questions().is_some();
        if is_refused { PermissionMode::Default } else { wanted }
    }

    /// What holds the commands at this moment. Waits for the trial of the sandbox.
    fn held(&self, wanted: PermissionMode, attended: bool) -> Held {
        let config = self.live.now();
        let mode = self.mode(wanted, &config);
        self.engine_for(config).1.held(mode, attended)
    }

    /// The places of the settings, and those of this session.
    fn places(&self, config: &Config, places: Places) -> Places {
        let places = with_private_places(config, places).with_readable(&self.outputs);
        // One that was switched off since is shut. None is resolved again.
        let on: HashSet<PathBuf> = config.readable_folders(&self.found).into_iter().collect();
        let brought = self.brought.iter().filter(|folder| on.contains(*folder));
        let notes = [MemoryScope::Project, MemoryScope::User].map(|scope| config.memory(scope));
        let places = brought.fold(places, Places::with_readable);
        notes.iter().fold(places, |places, notes| places.with_open(notes.folder()))
    }

    /// Whether a rule refuses to read a file, for instructions.
    fn refuses(self: &Arc<Self>) -> Refuses {
        let rules = Arc::clone(self);
        Arc::new(move |path| rules.engine().refuses_reading(path).is_some())
    }

    /// What holds for programs that run by themselves after an edit: what holds for a command at
    /// that moment.
    fn helpers(self: &Arc<Self>) -> HoldHelpers {
        let rules = Arc::clone(self);
        Arc::new(move |mode, helper| {
            let config = rules.live.now();
            let mode = rules.mode(mode, &config);
            let (engine, walls) = rules.engine_for(config);
            walls.helper(mode, helper, &closed(&engine))
        })
    }

    /// Where a command outside finds its programs. Without a sandbox nothing is outside, and nothing changes.
    fn path_outside(self: &Arc<Self>) -> PathOutside {
        let rules = Arc::clone(self);
        Arc::new(move |path| {
            let engine = rules.engine();
            if !engine.has_sandbox() {
                return path.to_owned();
            }
            engine.path_outside(path.as_ref()).to_string_lossy().into_owned()
        })
    }

    /// What `Grep` and `Glob` leave out.
    fn passes_over(self: &Arc<Self>) -> PassesOver {
        let rules = Arc::clone(self);
        Arc::new(move |root, shows_text| Box::new(rules.engine().passes_over(root, shows_text)))
    }
}

impl Permissions for Rules {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let config = self.live.now();
        let request = &PermissionCheck { mode: self.mode(request.mode, &config), ..*request };
        let only_company = config.policy().company_rules_only();
        let (engine, walls) = self.engine_for(config);
        let mut found = engine.decide(&call(request));
        // "Don't ask again" would be a rule of the person.
        found.offer = found.offer.filter(|_| !only_company);
        let verdict = verdict(request, found, &engine, walls);
        if let (Verdict::Allow { .. }, Access::Execute { command, cwd, .. }) = (&verdict, request.access) {
            engine.begins(command, cwd);
        }
        verdict
    }

    fn does(&self, command: &str, cwd: &Path) -> Does {
        let engine = self.engine();
        if engine.only_reads(command, cwd) {
            Does::OnlyReads
        } else if engine.destroys(command, cwd) {
            Does::Destroys
        } else {
            Does::Anything
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.engine().speaks_about(rule, &call(request))
    }

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.live.may_use_mode(mode)?;
        let why = self.walls.usual.needs_questions().filter(|_| mode == PermissionMode::Bypass);
        why.map_or(Ok(()), |why| Err(why.into()))
    }

    fn scripts(&self, request: &PermissionCheck<'_>) -> Result<Vec<ScriptSum>, String> {
        match request.access {
            Access::Execute { command, cwd, .. } => self.engine().scripts(command, cwd),
            _ => Ok(Vec::new()),
        }
    }

    fn exported(&self, variables: &[(String, String)]) {
        let known = Arc::clone(&self.now().exported);
        known.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(variables);
    }

    /// Counts at once, and in later sessions when it was kept in a file.
    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        if self.live.now().policy().company_rules_only() {
            return Err("your company lets only its own rules allow anything".into());
        }
        let level = match scope {
            RuleScope::Session => None,
            RuleScope::ProjectLocal => Some(Level::ProjectLocal),
            RuleScope::Project => Some(Level::Project),
            RuleScope::User => Some(Level::User),
        };
        // Read once more: what can't be read must not reach a file.
        let mut trial = (*self.engine()).clone();
        trial.allow(rule, Origin::default())?;
        if let Some(level) = level {
            let list = ["permissions", "allow"].map(str::to_owned).to_vec();
            let edit = Edit::Add(list, rule.into());
            return self.live.now().write(level, &[edit]).map(|_| ()).map_err(|error| error.to_string());
        }
        let mut now = self.now();
        now.given.push(rule.to_owned());
        now.made_from = None;
        Ok(())
    }
}

/// The verdict for a command, or for anything else.
fn verdict(
    request: &PermissionCheck<'_>,
    found: Evaluation,
    engine: &PermissionEngine,
    walls: &Walls,
) -> Verdict {
    let mode = request.mode;
    let mut reason = found.reason;
    // In the sandbox it might have needed no question, so say what is missing.
    if found.action != Action::Allow
        && found.rule.is_none()
        && matches!(request.access, Access::Execute { .. })
        && let Some(why) = walls.why_unconfined()
    {
        let end = if reason.ends_with(['.', '?', '!']) { "" } else { "." };
        reason = format!("{reason}{end} {why}");
    }
    if found.action == Action::Deny {
        let is_outside = found.hold == Some(Hold::Outside);
        // What the model does next, so that it doesn't try the same again.
        let next = match (found.rule, mode) {
            (Some(rule), _) => format!(" It is in {}.", rule.origin),
            (None, PermissionMode::Plan) if is_outside => {
                " Don't try it again: make it a step of your plan, and find out what you need with \
                 commands that work inside or with the file tools."
                    .into()
            }
            (None, PermissionMode::Plan) => " Show your plan with ExitPlanMode first.".into(),
            (None, PermissionMode::DontAsk) => {
                " Don't try it again: go on without it, and say at the end what is left to do.".into()
            }
            _ => String::new(),
        };
        return Verdict::Deny { reason: format!("{reason}{next}") };
    }
    let held = match &found.hold {
        None => Ok(Confinement::None),
        Some(hold @ Hold::Outside) => walls.confinement(mode, hold, &Closed::default()),
        Some(hold) => walls.confinement(mode, hold, &closed(engine)),
    };
    let leaves_sandbox = engine.has_sandbox() && found.hold == Some(Hold::Outside);
    let facts = found.facts.map(|facts| json!(facts)).unwrap_or_default();
    match (held, found.action) {
        (Ok(confinement), Action::Allow) => {
            let by = found.rule.map(|rule| format!("{} in {}", rule.text, rule.origin));
            Verdict::Allow { by: by.unwrap_or(reason), confinement }
        }
        (Ok(confinement), _) => Verdict::Ask {
            reason,
            suggested_rule: found.offer.map(|offer| offer.rule),
            destructive: found.destructive,
            leaves_sandbox,
            answered_by: found.answered_by,
            facts,
            confinement,
        },
        (Err(Refused::Never(reason)), _) => Verdict::Deny { reason },
        // The engine thought the sandbox works. Without it, a person decides.
        (Err(Refused::NeedsYes(reason)), _) => Verdict::Ask {
            reason,
            suggested_rule: None,
            destructive: found.destructive,
            leaves_sandbox: false,
            answered_by: found.answered_by,
            facts,
            confinement: Confinement::None,
        },
    }
}

/// What the rules refuse to read, and what the settings close.
fn closed(engine: &PermissionEngine) -> Closed {
    let (read_only, shut) = engine.places().closed();
    let unreadable = [&*engine.refused_files().files, shut].concat();
    Closed { read_only: read_only.to_vec(), unreadable }
}

fn call<'a>(request: &PermissionCheck<'a>) -> Call<'a> {
    Call { tool: request.tool, input: request.input, access: request.access, mode: request.mode }
}

/// What nobody reads: the same places that the sandbox hides.
fn with_private_places(config: &Config, places: Places) -> Places {
    let places = places.with_private([config.paths().data.clone()]);
    #[cfg(unix)]
    let places = places.with_private(blinkcode_sandbox::private_places());
    // The same that commands may read, so that a tool doesn't refuse what `cat` shows.
    let opened = walls::readable(config, &config.project().cwd);
    opened.iter().fold(places, |places, place| places.with_legible(place))
}

/// The same as [`Rules::refuses`] for the instructions a session begins with.
pub fn refuses(config: &Config) -> impl Fn(&Path) -> bool + use<> {
    let places = with_private_places(config, Places::from_config(config));
    let engine = PermissionEngine::new(RuleSet::from_config(config), places);
    move |path| engine.refuses_reading(path).is_some()
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use blinkcode_config::{Options, Paths};
    use serde_json::Value;

    use super::{
        super::walls::tests::{nothing_leaves, walls, without_a_sandbox},
        *,
    };

    struct Desk {
        folder: tempfile::TempDir,
        rules: Arc<Rules>,
        live: Arc<Live>,
    }

    impl Desk {
        /// A person with these settings, in a project of their own.
        fn new(walls: Walls, settings: &Value) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let at = |name: &str| folder.path().join(name);
            for name in ["project", "config", "data", "company"] {
                std::fs::create_dir(at(name)).unwrap();
            }
            std::fs::write(at("config/settings.json"), settings.to_string()).unwrap();
            let paths = Paths {
                config: at("config"),
                data: at("data"),
                home: Some(folder.path().to_owned()),
                company: vec![at("company")],
                managed: Vec::new(),
            };
            let live = Live::new(Config::load(Options::new(paths, at("project"))).unwrap(), false);
            let rules = Rules::new(
                Arc::clone(&live),
                Both { usual: walls.clone(), careful: walls },
                Arc::default(),
                &at("data/outputs"),
            );
            Self { folder, rules, live }
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.folder.path().join(name), text).unwrap();
        }

        fn check(&self, tool: &str, access: &Access) -> Verdict {
            let (input, cwd) = (json!({}), self.folder.path().join("project"));
            let mode = PermissionMode::Default;
            self.rules.check(&PermissionCheck {
                tool,
                input: &input,
                access,
                mode,
                cwd: &cwd,
                secrets: &[],
                agent_id: None,
            })
        }

        fn command(&self, command: &str) -> Verdict {
            let cwd = self.folder.path().join("project");
            self.check(
                "Bash",
                &Access::Execute { command: command.into(), cwd, unconfined_reason: None, hosts: Vec::new() },
            )
        }
    }

    fn is_allowed(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Allow { .. })
    }

    /// What `/permissions` lists: refusals first, then questions, then permissions, and at the end a yes for this
    /// session, which no file has. When only the company's rules count, that yes says so.
    #[test]
    fn the_rules_that_count_are_listed() {
        let settings =
            json!({"permissions": {"allow": ["Bash(ninja:*)"], "ask": ["Bash(git push:*)"], "deny": ["LS"]}});
        let desk = Desk::new(without_a_sandbox(walls()), &settings);
        desk.rules.remember("Bash(cargo run:*)", RuleScope::Session).unwrap();
        let listed = || -> Vec<(String, bool, Option<String>)> {
            desk.rules.list().into_iter().map(|one| (one.rule, one.origin.is_some(), one.problem)).collect()
        };
        let before = listed();
        let names: Vec<(&str, bool)> =
            before.iter().map(|(rule, in_a_file, _)| (&**rule, *in_a_file)).collect();
        assert_eq!(
            names,
            [("LS", true), ("Bash(git push:*)", true), ("Bash(ninja:*)", true), ("Bash(cargo run:*)", false)]
        );
        assert!(
            before[0].2.as_ref().unwrap().contains("refuses nothing") && before[3].2.is_none(),
            "{before:?}"
        );

        desk.write("company/managed.json", r#"{"policy": {"companyRulesOnly": true}}"#);
        let after = listed();
        assert!(!is_allowed(&desk.command("cargo run x")));
        let (rule, _, problem) = after.last().unwrap();
        assert!(
            rule == "Bash(cargo run:*)" && problem.as_ref().unwrap().contains("Only your company's"),
            "{after:?}"
        );
    }

    /// F-0095: what the person allowed for the session survives a change of the settings, and a
    /// refusal that comes with it is stronger.
    #[test]
    fn rules_change_while_a_session_runs() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let made = "make all";
        let Verdict::Ask { reason, .. } = desk.command(made) else { panic!() };
        assert!(reason.ends_with("There is no sandbox here."), "it says why it asks at all: {reason}");
        desk.rules.remember("Bash(make:*)", RuleScope::Session).unwrap();
        assert!(is_allowed(&desk.command(made)) && !is_allowed(&desk.command("ninja")));

        desk.write("config/settings.json", r#"{"permissions": {"allow": ["Bash(ninja:*)"]}}"#);
        assert!(is_allowed(&desk.command(made)) && is_allowed(&desk.command("ninja")));

        desk.write("config/settings.json", r#"{"permissions": {"deny": ["Bash(make:*)"]}}"#);
        let Verdict::Deny { reason } = desk.command(made) else { panic!() };
        assert!(
            reason.contains("Your rule `Bash(make:*)`") && reason.contains("settings.json:1"),
            "{reason}"
        );

        // The company's file can't be read: nothing goes through unasked, not even a look.
        let look = |desk: &Desk| is_allowed(&desk.command("ls"));
        assert!(look(&desk));
        desk.write("company/managed.json", "{");
        assert!(!look(&desk) && matches!(desk.command(made), Verdict::Deny { .. }));
        assert_eq!(desk.live.news().len(), 1);
        std::fs::remove_file(desk.folder.path().join("company/managed.json")).unwrap();
        assert!(look(&desk));
    }

    /// Where only the company's rules allow anything, "don't ask again" isn't offered, and what was
    /// allowed that way before rests for as long.
    #[test]
    fn a_yes_makes_no_rule_where_only_the_companys_count() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let offers = || match desk.command("npm run build") {
            Verdict::Ask { suggested_rule, .. } => suggested_rule.is_some(),
            other => panic!("{other:?}"),
        };
        assert!(offers());
        desk.rules.remember("Bash(make:*)", RuleScope::Session).unwrap();
        assert!(is_allowed(&desk.command("make all")));
        desk.write("company/managed.json", r#"{"policy": {"companyRulesOnly": true}}"#);
        assert!(!offers() && !is_allowed(&desk.command("make all")));
        for scope in [RuleScope::Session, RuleScope::ProjectLocal, RuleScope::Project, RuleScope::User] {
            assert!(desk.rules.remember("Bash(ninja:*)", scope).is_err(), "{scope:?}");
        }
        // Written by hand while the session runs.
        std::fs::create_dir_all(desk.folder.path().join("project/.blinkcode")).unwrap();
        let by_hand = r#"{"permissions": {"allow": ["Bash(cmake:*)"]}}"#;
        for file in ["config/settings.json", "project/.blinkcode/settings.local.json"] {
            desk.write(file, by_hand);
            assert!(!is_allowed(&desk.command("cmake .")), "{file}");
        }
        desk.write("company/managed.json", "{}");
        assert!(offers() && is_allowed(&desk.command("make all")) && is_allowed(&desk.command("cmake .")));
        assert!(!is_allowed(&desk.command("ninja")));
    }

    #[test]
    fn a_lasting_rule_is_kept_where_the_person_wants_it() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        for (scope, file) in [
            (RuleScope::ProjectLocal, "project/.blinkcode/settings.local.json"),
            (RuleScope::User, "config/settings.json"),
        ] {
            let tool = format!("tool-{scope:?}");
            assert!(!is_allowed(&desk.command(&tool)));
            desk.rules.remember(&format!("Bash({tool})"), scope).unwrap();
            assert!(is_allowed(&desk.command(&tool)), "{scope:?}");
            let text = std::fs::read_to_string(desk.folder.path().join(file)).unwrap();
            assert!(text.contains(&tool), "{text}");
        }
        assert!(desk.rules.remember("Bash(", RuleScope::User).is_err());
    }

    /// A mode that the company takes away stops counting at the next call.
    #[test]
    fn a_mode_can_be_taken_away() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let cwd = desk.folder.path().join("project");
        let access = Access::Execute {
            command: "make".into(),
            cwd: cwd.clone(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let runs = || {
            let (input, mode) = (json!({}), PermissionMode::Bypass);
            let check = PermissionCheck {
                tool: "Bash",
                input: &input,
                access: &access,
                mode,
                cwd: &cwd,
                secrets: &[],
                agent_id: None,
            };
            is_allowed(&desk.rules.check(&check))
        };
        assert!(runs());
        desk.write("company/managed.json", r#"{"policy": {"deniedModes": ["bypass"]}}"#);
        assert!(!runs());
    }

    /// The model gets the names of long outputs from us, so it may read them, and nothing else in
    /// our folder. Notes are saved only after a yes.
    #[test]
    fn what_is_open_in_our_own_folder() {
        let desk = Desk::new(walls(), &json!({}));
        let at = |name: &str| desk.folder.path().join(name);
        let read = |name: &str| desk.check("Read", &Access::Read { paths: vec![at(name)] });
        assert!(is_allowed(&read("data/outputs/one.txt")));
        assert!(!is_allowed(&read("data/sessions/one.jsonl")));
        let notes = desk.live.now().memory(MemoryScope::Project).index_file();
        assert!(matches!(desk.check("Notes", &Access::Write { paths: vec![notes] }), Verdict::Ask { .. }));
    }

    /// What the engine wants and what the walls give fit together.
    #[test]
    fn where_a_command_runs() {
        let inside = |verdict: &Verdict| match verdict {
            Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => {
                *confinement != Confinement::None
            }
            Verdict::Deny { .. } => panic!("{verdict:?}"),
        };
        let settings = json!({"permissions": {"deny": ["Read(.env)"]}});
        let desk = Desk::new(walls(), &settings);
        desk.write("project/.env", "x");
        let held = desk.command("./anything");
        assert!(is_allowed(&held) && inside(&held));
        let Verdict::Allow { confinement: Confinement::Sandbox { unreadable, .. }, .. } = held else {
            panic!()
        };
        assert!(unreadable.iter().any(|path| path.ends_with("project/.env")), "{unreadable:?}");
        let asked = desk.command("docker ps");
        assert!(!is_allowed(&asked) && !inside(&asked), "it only works outside, after a yes");

        let strict = json!({"sandbox": {"allowUnconfined": false}});
        let desk = Desk::new(nothing_leaves(walls()), &strict);
        assert!(inside(&desk.command("./anything")));
        assert!(matches!(desk.command("docker ps"), Verdict::Deny { .. }));
        let desk = Desk::new(nothing_leaves(without_a_sandbox(walls())), &strict);
        assert!(matches!(desk.command("./anything"), Verdict::Deny { .. }));
    }

    /// A judge gets the facts with the question, and only in its mode. A yes to a script is one to
    /// what is in it.
    #[test]
    fn what_a_judge_is_told() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let cwd = desk.folder.path().join("project");
        let access = Access::Execute {
            command: "sh go.sh".into(),
            cwd: cwd.clone(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let facts = |mode| {
            let input = json!({});
            let check = PermissionCheck {
                tool: "Bash",
                input: &input,
                access: &access,
                mode,
                cwd: &cwd,
                secrets: &[],
                agent_id: None,
            };
            let Verdict::Ask { facts, .. } = desk.rules.check(&check) else { panic!() };
            facts
        };
        desk.write("project/go.sh", "make");
        let first = facts(PermissionMode::Auto);
        assert_eq!(first["does"][0]["words"][1]["text"], "go.sh", "{first}");
        assert_eq!(facts(PermissionMode::Auto), first);
        desk.write("project/go.sh", "rm -rf src");
        assert_ne!(facts(PermissionMode::Auto), first);
        assert!(facts(PermissionMode::Default).is_null());
    }

    /// For the `if` of a hook.
    #[test]
    fn which_calls_a_rule_speaks_about() {
        let desk = Desk::new(walls(), &json!({}));
        let cwd = desk.folder.path().join("project");
        let run = Access::Execute {
            command: "git push".into(),
            cwd: cwd.clone(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let edit = Access::Write { paths: vec![cwd.join("src/a.rs")] };
        for (rule, tool, access, fits) in [
            ("Bash(git *)", "Bash", &run, true),
            ("Bash(npm *)", "Bash", &run, false),
            ("Bash", "Bash", &run, true),
            ("Edit(src/**)", "Edit", &edit, true),
            ("Edit(docs/**)", "Edit", &edit, false),
            ("Read(src/**)", "Edit", &edit, false),
            ("Bash(git", "Bash", &run, true),
        ] {
            let input = json!({});
            let mode = PermissionMode::Plan;
            let check = PermissionCheck {
                tool,
                input: &input,
                access,
                mode,
                cwd: &cwd,
                secrets: &[],
                agent_id: None,
            };
            assert_eq!(desk.rules.rule_fits(rule, &check), fits, "{rule}");
        }
    }
}
