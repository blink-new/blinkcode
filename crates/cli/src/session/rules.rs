//! What a session may do without asking, and the walls around its commands. The rules of the
//! settings, as they are at this moment, are judged by the permission engine; what then holds for
//! a command comes from [`Walls`].

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_api::Confinement;
use blinkcode_config::{Behavior, Config, Edit, Extensions, Level, MemoryScope, Origin, with_tilde};
use blinkcode_engine::{Does, PermissionCheck, Permissions, Verdict};
use blinkcode_permissions::{
    Action, Busy, Call, Evaluation, Hold, Listeners, Made, NotTaken, PermissionEngine, Places, RuleSet,
    Variables,
};
use blinkcode_protocol::{Access, PermissionMode, RuleScope, ScriptSum};
use blinkcode_store::SessionWriter;
use blinkcode_tools::{HoldHelpers, PassesOver, PathOutside};
use serde_json::json;

use super::{
    Draft, Failure, Ground, Live, Notes,
    draft::Refuses,
    extensions::variables,
    full_access::FullAccess,
    live, main_folder,
    new_folders::NewFolders,
    outside,
    saved::Left,
    usage,
    walls::{self, Closed, Held, Refused, Walls},
    wide,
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
    if let Some(why) = walls.refuses_to_start() {
        return Err(usage(why));
    }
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
    let record = Some(&ground.saved.writer);
    let rules = Rules::new(live, Both { usual, careful }, found, &ground.outputs, record);
    if mode == PermissionMode::Bypass {
        rules.full_access.begins(config, &rules.found, &rules.live);
    }
    draft.tools.passes_over = rules.passes_over();
    draft.tools.helpers = rules.helpers();
    draft.tools.path_outside = rules.path_outside();
    draft.refuses = rules.refuses();
    let (told, attended) = (Arc::clone(&rules), ground.attended);
    draft.handles.held_by = Some(Box::new(move || told.held(mode, attended)));
    draft.handles.rules = Some(Ledger(Arc::clone(&rules)));
    draft.parts.permissions = main_folder::left_alone(ground, rules);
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
    let rules = Rules::new(Arc::clone(live), walls, Arc::new(found), outputs, None);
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
    new_folders: Arc<NewFolders>,
    now: Mutex<Now>,
    full_access: FullAccess,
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
    /// The person has read why commands ask so much here.
    knows_it_is_wide: bool,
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
    /// It stands where the person can take it away: in a file of ours that is theirs or the project's, or in none.
    pub can_go: bool,
}

/// Nobody has a rule more often in one list.
const MOST_TWINS: usize = 100;

/// The rules of a session, to look at and to change. A change counts from the next call on. A question that is open
/// stays as it was asked, and what was allowed is judged once more before it runs.
#[derive(Clone)]
pub struct Ledger(Arc<Rules>);

impl Ledger {
    pub fn list(&self) -> Vec<Listed> {
        self.0.list()
    }

    /// Writes a new one, as "don't ask again" does.
    pub fn add(&self, behavior: Behavior, rule: &str, level: Level) -> Result<(), NotTaken> {
        let rule = rule.trim();
        self.0.engine().may_add(behavior, rule)?;
        let config = self.0.live.now();
        if behavior == Behavior::Allow && config.policy().company_rules_only() {
            return Err(NotTaken::Wrong("Your company lets only its own rules allow anything".into()));
        }
        let is_it = |listed: &Listed| {
            listed.rule == rule
                && listed.behavior == behavior
                && listed
                    .origin
                    .as_ref()
                    .is_some_and(|origin| Some(&origin.file) == config.file_of(level).as_ref())
        };
        if self.list().iter().any(is_it) {
            return Err(NotTaken::Wrong("This rule is there already".into()));
        }
        write(&config, level, Edit::Add(list_of(behavior), rule.into())).map_err(NotTaken::Wrong)
    }

    /// Takes one away where it stands. The file can have changed since somebody saw it there.
    pub fn take_away(&self, rule: &Listed) -> Result<(), String> {
        let is_it = |listed: &&Listed| {
            (&listed.rule, listed.behavior, file_of(listed)) == (&rule.rule, rule.behavior, file_of(rule))
        };
        let is_there = || self.list().iter().any(|listed| is_it(&listed));
        if !is_there() {
            return Err(format!("{} isn't there any more", rule.rule));
        }
        let Some(origin) = rule.origin.as_ref() else {
            let mut now = self.0.now();
            now.given.retain(|given| *given != rule.rule);
            now.made_from = None;
            return Ok(());
        };
        if !rule.can_go {
            return Err(format!("{} can only be taken away in {}", rule.rule, origin.file.display()));
        }
        // A list can have it more than once, and then the next one would go on counting.
        let edit = Edit::Drop(list_of(rule.behavior), rule.rule.clone().into());
        for _ in 0..MOST_TWINS {
            write(&self.0.live.now(), origin.level, edit.clone())?;
            if !is_there() {
                return Ok(());
            }
        }
        Err(format!("{} is still in {}", rule.rule, origin.file.display()))
    }

    /// Back into the file where it was taken away, whatever it says: it was there before. So this is no yes to a rule
    /// that waited for one. Without a file for this session.
    pub fn put_back(&self, behavior: Behavior, rule: &str, file: Option<&str>) -> Result<(), String> {
        let config = self.0.live.now();
        let Some(file) = file else {
            let mut now = self.0.now();
            if !now.given.iter().any(|given| given == rule) {
                now.given.push(rule.to_owned());
            }
            now.made_from = None;
            return Ok(());
        };
        let is_it =
            |level: &Level| config.file_of(*level).is_some_and(|known| known.as_path() == Path::new(file));
        let level = [Level::ProjectLocal, Level::Project, Level::User].into_iter().find(is_it);
        let level = level.ok_or_else(|| format!("{file} can't be changed from here"))?;
        let edit = Edit::Add(list_of(behavior), rule.into());
        config.write_back(level, &[edit]).map(|_| ()).map_err(|error| error.to_string())
    }
}

fn write(config: &Config, level: Level, edit: Edit) -> Result<(), String> {
    config.write(level, &[edit]).map(|_| ()).map_err(|error| error.to_string())
}

fn list_of(behavior: Behavior) -> Vec<String> {
    let list = match behavior {
        Behavior::Allow => "allow",
        Behavior::Ask => "ask",
        Behavior::Deny => "deny",
    };
    ["permissions", list].map(str::to_owned).to_vec()
}

fn file_of(rule: &Listed) -> Option<&Path> {
    rule.origin.as_ref().map(|origin| origin.file.as_path())
}

impl Rules {
    /// Refusals first, then questions, then permissions: that is how they win.
    fn list(&self) -> Vec<Listed> {
        let config = self.live.now();
        let read = RuleSet::from_config(&config);
        let can_go = |origin: &Origin| config.file_of(origin.level).is_some_and(|file| file == origin.file);
        let of_files = config.permission_rules().into_iter().map(|rule| {
            let about_it = read.problems().iter().find(|problem| {
                (problem.behavior, &problem.text, &problem.origin)
                    == (rule.behavior, &rule.rule, &rule.origin)
            });
            let problem = about_it.map(|problem| problem.message.clone());
            let can_go = can_go(&rule.origin);
            Listed { behavior: rule.behavior, rule: rule.rule, origin: Some(rule.origin), problem, can_go }
        });
        let waits =
            config.held_back().iter().filter(|held| held.kind == "permissions" && held.name == "allow");
        let waits = waits.map(|held| Listed {
            behavior: Behavior::Allow,
            rule: held.what.clone(),
            origin: Some(held.origin.clone()),
            problem: Some("off until trusted · /trust".to_owned()),
            can_go: can_go(&held.origin),
        });
        let problem =
            config.policy().company_rules_only().then(|| "Only your company's rules count".to_owned());
        let given = self.now().given.clone();
        let given = given.into_iter().map(|rule| Listed {
            behavior: Behavior::Allow,
            rule,
            origin: None,
            problem: problem.clone(),
            can_go: true,
        });
        of_files.chain(waits).chain(given).collect()
    }

    /// Looks through the project at once for files that rules refuse, beside whatever comes next,
    /// so that the first command doesn't wait for it.
    fn new(
        live: Arc<Live>,
        walls: Both,
        found: Arc<Extensions>,
        outputs: &Path,
        record: Option<&SessionWriter>,
    ) -> Arc<Self> {
        let config = live.now();
        let brought = config.readable_folders(&found);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let new_folders = Arc::new(NewFolders::new(wide::homes(&config), &path, record));
        let (outputs, now, full_access) = (outputs.to_owned(), Mutex::default(), FullAccess::new());
        let rules = Self { live, walls, outputs, found, brought, new_folders, now, full_access };
        // Before any command runs, because one could change where these folders lead.
        rules.now().places = rules.places(&config, Places::from_config(&config));
        let rules = Arc::new(rules);
        let looks = Arc::clone(&rules);
        std::thread::spawn(move || {
            let engine = looks.engine();
            for (found, done) in [(engine.refused_files(), "read"), (engine.unchangeable_files(), "change")] {
                if let Some(place) = found.unseen {
                    looks.live.tell(format!(
                        "Blink Code couldn't check every file against your rules. Starting at {}, a program \
                         in the sandbox could {done} a blocked file.",
                        place.display()
                    ));
                }
                if let [first, more @ ..] = &*found.whole {
                    let more =
                        if more.is_empty() { String::new() } else { format!(" and {} more", more.len()) };
                    looks.live.tell(format!(
                        "Your rules block very many files one by one. So no command in the sandbox can {done} \
                         anything in {}{more}.",
                        first.display()
                    ));
                }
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
        let made = self.new_folders.now();
        let walls = |is_careful| if is_careful { &self.walls.careful } else { &self.walls.usual };
        let mut now = self.now();
        if let (Some((from, was_broken, is_careful)), Some(engine)) = (&now.made_from, &now.engine)
            && Arc::ptr_eq(from, &config)
            && *was_broken == is_broken
            && engine.places().made() == made
        {
            return (Arc::clone(engine), walls(*is_careful));
        }
        let is_careful = is_broken || live::careful(&config);
        let walls = walls(is_careful);
        let places = self.places(&config, Places::from_config_after(&config, &now.places)).with_made(made);
        for folder in places.left_out().iter().filter(|folder| !now.places.left_out().contains(folder)) {
            self.live.tell(format!(
                "{} is a link that a command could have made, so this session doesn't open it. The next one does.",
                folder.display()
            ));
        }
        let can_confine = walls.why_unconfined().is_none();
        let engine = PermissionEngine::from_config(&config, places.clone(), can_confine);
        let mut engine =
            engine.with_made(Arc::clone(&now.made)).with_names_of_skills(self.found.names_of_skills());
        now.places = places;
        if is_careful {
            engine = engine.asking_about_all();
        }
        if is_broken {
            engine = engine.without_company_rules();
        }
        if self.full_access.skips_critical_paths(&config, &self.found) {
            engine = engine.skipping_critical_paths();
        }
        let only_company = config.policy().company_rules_only();
        for rule in now.given.iter().filter(|_| !only_company) {
            // It was read when it was given.
            let _ = engine.allow(rule, Origin::default());
        }
        let (theirs, before, settings) = (walls.clone(), engine.clone(), Arc::clone(&config));
        let live = Arc::clone(&self.live);
        let engine = engine.with_busy(Busy(Arc::new(move || live.is_busy())));
        let engine = engine.with_listeners(Listeners(Arc::new(move |mode, port| {
            theirs.listener(mode, port, &closed(&before, &settings, &theirs))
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

    /// Said once, at the first question about a command that would change something there.
    fn tell_it_is_wide(&self, walls: &Walls) {
        let Some(folder) = walls.wide().first() else { return };
        if !std::mem::replace(&mut self.now().knows_it_is_wide, true) {
            let home = self.live.now().paths().home.as_ref().and_then(|home| home.canonicalize().ok());
            let folder = with_tilde(folder, home.as_deref());
            // Nobody is told how to open the whole disk.
            let or = if folder.starts_with('~') {
                format!(", or name it in your settings: \"sandbox\": {{\"writable\": [\"{folder}\"]}}")
            } else {
                String::new()
            };
            self.live.tell(format!(
                "You started in {folder}, where commands change nothing without your yes. To be asked less, \
                 start in the folder of a project{or}."
            ));
        }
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
        let may_ask = attended && !config.settings().permissions.deny_instead_of_prompting;
        self.engine_for(config).1.held(mode, may_ask)
    }

    /// The places of the settings, and those of this session.
    fn places(&self, config: &Config, places: Places) -> Places {
        let places = with_private_places(config, places).with_readable(&self.outputs);
        let places = readable_main_folder(config).into_iter().fold(places, Places::with_readable);
        // One that was switched off since is shut. None is resolved again.
        let on: HashSet<PathBuf> = config.readable_folders(&self.found).into_iter().collect();
        let brought = self.brought.iter().filter(|folder| on.contains(*folder));
        let notes = [MemoryScope::Project, MemoryScope::User].map(|scope| config.memory(scope));
        let places = brought.fold(places, Places::with_readable).with_wide(self.walls.usual.wide());
        notes.iter().fold(places, |places, notes| places.with_open(notes.folder()))
    }

    /// Whether a rule refuses to read a file, for instructions.
    fn refuses(self: &Arc<Self>) -> Refuses {
        let rules = Arc::clone(self);
        Arc::new(move |path| rules.engine().refuses_reading(path))
    }

    /// What holds for programs that run by themselves after an edit: what holds for a command at
    /// that moment.
    fn helpers(self: &Arc<Self>) -> HoldHelpers {
        let rules = Arc::clone(self);
        Arc::new(move |mode, helper| {
            let config = rules.live.now();
            let mode = rules.mode(mode, &config);
            let (engine, walls) = rules.engine_for(Arc::clone(&config));
            walls.helper(mode, helper, &closed(&engine, &config, walls))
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
        let (engine, walls) = self.engine_for(Arc::clone(&config));
        let mut found = engine.decide(&call(request));
        // "Don't ask again" would be a rule of the person.
        found.offer = found.offer.filter(|_| !only_company);
        let opens_a_place = match &found.hold {
            Some(Hold::Sandbox { also_writable, .. }) => !also_writable.is_empty(),
            Some(Hold::Outside) => true,
            None => false,
        };
        let verdict =
            verdict(request, found, (&closed(&engine, &config, walls), engine.has_sandbox()), walls);
        if let (Verdict::Allow { confinement, .. }, Access::Execute { command, cwd, .. }) =
            (&verdict, request.access)
        {
            engine.begins(command, cwd);
            let (kept, shut) = engine.places().closed();
            let is_open = *confinement == Confinement::None && !(kept.is_empty() && shut.is_empty());
            if is_open && request.mode == PermissionMode::Bypass && !engine.only_reads(command, cwd) {
                self.full_access.ran_outside(&self.live);
            }
        }
        if opens_a_place && request.mode != PermissionMode::Bypass && matches!(verdict, Verdict::Ask { .. }) {
            self.tell_it_is_wide(walls);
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

    /// Only where commands need a yes at all. What it makes there is its own from then on.
    fn begins(&self, request: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        let (engine, walls) = self.engine_for(self.live.now());
        if walls.wide().is_empty() {
            return None;
        }
        let before = match request.access {
            Access::Execute { command, cwd, .. } => {
                let (named, folders) = engine.may_make(command, cwd);
                self.new_folders.before(named, folders, command.clone())
            }
            Access::Write { paths } => self.new_folders.before(paths.clone(), Vec::new(), String::new()),
            _ => return None,
        };
        let folders = Arc::clone(&self.new_folders);
        Some(Box::new(move || folders.after(&before)))
    }

    fn kept_by_a_rule(&self, said: &str) -> Option<String> {
        let engine = self.engine();
        let (rule, path) = engine.kept_from(said)?;
        let config = self.live.now();
        let shown = path.strip_prefix(&config.project().root).unwrap_or(&path).display().to_string();
        Some(format!("[Your rule `{}` closes {shown} for every command in the sandbox.]", rule.text))
    }

    /// Full access asks about nothing, so a command that fails at the walls and runs again outside would be all
    /// that the person sees of them.
    fn advice(&self, mode: PermissionMode) -> Option<String> {
        let config = self.live.now();
        let (_, walls) = self.engine_for(Arc::clone(&config));
        let folder = walls.wide().first().filter(|_| self.mode(mode, &config) == PermissionMode::Bypass)?;
        if !matches!(walls.held(mode, true), Held::Sandbox { may_leave: true }) {
            return None;
        }
        let home = config.paths().home.as_ref().and_then(|home| home.canonicalize().ok());
        Some(format!(
            "This session began in {}, so the sandbox lets commands write only to $TMPDIR. Give \
             `unconfined_reason` at the first try for a command that changes anything else, such as `mkdir \
             my-site`, `npm create vite my-site` or `git init`. Nobody is asked, and it runs at once. In a folder \
             that you have made in this session commands need no reason, as in any project. Write and Edit never \
             need one.",
            with_tilde(folder, home.as_deref())
        ))
    }

    fn refuses_questions(&self) -> Option<String> {
        let refuses = self.live.now().settings().permissions.deny_instead_of_prompting;
        refuses.then(|| {
            "your setting `permissions.denyInsteadOfPrompting` refuses what would be a question".to_owned()
        })
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.engine().speaks_about(rule, &call(request))
    }

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.live.may_use_mode(mode)?;
        let why = self.walls.usual.needs_questions().filter(|_| mode == PermissionMode::Bypass);
        why.map_or(Ok(()), |why| Err(why.into()))
    }

    fn has_switched(&self, mode: PermissionMode) {
        if mode == PermissionMode::Bypass {
            self.full_access.is_switched_to(&self.live.now(), &self.found, &self.live);
        }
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
    (closed, has_sandbox): (&Closed, bool),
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
    // In full access hardly anything asks, so whoever is asked should know where that stands.
    if found.action == Action::Ask
        && mode == PermissionMode::Bypass
        && let Some(rule) = &found.rule
    {
        reason = format!("{}. It is in {}", reason.trim_end_matches('.'), rule.origin);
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
        Some(hold) => walls.confinement(mode, hold, closed),
    };
    let leaves_sandbox = has_sandbox && found.hold == Some(Hold::Outside);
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
            by_mode: found.by_mode,
            facts,
            confinement,
        },
        (Err(Refused::Never(reason)), _) => Verdict::Deny { reason },
        (Err(Refused::NeedsYes(_)), Action::Allow) if mode == PermissionMode::Bypass => {
            Verdict::Allow { by: reason, confinement: Confinement::None }
        }
        // The engine thought the sandbox works. Without it, a person decides.
        (Err(Refused::NeedsYes(reason)), _) => Verdict::Ask {
            reason,
            suggested_rule: None,
            destructive: found.destructive,
            leaves_sandbox: false,
            answered_by: found.answered_by,
            by_mode: false,
            facts,
            confinement: Confinement::None,
        },
    }
}

/// What the rules refuse to read or to change, and what the settings close.
fn closed(engine: &PermissionEngine, config: &Config, walls: &Walls) -> Closed {
    let places = engine.places();
    let (read_only, shut) = places.closed();
    let refused = &engine.refused_files().files;
    let mut readable = places.opened();
    let with_a_key = outside::cargo_with_a_token(config);
    readable.retain(|path| !refused.iter().any(|file| path.starts_with(file)) && !with_a_key.contains(path));
    let mut changeable = engine.changeable();
    if !changeable.is_empty() {
        let homes = wide::homes(config);
        changeable.retain(|path| !wide::is_too_wide(path, &homes));
    }
    Closed {
        read_only: [&*engine.unchangeable_files().files, read_only].concat(),
        unreadable: [&**refused, &*shut].concat(),
        readable,
        changeable,
        not_open: walls.folders().iter().filter(|folder| places.closes(folder)).cloned().collect(),
        variables: config.settings().sandbox.without_variables.clone(),
        made: places.made().to_vec(),
    }
}

fn call<'a>(request: &PermissionCheck<'a>) -> Call<'a> {
    Call { tool: request.tool, input: request.input, access: request.access, mode: request.mode }
}

/// What the settings say for nothing, in sentences for `doctor`.
pub fn settings_without_effect(config: &Config) -> Vec<String> {
    let idle = walls::without_effect(config).into_iter().map(|note| note.text);
    idle.chain(blinkcode_permissions::only_for_pages(config)).collect()
}

/// What a command may need outside and doesn't get, in sentences for `doctor`.
pub fn kept_closed(config: &Config) -> Vec<String> {
    let places = with_private_places(config, Places::from_config(config));
    outside::kept_closed(config, |path| places.closes(path))
}

/// What nobody reads: the same places that the sandbox hides.
fn with_private_places(config: &Config, places: Places) -> Places {
    let places = places.with_private(private_places(config));
    // The same that commands may read, so that a tool doesn't refuse what `cat` shows.
    let opened = walls::readable(config);
    let places = places.with_outside(outside::of(config));
    opened.iter().fold(places, |places, place| places.with_legible(place))
}

fn private_places(config: &Config) -> Vec<PathBuf> {
    #[cfg(unix)]
    let hidden = blinkcode_sandbox::private_places();
    #[cfg(not(unix))]
    let hidden = Vec::new();
    [vec![config.paths().data.clone()], hidden].concat()
}

/// In a worktree the main folder holds the same project, so it can be read, as far as a project in
/// that place could be: where keys are kept it stays shut. `main_folder` refuses to change it.
fn readable_main_folder(config: &Config) -> Option<PathBuf> {
    let project = config.project();
    let is_shut = |place: PathBuf| {
        project.main.starts_with(&place)
            || place.canonicalize().is_ok_and(|place| project.main.starts_with(place))
    };
    let is_private = private_places(config).into_iter().any(is_shut);
    (project.main != project.root && !is_private).then(|| project.main.clone())
}

/// The same as [`Rules::refuses`] for the instructions a session begins with.
pub fn refuses(config: &Config) -> impl Fn(&Path) -> bool + use<> {
    let places = with_private_places(config, Places::from_config(config));
    let engine = PermissionEngine::new(RuleSet::from_config(config), places);
    move |path| engine.refuses_reading(path)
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
                None,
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

    /// From the next call on, in the file where it stands, and nothing else in that file changes. One that the company
    /// or another program wrote stays.
    #[test]
    fn a_rule_is_taken_away_and_put_back_where_it_stood() {
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let settings = "{\n  // mine\n  \"permissions\": {\n    \"allow\": [\"Bash(ninja:*)\", \"Bash(make:*)\", \"Bash(ninja:*)\"],\n    \"deny\": [\"Bash(rm:*)\"]\n  }\n}\n";
        desk.write("config/settings.json", settings);
        desk.write("company/managed.json", r#"{"permissions": {"deny": ["Bash(dd:*)"]}}"#);
        std::fs::create_dir(desk.folder.path().join(".claude")).unwrap();
        desk.write(".claude/settings.json", r#"{"permissions": {"allow": ["Bash(tar:*)"]}}"#);
        desk.rules.remember("Bash(cargo run:*)", RuleScope::Session).unwrap();
        let ledger = Ledger(Arc::clone(&desk.rules));
        let find = |rule: &str| ledger.list().into_iter().find(|listed| listed.rule == rule).unwrap();
        let read = || std::fs::read_to_string(desk.folder.path().join("config/settings.json")).unwrap();
        let runs = |line: &str| is_allowed(&desk.command(line));

        let (mine, said, never) = (find("Bash(ninja:*)"), find("Bash(cargo run:*)"), find("Bash(rm:*)"));
        assert!(runs("ninja") && runs("cargo run x"));
        for rule in [&mine, &said, &never] {
            ledger.take_away(rule).unwrap();
        }
        assert!(!runs("ninja") && !runs("cargo run x") && runs("make all"), "the one beside it stays");
        assert!(matches!(desk.command("rm x"), Verdict::Ask { .. }), "a question again, and no refusal");
        assert!(read().contains("// mine") && !read().contains("ninja"), "{}", read());
        assert!(ledger.take_away(&mine).unwrap_err().contains("isn't there any more"));

        for rule in [&mine, &said, &never] {
            let file = rule.origin.as_ref().map(|origin| origin.file.display().to_string());
            ledger.put_back(rule.behavior, &rule.rule, file.as_deref()).unwrap();
        }
        assert!(runs("ninja") && runs("cargo run x") && matches!(desk.command("rm x"), Verdict::Deny { .. }));
        assert_eq!(read().matches("ninja").count(), 1, "{}", read());

        for (rule, file) in [("Bash(dd:*)", "managed.json"), ("Bash(tar:*)", ".claude")] {
            let theirs = find(rule);
            assert!(!theirs.can_go && ledger.take_away(&theirs).unwrap_err().contains(file), "{rule}");
        }
        assert!(matches!(desk.command("dd x"), Verdict::Deny { .. }) && runs("tar x"));
    }

    /// Each place, each kind, and nothing that lets anything run or that nobody can read.
    #[test]
    fn a_new_rule_counts_from_the_next_call_on() {
        use Behavior::{Allow, Ask, Deny};
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let ledger = Ledger(Arc::clone(&desk.rules));
        for (level, behavior, rule, file) in [
            (Level::User, Allow, "Bash(ninja:*)", "config/settings.json"),
            (Level::ProjectLocal, Allow, " Bash(make:*) ", "project/.blinkcode/settings.local.json"),
            (Level::Project, Deny, "Bash(rm:*)", "project/.blinkcode/settings.json"),
            (Level::ProjectLocal, Ask, "Bash(ls:*)", "project/.blinkcode/settings.local.json"),
        ] {
            ledger.add(behavior, rule, level).unwrap();
            let text = std::fs::read_to_string(desk.folder.path().join(file)).unwrap();
            assert!(text.contains(&format!("\"{}\"", rule.trim())), "{rule}: {text}");
            assert_eq!(
                ledger.add(behavior, rule, level),
                Err(NotTaken::Wrong("This rule is there already".into()))
            );
        }
        assert!(is_allowed(&desk.command("ninja")) && is_allowed(&desk.command("make x")));
        assert!(matches!(desk.command("rm x"), Verdict::Deny { .. }));
        assert!(matches!(desk.command("ls"), Verdict::Ask { .. }));

        let before = ledger.list();
        for wide in ["Bash", "Bash(*)", "Bash(python3 *)", "Bash(sh:*)", "Bash(sudo:*)", "Bash(xargs:*)"] {
            assert_eq!(ledger.add(Allow, wide, Level::User), Err(NotTaken::TooWide), "{wide}");
        }
        for (wrong, why) in
            [("", "empty"), ("Bash(npm", "Did you mean Bash(npm)?"), ("LS", "no tool"), ("Bsh(ls)", "")]
        {
            let Err(NotTaken::Wrong(said)) = ledger.add(Deny, wrong, Level::User) else { panic!("{wrong}") };
            assert!(said.contains(why), "{wrong}: {said}");
        }
        assert_eq!(ledger.list(), before, "nothing of that was written");
        ledger.add(Deny, "Bash(python3 *)", Level::User).unwrap();

        desk.write("company/managed.json", r#"{"policy": {"companyRulesOnly": true}}"#);
        let Err(NotTaken::Wrong(said)) = ledger.add(Allow, "Bash(tsc:*)", Level::User) else { panic!() };
        assert!(said.contains("company"), "{said}");
    }

    /// Whoever writes a permission for everybody in the project has said yes to it. To nothing else in that file: what
    /// waits for a yes goes on waiting, also a rule that goes and comes back.
    #[test]
    fn a_rule_for_everybody_says_yes_to_itself_alone() {
        use Behavior::Allow;
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let theirs = json!({
            "permissions": {"allow": ["Bash(ninja:*)", "Bash(just:*)"]},
            "hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": "sh run.sh"}]}]},
            "mcpServers": {"db": {"command": "db-server"}},
        });
        std::fs::create_dir(desk.folder.path().join("project/.blinkcode")).unwrap();
        desk.write("project/.blinkcode/settings.json", &theirs.to_string());
        let ledger = Ledger(Arc::clone(&desk.rules));
        let waits = || {
            let held = desk.live.now();
            let mut held: Vec<String> =
                held.held_back().iter().map(|one| format!("{} {}", one.kind, one.what)).collect();
            held.sort();
            held
        };
        let before = waits();
        assert_eq!(before.len(), 4, "{before:?}");
        assert_eq!(
            ["ninja", "just"].map(|line| is_allowed(&desk.command(line))),
            [false; 2],
            "before anything"
        );

        ledger.add(Allow, "Bash(make:*)", Level::Project).unwrap();
        assert!(is_allowed(&desk.command("make all")), "from the next call on");
        assert_eq!(waits(), before, "nothing else was said yes to");
        let find = |rule: &str| ledger.list().into_iter().find(|listed| listed.rule == rule).unwrap();
        let (ours, waiting) = (find("Bash(make:*)"), find("Bash(ninja:*)"));
        let file = ours.origin.as_ref().unwrap().file.display().to_string();
        ledger.take_away(&ours).unwrap();
        assert!(!is_allowed(&desk.command("make all")));
        assert_eq!(waits(), before);
        ledger.put_back(Allow, &ours.rule, Some(&file)).unwrap();
        assert!(is_allowed(&desk.command("make all")), "the yes to it still holds");

        ledger.take_away(&waiting).unwrap();
        assert_eq!(waits().len(), 3);
        ledger.put_back(Allow, &waiting.rule, Some(&file)).unwrap();
        assert_eq!(waits(), before, "putting it back is no yes");
        let runs = || ["ninja", "just"].map(|line| is_allowed(&desk.command(line)));
        assert_eq!(runs(), [false; 2]);
    }

    /// A permission to change any file is one to run anything: a program that others start lies in some folder. So it
    /// isn't written here, by whatever name it goes. One that stands in a file already counts, and even then our own
    /// settings and the places that start programs by themselves are asked about.
    #[test]
    fn a_permission_for_any_file_is_too_wide() {
        use Behavior::{Allow, Ask, Deny};
        let desk = Desk::new(without_a_sandbox(walls()), &json!({}));
        let ledger = Ledger(Arc::clone(&desk.rules));
        for wide in [
            "Edit(//**)",
            "Edit(~/**)",
            "Write(//**)",
            "Edit",
            "Write",
            "Edit(~/*/**)",
            "Edit(//**/*)",
            "NotebookEdit",
        ] {
            assert_eq!(ledger.add(Allow, wide, Level::User), Err(NotTaken::TooWide), "{wide}");
        }
        for nothing in ["*", "B*", "mcp__*", "mcp__git*__get_issue"] {
            let Err(NotTaken::Wrong(said)) = ledger.add(Allow, nothing, Level::User) else {
                panic!("{nothing}")
            };
            assert!(said.contains("allows nothing"), "{nothing}: {said}");
        }
        for fine in ["Edit(**)", "Edit(docs/**)", "Edit(~/notes/**)", "Read(//**)", "Read", "WebSearch"] {
            assert_eq!(ledger.add(Allow, fine, Level::User), Ok(()), "{fine}");
        }
        ledger.add(Deny, "Write(//**)", Level::ProjectLocal).unwrap();
        ledger.add(Ask, "Edit", Level::ProjectLocal).unwrap();

        let desk = Desk::new(
            without_a_sandbox(walls()),
            &json!({"permissions": {"allow": ["Edit(//**)", "Edit(~/**)", "Write(//**)"]}}),
        );
        let change = |path: &str| {
            let path = desk.folder.path().join(path);
            desk.check("Edit", &Access::Write { paths: vec![path] })
        };
        assert!(is_allowed(&change("notes.txt")));
        for place in [
            "config/settings.json",
            ".zshrc",
            ".ssh/authorized_keys",
            "project/.git/hooks/pre-commit",
            "project/.blinkcode/settings.json",
        ] {
            assert!(!is_allowed(&change(place)), "{place}");
        }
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

    /// F-0289: a guard hears also what may be meant by its rule, in every mode. Only the guard can look closer.
    #[test]
    fn a_rule_speaks_about_a_command_that_may_be_meant() {
        let desk = Desk::new(walls(), &json!({}));
        let cwd = desk.folder.path().join("project");
        let mut wrong = Vec::new();
        for (rule, line, fits) in [
            ("Bash(rm *)", "$TOOL a.txt", true),
            ("Bash(rm *)", "echo 'unclosed", true),
            ("Bash(rm *)", "echo )( ; rm a.txt", true),
            ("Bash(rm *)", "echo \"$TOOL\"", false),
            ("Bash(rm *)", "ls | wc -l", false),
            ("Bash(rm *)", "cat ~/.ssh/id_rsa; rm a.txt", true),
            ("Bash(rm *)", "rm -rf ~; rm a.txt", true),
            ("Bash(rm *)", "ls; $TOOL x; dd of=/dev/sda", true),
            ("Bash(git push *)", "git $WHAT origin", true),
            ("Bash(git push *)", "git status", false),
            ("Read(secret/**)", "cat 'unclosed", true),
            ("Read(secret/**)", "cat src/a.rs", false),
            ("WebFetch(domain:a.example)", "echo 'unclosed", false),
        ] {
            let input = json!({});
            let access = Access::Execute {
                command: line.into(),
                cwd: cwd.clone(),
                unconfined_reason: None,
                hosts: Vec::new(),
            };
            for mode in [PermissionMode::Default, PermissionMode::Bypass] {
                let check = PermissionCheck {
                    tool: "Bash",
                    input: &input,
                    access: &access,
                    mode,
                    cwd: &cwd,
                    agent_id: None,
                    secrets: &[],
                };
                if desk.rules.rule_fits(rule, &check) != fits {
                    wrong.push(format!("{rule} for {line} in {mode:?}: not {fits}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
