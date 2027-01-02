//! The state of the screen. Events and keys go in; frames and commands come out. Nothing
//! here touches a terminal or a clock, so all of it can be tested as plain values.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use blinkcode_protocol::{
    Command, Decision, Effort, ErrorKind, Event, EventBody, Part, PermissionMode, Receipt, RewindPlan, Role,
    Takeover, event::TurnOutcome, report::FileCount,
};
use serde::Deserialize;

mod again;
mod agent_keys;
mod beside;
mod clicking;
mod draw;
mod in_background;
mod key_page;
mod keys;
mod models;
mod own_keys;
mod pages;
mod paying;
mod prompts;
mod reading;
mod reading_page;
mod rules;
mod selecting;
mod skills_page;
mod steady;
mod waiting;

use again::{Again, Once};
pub use beside::Aside;
pub(crate) use key_page::key_name;
pub use keys::{OWN_LEVEL, RESULTS};
pub use prompts::Prompt;
use prompts::SEND_AGAIN;
use reading::Reading;
use reading_page::CallPlaces;
pub use reading_page::{Call, Rest};

use crate::{
    agents::{Agent, Agents, Worker},
    ansi,
    areas::Area,
    ask::Ask,
    attach::{self, Dropped},
    away::Away,
    background::Background,
    changes::{self, Others, Since},
    commands::{self, CustomCommand, SessionReply, SessionWish},
    composer::{Composer, Kept},
    diff::Diff,
    format, fuzzy,
    goals::{self, Goals},
    history::Past,
    hooks::{self, HookRow},
    input::{Code, Input, Key},
    look::{foot, frame::Place, signs, wordmark},
    menu::{Kind, Menu},
    meter::Meter,
    own_theme::{OwnTheme, ThemeFile},
    page::{About, Changes, Page},
    payer,
    plan::Plan,
    question::{self, Asker, Pending, Permission, Questions},
    quiet::Quiet,
    rules_page::RuleOrder,
    screen::Screen,
    servers::{OtherServer, Server, ServerOrder},
    shortcuts::{self, Shortcuts, Taken},
    small::{self, Small},
    style::{ACCENT, BAD, Paper, SOFT, TEXT, WARN},
    takeover,
    terminal::Copied,
    text::{self, Line, wrap},
    theme,
    transcript::{self, Back, Doing, Found, Point, Transcript, View},
    trust::{self, HeldBack},
    undo,
    unread::Unread,
    words::Words,
    work_list::WorkList,
};

/// After this long without a sign from the model, say so.
const SILENCE_MS: u64 = 10_000;

/// The most rows that the person's own status command gets.
const OWN_LINES: usize = 3;

/// How long a passing line stays.
const SAID_MS: u64 = 3_000;
/// What somebody asked for stays until they do something else.
const UNTIL_A_KEY: u64 = u64::MAX;

/// Long enough to be read.
fn time_to_read(words: &str) -> u64 {
    SAID_MS + words.len() as u64 * 40
}

/// What full access means, when somebody goes to it.
const FULL_ACCESS: &str = "Full access allows edits and commands without approval, even outside the sandbox";

/// How long the mark stays lit after a sign from the model.
const BEAT_MS: u64 = 400;
/// An answered question keeps its place for so long when another one may follow.
const BETWEEN_MS: u64 = 300;
/// A question that comes this soon after an answer is the next one of the same step.
const FOLLOWS_MS: u64 = 1_000;
/// Whoever wrote so short a time before a question came is most likely still writing.
const STILL_WRITES_MS: u64 = 3_000;
/// A turn with nothing but an answer that took less than this says nothing about its time.
const A_MOMENT_MS: u64 = 1_000;

/// What the program knows before the first event.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Options {
    /// The working folder, as it should be shown: `~/code/orders`.
    pub folder: String,
    /// Branch and state, such as `main, 3 files changed`.
    pub branch: Option<String>,
    pub model: String,
    /// What the model costs, such as `$0.14 in, $0.28 out per million tokens`.
    pub price: Option<String>,
    /// One sentence about what commands can do here.
    pub safety: Option<String>,
    /// Changes to files can be taken back.
    pub can_undo: bool,
    /// Things to try first, made for this folder.
    pub ideas: Vec<String>,
    pub budget_usd: Option<f64>,
    /// Modes that the company or the settings don't allow. They are not offered.
    pub forbidden_modes: Vec<PermissionMode>,
    /// No motion at all.
    pub still: bool,
    /// The permission mode is told by an event, and isn't shown before that.
    pub mode_comes: bool,
}

/// How the person wants the screen to be. It comes from the settings, a moment after the start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// One of [`crate::theme::THEMES`], or one of the person's own. Empty is `auto`.
    pub theme: String,
    /// The ready parts of the line under the prompt.
    pub line_parts: Vec<String>,
    /// The file of that theme, when it is one of the person's own.
    pub theme_file: Option<ThemeFile>,
    /// No motion at all.
    pub still: bool,
    /// The widest a line of an answer gets.
    pub text_width: Option<usize>,
    /// Rows for each event of the wheel. Without it a notch moves three, as far as the terminal is known.
    pub wheel_rows: Option<usize>,
    /// Marking text with the mouse doesn't copy it. Ctrl+C does.
    pub copies_by_key: bool,
    /// The window keeps the name it has.
    pub leaves_title: bool,
    pub attention: Attention,
    /// What each answer and the session cost stands on the screen all the time.
    pub cost: bool,
    pub view: View,
    /// The steps of the work stand above the prompt. No setting says that, only the person while they work.
    pub steps: bool,
}

/// The pull request of the branch, with its checks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub passed: usize,
    pub failed: usize,
    pub running: usize,
}

/// What holds the commands of the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sandbox {
    Holds {
        /// A yes, a rule or a mode can let one run outside.
        may_leave: bool,
    },
    /// There is none, or the settings switch it off.
    Missing,
    /// There is none, and without one no command may run. Says why.
    NothingRuns(String),
}

impl Sandbox {
    /// For `/status`. What the person types after `!` runs outside in every mode, so this is about the agent.
    fn in_words(&self, mode: PermissionMode) -> String {
        let says: String = match (self, mode) {
            (Self::Missing, _) => "Off. Any command that runs can read and change anything you can".into(),
            (Self::NothingRuns(why), _) => format!("Not available, so the agent runs no commands. {why}"),
            (_, PermissionMode::Plan) => {
                "On. The agent's commands write only to temporary folders of this session".into()
            }
            (Self::Holds { may_leave: false }, _) => {
                "On, and no command of the agent runs outside it".into()
            }
            (_, PermissionMode::Bypass) => "On, but commands may run outside it without asking".into(),
            (_, PermissionMode::DontAsk) => "On. Only a rule lets a command of the agent run outside it".into(),
            _ => "On. The agent's commands write only to allowed folders, unless you, a rule or a hook allows more"
                .into(),
        };
        // macOS needs nothing in these places. In a plan commands can't write to the project.
        let stands = matches!(self, Self::Holds { .. }) && mode != PermissionMode::Plan;
        if !(cfg!(target_os = "linux") && stands) {
            return says;
        }
        format!("{says}. Empty folders such as .claude can stand in the project while a command runs")
    }
}

/// How somebody who looks elsewhere is told that they are needed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Attention {
    /// As well as this terminal can.
    #[default]
    Auto,
    Bell,
    /// A notice of the desktop, also where it isn't known whether the terminal shows one.
    Desktop,
    Off,
}

#[derive(Debug)]
struct Turn {
    since: u64,
    /// When the model last sent something.
    heard: u64,
    /// Esc was pressed, and the engine hasn't ended the turn yet.
    is_stopping: bool,
    /// It ran when the person chose another session, and may be stopped for that.
    is_left: bool,
    retry: Option<Retry>,
    /// The provider that is silent, and whether the connection to it isn't even open.
    silent: Option<(String, bool)>,
}

#[derive(Debug)]
struct Retry {
    attempt: u32,
    /// 0 when nothing is counted.
    of: u32,
    at: u64,
    reason: String,
    /// How often in a row it failed.
    times: u32,
    /// The reason stands in the conversation.
    is_told: bool,
    /// The first one of these.
    since: u64,
    is_offline: bool,
}

/// So long nobody is told more about a missing network than the row over the prompt says. A person's turn is
/// over by then.
const QUIET_MS: u64 = 60_000;

/// Whoever waits this long wants to know why.
const LONG_WAIT_MS: u64 = 5_000;

/// Somebody waits for the changes of a turn.
#[derive(Debug)]
struct TurnAsked {
    since: Since,
    span: transcript::Span,
    at: u64,
    /// The screen says that it is looking.
    is_told: bool,
}

/// After this somebody who waits is told for what.
const LOOKS_LONG_MS: u64 = 500;

pub struct App {
    options: Options,
    /// Long words of an earlier session that are still in its file.
    unread: Option<Unread>,
    now: u64,
    /// Somebody tells us the time. Until then the events do, as when a file is drawn.
    has_clock: bool,
    model: String,
    /// How many credits a dollar of a price takes, when credits pay.
    pays_in: Option<f64>,
    /// The model of the last answer.
    answered_by: Option<String>,
    effort: Option<Effort>,
    mode: PermissionMode,
    mode_is_known: bool,
    /// The session was started with full access. Only then does the engine let it go back to that.
    began_with_all: bool,
    /// Which call each open permission question is about.
    asked_about: Vec<(String, String)>,
    transcript: Transcript,
    questions: Questions,
    meter: Meter,
    turn: Option<Turn>,
    agents: Agents,
    background: Background,
    /// Questions beside the work, in their order.
    beside: Vec<beside::Beside>,
    goals: Goals,
    /// The list of agents and commands is on screen.
    agent_list: Option<WorkList>,
    /// The agent whose conversation is on screen. `transcript` is then its, and the main
    /// one waits in `parked`, together with its prompt.
    shown_agent: Option<String>,
    parked: (Transcript, Prompt),
    /// What the model hasn't read yet.
    sent: Vec<prompts::Sent>,
    /// What came back into the line because there was no network.
    again: Option<Words>,
    /// The turn is ending for that reason.
    is_offline: bool,
    /// The server on this computer that has the model isn't running.
    server_down: Option<String>,
    /// Prompts for after this turn. They are here until then, so they can still be changed. This and the rest of
    /// what is in [`Prompt`] belong to the conversation on the screen.
    queue: Vec<Composer>,
    draft: Composer,
    commands: Vec<Command>,
    effects: Vec<Effect>,
    /// A line above the prompt that goes away by itself, and until when.
    said: Option<(String, u64)>,
    /// Why the last prompt of a conversation came back, by its agent. It goes with the next one.
    refused: HashMap<Option<String>, String>,
    /// A command was run and no key pressed since, so what is said now is its answer.
    is_answering: bool,
    /// Another session comes in a moment. What is written goes along, and what would be sent now would be lost with this
    /// one.
    is_leaving: bool,
    /// Where it goes as soon as the work here has stopped: to that session, or to a new one.
    goes_to: Option<Option<String>>,
    /// A key was pressed that does something only the second time.
    pressed_once: Option<Once>,
    /// What the key that is handled now does, because it is the second one.
    second: Option<Again>,
    /// A command was run on the first screen, so what is told there may be its answer.
    has_asked: bool,
    /// The command that goes out now was written by a row of a list.
    is_chosen: bool,
    /// The first letter of the prompt is a slash that was typed, not pasted.
    is_command: bool,
    /// Looked like a command, wasn't one, and is sent if Enter comes again.
    /// The last plan and whether the person approved it, and one that has no answer yet.
    plan: Option<(String, bool)>,
    proposed: Option<String>,
    is_editing_plan: bool,
    selecting: selecting::Selecting,
    clicked: Option<clicking::Clicked>,
    /// Column and row of the pointer, until a key is pressed.
    pointer: Option<(usize, usize)>,
    confirmed_message: Option<String>,
    /// A command that was just answered with words and still stands in the prompt.
    answered: Option<String>,
    /// The name behind a slash that was pasted last. It may be meant as words.
    pasted_name: Option<String>,
    custom: Vec<CustomCommand>,
    /// The kinds of agents, those of the person and ours.
    kinds: [Vec<(String, String)>; 2],
    /// Up was the last key, and there was no earlier prompt yet.
    asked_for_older: bool,
    /// How many panels there have been.
    panels: u64,
    /// How much was wanted until now. Each wish has its own number, and so has each thing said at once.
    wishes: u64,
    /// The wish that the newest notice belongs to.
    said_for: u64,
    /// The steps of the work stand above the prompt.
    shows_steps: bool,
    /// They came after the list of agents, with the same key, so the next press puts them away.
    came_to_steps: bool,
    models: Vec<commands::Choice>,
    /// Those of the account are still on their way.
    more_models_come: bool,
    /// The files with the person's own themes are being read.
    themes_come: bool,
    /// A key with Alt has reached the program, or it will: only on a Mac most terminals write a letter for it,
    /// unless somebody has set them otherwise.
    has_alt: bool,
    /// Who is paid for the model, as in `Blink Max` or `OpenRouter`. Empty until somebody knows.
    payer: String,
    is_signed_out: bool,
    /// The first row of the start, where it stays when the conversation begins.
    start_top: usize,
    /// The name of the session. Empty when nobody gave it one.
    name: String,
    /// So many notes about the set-up of the person the start page names.
    set_up: usize,
    /// What other programs have for the person, and the command that shows it. Only the very first start says it.
    others_have: Option<(String, &'static str)>,
    /// What the empty prompt suggests at the start.
    idea: Option<String>,
    /// What came with the version that runs for the first time.
    news: String,
    /// The large name may move, and since when it does.
    may_move: bool,
    began_to_move: Option<u64>,
    /// How long the next model is to think, while one is chosen.
    level: Option<Effort>,
    /// What the project would run, and may not yet.
    held: HeldBack,
    /// Unknown until somebody has looked.
    sandbox: Option<Sandbox>,
    look: Look,
    /// Themes from files, and what was read in each.
    themes: Vec<(ThemeFile, Result<Arc<OwnTheme>, String>)>,
    servers: Vec<Server>,
    /// What the person's own command says, under everything else.
    own_lines: Vec<Line>,
    menu: Option<Menu>,
    /// Counts the questions of the lists, so that an old answer is known as old.
    asked: u64,
    /// Earlier prompts, and what the person ran after `!`, newest last, and which of them is in the editor.
    history: Vec<Past>,
    browsing: Option<usize>,
    /// Those among them that were emptied and never sent. Up brings one back, and nobody looks for them.
    emptied: Vec<Past>,
    /// The draft that waits while an earlier prompt is shown.
    unsent: Option<Composer>,
    /// What stood in the prompt when a key opened a command. It comes back afterwards.
    covered: Option<Composer>,
    /// What is chosen in that list is for every session, because it was opened from the page of settings.
    keeps_choice: bool,
    to_keep: Option<pages::ToKeep>,
    /// The level that is chosen together with a model, in one Enter.
    level_beside: Option<Effort>,
    model_list: models::ModelList,
    /// When somebody last wrote a letter, or sent words into work that goes on. None for who waits: they have sent
    /// what began the work, or answered a question.
    typed_at: Option<u64>,
    steady: steady::Steady,
    /// When a question was answered while more calls of that step wait.
    answered_one: Option<u64>,
    /// The rows of the question in the last frame that had one.
    last_asked: Vec<Line>,
    /// When somebody last stopped something.
    stopped_at: Option<u64>,
    /// When the last question was answered here.
    answered_at: Option<u64>,
    /// The session couldn't start, and this is what somebody hears who wants something from it.
    no_session: Option<&'static str>,
    shortcuts: Shortcuts,
    /// The next key is a new one for this action.
    rekeying: Option<&'static str>,
    pull_request: Option<PullRequest>,
    /// What this session changed and nobody has committed yet, and how many files more there are than it has room
    /// for. The head counts it, and `/diff` shows it.
    work: (Vec<changes::Changed>, u64),
    /// Something may have changed files since then, and nobody knows yet what.
    looks_at_work: bool,
    /// The session stands in the terminal's own scrollback.
    is_inline: bool,
    /// Drafts put aside for later with the names of their files, the newest last.
    aside: Vec<(String, Composer)>,
    /// The mode that was asked for last, until the engine says which one holds.
    wanted_mode: Option<PermissionMode>,
    focused_at: Option<u64>,
    /// The prompt as it was after a paste in it was opened.
    opened_paste: Option<Words>,
    /// What ended since the window went to the back.
    away: Option<Away>,
    /// The window is in front, or in the back. `None` until the terminal says so.
    is_in_front: Option<bool>,
    places: Places,
    /// The keyboard moves through the conversation.
    reading: Option<Reading>,
    /// What goes on while the model isn't asked.
    waits: waiting::Waits,
    /// Since when somebody is asked something.
    asked_since: Option<u64>,
    /// How often the conversation on the screen can have changed. It counts, so that nobody compares.
    changes: u64,
    /// Where its calls stand, for the pages about them.
    call_places: CallPlaces,
    /// Rows for each event of the wheel in this terminal.
    wheel: usize,
    /// Something to look at, over the conversation.
    page: Option<Page>,
    /// What a key on the page of the changes has asked for last. Any other answer comes too late.
    changes_asked: Option<Since>,
    receipt: Option<Receipt>,
    /// The list of sessions has those of other folders too.
    everywhere: bool,
    /// The rewind that `/redo` takes back.
    redo: Option<u64>,
    /// The last step, and whether it was a return: going back to before a step returns to what was there.
    rewound: Option<(u64, bool)>,
    /// What going back to before each prompt would bring back, as far as it is counted.
    rewinds: HashMap<u64, FileCount>,
    /// The prompts whose numbers were asked for last.
    counts_asked: HashSet<u64>,
    /// The turn whose changes somebody wants to see, until the answer is here.
    turn_asked: Option<TurnAsked>,
    /// The prompt that somebody chose in the list, until the plan for it is here.
    prompt_chosen: Option<u64>,
    /// The prompt that a step back has put into the line, as long as nothing came after it.
    given_back: Option<Words>,
    /// Those came with a step back, and nobody has touched them: they stand there like marked text, which the first
    /// letter replaces.
    is_marked: bool,
    /// How full the conversation was after which event, for the way back.
    contexts: Vec<(u64, u64)>,
    /// The last plan after which event, for the same.
    plans: Vec<(u64, Option<(String, bool)>)>,
    panel: Option<Panel>,
    paying: paying::Paying,
    /// Commands of the person that run, the newest last.
    own: Vec<own_keys::Running>,
    own_count: u64,
    completing: Option<own_keys::Completing>,
    /// A call that goes to the background as soon as it has started.
    goes_behind: Option<String>,
    /// The folder of the session, and where its commands run now, once one of them went elsewhere.
    folder: String,
    command_folder: Option<PathBuf>,
}

/// What only the terminal can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Suspend,
    /// Find files for the list; answer with [`App::found`].
    FindFiles {
        asked: u64,
        query: String,
    },
    /// Find sessions for the list; answer with [`App::found_sessions`].
    FindSessions {
        /// Also those of other folders.
        everywhere: bool,
        asked: u64,
        query: String,
    },
    /// Find what can be reviewed; answer with [`App::found_sessions`].
    FindReviews {
        asked: u64,
        query: String,
    },
    /// Close this session and open that one, or a new one.
    Switch(Option<String>),
    Session(SessionWish),
    /// These may be files that were dropped on the window; answer with [`App::dropped`].
    Drop {
        /// The agent whose conversation is on the screen now.
        whose: Option<String>,
        text: String,
        paths: Vec<String>,
    },
    /// Take what is in the clipboard for the conversation of this agent; answer with [`App::dropped`] or
    /// [`App::pasted`].
    TakeClipboard(Option<String>),
    /// Find files that begin with this word, for a command line in that folder or the first
    /// one; answer with [`App::found_paths`].
    FindPaths {
        asked: u64,
        folder: Option<PathBuf>,
        word: String,
    },
    /// Keep a prompt, or a command of the person's own, for the next time.
    Remember {
        words: Words,
        is_own: bool,
    },
    /// Keep a prompt that was put aside, under this name.
    KeepDraft {
        name: String,
        draft: Kept,
    },
    /// It was taken back.
    DropDraft(String),
    /// Write the prompt in the person's own editor; answer with [`App::edited`].
    Edit(String),
    /// Tell somebody who looks elsewhere, in the way of [`Look::attention`].
    Notify(String),
    /// Open a web address or a file of the project.
    Open(String),
    /// Put text into the person's clipboard.
    Copy {
        text: String,
        what: String,
    },
    /// Keep a setting from now on, and say so; answer with [`App::say`].
    Save {
        key: &'static str,
        value: String,
    },
    /// Read all that this call printed from its file; answer with [`App::output_is_read`].
    ReadOutput {
        call: String,
        file: String,
    },
    /// The last bytes, not more than `most`, of the files that these commands write to; answer with
    /// [`App::ends_are_read`].
    ReadEnds {
        files: Vec<(String, String)>,
        most: u64,
    },
    /// Find out what changed in the folder; answer with [`App::show_changes`].
    Changes(Since),
    /// Somebody looks at what the session changed, in files of these names. The answer goes to [`App::show_others`].
    Others(HashSet<String>),
    /// Do this with a server; what came of it is said with [`App::say`].
    Server {
        name: String,
        order: ServerOrder,
    },
    /// Hand this picture to the terminal, for the characters that stand for it.
    ShowPicture(Small),
    /// Show these parts under the prompt from now on.
    SaveLine(Vec<String>),
    /// Have a line like this written; answer with [`App::send_words`].
    WriteLine(String),
    /// The kinds of agents; answer with [`App::show_kinds`].
    Kinds,
    /// Read the themes from files; answer with [`App::set_themes`].
    FindThemes,
    /// Ask who pays, how much is left and what was spent; answer with [`App::learn_usage`].
    Usage {
        /// Also what was spent in the last days.
        days: bool,
    },
    /// Keep that this model is one to have at hand, or no longer.
    Favorite {
        model: String,
        is_on: bool,
    },
    /// Show what is new.
    Changelog,
    /// Look for servers of other tools; answer with [`App::set_more_servers`].
    MoreServers,
    /// Add these, as they stand on the screen; answer with [`App::servers_said`].
    AddServers(Vec<OtherServer>),
    /// Collect what is known about this session; answer with [`App::show_status`].
    Status,
    /// Look what waits for a yes right now; answer with [`App::ask_for_trust`].
    Held,
    /// Read the settings for the page; answer with [`App::show_settings`].
    Settings,
    /// Write `key=value` to the person's own file; answer with [`App::configured`].
    Configure(String),
    /// Collect the hooks that count; answer with [`App::show_hooks`].
    Hooks,
    /// Collect the rules that count; answer with [`App::show_rules`].
    Rules,
    /// Add a rule, take one away or put it back; answer with [`App::rules_changed`].
    ChangeRules(RuleOrder),
    /// Give an action this key from now on; answer with [`App::set_shortcuts`].
    SaveKey {
        key: String,
        action: &'static str,
    },
    /// Keep these settings for new sessions, too, and say so; answer with [`App::say`].
    KeepChoice {
        choices: Vec<(&'static str, Option<String>)>,
        /// What was chosen, in the words of the screen.
        said: String,
    },
    /// New sessions think as long as their model does by itself. This one stays at its level, which nobody knows before it
    /// has begun.
    OwnLevel {
        stays: Option<Effort>,
    },
    /// All keys as they were at first; answer with [`App::set_shortcuts`].
    ResetKeys,
    /// The person said yes to these things that the project would run.
    Trust(Vec<usize>),
    /// Sign in to Blink, with the terminal given back meanwhile; answer with [`App::signed_in`].
    SignIn,
    /// Show what other programs are set up with and bring it over after a yes, with the terminal given back meanwhile.
    Import,
    /// Write from now on what the program does into a file, and say into which.
    Debug,
    SignOut,
    /// The person said yes to the workspace that [`App::signed_in`] named. The next command counts
    /// on it.
    AcceptPayer,
    /// Ask what helps after this error; answer with [`App::help`].
    FindHelp {
        kind: ErrorKind,
        url: Option<String>,
    },
    /// Look for new money or a plan; answer with [`App::money`].
    AwaitMoney,
    /// Choose a model of somebody else, with the terminal given back meanwhile.
    OtherModel {
        is_local: bool,
    },
    /// Ask once more whether the service answers; the answer is for [`App::looked_again`].
    LookAgain,
    StopWaiting,
    /// Draw every cell again.
    Redraw,
}

/// Where things were drawn, for the mouse.
#[derive(Debug, Default)]
struct Places {
    /// First row, count of rows, first column.
    prompt: (usize, usize, usize),
    /// Rows of a long prompt that are scrolled away above.
    prompt_skipped: usize,
    /// First row and count of rows.
    transcript: (usize, usize),
    /// What stands on each row of the conversation, and where its first column and its last are.
    spots: Vec<Point>,
    /// What can be clicked in the last frame.
    areas: Vec<Area>,
    /// The page to choose a model on.
    has_models: bool,
    /// Agents stand side by side.
    has_columns: bool,
    left: usize,
    width: usize,
}

/// A screen that asks for a decision, in the place of the prompt or above it.
struct Panel {
    what: What,
    selected: usize,
    quiet: Quiet,
    /// No other one had it before.
    number: u64,
    /// It stands in the last frame that was drawn. A question of the agent goes before it.
    in_frame: bool,
    /// Somebody went to it from the words in the prompt.
    is_lent: bool,
    /// Words were sent beside it.
    is_written_beside: bool,
}

/// What stands in a frame for somebody to read before they answer. Two are equal only when nothing has
/// changed between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sight {
    question: Option<question::InFrame>,
    panel: Option<u64>,
}

enum What {
    /// The card, and over it what would be sent when the person asked for that.
    Takeover(Box<Takeover>, Option<takeover::Shown>),
    /// And whether its prompt was chosen in the list.
    Undo(RewindPlan, bool),
    Trust(trust::Question),
    Payer(payer::Question),
    /// One server, and how far its tools are scrolled.
    Server(Box<Server>, usize),
}

impl What {
    /// How many answers it has.
    fn count(&self) -> usize {
        match self {
            Self::Takeover(..) => 3,
            Self::Undo(plan, chosen) => undo::choices(plan, *chosen).len(),
            Self::Trust(question) => question.choices().len(),
            Self::Payer(question) => question.answers().len(),
            Self::Server(server, _) => server.choices().0.len(),
        }
    }
}

impl App {
    pub fn new(options: Options) -> Self {
        let meter = Meter::new(options.budget_usd);
        Self {
            model: options.model.clone(),
            mode_is_known: !options.mode_comes,
            options,
            now: 0,
            has_clock: false,
            unread: None,
            effort: None,
            mode: PermissionMode::Default,
            began_with_all: false,
            asked_about: Vec::new(),
            transcript: Transcript::default(),
            questions: Questions::default(),
            meter,
            turn: None,
            agents: Agents::default(),
            background: Background::default(),
            beside: Vec::new(),
            goals: Goals::default(),
            agent_list: None,
            shown_agent: None,
            parked: Default::default(),
            sent: Vec::new(),
            again: None,
            is_offline: false,
            server_down: None,
            queue: Vec::new(),
            draft: Composer::default(),
            commands: Vec::new(),
            effects: Vec::new(),
            said: None,
            refused: HashMap::new(),
            is_answering: false,
            is_leaving: false,
            goes_to: None,
            pressed_once: None,
            second: None,
            has_asked: false,
            is_chosen: false,
            is_command: false,
            plan: None,
            proposed: None,
            is_editing_plan: false,
            selecting: selecting::Selecting::default(),
            clicked: None,
            pointer: None,
            confirmed_message: None,
            pasted_name: None,
            answered: None,
            custom: Vec::new(),
            kinds: Default::default(),
            asked_for_older: false,
            panels: 0,
            wishes: 0,
            said_for: 0,
            shows_steps: false,
            came_to_steps: false,
            models: Vec::new(),
            more_models_come: true,
            themes_come: false,
            has_alt: true,
            payer: String::new(),
            is_signed_out: false,
            start_top: 1,
            name: String::new(),
            set_up: 0,
            others_have: None,
            idea: None,
            news: String::new(),
            may_move: false,
            began_to_move: None,
            level: None,
            held: HeldBack::default(),
            sandbox: None,
            look: Look::default(),
            themes: Vec::new(),
            servers: Vec::new(),
            own_lines: Vec::new(),
            menu: None,
            asked: 0,
            history: Vec::new(),
            browsing: None,
            emptied: Vec::new(),
            unsent: None,
            covered: None,
            keeps_choice: false,
            to_keep: None,
            level_beside: None,
            model_list: models::ModelList::default(),
            typed_at: None,
            stopped_at: None,
            answered_at: None,
            no_session: None,
            steady: steady::Steady::default(),
            answered_by: None,
            pays_in: None,
            answered_one: None,
            last_asked: Vec::new(),
            shortcuts: Shortcuts::default(),
            rekeying: None,
            pull_request: None,
            work: (Vec::new(), 0),
            looks_at_work: false,
            is_inline: false,
            aside: Vec::new(),
            wanted_mode: None,
            focused_at: None,
            opened_paste: None,
            away: None,
            is_in_front: None,
            places: Places::default(),
            reading: None,
            waits: waiting::Waits::default(),
            asked_since: None,
            changes: 0,
            call_places: CallPlaces::default(),
            wheel: keys::NOTCH,
            page: None,
            changes_asked: None,
            receipt: None,
            everywhere: false,
            redo: None,
            rewound: None,
            rewinds: HashMap::new(),
            counts_asked: HashSet::new(),
            turn_asked: None,
            prompt_chosen: None,
            given_back: None,
            is_marked: false,
            contexts: Vec::new(),
            plans: Vec::new(),
            panel: None,
            paying: paying::Paying::default(),
            own: Vec::new(),
            own_count: 0,
            completing: None,
            goes_behind: None,
            folder: String::new(),
            command_folder: None,
        }
    }

    /// Commands from files, skills and plugins, for the list after `/`.
    pub fn set_commands(&mut self, mut commands: Vec<CustomCommand>) {
        commands.retain(|custom| !commands::is_builtin(&custom.name));
        let had_a_list = self.finds(self.command_name());
        self.custom = commands;
        // Somebody may have typed faster than they were read.
        match &self.menu {
            Some(menu) if menu.kind == Kind::Command => self.list_again(),
            // The space after `/review` opens a list, and nobody knew that when it was typed.
            None if !had_a_list && self.finds(self.command_name()) => self.list_what_may_follow(),
            _ => {}
        }
    }

    /// The session couldn't start: for want of a sign-in, or for another reason that stands on the screen.
    pub fn has_no_session(&mut self, needs_sign_in: bool) {
        self.no_session = Some(if needs_sign_in {
            "Nobody is signed in    /login"
        } else {
            "This session couldn't start    /new tries again"
        });
    }

    /// Milliseconds since 1970, like the time of an event. Only for a moment in which no key is on its
    /// way to us: from then on a question can take an answer.
    pub fn set_time(&mut self, now: u64) {
        self.set_time_before_keys(now);
        if let Some(asked) = self.turn_asked.as_mut().filter(|asked| !asked.is_told)
            && self.now >= asked.at + LOOKS_LONG_MS
        {
            asked.is_told = true;
            self.said = Some(("Comparing the files …".into(), UNTIL_A_KEY));
        }
        self.settle(self.now);
    }

    /// Every key from before this time has been handled.
    pub fn settle(&mut self, at: u64) {
        self.questions.settle(at);
        if let Some(panel) = &mut self.panel {
            panel.quiet.settle(at);
        }
        if let Some(page) = &mut self.page {
            page.quiet.settle(at);
        }
    }

    /// The same when keys are waiting. Nobody knows how long ago they were pressed, so they never
    /// answer a question that only the time that has passed would have opened.
    pub fn set_time_before_keys(&mut self, now: u64) {
        self.has_clock = true;
        self.now = self.now.max(now);
        self.look_at_background();
    }

    /// When a question can take an answer, if nothing is pressed before. `None` when none waits for that.
    pub fn arms_at(&self) -> Option<u64> {
        let panel = self.panel.as_ref().and_then(|panel| panel.quiet.arms_at());
        let page = self.page.as_ref().and_then(|page| page.quiet.arms_at());
        [self.questions.arms_at(), panel, page].into_iter().flatten().min()
    }

    /// What the events of an earlier session have only the beginning of. Tell it before them.
    pub fn set_unread(&mut self, unread: Unread) {
        self.unread = Some(unread);
    }

    pub fn event(&mut self, event: Event) {
        self.hear(event);
        if self.goes_to.is_some()
            && let Some(why) = self.begun_since()
        {
            (self.is_leaving, self.goes_to) = (false, None);
            self.say(why);
        }
        if !self.has_work()
            && let Some(session) = self.goes_to.take()
        {
            self.go(session);
        }
        self.say_keys_of_sessions();
    }

    fn hear(&mut self, event: Event) {
        self.changes += 1;
        if !self.has_clock {
            self.now = self.now.max(event.at);
        }
        let is_main = event.agent_id.is_none();
        let unread = self.unread.clone();
        self.transcript_of(event.agent_id.as_deref()).at_event(event.seq, unread);
        self.waits.hear(&event, self.now);
        self.meter.hear(&event);
        match &event.body {
            EventBody::SessionStarted { permission_mode: mode, .. } => {
                self.began_with_all = *mode == PermissionMode::Bypass;
            }
            // In a session that goes on, what holds now comes after all that was, and has no number.
            EventBody::PermissionModeChanged { mode } if event.seq == 0 => {
                self.began_with_all = *mode == PermissionMode::Bypass;
            }
            _ => {}
        }
        let listed = self.listed_plans();
        let said = self.goals.hear(&event);
        self.follow_plans(&listed);
        self.transcript_of(None).hides_mark = self.goals.is_set();
        if let Some(said) = said {
            self.transcript_of(None).note(&said.text, said.style);
            if matches!(event.body, EventBody::GoalEnded { .. }) {
                self.notify(said.text);
            }
        }
        // In a session that goes on, an event tells when it was. The clock only knows when it was read.
        let happened = if event.at > 0 { event.at.min(self.now) } else { self.now };
        if let Some(away) = &mut self.away {
            away.hear(&event);
        }
        self.background.hear(&event, happened, &self.folder);
        if let EventBody::BackgroundFinished { id, note, .. } = &event.body {
            self.background_ended(id, note);
        }
        match event.body {
            EventBody::UsageUpdated { model, provider, usage, cost, context_window } => {
                let other = self.meter.other_provider(provider.as_deref(), &model);
                let who = event.agent_id.as_deref();
                if let Some(agent) = who.and_then(|id| self.agents.get(id)) {
                    agent.meter.is_unrecorded = self.meter.is_unrecorded;
                    agent.meter.add(None, other.as_deref(), &model, usage, cost);
                    (agent.meter.context, agent.meter.window) = (usage.context(), context_window);
                }
                let name =
                    who.map(|id| self.agents.get(id).map_or(id, |agent| agent.name.as_str()).to_owned());
                self.meter.add(name.as_deref(), other.as_deref(), &model, usage, cost);
                if is_main {
                    self.meter.context = usage.context();
                    self.meter.window = context_window;
                    self.contexts.push((event.seq, self.meter.context));
                }
            }
            EventBody::Compacted { after_tokens, .. } if is_main => {
                self.contexts.push((event.seq, after_tokens));
                self.main_event(event.body);
            }
            EventBody::PermissionRequested {
                request_id,
                call,
                access,
                reason,
                suggested_rule,
                destructive,
                by_mode,
            } => {
                let agent = self.asker(event.agent_id);
                self.asked_about.push((request_id.clone(), call.id.clone()));
                self.notify("A permission is needed".to_owned());
                self.questions.ask(Permission {
                    request_id,
                    agent,
                    call,
                    access,
                    reason,
                    rule: suggested_rule,
                    destructive,
                    by_mode,
                    may_free_edits: self.mode == PermissionMode::Default,
                    preview: None,
                    is_new: false,
                });
                if self.answered_one.take().is_some_and(|at| self.now.saturating_sub(at) < FOLLOWS_MS) {
                    self.questions.follows();
                }
                self.question_came();
            }
            // Whoever has begun something else isn't asked any more.
            EventBody::TakeoverFound { takeover } if self.turn.is_none() && self.panel.is_none() => {
                self.open(What::Takeover(Box::new(takeover), None));
            }
            EventBody::TakeoverFound { .. } => {}
            EventBody::TakeoverShown { shown: text } => {
                if let Some(Panel { what: What::Takeover(offer, shown), .. }) = &mut self.panel
                    && offer.id == text.id
                {
                    *shown = Some(takeover::Shown::new(text));
                }
            }
            EventBody::RewindPlanned { plan } => self.planned(plan),
            EventBody::TurnDiffed { from, diff, more } => {
                if let Some(TurnAsked { since, span, is_told, .. }) =
                    self.turn_asked.take_if(|asked| asked.span.0 == from)
                    && !self.has_gone_on(&since)
                {
                    self.said.take_if(|_| is_told);
                    match diff {
                        Some(diff) => self.show_files(&since, changes::read(&diff), more),
                        // Undo is off, or this is a copy: the edits themselves are all there is.
                        None => self.show_files(&since, self.transcript.edits_in(span), 0),
                    }
                }
            }
            EventBody::RewindCounted { to_event, files } => {
                self.rewinds.insert(to_event, files);
                if self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Turn) {
                    self.list_again();
                }
            }
            EventBody::QuestionAsked { request_id, questions } if !questions.is_empty() => {
                let now = self.now;
                let transcript = self.transcript_of(event.agent_id.as_deref());
                if transcript.waits_for_the_person("Ask", "not answered").is_none() {
                    transcript.asks_for_a_call(true, now);
                }
                let agent = self.asker(event.agent_id);
                self.notify("There is a question for you".to_owned());
                self.questions.add(Pending::Ask(Ask::new(request_id, agent, questions)));
                self.question_came();
            }
            EventBody::PlanProposed { request_id, plan } => {
                self.notify("A plan needs your approval".to_owned());
                let shown = Plan::new(request_id, &plan, &self.options.forbidden_modes);
                self.questions.add(Pending::Plan(shown));
                self.question_came();
                self.transcript_of(event.agent_id.as_deref()).waits_for_the_person("Plan", "not approved");
                self.proposed = Some(plan);
            }
            EventBody::PlanAnswered { request_id, approved, plan } => {
                self.withdraw(&request_id);
                let proposed = self.proposed.take();
                let note = match (approved, self.mode) {
                    (true, _) => "You approved the plan. /plan shows it again",
                    (false, PermissionMode::Plan) => {
                        "Plan not approved. Plan mode is still on    /plan shows it again"
                    }
                    (false, _) => "Plan not approved    /plan shows it again",
                };
                let transcript = self.transcript_of(event.agent_id.as_deref());
                if let Some(plan) = plan.or(proposed) {
                    transcript.plan_answered(&plan, approved);
                    transcript.note(note, SOFT);
                    self.plan = Some((plan, approved));
                    self.plans.push((event.seq, self.plan.clone()));
                }
            }
            EventBody::PermissionResolved { request_id, allowed, by } => {
                if let Some(at) = self.asked_about.iter().position(|(id, _)| *id == request_id) {
                    let (_, call_id) = self.asked_about.swap_remove(at);
                    if !allowed && by.starts_with("person") {
                        self.transcript_of(event.agent_id.as_deref()).declined(&call_id);
                    }
                }
                self.withdraw(&request_id);
            }
            EventBody::QuestionAnswered { request_id, answers } => {
                // Empty ones are what somebody left open, or a turn that was ended.
                let has_answer = answers.iter().any(|answer| !answer.trim().is_empty());
                let how = if has_answer { "answered" } else { "not answered" };
                let now = self.now;
                let transcript = self.transcript_of(event.agent_id.as_deref());
                transcript.waits_for_the_person("Ask", how);
                transcript.asks_for_a_call(false, now);
                self.withdraw(&request_id);
            }
            EventBody::AgentStarted { id, name, model, task, kind, .. } => {
                let mut agent = Agent::new(id, name, model, task, happened);
                agent.kind = kind;
                agent.transcript.set_folder(&self.folder);
                let worker = Worker {
                    kind: agent.kind.clone().unwrap_or_default(),
                    model: agent.model.clone(),
                    title: self.model_title(&agent.model),
                };
                // The call stands in the conversation of whoever asked, which can be another agent.
                let asked = self.transcript_of(event.agent_id.as_deref()).agent_began(&agent.name, worker);
                agent.called_at = asked.filter(|_| is_main);
                self.agents.add(agent);
            }
            EventBody::AgentFinished { id, ok, summary, stopped, .. } => {
                if let Some(agent) = self.agents.get(&id) {
                    agent.ended = Some((happened, ok, transcript::report_of(&summary).to_owned()));
                    agent.was_stopped = stopped;
                    agent.transcript.settle_calls(stopped);
                }
            }
            EventBody::Rewound { to_event, files, conversation, count } => {
                let back = Back::new(files.len(), count, conversation);
                let has_files = count.is_some() || !files.is_empty();
                if has_files {
                    self.transcript_of(None).files_went_back(event.seq, to_event);
                }
                self.in_main_prompt(|app| app.rewound(event.seq, to_event, back, conversation));
            }
            body if is_main => self.in_main_prompt(|app| app.main_event(body)),
            body => self.agent_event(event.agent_id.as_deref().unwrap_or(""), body),
        }
        self.ask_for_the_rest();
    }

    /// The whole reason, once, where it stays.
    fn tell_why_it_waits(&mut self) {
        let retry = self.turn.as_mut().and_then(|turn| turn.retry.as_mut()).filter(|retry| !retry.is_told);
        let Some(retry) = retry else { return };
        retry.is_told = true;
        let reason = text::exact(&retry.reason).into_owned();
        self.transcript_of(None).note(&reason, WARN);
    }

    fn asker(&mut self, id: Option<String>) -> Option<Asker> {
        let id = id?;
        let (now, waits_already) = (self.now, self.questions.agents().contains(&id));
        let Some(agent) = self.agents.get(&id) else { return Some(Asker { name: id.clone(), id }) };
        if !waits_already {
            agent.needs_you_since = now;
        }
        Some(Asker { name: agent.name.clone(), id })
    }

    /// The conversation of the main agent, or of another one, wherever it is kept.
    fn transcript_of(&mut self, agent: Option<&str>) -> &mut Transcript {
        if self.shown_agent.as_deref() == agent {
            return &mut self.transcript;
        }
        let Some(id) = agent else { return &mut self.parked.0 };
        if self.agents.get(id).is_none() {
            // Heard of before it was introduced.
            self.agents.add(Agent::new(id.to_owned(), id.to_owned(), String::new(), String::new(), self.now));
        }
        match self.agents.get(id) {
            Some(agent) => &mut agent.transcript,
            None => &mut self.parked.0,
        }
    }

    /// What an agent beside the main one does goes into its own conversation.
    fn agent_event(&mut self, id: &str, body: EventBody) {
        let now = self.now;
        if let Some(agent) = self.agents.get(id) {
            agent.heard = now;
        }
        // One that was never introduced has no prompt, and nobody can have written to it.
        let is_known = self.agents.find(id).is_some();
        match &body {
            EventBody::MessageAdded { message } if is_known => {
                if message.role == Role::User {
                    self.refused.remove(&Some(id.to_owned()));
                }
                self.in_prompt_of(Some(id), |app| app.was_read(message));
            }
            EventBody::PromptsReturned { prompts, reason } if is_known => {
                self.was_refused(Some(id), reason.clone());
                self.in_prompt_of(Some(id), |app| app.was_returned(prompts));
            }
            _ => {}
        }
        let transcript = self.transcript_of(Some(id));
        match body {
            EventBody::MessageAdded { message } => transcript.message(&message, now),
            EventBody::TextDelta { text } => transcript.text_delta(&text, now),
            EventBody::ReasoningDelta { text } => transcript.reasoning_delta(&text, now),
            EventBody::ToolCallDelta { call_id, name, .. } => transcript.tool_delta(&call_id, &name, now),
            EventBody::ToolStarted { call, access, title } => {
                transcript.tool_started(&call, &access, &title, now);
            }
            EventBody::ToolOutputDelta { call_id, text } => transcript.tool_output(&call_id, &text),
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                transcript.tool_finished(&call_id, &result, duration_ms, display.as_ref());
            }
            EventBody::PermissionDenied { call, reason, .. } => transcript.refused(&call, &reason),
            EventBody::Retrying { .. } => transcript.void_live(),
            EventBody::TodosChanged { todos } => transcript.todos(&todos),
            EventBody::Notice { text } | EventBody::WaitsForMoney { reason: Some(text) } => {
                transcript.note(&text, SOFT);
            }
            EventBody::Error { message, .. } => transcript.note(&message, BAD),
            _ => {}
        }
    }

    /// Where another model than before begins to answer. One that was only chosen, or failed, leaves no line.
    fn say_who_answers(&mut self) {
        if self.answered_by.as_ref() == Some(&self.model) {
            return;
        }
        if self.answered_by.replace(self.model.clone()).is_some() && !self.transcript.has_not_begun() {
            let words = format!("{} answers from here", self.model_title(&self.model));
            self.transcript_of(None).note(&words, SOFT);
        }
    }

    fn main_event(&mut self, body: EventBody) {
        let now = self.now;
        let leaves_the_wait = matches!(
            body,
            EventBody::Retrying { .. } | EventBody::Waiting { .. } | EventBody::TurnFinished { .. }
        );
        if let Some(turn) = self.turn.as_mut().filter(|_| !leaves_the_wait) {
            (turn.heard, turn.retry, turn.silent) = (now, None, None);
        }
        let is_answer = match &body {
            EventBody::TextDelta { .. }
            | EventBody::ReasoningDelta { .. }
            | EventBody::ToolCallDelta { .. } => true,
            EventBody::MessageAdded { message } => message.role == Role::Assistant,
            _ => false,
        };
        if is_answer {
            self.say_who_answers();
        }
        match body {
            EventBody::SessionStarted { cwd, model, permission_mode, forked_from, .. } => {
                if forked_from.is_some() {
                    // What was used until here belongs to the session this one is a copy of.
                    self.meter.begin_anew();
                    // What a step back had put into the line belongs to that one as well.
                    self.take_back_what_was_given();
                }
                self.transcript_of(None).set_folder(&cwd);
                (self.folder, self.command_folder) = (cwd, None);
                self.model = model;
                (self.mode, self.mode_is_known) = (permission_mode, true);
                self.models_again();
            }
            EventBody::TurnStarted { .. } => {
                self.refused.remove(&None);
                if matches!(self.panel, Some(Panel { what: What::Takeover(..), .. })) {
                    self.panel = None;
                }
                self.paying_is_over();
                let (since, heard) = (now, now);
                self.turn = Some(Turn {
                    since,
                    heard,
                    is_stopping: false,
                    is_left: false,
                    retry: None,
                    silent: None,
                });
            }
            EventBody::TurnFinished { outcome, duration_ms, .. } => {
                self.meter.prompts += 1;
                self.meter.worked_ms += duration_ms;
                self.end_turn(outcome, duration_ms)
            }
            EventBody::TurnReceipt { receipt, .. } => self.receipt = Some(receipt),
            EventBody::MessageAdded { message } => {
                self.take_back_what_was_given();
                self.was_read(&message);
                self.transcript_of(None).message(&message, now);
            }
            EventBody::PromptsReturned { prompts, reason } => {
                self.was_refused(None, reason);
                self.was_returned(&prompts);
            }
            EventBody::TextDelta { text } => self.transcript_of(None).text_delta(&text, now),
            EventBody::ReasoningDelta { text } => self.transcript_of(None).reasoning_delta(&text, now),
            EventBody::ToolCallDelta { call_id, name, .. } => {
                self.transcript_of(None).tool_delta(&call_id, &name, now)
            }
            EventBody::ToolStarted { call, access, title } => {
                self.transcript_of(None).tool_started(&call, &access, &title, now);
                self.has_started(&call.id);
            }
            EventBody::ToolOutputDelta { call_id, text } => {
                if let Some(own) = self.own.iter_mut().find(|own| own.id == call_id) {
                    own.heard = now;
                }
                self.transcript_of(None).tool_output(&call_id, &text)
            }
            EventBody::OwnStarted { id, command } => self.own_started(id, command),
            EventBody::FolderChanged { folder } => {
                self.command_folder = (folder != self.folder).then(|| folder.into());
            }
            EventBody::OwnFinished { id, how, exit_code, output, duration_ms, display } => {
                self.own_finished(&id, (how, exit_code), (&output, display.as_ref()), duration_ms);
            }
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                self.transcript_of(None).tool_finished(&call_id, &result, duration_ms, display.as_ref());
            }
            EventBody::Retrying { attempt, max_attempts, delay_ms, reason, offline, .. } => {
                self.transcript_of(None).void_live();
                if let Some(turn) = &mut self.turn {
                    turn.silent = None;
                    let before = turn.retry.take();
                    let (times, is_told, since) =
                        before.map_or((1, false, now), |retry| (retry.times + 1, retry.is_told, retry.since));
                    let (at, of, is_offline) = (now + delay_ms, max_attempts, offline);
                    turn.retry = Some(Retry { attempt, of, at, reason, times, is_told, since, is_offline });
                    // Two quick tries are nothing to speak of.
                    let is_long = times > 2 || delay_ms >= LONG_WAIT_MS;
                    if if offline { now - since >= QUIET_MS } else { is_long } {
                        self.tell_why_it_waits();
                    }
                }
            }
            EventBody::Waiting { provider, is_connecting } => {
                self.turn.iter_mut().for_each(|turn| turn.silent = Some((provider.clone(), is_connecting)));
            }
            EventBody::TodosChanged { todos } => self.transcript_of(None).todos(&todos),
            EventBody::Compacted { before_tokens, after_tokens, .. } => {
                self.meter.context = after_tokens;
                let (before, after) = (format::count(before_tokens), format::count(after_tokens));
                self.transcript
                    .note(&format!("Summarised the conversation: {before} → {after} tokens"), SOFT);
            }
            EventBody::CompactionFailed { reason } => {
                let why = format!("The conversation could not be made smaller: {reason}");
                self.transcript_of(None).note(&why, WARN);
            }
            // The effort of the new one is told right after it, if it has such a setting.
            EventBody::ModelChanged { model } => {
                (self.model, self.effort) = (model.clone(), None);
                self.models_again();
                self.has_taken_over(&model);
            }
            EventBody::EffortChanged { effort } => self.effort = Some(effort),
            EventBody::PermissionModeChanged { mode } => {
                if mode == PermissionMode::Bypass && self.mode_is_known && self.mode != mode {
                    self.say(FULL_ACCESS);
                } else if mode != PermissionMode::Bypass {
                    // What is said about a mode goes with it.
                    self.said.take_if(|(said, _)| said == FULL_ACCESS);
                }
                (self.mode, self.mode_is_known, self.wanted_mode) = (mode, true, None);
                self.keep_what_counts();
            }
            EventBody::Notice { text } => {
                self.drop_refused();
                if self.has_asked && self.transcript_of(None).has_not_begun() {
                    // A note would stand on the first screen for as long as that is there.
                    self.say(&text);
                } else {
                    self.transcript_of(None).note(&text, SOFT);
                }
            }
            EventBody::Beside { question, answer, is_error } => {
                self.beside_answered(&question, answer, is_error);
            }
            EventBody::WaitsForMoney { reason: Some(why) } => self.transcript_of(None).note(&why, SOFT),
            EventBody::Context { report } => self.knows_context(report),
            EventBody::PermissionDenied { call, reason, .. } => {
                self.transcript_of(None).refused(&call, &reason)
            }
            // The end of the turn says it, together with what to do.
            EventBody::Error { kind: ErrorKind::Offline, .. } if !self.goals.is_round() => {
                self.note_error(ErrorKind::Offline, None);
                self.transcript_of(None).end_live(now);
                self.is_offline = true;
            }
            EventBody::Error { kind, message, url } => {
                self.note_error(kind, url.as_deref());
                self.transcript_of(None).end_live(now);
                self.transcript_of(None).note(&message, BAD);
                if let Some(url) = url {
                    self.transcript_of(None).note(&url, TEXT.underline());
                }
            }
            _ => {}
        }
    }

    fn rewound(&mut self, seq: u64, to_event: u64, back: Back, conversation: bool) {
        self.redo = Some(seq);
        let is_redo = self.rewound == Some((to_event, false));
        self.rewound = Some((seq, is_redo));
        self.take_back_what_was_given();
        if conversation {
            let set_a_goal = self.goals.rewound(seq, to_event).map(Words::from);
            let prompt = self.transcript_of(None).rewind(seq, to_event);
            if let Some(prompt) = set_a_goal.or(prompt)
                && self.draft.is_empty()
            {
                // The words that led there can be changed and sent again.
                self.draft.set(&prompt);
                self.given_back = Some(self.draft.words());
                self.is_marked = true;
            }
            let before = self.contexts.iter().rev().find(|(at, _)| *at < to_event);
            self.meter.context = before.map_or(0, |(_, tokens)| *tokens);
            self.contexts.push((seq, self.meter.context));
            let before = self.plans.iter().rev().find(|(at, _)| *at < to_event);
            self.plan = before.and_then(|(_, plan)| plan.clone());
            self.plans.push((seq, self.plan.clone()));
        }
        self.transcript_of(None).mark_what_is_undone();
        // Also after a return: what was there before it can be had again, and nobody guesses that.
        let now = self.now;
        self.transcript_of(None).went_back(back, now);
    }

    /// The conversation went on, also when that is only read from a file: what a step back had put into the
    /// line has been answered, and nobody has touched it.
    fn take_back_what_was_given(&mut self) {
        if self.given_back.take().is_some_and(|words| words == self.draft.words()) {
            self.draft.clear();
        }
    }

    /// A question comes while nothing stands in the prompt. Between two sentences it doesn't get the keys.
    fn question_came(&mut self) {
        let is_writing = self.typed_at.is_some_and(|at| self.now.saturating_sub(at) < STILL_WRITES_MS);
        if is_writing && self.draft.is_empty() && self.questions.len() == 1 {
            self.questions.was_written_beside();
        }
    }

    /// Words that somebody was writing to a question that is gone now stand in the prompt again.
    fn withdraw(&mut self, request_id: &str) {
        if let Some(words) = self.questions.withdraw(request_id)
            && self.draft.is_empty()
        {
            self.draft.take_from_editor(&words);
        }
    }

    fn end_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        self.notify_about_turn(outcome, ms);
        // Nobody was reached, and it was about to try again or still at it.
        let was_waiting = self.turn.as_ref().is_some_and(|turn| {
            turn.retry.is_some() || turn.silent.as_ref().is_some_and(|(_, is_connecting)| *is_connecting)
        });
        (self.turn, self.goes_behind) = (None, None);
        let now = self.now;
        self.transcript_of(None).end_live(now);
        let took = format::took(ms);
        // One with nothing but the time would say again how long a failed one took, and nobody waited for a moment.
        let says_more = |receipt: &Receipt| {
            outcome != TurnOutcome::Failed && ms >= A_MOMENT_MS
                || crate::receipt::says_more(receipt)
                || receipt.cost.is_some() && self.look.cost
        };
        if let Some(receipt) = self.receipt.take().filter(says_more) {
            {
                let now = self.now;
                let cost = receipt.cost.filter(|_| self.look.cost);
                self.transcript_of(None).receipt(Receipt { cost, ..receipt }, ms, now)
            };
        }
        self.transcript_of(None).settle_calls(outcome == TurnOutcome::Interrupted);
        self.transcript_of(None).fold_changes();
        if outcome == TurnOutcome::Failed {
            self.ask_what_helps();
        }
        match outcome {
            TurnOutcome::Done => {}
            TurnOutcome::Interrupted => {
                let agents = self.key_for("agents").unwrap_or_else(|| "/tasks".into());
                // Whoever works in the background isn't part of the turn.
                let go_on = match self.agents.running() {
                    0 => String::new(),
                    1 if self.has_alt => ". 1 agent goes on, alt+x twice stops it".to_owned(),
                    1 => format!(". 1 agent goes on, {agents} shows it"),
                    count if self.has_alt => format!(". {count} agents go on, alt+x twice stops them"),
                    count => format!(". {count} agents go on, {agents} shows them"),
                };
                let is_back = was_waiting && !self.goals.is_round() && self.ask_once_more();
                let again = if is_back { format!(". {SEND_AGAIN}") } else { String::new() };
                self.transcript_of(None).note(&format!("Stopped after {took}{go_on}{again}"), WARN);
            }
            TurnOutcome::Failed if std::mem::take(&mut self.is_offline) => self.offer_again(),
            TurnOutcome::Failed => self.transcript_of(None).note(&format!("Failed after {took}"), BAD),
            TurnOutcome::TurnLimit => self.transcript_of(None).note("Stopped at the turn limit", WARN),
            TurnOutcome::BudgetLimit => self.transcript_of(None).note("Stopped at the budget", WARN),
        }
    }

    /// The window is in the back, as far as the terminal says.
    pub fn is_away(&self) -> bool {
        self.is_in_front == Some(false)
    }

    /// Nobody told us where the person went while another program had the terminal.
    pub fn forget_focus(&mut self) {
        self.is_in_front = None;
    }

    /// Only for somebody who looks elsewhere, and once for each thing.
    fn notify(&mut self, text: String) {
        if self.is_away() {
            self.effects.push(Effect::Notify(text));
        }
    }

    fn notify_about_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        if self.goals.is_round() {
            // The end of the goal is told, and not that of each round.
        } else if outcome == TurnOutcome::Done && self.queue.is_empty() {
            let more = match self.agents.running() {
                0 => String::new(),
                1 => ". 1 agent still works".to_owned(),
                count => format!(". {count} agents still work"),
            };
            self.notify(format!("Done after {}{more}", format::took(ms)));
        } else if outcome != TurnOutcome::Interrupted && outcome != TurnOutcome::Done {
            self.notify("Stopped before the work was done".to_owned());
        }
        // After a stop nothing goes out by itself: the person had a reason. The turn may have been done just then.
        let was_stopped = self.turn.as_ref().is_some_and(|turn| turn.is_stopping);
        if outcome == TurnOutcome::Done && !was_stopped && !self.queue.is_empty() {
            let mut next = self.queue.remove(0);
            // It goes out by itself, so that is no sign of somebody who writes.
            let typed_at = self.typed_at;
            self.send_parts(next.take());
            self.typed_at = typed_at;
            // The turn it begins is the next one, and that comes at once.
            self.sent.iter_mut().for_each(|sent| sent.waits = false);
        } else {
            self.take_back_queue();
        }
    }

    /// How the person wants to be told while they look elsewhere.
    pub fn attention(&self) -> Attention {
        self.look.attention
    }

    /// For the title of the window: what it is about, and whether somebody is needed. `None` leaves the
    /// one that is there.
    pub fn title(&self) -> Option<String> {
        if self.look.leaves_title {
            return None;
        }
        let folder = self.options.folder.rsplit(['/', '\\']).next().unwrap_or("");
        let state = if !self.questions.is_empty() {
            "needs you: "
        } else if self.turn.is_some() || self.agents.running() > 0 {
            "working: "
        } else {
            ""
        };
        let folder = if folder.is_empty() { "Blink Code" } else { folder };
        let name = if self.name.is_empty() { String::new() } else { format!("{} · ", self.name) };
        Some(format!("{state}{name}{folder}"))
    }

    /// The text for the editor outside, and what came back from it.
    pub fn edited(&mut self, result: Result<String, String>) {
        match result {
            Ok(text) if self.is_editing_plan => {
                let plan = self.questions.planned().map(|plan| plan.change(&text));
                if let Some(Err(why)) = plan {
                    self.say(why);
                }
            }
            Ok(text) => self.draft.take_from_editor(&text),
            Err(why) => {
                self.is_answering = true;
                self.say(&why);
            }
        }
        self.is_editing_plan = false;
    }

    /// The last frame is on the terminal: from now on a question can be answered.
    pub fn shown(&mut self) {
        self.shown_at(self.now);
    }

    fn shown_at(&mut self, now: u64) {
        self.questions.drawn(now);
        match &mut self.panel {
            Some(panel) if panel.in_frame => panel.quiet.shown(now),
            // A question of the agent hides it, so it has to be read again after that.
            Some(panel) => panel.quiet = Quiet::default(),
            None => {}
        }
    }

    fn sight(&self) -> Sight {
        let panel = self.panel.as_ref().filter(|panel| panel.in_frame).map(|panel| panel.number);
        Sight { question: self.questions.sight(), panel }
    }

    /// What is asked in the last frame, as long as nobody has proved that it is on the terminal.
    pub fn unseen(&self) -> Option<Sight> {
        let is_panel_new =
            self.panel.as_ref().is_some_and(|panel| panel.in_frame && !panel.quiet.was_shown());
        (is_panel_new || self.questions.is_sight_new()).then(|| self.sight())
    }

    /// The terminal has shown this. When something else is asked by now, that has to be proved anew.
    pub fn seen(&mut self, sight: Sight) {
        if self.sight() == sight {
            self.shown();
        }
    }

    /// What to send to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<Command> {
        self.count_what_is_shown();
        std::mem::take(&mut self.commands)
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn folder(&self) -> &str {
        &self.options.folder
    }

    /// What became of a copy. Claims only what is known.
    pub fn copied(&mut self, what: &str, how: &Copied) {
        self.say(&how.words(what));
    }

    /// With the list of earlier sessions open.
    pub fn choose_session(&mut self) {
        self.type_command("/resume ");
    }

    /// Words from a pipe wait in the prompt. Somebody else may have written them, so they stay words, also
    /// with a `!` in front.
    pub fn begin_with(&mut self, words: &Words) {
        self.draft.put(words);
    }

    /// What the dropped files turned out to be. `None` when they don't exist, so it was text.
    /// `whose` is the agent whose conversation they were dropped into, because somebody may have gone to another one
    /// since.
    pub fn dropped(&mut self, whose: Option<&str>, text: &str, files: Option<Vec<Dropped>>) {
        self.in_prompt_of(whose, |app| app.take_dropped(text, files));
    }

    /// Text from the clipboard, which takes a moment to be read. It is a paste, and never of another conversation.
    pub fn pasted(&mut self, whose: Option<&str>, text: String) {
        if self.shown_agent.as_deref() == whose {
            self.input(Input::Paste(text));
        } else {
            self.in_prompt_of(whose, |app| app.draft.paste(&text));
        }
    }

    fn take_dropped(&mut self, text: &str, files: Option<Vec<Dropped>>) {
        let Some(files) = files else {
            // A name alone behind a slash was copied as a command, also where it is none of ours.
            let name = Some(text.trim()).filter(|name| keys::is_name_after_slash(name));
            let name = name.filter(|_| self.draft.is_empty());
            self.is_command |= name.is_some();
            self.pasted_name = name.map(str::to_owned);
            return self.draft.paste(name.unwrap_or(text));
        };
        for file in files {
            match file {
                Dropped::Image(chip, small) => {
                    self.effects.extend(small.map(Effect::ShowPicture));
                    self.draft.attach(chip);
                    self.draft.type_text(" ");
                    self.warn_of_blind_model();
                }
                Dropped::File(path) if path.contains(char::is_whitespace) => {
                    self.draft.put(&format!("@\"{path}\" ").into());
                }
                Dropped::File(path) => self.draft.put(&format!("@{path} ").into()),
                Dropped::Refused(why) => self.say(&why),
            }
        }
    }

    /// Whether commands run inside walls. The last line says so for as long as the session lasts.
    pub fn set_sandbox(&mut self, sandbox: Sandbox) {
        self.sandbox = Some(sandbox);
    }

    /// How many notes about their set-up the person finds in `/doctor`. Only the start page says it.
    pub fn set_up(&mut self, notes: usize) {
        self.set_up = notes;
    }

    /// The start page says this in the place of that number, and where to go: `/mcp`.
    /// The server on this computer that has the model isn't running, and this is what to do. `None` as soon as it
    /// runs. A turn that needs it says so itself.
    pub fn server_down(&mut self, words: Option<String>) {
        let has_begun = self.is_inline || !self.transcript_of(None).has_not_begun();
        match words {
            Some(words) if has_begun && self.turn.is_none() => self.transcript_of(None).note(&words, SOFT),
            words => self.server_down = words.filter(|_| !has_begun),
        }
    }

    pub fn others_have(&mut self, what: String, place: &'static str) {
        self.others_have = Some((what, place));
    }

    /// The change that a question asks about, as a unified diff with its place in the file.
    pub fn preview(&mut self, request_id: String, path: &str, change: &str, is_new: bool) {
        self.questions.preview(request_id, Diff::parse(path, change), is_new);
    }

    /// The project would run these, and may not yet. That stops nothing else.
    pub fn hold(&mut self, held: HeldBack) {
        if !held.things.is_empty() && !self.transcript.is_empty() {
            self.transcript.note(&trust::notice(&held), SOFT);
        }
        self.held = held;
    }

    pub(crate) fn mode(&self) -> PermissionMode {
        self.mode
    }

    /// How the screen is now, with all that was chosen on it. The next session is on the same one.
    pub(crate) fn look(&self) -> Look {
        let theme = self.themes.iter().find(|(file, _)| file.name == self.look.theme);
        Look { theme_file: theme.map(|(file, _)| file.clone()), steps: self.shows_steps, ..self.look.clone() }
    }

    pub fn set_look(&mut self, look: Look) {
        if let Some(file) = &look.theme_file {
            self.add_theme(file);
        }
        if let Err(why) = self.theme_named(&look.theme) {
            self.say(&why);
        }
        self.options.still |= look.still;
        self.shows_steps |= look.steps;
        self.agents.has_cost = look.cost;
        self.look = look;
        self.transcript.set_view(self.look.view);
    }

    /// The name somebody gave this session. It stands in the first row.
    pub fn set_name(&mut self, name: &str) {
        self.name = text::exact(name).replace('\n', " ");
    }

    /// Who is paid for the model. `None` when nobody is signed in.
    pub fn set_payer(&mut self, payer: Option<String>) {
        self.is_signed_out = payer.is_none();
        self.payer = payer.map(|name| text::exact(&name).into_owned()).unwrap_or_default();
    }

    /// How many credits a dollar of a model's price takes. `None` when Blink is paid in dollars.
    pub fn set_pays_in(&mut self, credits_for_a_dollar: Option<f64>) {
        self.pays_in = credits_for_a_dollar;
        self.models_again();
    }

    /// What the empty prompt suggests, from what is in the folder. Not when somebody has begun already.
    pub fn suggest(&mut self, idea: &str) {
        self.idea = Some(format!("Try \"{}\"", text::exact(idea)));
    }

    /// What is new since the version that ran last, in a few words.
    pub fn set_news(&mut self, news: &str) {
        self.news = text::exact(news).into_owned();
    }

    /// The terminals of this system write a letter with the Alt key, unless somebody has changed that. Keys with
    /// it aren't shown until the first one comes.
    pub fn without_alt(&mut self) {
        self.has_alt = false;
    }

    /// Let the large name of the first screen light up, once. A key ends it, and so does a slow line.
    pub fn let_name_move(&mut self, may: bool) {
        self.may_move = may;
    }

    /// The session stands in the terminal's own scrollback, and not in a window of its own.
    pub fn set_inline(&mut self) {
        self.is_inline = true;
    }

    pub fn set_pull_request(&mut self, pull: Option<PullRequest>) {
        self.pull_request = pull;
    }

    /// Says whether it is another one than before.
    pub fn set_branch(&mut self, branch: Option<String>) -> bool {
        let is_other = self.options.branch != branch;
        self.options.branch = branch;
        is_other
    }

    /// Something may have changed files. What it was comes with [`Self::set_work`].
    pub fn work_may_be_new(&mut self) {
        self.looks_at_work = true;
    }

    /// The key that does this now, the person's own one first. `None` when none does.
    pub(crate) fn key_for(&self, action: &str) -> Option<String> {
        let keys = self.shortcuts.keys_of(action);
        keys.split(", ").next().filter(|key| !key.is_empty()).map(str::to_owned)
    }

    /// What this session changed and nobody has committed yet, and how many files more there are. A page that shows
    /// it follows. Says whether it is anything else than before.
    pub fn set_work(&mut self, files: Vec<changes::Changed>, more: u64) -> bool {
        let work = (files, more);
        let was_looking = std::mem::take(&mut self.looks_at_work);
        // A page that said that it looks has to say now that there is nothing.
        if self.work == work && !(was_looking && work.0.is_empty()) {
            return false;
        }
        self.work = work;
        if let Some(before) = self.page.take_if(|page| page.shows_the_work()) {
            self.look_at_work();
            self.page = self.page.take().map(|page| page.goes_on_from(before));
        }
        true
    }

    /// What the person's own status command printed. Nothing takes its lines away.
    pub fn set_status_line(&mut self, text: &str) {
        self.own_lines = ansi::lines(text, OWN_LINES);
    }

    /// The person's own keys, as their file has them.
    pub fn set_shortcuts(&mut self, text: &str) {
        let (shortcuts, problems) = Shortcuts::read(text);
        self.shortcuts = shortcuts;
        for problem in problems {
            self.transcript.note(&problem, WARN);
        }
    }

    /// All servers as they are now. A view of one that is open changes with it.
    pub fn set_servers(&mut self, servers: Vec<Server>) {
        self.change_servers(|app| app.servers = servers);
        let Some(panel) = &mut self.panel else { return };
        let What::Server(shown, _) = &mut panel.what else { return };
        match self.servers.iter().find(|server| server.name == shown.name) {
            Some(server) if **shown == (Server { is_leaving: shown.is_leaving, ..server.clone() }) => {}
            Some(server) => {
                **shown = Server { is_leaving: shown.is_leaving, ..server.clone() };
                panel.selected = panel.selected.min(panel.what.count() - 1);
                // Other choices may stand there now, so it has to be seen again before a key counts.
                self.panels += 1;
                (panel.number, panel.quiet) = (self.panels, Quiet::default());
            }
            None => self.panel = None,
        }
    }

    /// The colors to draw with now: while the list of themes is open, those of the marked one.
    pub fn colors(&self) -> theme::Wish {
        let marked = self.menu.as_ref().filter(|_| self.is_choosing_theme()).and_then(Menu::marked);
        let name = marked.map_or(&self.look.theme, |item| &item.label);
        self.theme_named(name).unwrap_or_default()
    }

    /// The colors with this name, or why there are none.
    pub(super) fn theme_named(&self, name: &str) -> Result<theme::Wish, String> {
        if name.is_empty() {
            return Ok(theme::Wish::default());
        }
        if let Some(wish) = theme::Wish::named(name) {
            return Ok(wish);
        }
        match self.themes.iter().find(|(file, _)| file.name == name) {
            Some((_, read)) => read.clone().map(theme::Wish::own),
            None => Err(format!("There is no theme {}. /theme lists them", text::exact(name))),
        }
    }

    fn add_theme(&mut self, file: &ThemeFile) {
        self.themes.retain(|(known, _)| known.name != file.name);
        self.themes.push((file.clone(), OwnTheme::read(file).map(Arc::new)));
    }

    /// The answer to [`Effect::FindThemes`]: all files with themes, each name only once.
    pub fn set_themes(&mut self, files: &[ThemeFile]) {
        files.iter().for_each(|file| self.add_theme(file));
        self.themes_come = false;
        if self.is_choosing_theme() {
            self.list_again();
            self.waiting_key_counts(true);
        }
    }

    fn look_at_changes(&mut self, since: Since) {
        match since {
            Since::Session => self.look_at_work(),
            Since::Turn(turn) => self.look_at_turn(turn),
            since => self.effects.push(Effect::Changes(since)),
        }
    }

    /// It opens at once, also when there is nothing: its keys lead to what others have changed.
    fn look_at_work(&mut self) {
        let (files, more) = self.work.clone();
        let names = files.iter().map(|file| file.diff.path.clone()).collect();
        if files.is_empty() {
            // An empty answer stands there only once it is one.
            let says = if self.looks_at_work { "Looking …" } else { "No file at the moment" };
            self.open_changes(&Since::Session, "", Vec::new(), says);
        } else {
            self.show_files(&Since::Session, files, more);
        }
        self.effects.push(Effect::Others(names));
    }

    /// The answer to [`Effect::Others`], below the files of the session.
    pub fn show_others(&mut self, others: Others) {
        let Some(Page { about: About::Changes(changes), .. }) = &mut self.page else { return };
        if changes.since != Since::Session {
            return;
        }
        // Those that had no room are its own as well.
        let others = match others {
            Others::Files(count) => Others::Files(count.saturating_sub(self.work.1 as usize)),
            Others::Home => others,
        };
        changes.beside = match others {
            Others::Files(0) => Vec::new(),
            Others::Files(count) => {
                let more = if changes.files.is_empty() { "" } else { "more " };
                let files = if count == 1 { "file" } else { "files" };
                vec![
                    format!("{count} {more}{files} changed outside this session"),
                    "c shows all since the last commit".to_owned(),
                ]
            }
            Others::Home => vec![
                "Changes made by commands aren't listed here, because this is your home folder. Edits are."
                    .to_owned(),
            ],
        };
    }

    /// The answer to [`Effect::Changes`]: a unified diff, or why there is none. Without Git there is `None`.
    pub fn show_changes(&mut self, since: &Since, found: Result<Option<String>, String>) {
        if self.has_gone_on(since) {
            return;
        }
        match found {
            Ok(Some(unified)) => self.show_files(since, changes::read(&unified), 0),
            Ok(None) => self.no_changes(since, "This folder isn't in a Git repository"),
            Err(why) => self.no_changes(since, &why),
        }
    }

    /// Whoever asked on the page of the changes and has gone on meanwhile isn't interrupted.
    fn has_gone_on(&self, since: &Since) -> bool {
        self.changes_asked.as_ref().is_some_and(|asked| asked != since || !self.is_on_changes())
    }

    fn is_on_changes(&self) -> bool {
        matches!(&self.page, Some(Page { about: About::Changes(_), .. }))
    }

    /// Asks how the files were before a turn and after it. Its edits one after the other would show lines that
    /// the next one has changed again.
    pub(super) fn look_at_turn(&mut self, turn: Option<usize>) {
        let since = Since::Turn(turn);
        match self.transcript.turn(turn) {
            Found::At(span @ (from, until)) => {
                self.turn_asked = Some(TurnAsked { since, span, at: self.now, is_told: false });
                self.commands.push(Command::DiffTurn { from, until });
            }
            Found::Undone => {
                let which = turn.map_or("the last turn".to_owned(), |turn| format!("turn {turn}"));
                self.no_changes(&since, &format!("The changes of {which} were undone"));
            }
            Found::Nothing if turn.is_some() => {
                self.no_changes(&since, "There is no such turn in this session");
            }
            Found::Nothing => self.show_files(&since, Vec::new(), 0),
        }
    }

    /// `more` files changed than there is room for.
    fn show_files(&mut self, since: &Since, files: Vec<changes::Changed>, more: u64) {
        if files.is_empty() {
            let title = since.title();
            return self.no_changes(since, &format!("Nothing {}{}", title[..1].to_lowercase(), &title[1..]));
        }
        let (mut count, files) = transcript::changes(files);
        if more > 0 {
            count.push_str(&format!(", and {}", format::plural(more as usize, "more file", "more files")));
        }
        self.open_changes(since, &format!(": {count}"), files, "");
    }

    /// `count` stands behind the title, and `says` in place of files.
    fn open_changes(&mut self, since: &Since, count: &str, files: Vec<transcript::Tool>, says: &str) {
        let has_git = self.options.branch.is_some();
        let what = if has_git && *since == Since::Session { ", not committed yet" } else { "" };
        let title = format!("{}{what}{count}", since.title());
        let (since, says) = (since.clone(), says.to_owned());
        let changes = Changes { since, files, says, beside: Vec::new(), has_git };
        self.open_page(Page::new(&title, About::Changes(changes)));
    }

    /// On the page of the changes it stands there, and the keys lead on. Without a page it is one line.
    fn no_changes(&mut self, since: &Since, why: &str) {
        if self.changes_asked.is_none() {
            return self.say(why);
        }
        self.open_changes(since, "", Vec::new(), why);
    }

    /// The models have names now, so the rows of the calls that started an agent say them, in all conversations.
    fn name_models(&mut self) {
        let ids: HashSet<&String> = self.agents.in_order().iter().map(|agent| &agent.model).collect();
        let titles: HashMap<String, String> =
            ids.into_iter().map(|id| (id.clone(), self.model_title(id))).collect();
        if titles.is_empty() {
            return;
        }
        self.agents.transcripts().chain([&mut self.transcript, &mut self.parked.0]).for_each(|transcript| {
            transcript.name_models(&titles);
        });
    }

    /// The kinds of agents for the list behind `@`: those of the person with what they are for, then ours.
    pub fn set_kinds(&mut self, kinds: [Vec<(String, String)>; 2]) {
        self.kinds = kinds;
    }

    /// The kinds of agents there are: those of the person with what they are for, then ours.
    pub fn show_kinds(&mut self, own: &[(String, String)], ours: &[(String, String)]) {
        let mut page = String::new();
        let agents = self.key_for("agents").unwrap_or_else(|| "/tasks".into());
        match self.agents.count() {
            0 => {}
            1 => page.push_str(&format!("One has worked in this session. `{agents}` shows it.\n")),
            count => page.push_str(&format!("{count} have worked in this session. `{agents}` shows them.\n")),
        }
        for (title, kinds) in [("Yours", own), ("Built-in", ours)] {
            if kinds.is_empty() {
                continue;
            }
            page.push_str(&format!("\n**{title}**\n\n| | |\n|---|---|\n"));
            for (name, about) in kinds {
                let [name, about] = [name, about].map(|text| crate::pages::cell(text));
                page.push_str(&format!("| {name} | {about} |\n"));
            }
        }
        if own.is_empty() {
            page.push_str(
                "\nAdd a file to `.claude/agents` or `.blinkcode/agents` to define a custom agent\n",
            );
        }
        self.open_page(Page::in_columns("Agents", &page));
    }

    /// The hooks that count, and what they have told the model. Its instruction files are listed in `/context`.
    pub fn show_hooks(&mut self, rows: &[HookRow]) {
        let mut page = hooks::page(rows);
        let of_hooks = self.transcript.told().filter(|told| told.starts_with(hooks::FROM_A_HOOK));
        for (at, told) in of_hooks.enumerate() {
            if at == 0 {
                page.push_str("\n**Additional context sent to the model**\n");
            }
            page.push_str(&format!("\n{}\n", crate::pages::block(told)));
        }
        self.open_page(Page::in_columns("Hooks", &page));
    }

    /// Asks about what waits right now. `None` when nobody looked, and then it is what was known.
    pub fn ask_for_trust(&mut self, held: Option<HeldBack>) {
        self.held = held.unwrap_or_else(|| self.held.clone());
        if self.held.things.is_empty() {
            self.say("Nothing in this project is waiting for your trust");
        } else {
            self.open(What::Trust(trust::Question::new(self.held.clone())));
        }
    }

    /// A turn, or a command of the person's own.
    pub(crate) fn has_work(&self) -> bool {
        self.turn.is_some() || !self.own.is_empty()
    }

    /// The person chooses another session, or a new one. What runs now may be stopped for it.
    pub(crate) fn leaves_work(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.is_left = true;
        }
        for own in &mut self.own {
            own.is_left = true;
        }
    }

    /// Why nobody is taken away from here: something began after the choice.
    fn begun_since(&self) -> Option<&'static str> {
        if self.turn.as_ref().is_some_and(|turn| !turn.is_left) {
            return Some("Not now: it is working again");
        }
        self.own.iter().any(|own| !own.is_left).then_some("Not now: your command still runs")
    }

    /// Goes to another session, or to a new one. What works here is stopped first, as Esc does it, and this session
    /// stays in the list with all that it has until then.
    pub(crate) fn stop_and_go(&mut self, session: Option<String>) {
        if !self.has_work() {
            return self.go(session);
        }
        // What waits for its turn goes along in the prompt, and doesn't begin the next one here.
        self.take_back_queue();
        while self.own.iter().any(|own| !own.is_stopping) {
            self.stop_own();
        }
        if self.turn.as_ref().is_some_and(|turn| !turn.is_stopping) {
            self.stop();
        }
        (self.is_leaving, self.goes_to) = (true, Some(session));
    }

    /// Leaves this session for another one, or for a new one.
    pub(crate) fn go(&mut self, session: Option<String>) {
        self.is_leaving = true;
        self.commands.push(Command::Shutdown);
        self.effects.push(Effect::Switch(session));
    }

    /// What came of something about the session as a whole.
    pub fn session_replied(&mut self, reply: Result<SessionReply, String>) {
        self.is_leaving = false;
        match reply {
            Ok(SessionReply::Go(id)) => match self.begun_since() {
                Some(why) => self.say(why),
                None => self.stop_and_go(Some(id)),
            },
            Ok(SessionReply::Named(name)) => {
                self.set_name(&name);
                self.say(&format!("It is called “{name}” now"));
            }
            Ok(SessionReply::Said(words)) => self.say(&words),
            // Several fit, one on each line, which in Markdown takes two spaces.
            Err(why) if why.contains('\n') => {
                self.open_words("Which session?", &why.replace('\n', "  \n"));
            }
            Err(why) => self.say(&why),
        }
    }

    pub fn trusted(&mut self, result: Result<trust::Trusted, String>) {
        match result {
            Ok(trust::Trusted { said, left }) => {
                self.held = left;
                self.say(&said);
            }
            Err(why) => self.say(&format!("Still off: {why}")),
        }
    }

    /// Say something that goes away by itself.
    pub fn say(&mut self, text: &str) {
        let wish = self.wish();
        self.say_for(wish, text);
    }

    /// The same for what is never said again. It stays until a key is pressed.
    pub fn say_once(&mut self, text: &str) {
        self.say(text);
        self.stays_until_a_key();
    }

    /// What was said last is for who may not be at the keys.
    fn stays_until_a_key(&mut self) {
        if let Some((_, until)) = &mut self.said {
            *until = UNTIL_A_KEY;
        }
    }

    fn say_for(&mut self, wish: u64, text: &str) {
        let until = self.now + time_to_read(text);
        // Whatever asked for a second press isn't there any more, so that press does nothing.
        self.pressed_once = None;
        self.said = Some((text.to_owned(), if self.is_answering { UNTIL_A_KEY } else { until }));
        self.said_for = wish;
    }

    /// A hook refused a prompt of this agent, or of the main one.
    fn was_refused(&mut self, whose: Option<&str>, reason: Option<String>) {
        if let Some(reason) = reason {
            // While other work goes on, its clock comes back after a moment.
            self.say(&reason);
            self.refused.insert(whose.map(str::to_owned), reason);
        }
    }

    /// What is said in passing, or else why the last prompt of this conversation came back.
    fn passing(&self) -> Option<Line> {
        let why = || self.refused.get(&self.shown_agent).filter(|_| !self.is_at_work());
        self.said_now(false).or_else(|| Some(self.line_said(why()?)))
    }

    /// What is said in passing now, also on one row.
    fn said_now(&self, on_one_row: bool) -> Option<Line> {
        let (said, _) = self.said.as_ref().filter(|(_, until)| *until > self.now)?;
        Some(if on_one_row { self.line_said(&said.replace('\n', " ")) } else { self.line_said(said) })
    }

    /// Why a prompt came back are the words of a hook, so nothing in them is a sign of ours.
    fn line_said(&self, words: &str) -> Line {
        let clean = text::prose(words);
        let is_of_a_hook =
            self.refused.values().any(|why| why.replace('\n', " ") == words.replace('\n', " "));
        if is_of_a_hook { Line::new(&clean, WARN) } else { Line::with_code(&clean, SOFT) }
    }

    /// A number for something that is wanted now and answered later, for [`Self::say_unless_newer`].
    pub fn wish(&mut self) -> u64 {
        self.wishes += 1;
        self.wishes
    }

    /// Something has gone well, a while after somebody wanted it. What was wanted since then matters more, and not
    /// what was wanted before and is only said later.
    pub fn say_unless_newer(&mut self, text: &str, wish: u64) {
        if self.said_for <= wish || self.said.as_ref().is_none_or(|(_, until)| *until <= self.now) {
            self.say_for(wish, text);
        }
    }

    /// When the screen changes although nothing arrives. `None` lets the program sleep.
    pub fn wakes_at(&self) -> Option<u64> {
        let after = |at: u64| Some(at).filter(|at| *at > self.now);
        let mut times = vec![self.arms_at().and_then(after)];
        times.push(self.said.as_ref().and_then(|(_, until)| after(*until)).filter(|at| *at != UNTIL_A_KEY));
        if let Some(turn) = &self.turn {
            times.push(after(turn.heard + BEAT_MS));
            // Clocks tick with the turn, all at once.
            times.push(after(self.now + 1_000 - self.now.saturating_sub(turn.since) % 1_000));
        }
        if let Some(since) = self.waits.summarises_since() {
            times.push(after(self.now + 1_000 - self.now.saturating_sub(since) % 1_000));
        }
        if let Some((left, _)) = self.waits_for_money() {
            // The minutes that are left.
            times.push(after(self.now + (left % 60_000).max(1_000)));
        }
        if let Some(own) = self.own.last() {
            times.push(after(own.heard + BEAT_MS));
            times.push(after(self.now + 1_000 - self.now.saturating_sub(own.since) % 1_000));
        }
        times.push(self.steady.changes_at().and_then(after));
        times.push(self.answered_one.and_then(|at| after(at + BETWEEN_MS)));
        times.push(self.selecting_wakes_at());
        times.push(self.turn_asked.as_ref().and_then(|asked| after(asked.at + LOOKS_LONG_MS)));
        let count = self.agents.running() + self.background.count();
        if (self.agent_list.is_some() || self.shown_agent.is_some()) && count > 0 {
            times.push(after(self.now + 1_000 - self.now % 1_000));
        }
        if self.is_searching() {
            times.push(Some(self.now));
        }
        if self.page.as_ref().is_some_and(|page| page.moves) {
            times.push(after(self.now + 1_000 - self.now % 1_000));
        }
        // Only the start page ends the movement, and something may cover that page.
        if self.may_move
            && let Some(began) = self.began_to_move
            && self.now < began + wordmark::MOVES_MS
        {
            times.push(after(self.now + wordmark::FRAME_MS));
        }
        if !self.options.still && self.transcript.has_moment(self.now) {
            times.push(after(self.now + 16));
        }
        times.into_iter().flatten().min()
    }
}
