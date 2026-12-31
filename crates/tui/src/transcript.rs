//! The conversation of one agent: what happened, in order, and how each part is laid out.
//!
//! Everything a tool does is one row of a ledger: what it did, to what, and what came of it.
//! Verbs share a column, results share the right edge, so a long turn reads like a table.

use std::ops::Range;

use blinkcode_protocol::{
    Access, Message, OwnEnd, Part, Receipt, Role, ToolCall, ToolContent, ToolResult,
    event::{Todo, TodoStatus},
    message::{OWN_COMMAND, PROGRAM_MARKS},
    report::FileCount,
};
use serde_json::Value;

use crate::{
    changes::Changed,
    diff::Diff,
    format,
    markdown::Document,
    receipt, search,
    style::{ACCENT, BAD, GOOD, OWN, SOFT, Style, TEXT, WARN},
    terminal::keep_end,
    text::{self, Line, wrap},
    words::Words,
};

/// The width of the verb column, with the space after it.
pub const VERBS: usize = 9;
/// Rows of a change that are shown before it has to be opened.
const DIFF_PREVIEW: usize = 24;
/// Rows of a failed command that are shown without opening it.
const FAILURE_PREVIEW: usize = 6;
/// Rows of what a running command prints that are shown under it.
const LIVE_PREVIEW: usize = 3;
/// Of a command that the person ran.
const OWN_PREVIEW: usize = 16;
/// Bytes of a running command's output that are kept. Its result has the whole.
const MAX_LIVE: usize = 64 * 1024;
/// Bytes of output that all commands together may keep. After that the oldest keep only what
/// a glance needs; the session file has the rest.
const MAX_OUTPUT: usize = 48 * 1024 * 1024;
const GLANCE: usize = 1024;
/// Changed lines up to which a view of changes shows all of them at once.
const MOST_OPEN: usize = 80;
/// Rows of an opened block. Longer output has its own view.
const MAX_OPEN: usize = 400;

/// How much of the conversation is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// Each call is a row. Changes and what failed are open.
    #[default]
    Normal,
    /// The whole output of every call, and what the model thought.
    Verbose,
    /// The prompts and what came of them. Calls are counted.
    Focus,
}

impl View {
    pub const ALL: [(&'static str, Self); 3] =
        [("normal", Self::Normal), ("verbose", Self::Verbose), ("focus", Self::Focus)];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, view)| *view)
    }

    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Verbose,
            Self::Verbose => Self::Focus,
            Self::Focus => Self::Normal,
        }
    }
}

#[derive(Debug, Default)]
pub struct Transcript {
    items: Vec<Item>,
    view: View,
    /// The first item of the model call that is running, which `MessageAdded` settles.
    live_from: usize,
    /// The project folder, which paths are shown without.
    folder: String,
    /// The event that is being added.
    seq: u64,
    /// Bytes of output that are kept, and the item from which on none has been cut yet.
    output: (usize, usize),
    /// Where the view begins, or `None` to follow the newest text.
    anchor: Option<Anchor>,
    /// Width and height of the last view.
    size: (usize, usize),
    /// The items before this one are in the terminal's scrollback, where nothing changes.
    printed: usize,
    undone: Option<Undone>,
    /// What the model was told before the first prompt, which it will stand with.
    told_before: Vec<String>,
}

/// What the last step back took away, for the step that returns to it.
#[derive(Debug)]
struct Undone {
    /// The number of that step.
    event: u64,
    /// The items stood from here on.
    from: usize,
    items: Vec<Item>,
}

/// A row of the conversation: an item, and a row in it, blank rows before it included. It
/// stays right when items above change their height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Anchor {
    item: usize,
    row: usize,
}

#[derive(Debug)]
struct Item {
    /// The event it came from, so that a rewind knows what to take away.
    seq: u64,
    body: Body,
    /// Rows, and the width they were made for.
    rows: Option<(usize, Vec<Line>)>,
    /// The view leaves it out.
    is_hidden: bool,
    /// The person asked for it, so no view leaves it out.
    is_asked_for: bool,
    /// What the view left out below this prompt.
    calls: Option<Calls>,
    /// The person wants to see what is below this prompt all the same.
    is_unfolded: bool,
}

/// The calls of a turn, for a view that only counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Calls {
    all: usize,
    failed: usize,
    is_running: bool,
}

#[derive(Debug)]
enum Body {
    Prompt {
        text: String,
        /// Where it came from elsewhere, in bytes.
        brought: Vec<Range<usize>>,
        images: usize,
        /// What the program told the model with it and after it. Shown when the person opens it.
        told: Vec<String>,
        open: bool,
    },
    Answer(Document),
    Thinking {
        text: String,
        since: u64,
        took: Option<u64>,
        /// The person's choice.
        open: Option<bool>,
    },
    Tool(Box<Tool>),
    Note {
        text: String,
        style: Style,
    },
    Receipt {
        receipt: Box<Receipt>,
        ms: u64,
        since: u64,
        open: Option<bool>,
    },
    Counted {
        count: u64,
        since: u64,
    },
    Todos(Vec<Todo>),
}

#[derive(Debug)]
struct Tool {
    call_id: String,
    verb: String,
    object: String,
    state: State,
    result: Line,
    detail: Detail,
    /// Why it wasn't allowed to run.
    refused: Option<String>,
    /// The person's choice; without one, changes and failures are open.
    open: Option<bool>,
    /// The person ran it, so its output is what they want to see.
    is_own: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The model has asked for it, and it hasn't started.
    Waiting,
    Running {
        since: u64,
    },
    Done,
    Failed,
}

#[derive(Debug)]
enum Detail {
    None,
    /// The end of what was printed, and how many lines there were in all.
    Output {
        text: String,
        lines: usize,
    },
    Diff(Diff),
}

/// What is going on right now, for the line above the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    /// Waiting for the model's first word, or reading its thoughts.
    Thinking,
    Writing,
    /// At least one tool runs.
    Working,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

/// A row to draw, and what it says that depends on the time of drawing.
pub struct Row<'a> {
    pub line: &'a Line,
    /// Drawn at the right edge: how long it has been running.
    pub since: Option<u64>,
    /// The first row of something the person wrote.
    pub is_prompt: bool,
    /// The item it belongs to, which row of it this is, blank ones before it included.
    pub item: usize,
    pub row: usize,
    /// Where `u undo` stands, while that is what the key does.
    pub undo: Option<std::ops::Range<usize>>,
    pub moment: Option<Moment>,
}

/// A place in the conversation: an item, a row of it as in [`Row`], and a cell of that row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point {
    pub item: usize,
    pub row: usize,
    pub col: usize,
}

/// Something small that happens once, and only when it says something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// Everything of the turn was proved: a light runs along the line of the receipt.
    Proved { since: u64 },
    /// Files came back: their number counts up.
    Counted { count: u64, since: u64 },
}

/// How long a moment takes.
pub const MOMENT_MS: u64 = 600;

/// `41,208 files are back`
pub fn counted(count: u64) -> Line {
    let mut line = Line::new(&format::thousands(count), TEXT.bold());
    line.push(if count == 1 { " file is back" } else { " files are back" }, TEXT);
    line.push("   /redo returns to where you were", SOFT);
    line
}

impl Transcript {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Nothing was said yet. What the program has to say about the start doesn't count.
    pub fn has_not_begun(&self) -> bool {
        self.items.iter().all(|item| matches!(item.body, Body::Note { .. }))
    }

    fn push(&mut self, body: Body) {
        self.items.push(Item::new(self.seq, body));
    }

    /// Something that is complete. An answer that is still being written stays the last thing,
    /// because its message will take the place of all its pieces.
    fn add(&mut self, body: Body) {
        // What is printed can't get anything put before it any more.
        let at = self.live_from.clamp(self.printed.min(self.items.len()), self.items.len());
        self.items.insert(at, Item::new(self.seq, body));
        self.live_from = at + 1;
        if let Some(anchor) = self.anchor.as_mut().filter(|anchor| anchor.item >= at) {
            anchor.item += 1;
        }
    }

    /// The same for what the person asked for.
    fn add_asked_for(&mut self, body: Body) {
        self.add(body);
        self.items[self.live_from - 1].is_asked_for = true;
    }

    /// Show more or less of everything.
    pub fn set_view(&mut self, view: View) {
        if self.view == view {
            return;
        }
        self.view = view;
        for item in &mut self.items {
            (item.rows, item.is_hidden, item.calls) = (None, false, None);
        }
        if let Some(anchor) = &mut self.anchor {
            anchor.row = 0;
        }
        self.fold();
    }

    /// Find what a view of prompts and results leaves out. A turn keeps its prompt, which counts the calls,
    /// its last answer and its receipt.
    fn fold(&mut self) {
        if self.view != View::Focus {
            return;
        }
        let mut end = self.items.len();
        while end > 0 {
            let start = self.items[..end].iter().rposition(|item| item.body.is_prompt()).unwrap_or(0);
            fold_turn(&mut self.items[start..end]);
            end = start;
        }
    }

    /// The nearest item above that is shown.
    fn before(&self, index: usize) -> Option<usize> {
        self.items[..index].iter().rposition(|item| !item.is_hidden)
    }

    /// Nothing more will be written to what is live.
    pub fn end_live(&mut self, now: u64) {
        self.end_thinking(now);
        self.live_from = self.items.len();
    }

    pub fn note(&mut self, text: &str, style: Style) {
        self.add(Body::Note { text: text.to_owned(), style });
    }

    pub fn receipt(&mut self, receipt: Receipt, ms: u64, now: u64) {
        self.add(Body::Receipt { receipt: Box::new(receipt), ms, since: now, open: None });
    }

    /// A model call begins: what comes now is live until its message arrives.
    fn live(&mut self) -> &mut [Item] {
        &mut self.items[self.live_from..]
    }

    pub fn text_delta(&mut self, text: &str, now: u64) {
        self.end_thinking(now);
        if let Some(Item { body: Body::Answer(document), rows, .. }) = self.live().last_mut() {
            document.push(text);
            *rows = None;
            return;
        }
        let mut document = Document::default();
        document.push(text);
        self.push(Body::Answer(document));
    }

    pub fn set_folder(&mut self, folder: &str) {
        folder.clone_into(&mut self.folder);
    }

    fn new_tool(&self, call: &ToolCall, title: &str) -> Tool {
        let mut tool = Tool::new(call, title);
        let inside = tool.object.strip_prefix(self.folder.as_str()).filter(|_| !self.folder.is_empty());
        if let Some(path) =
            inside.and_then(|rest| rest.strip_prefix(['/', '\\'])).filter(|path| !path.is_empty())
        {
            tool.object = path.to_owned();
        }
        tool
    }

    /// What comes next belongs to this event.
    pub fn at_event(&mut self, seq: u64) {
        self.seq = seq;
    }

    /// The plan, as it is now. Within one turn it stays one list that changes.
    pub fn todos(&mut self, todos: &[Todo]) {
        let turn = self.items.iter().rposition(|item| item.body.is_prompt()).unwrap_or(0);
        let known = self.items[turn..].iter_mut().find(|item| matches!(item.body, Body::Todos(_)));
        match known {
            Some(item) => (item.body, item.rows) = (Body::Todos(todos.to_vec()), None),
            None if todos.is_empty() => {}
            None => self.add(Body::Todos(todos.to_vec())),
        }
    }

    /// The steps of the work as they stand now, from the newest turn that has any.
    pub fn steps(&self) -> &[Todo] {
        let steps = self.items.iter().rev().find_map(|item| match &item.body {
            Body::Todos(todos) => Some(&todos[..]),
            _ => None,
        });
        steps.unwrap_or_default()
    }

    /// Go back to just before an event. Gives the words of the prompt that was taken back.
    pub fn rewind(&mut self, event: u64, to_event: u64) -> Option<Words> {
        let place = |item: &Item| item.seq >= to_event;
        let (from, back) = match self.undone.take().filter(|undone| undone.event == to_event) {
            Some(undone) => (undone.from.min(self.items.len()), undone.items),
            None => (self.items.iter().position(place).unwrap_or(self.items.len()), Vec::new()),
        };
        let mut items = self.items.split_off(from);
        // What a step said about itself is no part of what it returns to.
        items.retain(|item| !matches!(item.body, Body::Counted { .. }));
        let is_redo = !back.is_empty();
        let prompt = items.iter().find_map(|item| match &item.body {
            Body::Prompt { text, brought, .. } if !is_redo => {
                Some(Words::with(text.clone(), brought.clone()))
            }
            _ => None,
        });
        self.items.extend(back);
        (self.live_from, self.anchor) = (self.items.len(), None);
        self.printed = self.printed.min(from);
        self.output.1 = self.output.1.min(from);
        self.undone = Some(Undone { event, from, items });
        prompt
    }

    /// Files came back. Many of them are counted up in front of the person's eyes.
    pub fn files_are_back(&mut self, count: u64, now: u64) {
        self.add(Body::Counted { count, since: now });
    }

    /// The answer that was streaming broke off, and will be written again from the start.
    pub fn void_live(&mut self) {
        self.items.truncate(self.live_from);
    }

    /// A call that a rule refused, or that needed a person when nobody was there.
    pub fn refused(&mut self, call: &ToolCall, reason: &str) {
        if self.open_tool(&call.id).is_none() {
            self.push(Body::Tool(Box::new(self.new_tool(call, ""))));
        }
        // Its `ToolFinished` still comes, and says no more than this.
        if let Some(Item { body: Body::Tool(tool), rows, .. }) = self.tool(&call.id) {
            tool.refused = Some(reason.to_owned());
            *rows = None;
        }
        self.live_from = self.items.len();
    }

    pub fn reasoning_delta(&mut self, text: &str, now: u64) {
        if let Some(Item { body: Body::Thinking { text: thought, .. }, rows, .. }) = self.live().last_mut() {
            thought.push_str(text);
            *rows = None;
            return;
        }
        self.push(Body::Thinking { text: text.to_owned(), since: now, took: None, open: None });
    }

    fn end_thinking(&mut self, now: u64) {
        for item in self.live() {
            if let Body::Thinking { since, took: took @ None, .. } = &mut item.body {
                *took = Some(now.saturating_sub(*since));
                item.rows = None;
            }
        }
    }

    pub fn tool_delta(&mut self, call_id: &str, name: &str, now: u64) {
        self.end_thinking(now);
        // Many models count their calls from the start in every answer, so an old one doesn't count.
        let is_it = |item: &Item| matches!(&item.body, Body::Tool(tool) if tool.call_id == call_id);
        if !self.live().iter().any(is_it) {
            let call = ToolCall { id: call_id.to_owned(), name: name.to_owned(), arguments: String::new() };
            self.push(Body::Tool(Box::new(self.new_tool(&call, ""))));
        }
    }

    fn tool(&mut self, call_id: &str) -> Option<&mut Item> {
        self.items
            .iter_mut()
            .rev()
            .find(|item| matches!(&item.body, Body::Tool(tool) if tool.call_id == call_id))
    }

    /// The program told the model something between two prompts, so it stands with the first.
    fn tell(&mut self, more: Vec<String>) {
        let last = self.items.iter_mut().rev().find_map(|item| match &mut item.body {
            Body::Prompt { told, .. } => Some((told, &mut item.rows)),
            _ => None,
        });
        match last {
            Some((told, rows)) => {
                told.extend(more);
                *rows = None;
            }
            None => self.told_before.extend(more),
        }
    }

    /// All that the program told the model by itself. It is never kept from a person who asks.
    pub fn told(&self) -> impl Iterator<Item = &str> {
        let with_prompts = self.items.iter().filter_map(|item| match &item.body {
            Body::Prompt { told, .. } => Some(told),
            _ => None,
        });
        with_prompts.flatten().chain(&self.told_before).map(String::as_str)
    }

    /// The same for one that isn't over: its id may have been used before.
    fn open_tool(&mut self, call_id: &str) -> Option<&mut Item> {
        let is_open = |state| matches!(state, State::Waiting | State::Running { .. });
        self.tool(call_id).filter(|item| matches!(&item.body, Body::Tool(tool) if is_open(tool.state)))
    }

    /// A finished message replaces the live pieces it was made of.
    pub fn message(&mut self, message: &Message, now: u64) {
        match message.role {
            Role::User => {
                let parts = own_parts(&message.parts);
                let images = parts.iter().filter(|part| matches!(part, Part::Image { .. })).count();
                let told = told(&message.parts);
                if parts.is_empty() {
                    self.tell(told);
                } else {
                    let words = Words::of(&parts);
                    let brought = words.ranges().to_vec();
                    let told = std::mem::take(&mut self.told_before).into_iter().chain(told).collect();
                    self.add(Body::Prompt { text: words.into_text(), brought, images, told, open: false });
                }
                return;
            }
            Role::Assistant => {
                self.settle(message, now);
                if message.plain_text().trim().is_empty() && message.tool_calls().next().is_none() {
                    self.push(Body::Note { text: "The model answered with nothing".to_owned(), style: SOFT });
                }
            }
            Role::System | Role::Tool => return,
        }
        self.live_from = self.items.len();
    }

    fn settle(&mut self, message: &Message, now: u64) {
        self.end_thinking(now);
        let seq = self.seq;
        let mut live = self.items.split_off(self.live_from);
        let mut take = |matches: &dyn Fn(&Body) -> bool| {
            let at = live.iter().position(|item| matches(&item.body))?;
            Some(live.remove(at))
        };
        let mut settled = Vec::new();
        for part in &message.parts {
            match part {
                Part::Text { text } if !text.trim().is_empty() => {
                    let item = take(&|body| matches!(body, Body::Answer(_)));
                    settled.push(match item {
                        Some(Item { body: Body::Answer(mut document), rows, .. })
                            if document.source() == text =>
                        {
                            document.finish();
                            Item { rows, ..Item::new(seq, Body::Answer(document)) }
                        }
                        _ => Item::new(seq, Body::Answer(Document::new(text))),
                    });
                }
                Part::Reasoning { text, .. } if !text.trim().is_empty() => {
                    let item = take(&|body| matches!(body, Body::Thinking { .. }));
                    settled.push(item.unwrap_or_else(|| {
                        let (text, took) = (text.clone(), Some(0));
                        Item::new(seq, Body::Thinking { text, since: now, took, open: None })
                    }));
                }
                Part::ToolCall(call) => {
                    let item = take(&|body| matches!(body, Body::Tool(tool) if tool.call_id == call.id));
                    let mut tool = self.new_tool(call, "");
                    if let Some(Item { body: Body::Tool(live), .. }) = item {
                        tool.state = live.state;
                    }
                    settled.push(Item::new(seq, Body::Tool(Box::new(tool))));
                }
                _ => {}
            }
        }
        self.items.append(&mut settled);
    }

    pub fn tool_started(&mut self, call: &ToolCall, access: &Access, title: &str, now: u64) {
        let mut tool = self.new_tool(call, title);
        if let Access::Execute { command, .. } = access {
            tool.object = one_line(command);
        }
        tool.state = State::Running { since: now };
        let body = Body::Tool(Box::new(tool));
        match self.open_tool(&call.id) {
            Some(item) => (item.body, item.rows) = (body, None),
            None => self.push(body),
        }
        self.live_from = self.items.len();
    }

    pub fn tool_output(&mut self, call_id: &str, output: &str) {
        if let Some(item) = self.tool(call_id)
            && let Body::Tool(tool) = &mut item.body
        {
            match &mut tool.detail {
                Detail::Output { text, lines } => {
                    *lines += output.matches('\n').count();
                    text.push_str(output);
                    keep_end(text, MAX_LIVE);
                }
                detail => *detail = Detail::output(output),
            }
            item.rows = None;
        }
    }

    /// The person runs something. It stands before an answer that is being written.
    pub fn own_started(&mut self, id: &str, command: &str, now: u64) {
        self.add_asked_for(Body::Tool(Box::new(Tool {
            call_id: id.to_owned(),
            verb: "!".to_owned(),
            object: one_line(command),
            state: State::Running { since: now },
            result: Line::default(),
            detail: Detail::None,
            refused: None,
            open: None,
            is_own: true,
        })));
    }

    pub fn own_finished(&mut self, id: &str, how: OwnEnd, code: Option<i32>, output: &str, ms: u64) {
        let Some(Item { body: Body::Tool(tool), rows, .. }) = self.tool(id) else { return };
        let before = tool.detail.size();
        tool.state = State::Done;
        tool.result = match (how, code) {
            (OwnEnd::InBackground, _) => Line::new("in the background", SOFT),
            (OwnEnd::Stopped, _) => Line::new(&format!("stopped after {}", format::took(ms)), WARN),
            (OwnEnd::Ended, Some(0)) => Line::new(&format::took(ms), SOFT),
            (OwnEnd::Ended, Some(code)) => {
                let mut line = Line::new(&format!("exit {code}"), BAD);
                line.push(&format!("  {}", format::took(ms)), SOFT);
                line
            }
            (OwnEnd::Ended, None) => Line::new("could not start", BAD),
        };
        // What the row says already isn't said again below it.
        let is_said = |line: &&str| !(line.starts_with("[exit code ") || *line == "(no output)");
        let output = output.lines().filter(is_said).collect::<Vec<_>>().join("\n");
        tool.detail = if output.trim().is_empty() { Detail::None } else { Detail::output(&output) };
        let after = tool.detail.size();
        *rows = None;
        self.output.0 = (self.output.0 + after).saturating_sub(before);
        self.forget_old_output();
    }

    /// A command or an agent that the turn waits for, and that can go on without it. With `false` when
    /// it is on the screen and hasn't started.
    pub fn can_go_on(&self) -> Option<(String, bool)> {
        let find = |wanted: fn(&Tool) -> bool| {
            self.items.iter().rev().take(256).find_map(|item| match &item.body {
                Body::Tool(tool) if wanted(tool) && matches!(&*tool.verb, "Run" | "Agent") => {
                    Some(tool.call_id.clone())
                }
                _ => None,
            })
        };
        let running = find(Tool::is_running).map(|id| (id, true));
        running.or_else(|| find(|tool| tool.state == State::Waiting).map(|id| (id, false)))
    }

    pub fn tool_finished(&mut self, call_id: &str, result: &ToolResult, ms: u64, display: Option<&Value>) {
        if let Some(item) = self.tool(call_id)
            && let Body::Tool(tool) = &mut item.body
        {
            let before = tool.detail.size();
            tool.finish(result, ms, display);
            let after = tool.detail.size();
            item.rows = None;
            self.output.0 = (self.output.0 + after).saturating_sub(before);
        }
        self.forget_old_output();
    }

    fn forget_old_output(&mut self) {
        while self.output.0 > MAX_OUTPUT
            && let Some(item) = self.items.get_mut(self.output.1)
        {
            self.output.1 += 1;
            if let Body::Tool(tool) = &mut item.body
                && let Detail::Output { text, .. } = &mut tool.detail
                && text.len() > GLANCE
            {
                self.output.0 -= text.len() - end_of(text, GLANCE).len();
                *text = end_of(text, GLANCE).to_owned();
            }
        }
    }

    pub fn doing(&self) -> Doing {
        let runs = |item: &Item| matches!(&item.body, Body::Tool(tool) if tool.is_running() && !tool.is_own);
        if self.items.iter().rev().take(256).any(runs) {
            return Doing::Working;
        }
        match self.items[self.live_from..].last().map(|item| &item.body) {
            Some(Body::Answer(_) | Body::Tool(_)) => Doing::Writing,
            _ => Doing::Thinking,
        }
    }

    /// The rows to show, oldest first: the newest ones, or those at the place somebody
    /// scrolled to. Only what is in view is laid out.
    pub fn view(&mut self, width: usize, height: usize) -> Vec<Row<'_>> {
        self.size = (width, height);
        self.fold();
        let from = match self.anchor {
            Some(anchor) if anchor.item < self.items.len() => anchor,
            _ => self.newest(height),
        };
        let (mut item, mut skip) = (from.item, from.row);
        let mut height_so_far = 0;
        while item < self.items.len() && height_so_far < height {
            height_so_far += self.height(item).saturating_sub(skip);
            (item, skip) = (item + 1, 0);
        }
        // The end is in view: from here on the newest text is followed again.
        if item == self.items.len() && height_so_far <= height {
            self.anchor = None;
        }
        let first = if self.anchor.is_none() { self.newest(height) } else { from };
        self.collect(first, item, height)
    }

    /// Where a view of the newest rows begins: not in what the scrollback has already.
    fn newest(&mut self, height: usize) -> Anchor {
        let from = self.back_from_end(height);
        if from.item < self.printed { Anchor { item: self.printed, row: 0 } } else { from }
    }

    /// The rows of what will not change any more and isn't in the scrollback yet. With `is_over`
    /// that is everything.
    pub fn take_settled(&mut self, width: usize, works: bool, is_over: bool) -> Vec<Row<'_>> {
        let is_done = |index: usize, item: &Item| {
            index < self.live_from
                && match &item.body {
                    Body::Tool(tool) => matches!(tool.state, State::Done | State::Failed),
                    Body::Todos(_) => !works,
                    _ => true,
                }
        };
        let from = self.printed.min(self.items.len());
        let waits = self.items.iter().enumerate().skip(from).find(|(index, item)| !is_done(*index, item));
        let end = waits.map_or(self.items.len(), |(index, _)| index);
        // What is shown of a turn is known when it ends.
        let turn = self.items.iter().rposition(|item| item.body.is_prompt());
        let end =
            turn.filter(|_| works && self.view == View::Focus).map_or(end, |turn| end.min(turn.max(from)));
        let end = if is_over { self.items.len() } else { end };
        self.printed = end;
        self.size.0 = width;
        self.fold();
        let height = (from..end).map(|item| self.height(item)).sum();
        self.collect(Anchor { item: from, row: 0 }, end, height)
    }

    /// The rows from `first` up to the item `end`. They have been laid out.
    fn collect(&self, first: Anchor, end: usize, height: usize) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        static BLANK: Line =
            Line { text: String::new(), runs: Vec::new(), skip: 0, wrapped: None, fill: TEXT };
        for index in first.item..end {
            let skip = if index == first.item { first.row } else { 0 };
            let gap = self.gap_before(index);
            for row in skip..gap {
                rows.push(Row {
                    row,
                    line: &BLANK,
                    since: None,
                    is_prompt: false,
                    item: index,
                    undo: None,
                    moment: None,
                });
            }
            let item = &self.items[index];
            let since = item.running_since();
            let undo = |line: &Line| {
                let at = text::width(&line.text[..line.text.find(receipt::UNDO)?]);
                Some(at..at + receipt::UNDO.len())
            };
            let offers_undo = index + 1 == self.items.len() && self.offers_undo();
            for (at, line) in item.rows().enumerate().skip(skip.saturating_sub(gap)) {
                rows.push(Row {
                    row: gap + at,
                    line,
                    since: since.filter(|_| at == 0),
                    is_prompt: at == 0 && item.body.is_prompt(),
                    item: index,
                    undo: if offers_undo { undo(line) } else { None },
                    moment: item.moment().filter(|_| at == 0),
                });
            }
        }
        rows.truncate(height);
        rows
    }

    /// Rows of an item, with the blank ones before it.
    fn height(&mut self, index: usize) -> usize {
        if self.items[index].is_hidden {
            return 0;
        }
        let (width, all) = (self.size.0, self.view == View::Verbose);
        if let Some(before) = self.before(index) {
            // Whether there is a gap depends on how the item before was laid out.
            self.items[before].layout(width, all);
        }
        self.items[index].layout(width, all) + self.gap_before(index)
    }

    /// The place `rows` above the end.
    fn back_from_end(&mut self, rows: usize) -> Anchor {
        self.back(Anchor { item: self.items.len(), row: 0 }, rows)
    }

    fn back(&mut self, mut from: Anchor, mut rows: usize) -> Anchor {
        while rows > from.row {
            rows -= from.row;
            let Some(before) = from.item.checked_sub(1) else { return Anchor::default() };
            from = Anchor { item: before, row: self.height(before) };
        }
        Anchor { row: from.row - rows, ..from }
    }

    /// Move the view. At the end it follows the newest text again.
    pub fn scroll(&mut self, by: isize) {
        let height = self.size.1;
        let from = match self.anchor {
            Some(anchor) => anchor,
            None => self.back_from_end(height),
        };
        if by < 0 {
            let to = self.back(from, by.unsigned_abs());
            // A conversation that fits has nowhere to go.
            self.anchor = (to != from).then_some(to).or(self.anchor);
            return;
        }
        if self.anchor.is_none() {
            return;
        }
        let mut to = from;
        to.row += by.unsigned_abs();
        while to.item < self.items.len() && to.row >= self.height(to.item) {
            to = Anchor { item: to.item + 1, row: to.row - self.height(to.item) };
        }
        let last = self.back_from_end(height);
        self.anchor = ((to.item, to.row) < (last.item, last.row)).then_some(to);
    }

    /// A moment that began at `now` or shortly before is still going on.
    pub fn has_moment(&self, now: u64) -> bool {
        self.items.iter().rev().take(4).filter_map(Item::moment).any(|moment| {
            let (Moment::Proved { since } | Moment::Counted { since, .. }) = moment;
            now.saturating_sub(since) < MOMENT_MS
        })
    }

    pub fn is_scrolled(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn go_to_start(&mut self) {
        self.anchor = Some(Anchor::default());
    }

    pub fn go_to_end(&mut self) {
        self.anchor = None;
    }

    /// What was done last, in one line.
    pub fn last_line(&self) -> Option<String> {
        self.items.iter().rev().take(8).find_map(|item| match &item.body {
            Body::Tool(tool) => Some(format!("{} {}", tool.verb, tool.object)),
            Body::Answer(document) => document.source().trim().lines().next_back().map(str::to_owned),
            _ => None,
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The next item in this direction, or the last one there is when nothing is marked.
    pub fn step(&self, from: Option<usize>, to: Direction) -> Option<usize> {
        let shown = |index: &usize| self.items.get(*index).is_some_and(|item| !item.is_hidden);
        let all = 0..self.items.len();
        let next = match (from, to) {
            (None, Direction::Up) => all.rev().find(shown),
            (None, Direction::Down) => all.into_iter().find(shown),
            (Some(from), Direction::Up) => (0..from.min(all.end)).rev().find(shown),
            (Some(from), Direction::Down) => (from + 1..all.end).find(shown),
        };
        next.or(from.filter(shown))
    }

    pub fn prompt(&self, from: usize, to: Direction) -> Option<usize> {
        let is_prompt = |index: &usize| self.items[*index].body.is_prompt();
        match to {
            Direction::Up => (0..from.min(self.items.len())).rev().find(is_prompt),
            Direction::Down => (from + 1..self.items.len()).find(is_prompt),
        }
    }

    /// The last thing is the receipt of a turn that changed files.
    pub fn offers_undo(&self) -> bool {
        let last = self.items.last().map(|item| &item.body);
        matches!(last, Some(Body::Receipt { receipt, .. }) if receipt.files != FileCount::default())
    }

    /// The prompts of the session, each with its number, the newest first.
    /// The same, with what changed after each of them until the next.
    pub fn turns(&self) -> impl Iterator<Item = (u64, &str, FileCount)> {
        let mut files = FileCount::default();
        self.items.iter().rev().filter_map(move |item| match &item.body {
            Body::Receipt { receipt, .. } => {
                files = receipt.files;
                None
            }
            Body::Prompt { text, .. } => Some((item.seq, text.as_str(), std::mem::take(&mut files))),
            _ => None,
        })
    }

    pub fn prompts(&self) -> impl Iterator<Item = (u64, &str)> {
        self.items.iter().rev().filter_map(|item| match &item.body {
            Body::Prompt { text, .. } => Some((item.seq, text.as_str())),
            _ => None,
        })
    }

    /// The edits of one turn, or of the last one that had any. `None` when there is no such turn.
    pub fn changes_of_turn(&self, turn: Option<usize>) -> Option<Vec<Changed>> {
        let mut turns: Vec<Vec<Changed>> = Vec::new();
        for item in &self.items {
            match (&item.body, turns.last_mut()) {
                (Body::Prompt { .. }, _) => turns.push(Vec::new()),
                (Body::Tool(tool), Some(turn)) if !tool.call_id.is_empty() => {
                    if let Detail::Diff(diff) = &tool.detail {
                        let verb = if diff.removed == 0 && tool.verb == "Write" { "New" } else { "Edit" };
                        turn.push(Changed { verb, diff: diff.clone(), is_binary: false });
                    }
                }
                _ => {}
            }
        }
        match turn {
            Some(turn) => turns.into_iter().nth(turn - 1),
            None => Some(turns.into_iter().rfind(|turn| !turn.is_empty()).unwrap_or_default()),
        }
    }

    /// A view of what changed. Gives the item that is its first file.
    pub fn changes(&mut self, title: &str, files: Vec<Changed>) -> usize {
        let sum = |count: fn(&Diff) -> usize| files.iter().map(|file| count(&file.diff)).sum::<usize>();
        let (added, removed) = (sum(|diff| diff.added), sum(|diff| diff.removed));
        let count = format::plural(files.len(), "file", "files");
        self.note(&format!("{title}: {count}, +{added} −{removed}"), TEXT.bold());
        let first = self.live_from;
        // A few lines are read at once. Many are a list to choose from.
        let is_open = added + removed <= MOST_OPEN;
        for Changed { verb, diff, is_binary } in files {
            let result = if is_binary { Line::new("not text", SOFT) } else { diff.summary() };
            let detail = if diff.hunks.is_empty() { Detail::None } else { Detail::Diff(diff.clone()) };
            self.add_asked_for(Body::Tool(Box::new(Tool {
                call_id: String::new(),
                verb: verb.to_owned(),
                object: diff.path,
                state: State::Done,
                result,
                detail,
                refused: None,
                open: Some(is_open),
                is_own: false,
            })));
        }
        first
    }

    /// Put the item at the top of the view, with what stands right above it.
    pub fn show_top(&mut self, item: usize) {
        self.go_to_end();
        let (width, height) = self.size;
        let below: usize = if width == 0 {
            0
        } else {
            (item.saturating_sub(1)..self.items.len()).map(|item| self.height(item)).sum()
        };
        if below > height {
            self.anchor = Some(Anchor { item: item.saturating_sub(1), row: 0 });
        }
    }

    /// Move the view as little as possible so that the item can be seen.
    pub fn show(&mut self, item: usize) {
        self.show_row(item, 0);
    }

    fn show_row(&mut self, item: usize, row: usize) {
        let (_, height) = self.size;
        if item >= self.items.len() || height == 0 {
            return;
        }
        let whole = self.height(item);
        let gap = self.gap_before(item);
        let from = self.anchor.unwrap_or_else(|| self.back_from_end(height));
        let start = Anchor { item, row: (gap + row).min(whole.saturating_sub(1)) };
        let is_above = (start.item, start.row) < (from.item, from.row);
        if is_above {
            self.anchor = Some(self.back(start, 1));
            return;
        }
        // The end of the item, or as much of it as fits under its first row.
        let end = Anchor { item, row: whole.min(start.row + height.saturating_sub(2)) };
        let lowest = self.back(end, height.saturating_sub(1));
        if (lowest.item, lowest.row) > (from.item, from.row) {
            self.anchor = Some(lowest);
        } else {
            self.anchor = Some(from);
        }
    }

    /// Would a click on this row open or close something?
    pub fn opens(&self, point: Point) -> bool {
        // The calls stand in the last row under the prompt.
        if let Some(Item { calls: Some(_), rows: Some((_, rows)), .. }) = self.items.get(point.item) {
            return point.row + 1 == self.gap_before(point.item) + rows.len();
        }
        let body = self.items.get(point.item).map(|item| &item.body);
        let has_more = match body {
            Some(Body::Tool(tool)) => !matches!(tool.detail, Detail::None),
            Some(Body::Thinking { .. }) => true,
            // It has no row that stands for all of it.
            Some(Body::Receipt { receipt, .. }) => return receipt::hides(receipt),
            _ => false,
        };
        has_more && self.is_first_row(point)
    }

    /// The address of a link there.
    pub fn link_at(&self, point: Point) -> Option<String> {
        let line = self.row(point)?;
        let at = text::byte_at(&line.text, point.col);
        let run = line.runs.iter().find(|run| at < run.end)?;
        run.link.as_ref().map(ToString::to_string)
    }

    /// Open or close an item. False when it has nothing more to show.
    pub fn toggle(&mut self, item: usize) -> bool {
        let all = self.view == View::Verbose;
        let Some(Item { body, rows, calls, is_unfolded, .. }) = self.items.get_mut(item) else {
            return false;
        };
        match body {
            Body::Prompt { open, .. } if calls.is_some() => {
                *is_unfolded = !*is_unfolded;
                // All that the turn hides, so also what the model was told with it.
                (*open, *rows) = (*is_unfolded, None);
                self.fold();
                return true;
            }
            Body::Tool(tool) if !matches!(tool.detail, Detail::None) => {
                tool.open = Some(match tool.detail {
                    _ if all => !tool.is_open(all),
                    // A change that is shown in part opens all the way first.
                    Detail::Diff(ref diff) if tool.open.is_none() => diff.len() > DIFF_PREVIEW,
                    Detail::Output { lines, .. } if tool.open.is_none() && tool.is_own => lines > OWN_PREVIEW,
                    _ => !tool.is_open(all),
                });
            }
            Body::Prompt { told, open, .. } if !told.is_empty() => *open = !*open,
            Body::Thinking { open, .. } => *open = Some(!open.unwrap_or(all)),
            Body::Receipt { receipt, open, .. } if receipt::hides(receipt) => {
                *open = Some(!open.unwrap_or(all));
            }
            _ => return false,
        }
        *rows = None;
        true
    }

    /// Show the row of an item that holds a word, opening the item when it hides there.
    pub fn show_word(&mut self, item: usize, wanted: &str) {
        let (width, _) = self.size;
        if self.items.get(item).is_some_and(|item| item.is_hidden)
            && let Some(prompt) = self.prompt(item, Direction::Up)
        {
            self.toggle(prompt);
        }
        for is_second_try in [false, true] {
            self.height(item);
            let row =
                self.items[item].rows().position(|line| !search::fold(&line.text).find(wanted).is_empty());
            if let Some(row) = row {
                return self.show_row(item, row);
            }
            if is_second_try || !self.toggle(item) {
                break;
            }
            self.items[item].layout(width, self.view == View::Verbose);
        }
        self.show(item);
    }

    pub fn holds(&self, item: usize, wanted: &str) -> bool {
        self.items.get(item).is_some_and(|item| match &item.body {
            Body::Prompt { text, told, .. } => {
                search::contains(text, wanted) || told.iter().any(|told| search::contains(told, wanted))
            }
            Body::Thinking { text, .. } | Body::Note { text, .. } => search::contains(text, wanted),
            Body::Answer(document) => search::contains(document.source(), wanted),
            Body::Tool(tool) => {
                search::contains(&tool.object, wanted)
                    || match &tool.detail {
                        Detail::None => false,
                        Detail::Output { text, .. } => search::contains(text, wanted),
                        Detail::Diff(diff) => diff.holds(wanted),
                    }
            }
            Body::Receipt { .. } | Body::Counted { .. } => false,
            Body::Todos(todos) => todos.iter().any(|todo| search::contains(&todo.text, wanted)),
        })
    }

    /// What an item is, in words, and its text as it was written.
    pub fn source(&self, item: usize) -> Option<(&'static str, String)> {
        Some(match &self.items.get(item)?.body {
            Body::Prompt { text, .. } => ("the prompt", text.clone()),
            Body::Answer(document) => ("the answer", document.source().to_owned()),
            Body::Thinking { text, .. } => ("the thought", text.clone()),
            Body::Note { text, .. } => ("the line", text.clone()),
            Body::Tool(tool) => match &tool.detail {
                Detail::None => ("the line", tool.object.clone()),
                Detail::Output { text, .. } => ("the output", text::output(text).into_owned()),
                Detail::Diff(diff) => ("the change", diff.to_text()),
            },
            Body::Todos(todos) => {
                let line = |todo: &Todo| {
                    let mark = if todo.status == TodoStatus::Done { "x" } else { " " };
                    format!("- [{mark}] {}\n", todo.text)
                };
                ("the plan", todos.iter().map(line).collect())
            }
            Body::Receipt { receipt, ms, .. } => {
                let mut rows = Vec::new();
                receipt::rows(receipt, *ms, true, 80, &mut rows);
                ("the receipt", rows.iter().skip(1).map(|row| format!("{}\n", row.text)).collect())
            }
            Body::Counted { count, .. } => ("the line", counted(*count).text),
        })
    }

    /// The code in an answer, all blocks of it, exactly as written.
    pub fn code(&self, item: usize) -> Option<String> {
        match &self.items.get(item)?.body {
            Body::Answer(document) => document.code(),
            Body::Tool(tool) if tool.verb == "Run" => Some(tool.object.clone()),
            _ => None,
        }
    }

    /// The first web address or file that an item names.
    pub fn address(&self, item: usize) -> Option<String> {
        match &self.items.get(item)?.body {
            Body::Tool(tool) if matches!(tool.verb.as_str(), "Read" | "Edit" | "Write" | "Fetch") => {
                Some(tool.object.clone())
            }
            Body::Answer(document) => document.links().next().map(|link| link.to_string()),
            Body::Prompt { text, .. } | Body::Note { text, .. } => {
                crate::markdown::find_address(text).map(|(_, address)| address.to_owned())
            }
            _ => None,
        }
    }

    /// The conversation as a document: prompts as quotes, commands and changes as code.
    pub fn as_markdown(&self) -> String {
        let mut out = String::new();
        for (index, item) in self.items.iter().enumerate() {
            let Some((_, text)) = self.source(index) else { continue };
            let text = text.trim_end();
            match &item.body {
                Body::Prompt { .. } => {
                    out.extend(text.lines().map(|line| format!("> {line}\n")));
                }
                Body::Answer(_) | Body::Note { .. } | Body::Counted { .. } | Body::Todos(_) => {
                    out.push_str(text)
                }
                Body::Thinking { .. } => continue,
                Body::Tool(tool) => {
                    out.push_str(&format!("**{}** `{}`", tool.verb, tool.object));
                    if !matches!(tool.detail, Detail::None) {
                        // One more mark than any in the text, so that nothing ends it early.
                        let longest = text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
                        let fence = "`".repeat(longest.max(2) + 1);
                        out.push_str(&format!("\n\n{fence}\n{text}\n{fence}"));
                    }
                }
                Body::Receipt { .. } => out.push_str(&format!("```\n{text}\n```")),
            }
            out.push_str("\n\n");
        }
        out
    }

    /// The last answer with text, and whether it is complete.
    pub fn last_answer(&self) -> Option<(String, bool)> {
        self.items.iter().enumerate().rev().find_map(|(index, item)| match &item.body {
            Body::Answer(document) if !document.source().trim().is_empty() => {
                Some((document.source().to_owned(), index < self.live_from))
            }
            _ => None,
        })
    }

    // ---- What is marked with the mouse ----

    fn row(&self, point: Point) -> Option<&Line> {
        let gap = self.gap_before(point.item);
        self.items.get(point.item)?.rows().nth(point.row.checked_sub(gap)?)
    }

    pub fn is_first_row(&self, point: Point) -> bool {
        point.item < self.items.len() && point.row == self.gap_before(point.item)
    }

    /// The word there, or the space between two.
    pub fn word_at(&self, point: Point) -> Option<(Point, Point)> {
        let line = self.row(point)?;
        let at = text::byte_at(&line.text, point.col);
        let is_word = |letter: char| letter.is_alphanumeric() || "_-./~@:#$%&+=?".contains(letter);
        let kind = is_word(line.text[at..].chars().next()?);
        let same = |letter: char| is_word(letter) == kind;
        let from = line.text[..at].char_indices().rev().take_while(|(_, letter)| same(*letter)).last();
        let from = from.map_or(at, |(from, _)| from).max(line.skip.min(at));
        let to = line.text[at..].find(|letter| !same(letter)).map_or(line.text.len(), |to| at + to);
        let col = |byte: usize| text::width(&line.text[..byte]);
        Some((Point { col: col(from), ..point }, Point { col: col(to).saturating_sub(1), ..point }))
    }

    /// The whole line there, over all its rows.
    pub fn line_at(&self, point: Point) -> (Point, Point) {
        let goes_on =
            |row: usize| self.row(Point { row, ..point }).is_some_and(|line| line.wrapped.is_some());
        let (mut first, mut last) = (point.row, point.row);
        while first > 0 && goes_on(first - 1) {
            first -= 1;
        }
        while goes_on(last) {
            last += 1;
        }
        (Point { row: first, col: 0, ..point }, Point { row: last, col: usize::MAX - 1, ..point })
    }

    /// The text from one place to another, both included, as it was written.
    pub fn text_between(&self, from: Point, to: Point) -> String {
        let mut out = String::new();
        for item in from.item..=to.item.min(self.items.len().saturating_sub(1)) {
            let gap = self.gap_before(item);
            let count = gap + self.items[item].rows().count();
            let first = if item == from.item { from.row } else { 0 };
            let last =
                if item == to.item { to.row.min(count.saturating_sub(1)) } else { count.saturating_sub(1) };
            for row in first..=last {
                let place = Point { item, row, col: 0 };
                let is_last = (item, row) == (to.item, last);
                let Some(line) = self.row(place) else {
                    out.push_str(if is_last { "" } else { "\n" });
                    continue;
                };
                let start = if (item, row) == (from.item, from.row) { from.col } else { 0 };
                let start = text::byte_at(&line.text, start).max(line.skip.min(line.text.len()));
                let end = if is_last {
                    text::byte_at(&line.text, to.col.saturating_add(1))
                } else {
                    line.text.len()
                };
                let part = &line.text[start..end.max(start)];
                match line.wrapped {
                    _ if is_last => out.push_str(part),
                    Some(spaces) => {
                        out.push_str(part);
                        out.push_str(&" ".repeat(spaces));
                    }
                    None => {
                        out.push_str(part.trim_end());
                        out.push('\n');
                    }
                }
            }
        }
        out
    }

    /// A page of our own, such as the help.
    pub fn page(&mut self, markdown: &str) {
        self.add_asked_for(Body::Answer(Document::new(markdown)));
        self.go_to_end();
        // A page that is higher than the window is read from its beginning.
        let item = self.live_from - 1;
        if self.size.0 > 0 && self.height(item) > self.size.1 {
            self.anchor = Some(Anchor { item, row: 0 });
        }
    }

    /// Blank rows before an item. Rows of the ledger stand together; a prompt opens a chapter.
    fn gap_before(&self, index: usize) -> usize {
        if self.items[index].is_hidden {
            return 0;
        }
        let Some(before) = self.before(index).map(|index| &self.items[index]) else { return 0 };
        match (&before.body, &self.items[index].body) {
            (_, Body::Prompt { .. }) => 2,
            (Body::Tool(_) | Body::Thinking { .. }, Body::Tool(_) | Body::Thinking { .. }) => {
                usize::from(before.rows.as_ref().is_some_and(|(_, rows)| rows.len() > 1))
            }
            _ => 1,
        }
    }
}

/// One turn in a view of prompts and results. The first item is its prompt; without one, nobody could say
/// what was left out.
fn fold_turn(items: &mut [Item]) {
    let Some((prompt, rest)) = items.split_first_mut().filter(|(first, _)| first.body.is_prompt()) else {
        return;
    };
    let is_work = |item: &Item| !item.is_asked_for && matches!(item.body, Body::Answer(_) | Body::Tool(_));
    let last = rest.iter().rposition(is_work);
    let mut calls = Calls::default();
    for (at, item) in rest.iter_mut().enumerate() {
        let is_left_out = match &item.body {
            _ if item.is_asked_for => false,
            Body::Tool(tool) => {
                calls.all += 1;
                calls.failed += usize::from(tool.state == State::Failed);
                calls.is_running |= tool.is_running();
                true
            }
            Body::Thinking { .. } | Body::Todos(_) => true,
            Body::Answer(_) => Some(at) != last,
            _ => false,
        };
        item.is_hidden = is_left_out && !prompt.is_unfolded;
    }
    let calls = Some(calls).filter(|calls| calls.all > 0);
    if prompt.calls != calls {
        (prompt.calls, prompt.rows) = (calls, None);
    }
}

impl Calls {
    fn row(self, width: usize) -> Line {
        let (verb, style) = if self.is_running { ("Working", ACCENT) } else { ("Worked", SOFT) };
        let result = match self.failed {
            0 => Line::default(),
            failed => Line::new(&format!("{failed} failed"), BAD),
        };
        ledger(verb, style, &format::plural(self.all, "call", "calls"), TEXT, &result, width)
    }
}

impl Item {
    fn new(seq: u64, body: Body) -> Self {
        let (is_hidden, is_asked_for, is_unfolded) = (false, false, false);
        Self { seq, body, rows: None, is_hidden, is_asked_for, calls: None, is_unfolded }
    }

    /// Lay out if needed, with `all` there is to see; returns the height.
    fn layout(&mut self, width: usize, all: bool) -> usize {
        if let Body::Answer(document) = &mut self.body {
            return document.height(width);
        }
        if self.rows.as_ref().is_none_or(|(made_for, _)| *made_for != width) {
            let mut rows = Vec::new();
            self.body.rows(width, all, &mut rows);
            if let Some(calls) = self.calls {
                rows.extend([Line::default(), calls.row(width)]);
            }
            self.rows = Some((width, rows));
        }
        self.rows.as_ref().map_or(0, |(_, rows)| rows.len())
    }

    /// The rows made by the last `layout`.
    fn rows(&self) -> Box<dyn Iterator<Item = &Line> + '_> {
        match &self.body {
            _ if self.is_hidden => Box::new(std::iter::empty()),
            Body::Answer(document) => Box::new(document.drawn()),
            _ => Box::new(self.rows.iter().flat_map(|(_, rows)| rows)),
        }
    }

    fn moment(&self) -> Option<Moment> {
        match &self.body {
            Body::Receipt { receipt, since, .. } if receipt::is_all_proved(receipt) => {
                Some(Moment::Proved { since: *since })
            }
            Body::Counted { count, since } => Some(Moment::Counted { count: *count, since: *since }),
            _ => None,
        }
    }

    fn running_since(&self) -> Option<u64> {
        match &self.body {
            Body::Tool(tool) => match tool.state {
                State::Running { since } => Some(since),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Body {
    fn rows(&self, width: usize, all: bool, out: &mut Vec<Line>) {
        match self {
            Self::Prompt { text, images, told, open, .. } => {
                let text = text::prose(text);
                let (first, rest) = (Line::default(), Line::default());
                for line in text.trim_end().split('\n') {
                    wrap(&Line::new(line, TEXT.bold()), width, &first, &rest, out);
                }
                if *images > 0 {
                    out.push(Line::new(&format::plural(*images, "image", "images"), SOFT));
                }
                for told in told.iter().filter(|_| *open) {
                    out.push(Line::new("Told the model:", SOFT));
                    let indent = Line::new("  ", TEXT);
                    for line in text::prose(told).split('\n') {
                        wrap(&Line::new(line, SOFT), width, &indent, &indent, out);
                    }
                }
            }
            Self::Answer(_) => {}
            Self::Thinking { text, took, open, .. } => {
                let is_open = open.unwrap_or(all);
                let gist = text::prose(text);
                let gist = gist.trim().rsplit(". ").next().unwrap_or("").replace('\n', " ");
                let verb = if took.is_some() { "Thought" } else { "Thinking" };
                let mut result = Line::default();
                if let Some(ms) = took.filter(|ms| *ms > 0) {
                    result.push(&format::took(ms), SOFT);
                }
                out.push(ledger(verb, SOFT, if is_open { "" } else { &gist }, SOFT.italic(), &result, width));
                if is_open {
                    let indent = Line::new(&" ".repeat(VERBS), TEXT);
                    for line in text::prose(text.trim()).split('\n') {
                        wrap(&Line::new(line, SOFT.italic()), width, &indent, &indent, out);
                    }
                }
            }
            Self::Tool(tool) => tool.rows(width, all, out),
            Self::Receipt { receipt, ms, open, .. } => {
                receipt::rows(receipt, *ms, open.unwrap_or(all), width, out)
            }
            Self::Counted { count, .. } => out.push(counted(*count)),
            Self::Todos(todos) => todos.iter().for_each(|todo| step_rows(todo, width, out)),
            Self::Note { text, style } => {
                for line in text::prose(text).split('\n') {
                    wrap(&Line::new(line, *style), width, &Line::default(), &Line::default(), out);
                }
            }
        }
    }

    fn is_prompt(&self) -> bool {
        matches!(self, Self::Prompt { .. })
    }
}

/// The parts of a prompt that the person wrote, without those the program puts beside them.
fn own_parts(parts: &[Part]) -> Vec<&Part> {
    let is_ours = |part: &&Part| match part {
        Part::Text { text } => PROGRAM_MARKS.iter().any(|mark| text.starts_with(mark)),
        _ => false,
    };
    // A message of one part is somebody's words, also when they begin like that. What a command of the person
    // printed can come alone, and stands on the screen as that already.
    let only_one = parts.len() == 1;
    parts
        .iter()
        .filter(|part| !is_ours(part) || (only_one && !is_note(part) && !is_own_command(part)))
        .collect()
}

fn is_own_command(part: &Part) -> bool {
    matches!(part, Part::Text { text } if text.starts_with(OWN_COMMAND) && text.ends_with("</own-command>"))
}

const PROGRAM_NOTE: &str = "<program-note>";

fn is_note(part: &Part) -> bool {
    matches!(part, Part::Text { text } if text.starts_with(PROGRAM_NOTE))
}

/// What the program told the model by itself.
fn told(parts: &[Part]) -> Vec<String> {
    let notes = parts.iter().filter(|part| is_note(part)).filter_map(|part| match part {
        Part::Text { text } => Some(text.trim_start_matches(PROGRAM_NOTE)),
        _ => None,
    });
    notes.map(|text| text.trim().trim_end_matches("</program-note>").trim().to_owned()).collect()
}

/// One row of the ledger.
pub fn ledger(
    verb: &str,
    verb_style: Style,
    object: &str,
    style: Style,
    result: &Line,
    width: usize,
) -> Line {
    let mut line = Line::new(&text::shorten(verb, VERBS - 1), verb_style);
    line.push(&" ".repeat(VERBS.saturating_sub(line.width())), TEXT);
    let room = width.saturating_sub(VERBS + result.width() + 2);
    let is_path = object.contains('/') && !object.contains(' ');
    let object = if is_path { text::shorten_middle(object, room) } else { text::shorten(object, room) };
    line.push(&object, style);
    if !result.is_empty() {
        line.push(&" ".repeat(width.saturating_sub(line.width() + result.width()).max(1)), TEXT);
        line.push_line(result);
    }
    line
}

impl Tool {
    fn new(call: &ToolCall, title: &str) -> Self {
        let (verb, object) = describe(call, title);
        Self {
            call_id: call.id.clone(),
            verb,
            object,
            state: State::Waiting,
            result: Line::default(),
            detail: Detail::None,
            refused: None,
            open: None,
            is_own: false,
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    fn is_open(&self, all: bool) -> bool {
        let is_usually = self.is_own || matches!(self.detail, Detail::Diff(_)) || self.state == State::Failed;
        self.open.unwrap_or(all || is_usually)
    }

    fn finish(&mut self, result: &ToolResult, ms: u64, display: Option<&Value>) {
        self.state = if result.is_error { State::Failed } else { State::Done };
        let output: String = result
            .content
            .iter()
            .filter_map(|content| match content {
                ToolContent::Text { text } => Some(text.as_str()),
                ToolContent::Image { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let shown = |key: &str| display.and_then(|display| display.get(key)).and_then(Value::as_str);
        self.result = match shown("summary") {
            Some(summary) => Line::new(&one_line(summary), SOFT),
            None => self.summary(&output, ms),
        };
        if let Some(unified) = shown("diff") {
            let diff = Diff::parse(shown("path").unwrap_or(&self.object), unified);
            self.result = diff.summary();
            self.detail = Detail::Diff(diff);
        } else if !output.trim().is_empty() {
            self.detail = Detail::output(&output);
        }
        if let Some(reason) = &self.refused {
            self.result = Line::new("not allowed", BAD);
            self.detail = Detail::output(reason);
        } else if result.is_error {
            let what = shown("summary").map_or_else(|| "failed".to_owned(), one_line);
            self.result = Line::new(&what, BAD);
        }
    }

    fn summary(&self, output: &str, ms: u64) -> Line {
        let lines = output.lines().count();
        let what = match self.verb.as_str() {
            "Read" => format::plural(lines, "line", "lines"),
            "Search" => format::plural(lines, "match", "matches"),
            "Find" => format::plural(lines, "file", "files"),
            _ => format::took(ms),
        };
        Line::new(&what, SOFT)
    }

    /// How many rows are shown until somebody opens it all the way.
    fn limit(&self, usual: usize, all: bool) -> usize {
        match self.open {
            _ if all => usize::MAX,
            Some(true) => MAX_OPEN,
            _ if self.is_own => OWN_PREVIEW,
            _ => usual,
        }
    }

    fn rows(&self, width: usize, all: bool, out: &mut Vec<Line>) {
        let verb_style = match self.state {
            _ if self.is_own => OWN,
            State::Running { .. } => ACCENT,
            State::Failed => BAD,
            State::Waiting | State::Done => SOFT,
        };
        out.push(ledger(&self.verb, verb_style, &self.object, TEXT, &self.result, width));
        if let (State::Running { .. }, Detail::Output { text, lines }) = (self.state, &self.detail) {
            let limit = self.limit(LIVE_PREVIEW, all);
            return output_rows(text, *lines, width, limit, false, out);
        }
        if !self.is_open(all) {
            return;
        }
        match &self.detail {
            Detail::None => {}
            Detail::Diff(diff) => {
                out.push(Line::default());
                let limit = self.limit(DIFF_PREVIEW, all);
                diff.rows(width, limit, out);
            }
            Detail::Output { text, lines } => {
                let limit = self.limit(FAILURE_PREVIEW, all);
                if !self.is_own {
                    out.push(Line::default());
                }
                output_rows(text, *lines, width, limit, true, out);
            }
        }
    }
}

/// One step with its state.
pub fn step_rows(todo: &Todo, width: usize, out: &mut Vec<Line>) {
    let (mark, mark_style, style) = match todo.status {
        TodoStatus::Done => ("✓ ", GOOD, SOFT),
        TodoStatus::InProgress => ("▸ ", ACCENT, TEXT),
        TodoStatus::Pending => ("○ ", SOFT, TEXT),
    };
    let text = Line::new(&text::prose(&todo.text).replace('\n', " "), style);
    wrap(&text, width, &Line::new(mark, mark_style), &Line::new("  ", TEXT), out);
}

/// The end of what a command printed: that is where it says what went wrong.
fn output_rows(output: &str, lines: usize, width: usize, limit: usize, say_more: bool, out: &mut Vec<Line>) {
    let indent = Line::new(&" ".repeat(VERBS), TEXT);
    // Instead of saying that one line is hidden, it can stand there itself.
    let limit = if lines - 1 == limit { lines } else { limit };
    let kept: Vec<_> = output.trim_end().rsplit('\n').take(limit).collect();
    if say_more && lines > kept.len() {
        let mut line = indent.clone();
        line.push(&format!("{} more lines", lines - kept.len()), SOFT);
        out.push(line);
    }
    for line in kept.into_iter().rev() {
        let mut line = line;
        // No row shows more of a line than this, whatever is hidden in it.
        let most = width * 16;
        if line.len() > most {
            line = &line[..(0..=most).rev().find(|at| line.is_char_boundary(*at)).unwrap_or(0)];
        }
        let line = text::output(line);
        let line = Line::new(&text::shorten(&line, width.saturating_sub(VERBS)), SOFT);
        wrap(&line, width, &indent, &indent, out);
    }
}

impl Detail {
    fn output(output: &str) -> Self {
        let lines = output.trim_end().matches('\n').count() + 1;
        Self::Output { text: end_of(output, MAX_LIVE).to_owned(), lines }
    }

    fn size(&self) -> usize {
        match self {
            Self::Output { text, .. } => text.len(),
            Self::None | Self::Diff(_) => 0,
        }
    }
}

/// The last `most` bytes, or a few less.
fn end_of(text: &str, most: usize) -> &str {
    let from = (text.len().saturating_sub(most)..=text.len()).find(|at| text.is_char_boundary(*at));
    &text[from.unwrap_or(0)..]
}

pub fn one_line(text: &str) -> String {
    let text = text::exact(text.trim());
    match text.split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end().trim_end_matches('\\').trim_end()),
        None => text.into_owned(),
    }
}

/// What a tool does, in one word, and to what.
/// What a plan is about: its first line with words, without the signs of a heading.
fn heading(plan: &str) -> String {
    let line = plan.lines().map(|line| line.trim_start_matches(['#', ' '])).find(|line| !line.is_empty());
    one_line(line.unwrap_or_default())
}

pub fn describe(call: &ToolCall, title: &str) -> (String, String) {
    let arguments: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    let argument = |names: &[&str]| {
        names.iter().find_map(|name| arguments.get(name).and_then(Value::as_str)).map(one_line)
    };
    let (verb, object) = match call.name.as_str() {
        "Read" => ("Read", argument(&["file_path", "path"])),
        "Write" => ("Write", argument(&["file_path", "path"])),
        "Edit" => ("Edit", argument(&["file_path", "path"])),
        "Glob" => ("Find", argument(&["pattern"])),
        "Grep" => ("Search", argument(&["pattern"])),
        "Bash" => ("Run", argument(&["command"])),
        "BashOutput" => ("Check", argument(&["shell_id"])),
        "KillShell" => ("Stop", argument(&["shell_id"])),
        "WebFetch" => ("Fetch", argument(&["url"])),
        "WebSearch" => ("Web", argument(&["query"])),
        "TodoWrite" => ("Plan", None),
        "AskUserQuestion" => ("Ask", None),
        "ExitPlanMode" => ("Plan", arguments.get("plan").and_then(Value::as_str).map(heading)),
        "Task" => ("Agent", argument(&["description", "prompt"])),
        "Skill" => ("Skill", argument(&["skill"])),
        "ToolSearch" => ("Tools", argument(&["query"])),
        other => {
            let name = other.strip_prefix("mcp__").unwrap_or(other).replace("__", " ");
            return ("Use".to_owned(), if title.is_empty() { one_line(&name) } else { one_line(title) });
        }
    };
    let object = object.filter(|object| !object.is_empty()).unwrap_or_else(|| one_line(title));
    (verb.to_owned(), object)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(transcript: &mut Transcript) -> String {
        transcript.view(60, 100).iter().map(|row| format!("{}\n", row.line.text.trim_end())).collect()
    }

    /// TUI-069
    /// An answer that is still being written isn't doubled by what arrives meanwhile.
    #[test]
    fn what_comes_during_an_answer_stands_before_it() {
        let mut transcript = Transcript::default();
        transcript.text_delta("I read", 1);
        transcript.note("The model read only a part", SOFT);
        let mine = Message::user("and be brief");
        transcript.message(&mine, 2);
        transcript.text_delta(" it.", 3);
        let parts = vec![Part::Text { text: "I read it.".into() }];
        transcript.message(&Message { role: Role::Assistant, parts }, 4);
        let rows = transcript.view(60, 40);
        let shown: String = rows.iter().map(|row| format!("{}\n", row.line.text)).collect();
        assert_eq!(shown.matches("I read").count(), 1, "{shown}");
        assert!(shown.find("only a part") < shown.find("and be brief"), "{shown}");
        assert!(shown.find("and be brief") < shown.find("I read it."), "{shown}");
    }

    #[test]
    fn an_empty_answer_says_so() {
        for answer in ["", "\n\n\n", "   "] {
            let mut transcript = Transcript::default();
            transcript.text_delta(answer, 0);
            transcript.message(&Message::assistant(answer), 1);
            assert_eq!(text(&mut transcript), "The model answered with nothing\n");
        }
    }

    /// TUI-054
    #[test]
    fn an_open_fence_ends_with_its_message() {
        let mut transcript = Transcript::default();
        transcript.text_delta("```rust\nfn main() {", 0);
        transcript.message(&Message::assistant("```rust\nfn main() {"), 1);
        transcript.message(&Message::user("go on"), 2);
        assert_eq!(text(&mut transcript), "  fn main() {\n\n\ngo on\n");
    }

    #[test]
    fn a_settled_message_is_drawn_once() {
        let mut transcript = Transcript::default();
        transcript.reasoning_delta("Look. Then act", 0);
        transcript.text_delta("Done **well**.", 2_000);
        transcript.tool_delta("c1", "Read", 2_100);
        let call =
            ToolCall { id: "c1".into(), name: "Read".into(), arguments: r#"{"file_path":"a.rs"}"#.into() };
        let parts = vec![
            Part::Reasoning { text: "Look. Then act".into(), opaque: None },
            Part::Text { text: "Done **well**.".into() },
            Part::ToolCall(call.clone()),
        ];
        transcript.message(&Message { role: Role::Assistant, parts }, 2_200);
        transcript.tool_started(&call, &Access::None, "", 2_300);
        transcript.tool_finished("c1", &ToolResult::ok("c1", "one\ntwo"), 5, None);
        insta::assert_snapshot!(text(&mut transcript));
    }

    /// TUI-120, TUI-125, TUI-126
    #[test]
    fn a_hidden_word_is_found_and_copied_as_it_was_written() {
        let mut transcript = Transcript::default();
        for number in 0..60 {
            transcript.message(&Message::user(format!("prompt {number}")), 0);
        }
        let call =
            ToolCall { id: "c".into(), name: "Bash".into(), arguments: r#"{"command":"make"}"#.into() };
        transcript.tool_started(&call, &Access::None, "", 0);
        let output: String = (0..300).map(|n| format!("line {n}\n")).collect();
        transcript.tool_finished("c", &ToolResult::ok("c", output.clone()), 5, None);
        let code = "x".repeat(300);
        transcript.message(&Message::assistant(format!("Do:\n\n```sh\n{code}\n\tmake\n```\n")), 0);
        for number in 60..90 {
            transcript.message(&Message::user(format!("prompt {number}")), 0);
        }
        transcript.view(40, 10);
        assert!(transcript.holds(60, "line 250") && !transcript.holds(61, "line 250"));
        transcript.show_word(60, "line 250");
        assert!(text(&mut transcript).contains("line 250"));
        transcript.view(40, 10);
        assert_eq!(transcript.source(60).unwrap().1, output);
        assert_eq!(transcript.code(61).unwrap(), format!("{code}\n\tmake\n"));
        assert_eq!(transcript.prompt(60, Direction::Up), Some(59));
        transcript.show(3);
        let shown: String = transcript.view(40, 10).iter().map(|row| row.line.text.clone()).collect();
        assert!(shown.contains("prompt 3") && !shown.contains("prompt 20"), "{shown}");
        assert!(transcript.as_markdown().contains("> prompt 3\n"));
    }

    #[test]
    fn only_the_persons_own_words_are_shown_and_paths_without_the_folder() {
        let mut transcript = Transcript::default();
        transcript.set_folder("/work/shop");
        let part = |text: &str| Part::Text { text: text.into() };
        let skill = part("<skill name=\"fix\" folder=\"/s\">\nBe careful\n</skill>");
        let parts = vec![part("<environment>\nDate: x\n</environment>"), part("fix it"), skill];
        transcript.message(&Message { role: Role::User, parts }, 0);
        transcript.message(&Message::user("<environment>\nmine"), 0);
        for (id, path) in [("a", "/work/shop/src/a.rs"), ("b", "/work/shopping/b.rs")] {
            let arguments = format!(r#"{{"file_path":"{path}"}}"#);
            let call = ToolCall { id: id.into(), name: "Read".into(), arguments };
            transcript.tool_started(&call, &Access::None, "", 0);
        }
        let note = || part("<program-note>\nThe hook said no\nand more\n</program-note>");
        transcript.message(&Message { role: Role::User, parts: vec![note(), part("go on")] }, 0);
        transcript.message(&Message { role: Role::User, parts: vec![note()] }, 0);
        let shown = text(&mut transcript);
        assert!(!shown.contains("Told the model") && !shown.contains("The hook said no"), "{shown}");
        assert_eq!(transcript.told().collect::<Vec<_>>(), ["The hook said no\nand more"; 2]);
        let last = transcript.items.len() - 1;
        assert!(transcript.holds(last, "hook said") && transcript.toggle(last));
        let opened = text(&mut transcript);
        assert_eq!(
            opened.matches("Told the model:\n  The hook said no\n  and more\n").count(),
            2,
            "{opened}"
        );
        assert!(shown.contains("\ngo on\n") && !shown.contains("program-note"), "{shown}");
        // A view that leaves out the calls opens both with one key.
        let call =
            ToolCall { id: "c".into(), name: "Read".into(), arguments: r#"{"file_path":"c.rs"}"#.into() };
        transcript.tool_started(&call, &Access::None, "", 0);
        transcript.toggle(last);
        transcript.set_view(View::Focus);
        assert!(!text(&mut transcript).contains("Told the model"));
        for is_open in [true, false] {
            assert!(transcript.toggle(last));
            let shown = text(&mut transcript);
            assert_eq!(
                (shown.contains("Told the model"), shown.contains("c.rs")),
                (is_open, is_open),
                "{shown}"
            );
        }
        transcript.set_view(View::Normal);
        assert!(!shown.contains("Be careful"), "{shown}");
        assert!(shown.starts_with("fix it\n") && shown.contains("<environment>\nmine"), "{shown}");
        assert!(shown.contains("Read     src/a.rs\n") && shown.contains("/work/shopping/b.rs"), "{shown}");
    }

    #[test]
    fn a_refused_call_says_why() {
        let mut transcript = Transcript::default();
        let call =
            ToolCall { id: "c".into(), name: "Bash".into(), arguments: r#"{"command":"make"}"#.into() };
        transcript.refused(&call, "A rule of your company forbids make");
        transcript.tool_finished("c", &ToolResult::error("c", "denied"), 0, None);
        let shown = text(&mut transcript);
        assert!(shown.contains("not allowed") && shown.contains("A rule of your company"), "{shown}");
    }

    /// TUI-094
    /// A model that begins to count again: the new call is on the screen while it is written.
    #[test]
    fn an_id_that_comes_again_is_another_call() {
        let call = ToolCall { id: "0".into(), name: "Read".into(), arguments: String::new() };
        let mut transcript = Transcript::default();
        for (turn, calls) in [(1, 1), (2, 2)] {
            transcript.tool_delta("0", "Read", turn);
            transcript.tool_delta("0", "Read", turn);
            assert_eq!(text(&mut transcript).matches("Read").count(), calls);
            transcript
                .message(&Message { role: Role::Assistant, parts: vec![Part::ToolCall(call.clone())] }, turn);
            transcript.tool_started(&call, &Access::None, "", turn);
            transcript.tool_finished("0", &ToolResult::ok("0", "one"), 5, None);
            assert_eq!(text(&mut transcript).matches("1 line").count(), calls);
        }
    }

    #[test]
    fn a_broken_answer_is_replaced_by_the_next_try() {
        let mut transcript = Transcript::default();
        transcript.message(&Message::user("hi"), 0);
        transcript.text_delta("Half an ans", 1);
        transcript.void_live();
        transcript.text_delta("Hello.", 2);
        assert_eq!(text(&mut transcript), "hi\n\nHello.\n");
    }

    #[test]
    fn a_plan_stays_one_list_that_changes() {
        let todo = |text: &str, status| Todo { text: text.into(), status };
        let mut transcript = Transcript::default();
        transcript.message(&Message::user("go"), 0);
        transcript.todos(&[todo("read", TodoStatus::InProgress), todo("write", TodoStatus::Pending)]);
        transcript.note("something", SOFT);
        transcript.todos(&[todo("read", TodoStatus::Done), todo("write", TodoStatus::InProgress)]);
        assert_eq!(text(&mut transcript), "go\n\n✓ read\n▸ write\n\nsomething\n");
    }

    #[test]
    fn a_failed_command_shows_its_end() {
        let mut transcript = Transcript::default();
        let call = ToolCall {
            id: "c".into(),
            name: "Bash".into(),
            arguments: r#"{"command":"make\nmake test"}"#.into(),
        };
        transcript.tool_started(&call, &Access::None, "", 0);
        let output: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        transcript.tool_finished("c", &ToolResult::error("c", output), 5, None);
        insta::assert_snapshot!(text(&mut transcript));
    }
}
