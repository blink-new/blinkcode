//! The conversation of one agent: what happened, in order, and how each part is laid out.
//!
//! Everything a tool does is one row of a ledger: what it did, to what, and what came of it.
//! Verbs share a column, results share the right edge, so a long turn reads like a table.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    ops::Range,
};

use blinkcode_protocol::{
    Access, GoalMark, Message, OwnEnd, Part, Receipt, Role, ToolCall, ToolContent, ToolResult,
    event::{Todo, TodoStatus},
    message::{OWN_COMMAND, PROGRAM_MARKS},
    report::FileCount,
};
use serde_json::Value;

use crate::{
    agents::Worker,
    changes::Changed,
    diff::Diff,
    find, format,
    look::rows::{self, DIFF_PREVIEW, FOLDED_PREVIEW, LIVE_PREVIEW, OWN_PREVIEW},
    markdown::Document,
    own_folder::without_cd,
    printed::{Hidden, Printed},
    receipt::{self, Told},
    search,
    style::{BAD, GOOD, SOFT, Style, TEXT, WARN},
    text::{self, Line},
    unread::{Rest, Unread},
    words::Words,
};

/// Bytes of output that all commands together may keep. After that the oldest keep only what
/// a glance needs; the session file has the rest.
const MAX_OUTPUT: usize = 48 * 1024 * 1024;
const GLANCE: usize = 1024;
/// A command that is over sooner shows nothing of what it prints while it runs.
const QUICK_MS: u64 = 1_000;
/// So much of the end of a thought is looked at for its last sentence.
const LAST_OF_THOUGHT: usize = 4 * 1024;
/// Changed lines up to which a change stays open when its turn is over.
const STAY_OPEN: usize = 20;
/// Changed lines that stay of all changes of a turn: the beginnings of three large ones, or a few small ones.
const STAY_IN_ALL: usize = 30;
/// Changed lines up to which a view of changes shows all of them at once.
const MOST_OPEN: usize = 80;

/// How much of the conversation is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// Each call is a row. Changes and what failed are open. A thought is there while it is thought.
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
    /// Words of an earlier session that are still in its file.
    unread: Option<Unread>,
    /// Bytes of output that are kept, and the item from which on none has been cut yet.
    output: (usize, usize),
    /// Where the view begins, or `None` to follow the newest text.
    anchor: Option<Anchor>,
    /// Width and height of the last view.
    size: (usize, usize),
    /// A turn works, and somebody reads: what is there moves up to make room, and never down again.
    pub holds: bool,
    /// Where the last view of the newest rows began, and its size.
    held_at: Option<(Anchor, (usize, usize))>,
    /// The items before this one are in the terminal's scrollback, where nothing changes.
    printed: usize,
    undone: Option<Undone>,
    /// After each step back, the receipts whose files it left undone.
    taken_back: Vec<(u64, BTreeSet<u64>)>,
    /// What the model was told before the first prompt, which it will stand with.
    told_before: Vec<String>,
    /// What a search has opened to show a place in it.
    peeked: Option<Peeked>,
    /// There is a goal: the line with which an agent ends its answer is for the program.
    pub hides_mark: bool,
    /// The begin of a last line that may become one.
    held: String,
}

/// How an item was before a search opened it.
#[derive(Debug)]
struct Peeked {
    item: usize,
    open: Option<bool>,
    is_hidden: bool,
}

/// The first event of a turn, and the one it was over with, if it is.
pub type Span = (u64, Option<u64>);

/// What `/diff turn` finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    At(Span),
    /// Its files went back to what they were.
    Undone,
    Nothing,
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
    /// Only the beginning of its words is here.
    rest: Option<Rest>,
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
pub struct Calls {
    pub all: usize,
    pub failed: usize,
    pub is_running: bool,
}

#[derive(Debug)]
pub enum Body {
    Prompt {
        text: String,
        /// Where it came from elsewhere, in bytes.
        brought: Vec<Range<usize>>,
        images: usize,
        /// What the program told the model with it and after it. Shown when the person opens it in the view
        /// with all details: between the program and the model there is nothing for anybody else.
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
        told: Told,
    },
    WentBack {
        back: Back,
        since: u64,
    },
    Todos(Vec<Todo>),
}

/// What a step back did to the files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Back {
    pub restored: u64,
    pub removed: u64,
    /// Files of which an older session doesn't say what happened to them.
    pub others: u64,
    /// The conversation went back as well, or alone.
    pub conversation: bool,
}

impl Back {
    pub fn new(files: usize, count: Option<FileCount>, conversation: bool) -> Self {
        match count {
            None => Self { others: files as u64, conversation, ..Self::default() },
            Some(FileCount { changed, created, deleted, .. }) => {
                Self { restored: changed + created, removed: deleted, others: 0, conversation }
            }
        }
    }

    /// What to say when there is no number.
    pub fn without_files(&self) -> &'static str {
        if self.conversation { "The conversation went back" } else { "No file went back" }
    }

    /// Each number with its words, those that aren't zero.
    pub fn parts(&self) -> impl Iterator<Item = (u64, &'static str)> {
        let words = |one, many, count| if count == 1 { one } else { many };
        [
            (self.others, words(" file is back", " files are back", self.others)),
            (self.restored, words(" file restored", " files restored", self.restored)),
            (
                self.removed,
                match self.restored {
                    0 => words(" file removed", " files removed", self.removed),
                    _ => " removed",
                },
            ),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fold {
    #[default]
    Not,
    ToItsBeginning,
    ToARow,
}

#[derive(Debug)]
pub struct Tool {
    pub call_id: String,
    pub verb: String,
    pub object: String,
    pub state: State,
    pub result: Line,
    pub detail: Detail,
    /// Why it wasn't allowed to run.
    pub refused: Option<String>,
    /// The person said no to it. Nothing went wrong then.
    pub is_declined: bool,
    /// It shows something to the person and waits. This is what came of that until now.
    pub answer: Option<&'static str>,
    /// The person's choice; without one, changes and failures are open.
    pub open: Option<bool>,
    /// What is left of a change when its turn is over.
    pub fold: Fold,
    /// The person ran it, so its output is what they want to see.
    pub is_own: bool,
    /// It has been running for a while, so somebody wants to see what it prints. The rows of one that is over at
    /// once would only come and go.
    pub is_long: bool,
    /// Of a call that started an agent: who works there.
    pub worker: Option<Worker>,
    /// All of a command that has more than one line.
    pub script: Option<String>,
    /// Nobody could make a call of it, so it never ran.
    pub no_call: Option<NoCall>,
}

/// What came of a call whose form was wrong. That is between the model and us as long as it goes well in the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCall {
    /// The model mostly sends it again at once.
    TriesAgain,
    /// It did, so the one before has nothing to say.
    Settled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The model has asked for it, and it hasn't started.
    Waiting,
    Running {
        since: u64,
    },
    Done,
    Failed,
}

#[derive(Debug)]
pub enum Detail {
    None,
    Output(Printed),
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
    /// The item it belongs to, which row of it this is, blank ones before it included.
    pub item: usize,
    pub row: usize,
    /// Where `/undo` stands, while a click on it takes something back.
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
    /// Files came back or went: their number counts up.
    WentBack { back: Back, since: u64 },
}

/// How long a moment takes.
pub const MOMENT_MS: u64 = 600;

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
            item.hide_aside(view);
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

    /// The turn is over. Its last changes stay, a large one with its first lines, as long as they are few together.
    /// Those before them are a row each: many changes would be a wall in front of the answer. Not under the eyes of
    /// somebody who reads above.
    pub fn fold_changes(&mut self) {
        if self.anchor.is_some() {
            return;
        }
        let mut left = Some(STAY_IN_ALL);
        for item in self.items.iter_mut().rev().take_while(|item| !item.body.is_prompt()) {
            let Body::Tool(tool) = &mut item.body else { continue };
            let Detail::Diff(diff) = &tool.detail else { continue };
            if tool.is_own || tool.call_id.is_empty() {
                continue;
            }
            let changed = diff.added + diff.removed;
            let is_large = changed > STAY_OPEN;
            let takes = if is_large { FOLDED_PREVIEW } else { changed };
            // Nothing before one that doesn't fit is shown, so that what stays is the end of the work.
            left = left.and_then(|left: usize| left.checked_sub(takes));
            tool.fold = match left {
                None => Fold::ToARow,
                Some(_) if is_large => Fold::ToItsBeginning,
                Some(_) => Fold::Not,
            };
            item.rows = None;
        }
    }

    pub fn note(&mut self, text: &str, style: Style) {
        self.add(Body::Note { text: text.to_owned(), style });
    }

    pub fn receipt(&mut self, mut receipt: Receipt, ms: u64, now: u64) {
        for check in &mut receipt.checks {
            check.command = without_cd(&check.command, &self.folder).to_owned();
        }
        self.add(Body::Receipt { receipt: Box::new(receipt), ms, since: now, open: None, told: Told::Here });
    }

    /// A model call begins: what comes now is live until its message arrives.
    fn live(&mut self) -> &mut [Item] {
        &mut self.items[self.live_from..]
    }

    pub fn text_delta(&mut self, text: &str, now: u64) {
        self.end_thinking(now);
        let text = &self.without_mark(text);
        if text.is_empty() {
            return;
        }
        if let Some(Item { body: Body::Answer(document), rows, .. }) = self.live().last_mut() {
            document.push(text);
            *rows = None;
            return;
        }
        let mut document = Document::default();
        document.push(text);
        self.push(Body::Answer(document));
    }

    /// Text that comes, but for a last line that may be a mark. The whole message brings that back if it is none.
    fn without_mark(&mut self, text: &str) -> String {
        let mut text = std::mem::take(&mut self.held) + text;
        if self.hides_mark {
            let last = text.rfind('\n').map_or(0, |at| at + 1);
            if GoalMark::may_become(&text[last..]) {
                self.held = text.split_off(last);
            }
        }
        text
    }

    pub fn set_folder(&mut self, folder: &str) {
        folder.clone_into(&mut self.folder);
    }

    fn new_tool(&self, call: &ToolCall, title: &str) -> Tool {
        let mut tool = Tool::new(call, title, &self.folder);
        let inside = tool.object.strip_prefix(self.folder.as_str()).filter(|_| !self.folder.is_empty());
        if let Some(path) =
            inside.and_then(|rest| rest.strip_prefix(['/', '\\'])).filter(|path| !path.is_empty())
        {
            tool.object = path.to_owned();
        }
        tool
    }

    /// What comes next belongs to this event.
    pub fn at_event(&mut self, seq: u64, unread: Option<Unread>) {
        (self.seq, self.unread) = (seq, unread);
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
        items.retain(|item| !matches!(item.body, Body::WentBack { .. }));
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

    /// The files went back to just before an event. The turns after it say that they were undone, until a redo
    /// goes back to before that.
    pub fn files_went_back(&mut self, event: u64, to_event: u64) {
        let before = self.taken_back.iter().rev().find(|(at, _)| *at < to_event);
        let mut undone = before.map(|(_, undone)| undone.clone()).unwrap_or_default();
        let is_receipt = |item: &&Item| matches!(item.body, Body::Receipt { .. }) && item.seq >= to_event;
        undone.extend(self.items.iter().filter(is_receipt).map(|item| item.seq));
        self.taken_back.push((event, undone));
    }

    /// Each receipt says whether its files were taken back.
    pub fn mark_what_is_undone(&mut self) {
        let Some((_, undone)) = self.taken_back.last() else { return };
        for item in &mut self.items {
            let Body::Receipt { told, .. } = &item.body else { continue };
            match (undone.contains(&item.seq), *told == Told::Undone) {
                (true, false) => item.tell(Told::Undone),
                (false, true) => item.tell(Told::Here),
                _ => {}
            }
        }
    }

    /// Many files are counted up in front of the person's eyes.
    pub fn went_back(&mut self, back: Back, now: u64) {
        self.add(Body::WentBack { back, since: now });
    }

    /// The answer that was streaming broke off, and will be written again from the start.
    pub fn void_live(&mut self) {
        self.items.truncate(self.live_from);
    }

    /// The person didn't wait for the end of this answer. What was written of it is its message by now. Half a call
    /// was never one.
    pub fn was_cut(&mut self) {
        self.void_live();
        if matches!(self.items.last(), Some(Item { body: Body::Answer(_), .. })) {
            self.note("Cut off to read what you wrote", SOFT);
        }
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

    /// The person said no to this call.
    pub fn declined(&mut self, call_id: &str) {
        if let Some(Item { body: Body::Tool(tool), rows, .. }) = self.tool(call_id) {
            tool.is_declined = true;
            *rows = None;
        }
    }

    /// The newest call with this verb shows something to the person, and `answer` is what came of it until now.
    pub fn waits_for_the_person(&mut self, verb: &str, answer: &'static str) -> Option<usize> {
        let waits =
            |item: &Item| matches!(&item.body, Body::Tool(tool) if tool.verb == verb && tool.is_running());
        let at = self.items.iter().rposition(waits)?;
        if let Item { body: Body::Tool(tool), rows, .. } = &mut self.items[at] {
            (tool.answer, *rows) = (Some(answer), None);
        }
        Some(at)
    }

    /// The person said something to a plan, or nothing. The whole of it stays, above the call that showed it, also
    /// where only prompts and results are shown.
    pub fn plan_answered(&mut self, plan: &str, approved: bool) {
        let answer = if approved { "approved" } else { "not approved" };
        let call = self.waits_for_the_person("Plan", answer);
        let at = call.unwrap_or(self.live_from).clamp(self.printed.min(self.items.len()), self.items.len());
        let seq = call.map_or(self.seq, |at| self.items[at].seq);
        if let Some(Item { body: Body::Tool(tool), .. }) = call.map(|at| &mut self.items[at]) {
            // Nothing more comes when the program ended here.
            (tool.state, tool.result) = (State::Done, Line::new(answer, SOFT));
        }
        let mut item = Item::new(seq, Body::Answer(Document::new(plan)));
        item.is_asked_for = true;
        self.items.insert(at, item);
        self.live_from += usize::from(at <= self.live_from);
        if let Some(anchor) = self.anchor.as_mut().filter(|anchor| anchor.item >= at) {
            anchor.item += 1;
        }
    }

    pub fn reasoning_delta(&mut self, text: &str, now: u64) {
        if let Some(Item { body: Body::Thinking { text: thought, .. }, rows, .. }) = self.live().last_mut() {
            thought.push_str(text);
            *rows = None;
            return;
        }
        self.push(Body::Thinking { text: text.to_owned(), since: now, took: None, open: None });
        let view = self.view;
        self.live().iter_mut().for_each(|item| item.hide_aside(view));
    }

    /// The last sentence of what the model thinks right now. The row that says what goes on has it, so it has none in
    /// the conversation.
    pub fn thought(&self) -> Option<String> {
        let item =
            self.items[self.live_from..].last().filter(|item| item.is_hidden && self.view == View::Normal)?;
        let Body::Thinking { text, took: None, .. } = &item.body else { return None };
        // Asked for with every frame, and some models think for hundreds of KB.
        let from = text.len().saturating_sub(LAST_OF_THOUGHT);
        let from = (from..text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
        let text = text::prose(&text[from..]);
        let last = last_sentence(&text, from == 0)?;
        Some(last.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// At least so many calls haven't begun, and maybe wait for an answer.
    pub fn has_waiting(&self, count: usize) -> bool {
        let waits = |item: &&Item| matches!(&item.body, Body::Tool(tool) if tool.state == State::Waiting);
        self.items.iter().rev().take(256).filter(waits).nth(count - 1).is_some()
    }

    fn end_thinking(&mut self, now: u64) {
        let view = self.view;
        for item in self.live() {
            if let Body::Thinking { since, took: took @ None, .. } = &mut item.body {
                *took = Some(now.saturating_sub(*since));
                item.rows = None;
                item.hide_aside(view);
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
                self.held.clear();
                self.settle(message, now);
                if message.plain_text().trim().is_empty() && message.tool_calls().next().is_none() {
                    self.push(Body::Note { text: "The model returned no answer".to_owned(), style: SOFT });
                }
            }
            Role::System | Role::Tool => return,
        }
        self.live_from = self.items.len();
    }

    fn settle(&mut self, message: &Message, now: u64) {
        self.end_thinking(now);
        let (seq, hides_mark) = (self.seq, self.hides_mark);
        let unread = self.unread.take();
        let rest = |part| unread.as_ref().and_then(|unread| unread.rest(seq, part));
        let mut live = self.items.split_off(self.live_from);
        let mut take = |matches: &dyn Fn(&Body) -> bool| {
            let at = live.iter().position(|item| matches(&item.body))?;
            Some(live.remove(at))
        };
        let mut settled = Vec::new();
        for (at, part) in message.parts.iter().enumerate() {
            match part {
                Part::Text { text } if !text.trim().is_empty() => {
                    let (mark, words) = GoalMark::split(text);
                    let text = if hides_mark && mark.is_some() { words } else { text };
                    if text.is_empty() {
                        continue;
                    }
                    let item = take(&|body| matches!(body, Body::Answer(_)));
                    settled.push(match item {
                        Some(Item { body: Body::Answer(mut document), rows, .. })
                            if document.source() == text =>
                        {
                            document.finish();
                            Item { rows, ..Item::new(seq, Body::Answer(document)) }
                        }
                        _ => Item { rest: rest(at), ..Item::new(seq, Body::Answer(Document::new(text))) },
                    });
                }
                Part::Reasoning { text, .. } if !text.trim().is_empty() => {
                    let item = take(&|body| matches!(body, Body::Thinking { .. }));
                    settled.push(item.unwrap_or_else(|| {
                        let (text, took) = (text.clone(), Some(0));
                        let mut item = Item::new(seq, Body::Thinking { text, since: now, took, open: None });
                        item.hide_aside(self.view);
                        item.rest = rest(at);
                        item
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
        self.end_thinking(now);
        let mut tool = self.new_tool(call, title);
        if let Access::Execute { command, .. } = access {
            tool.object = one_line(without_cd(command, &self.folder));
            tool.script = script_of(without_cd(command, &self.folder));
        }
        tool.state = State::Running { since: now };
        self.was_sent_again(&tool.verb, &call.id);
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
                Detail::Output(printed) => printed.push(output),
                detail => *detail = Detail::output(output, None),
            }
            item.rows = None;
        }
    }

    /// What time it is. A command that still runs after a moment shows what it prints.
    pub fn at_time(&mut self, now: u64) {
        for item in self.items.iter_mut().rev().take(256) {
            if let Body::Tool(tool) = &mut item.body
                && let State::Running { since } = tool.state
                && !tool.is_long
                && now.saturating_sub(since) >= QUICK_MS
            {
                (tool.is_long, item.rows) = (true, None);
            }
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
            is_declined: false,
            answer: None,
            open: None,
            fold: Fold::Not,
            is_own: true,
            is_long: true,
            worker: None,
            script: script_of(command),
            no_call: None,
        })));
    }

    pub fn own_finished(
        &mut self,
        id: &str,
        (how, code): (OwnEnd, Option<i32>),
        (output, display): (&str, Option<&Value>),
        ms: u64,
    ) {
        let Some(Item { body: Body::Tool(tool), rows, .. }) = self.tool(id) else { return };
        let before = tool.detail.size();
        tool.state = State::Done;
        tool.result = match (how, code) {
            (OwnEnd::InBackground, _) => Line::new("in the background", SOFT),
            (OwnEnd::Stopped, _) => stopped(Some(ms)),
            (OwnEnd::Ended, Some(0)) => Line::new(&format::took(ms), SOFT),
            (OwnEnd::Ended, Some(code)) => {
                let mut line = Line::new(&format!("exit {code}"), BAD);
                line.push(&format!("  {}", format::took(ms)), SOFT);
                line
            }
            (OwnEnd::Ended, None) => Line::new("could not start", BAD),
        };
        // What the row says already isn't said again below it.
        let words = display.and_then(|display| display.get("words")).and_then(Value::as_str);
        let output = words.unwrap_or(output);
        let is_said = |line: &&str| !(line.starts_with("[exit code ") || *line == "(no output)");
        let before_that = output.lines().count();
        let output: Vec<&str> = output.lines().filter(is_said).collect();
        let (taken, output) = (before_that - output.len(), output.join("\n"));
        tool.detail = match output.trim().is_empty() {
            true => Detail::None,
            false => Detail::Output(Printed::new(&output, display).without_last(taken)),
        };
        let after = tool.detail.size();
        *rows = None;
        self.output.0 = (self.output.0 + after).saturating_sub(before);
        self.forget_old_output();
    }

    /// The calls that the model waits for: what each does, and since when.
    pub fn runs_now(&self) -> Vec<(String, u64)> {
        let recent = self.items.iter().rev().take(256);
        let mut runs: Vec<_> = recent
            .filter_map(|item| match &item.body {
                Body::Tool(tool) if !tool.is_own => match tool.state {
                    State::Running { since } => Some((tool.object.clone(), since)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        runs.reverse();
        runs
    }

    /// A command or an agent that the turn waits for, and that can go on without it. With `false` when
    /// it is on the screen and hasn't started.
    pub fn can_go_on(&self) -> Option<(String, bool)> {
        let find = |wanted: fn(&Tool) -> bool| {
            self.items.iter().rev().take(256).find_map(|item| match &item.body {
                Body::Tool(tool) if wanted(tool) && tool.can_go_on() => Some(tool.call_id.clone()),
                _ => None,
            })
        };
        let running = find(Tool::is_running).map(|id| (id, true));
        running.or_else(|| find(|tool| tool.state == State::Waiting).map(|id| (id, false)))
    }

    pub fn tool_finished(&mut self, call_id: &str, result: &ToolResult, ms: u64, display: Option<&Value>) {
        let told = display.and_then(|display| display.get("told")?.as_u64()).unwrap_or(0) as usize;
        let (content, told) = result.content.split_at(result.content.len().saturating_sub(told));
        let result = &ToolResult { content: content.to_vec(), ..result.clone() };
        if !told.is_empty() {
            let words = told.iter().filter_map(|content| match content {
                ToolContent::Text { text } => Some(without_marks(text)),
                ToolContent::Image { .. } => None,
            });
            self.tell(words.collect());
        }
        if let Some(item) = self.tool(call_id)
            && let Body::Tool(tool) = &mut item.body
        {
            let before = tool.detail.size();
            tool.finish(result, ms, display);
            let after = tool.detail.size();
            let done = (tool.state == State::Done && matches!(tool.detail, Detail::Diff(_)))
                .then(|| (tool.verb.clone(), tool.object.clone()));
            let again = tool.no_call.map(|_| tool.verb.clone());
            item.rows = None;
            self.output.0 = (self.output.0 + after).saturating_sub(before);
            if let Some((verb, file)) = done {
                self.was_tried_again(&verb, &file);
            }
            if let Some(verb) = again {
                self.was_sent_again(&verb, call_id);
            }
        }
        self.forget_old_output();
    }

    /// A change that didn't fit and then did is no fault any more, so the first try isn't red and folds.
    fn was_tried_again(&mut self, verb: &str, file: &str) {
        let of_this_turn =
            self.items.iter_mut().rev().take_while(|item| !matches!(item.body, Body::Prompt { .. }));
        for item in of_this_turn {
            if let Body::Tool(tool) = &mut item.body
                && tool.state == State::Failed
                && (&*tool.verb, &*tool.object) == (verb, file)
                && tool.refused.is_none()
            {
                (tool.state, tool.result, item.rows) = (State::Done, Line::new("tried again", SOFT), None);
            }
        }
    }

    fn calls_without_a_form(&mut self) -> impl Iterator<Item = &mut Item> {
        let of_this_turn =
            self.items.iter_mut().rev().take_while(|item| !matches!(item.body, Body::Prompt { .. }));
        of_this_turn
            .filter(|item| matches!(&item.body, Body::Tool(tool) if tool.no_call == Some(NoCall::TriesAgain)))
    }

    /// A call whose form was wrong has one row at most, and none once the next one runs.
    fn was_sent_again(&mut self, verb: &str, id: &str) {
        let view = self.view;
        for item in self.calls_without_a_form() {
            // Under a name that there isn't, any other call is the next try.
            if let Body::Tool(tool) = &mut item.body
                && tool.call_id != id
                && (tool.verb == verb || tool.verb == "Use")
            {
                (tool.no_call, item.rows) = (Some(NoCall::Settled), None);
                item.hide_aside(view);
            }
        }
    }

    /// The turn is over, and what was never sent again did fail. Whoever stopped it knows why it isn't there.
    pub fn settle_calls(&mut self, was_stopped: bool) {
        let view = self.view;
        for item in self.calls_without_a_form() {
            let Body::Tool(tool) = &mut item.body else { continue };
            tool.no_call = was_stopped.then_some(NoCall::Settled);
            if !was_stopped {
                let is_question = tool.verb == "Ask";
                if is_question {
                    tool.object = "The question".to_owned();
                }
                let what = if is_question { "couldn't be asked" } else { "couldn't be run" };
                // What the model read about it is for who looks.
                (tool.state, tool.open) = (State::Failed, Some(false));
                tool.result = Line::new(what, BAD);
            }
            item.rows = None;
            item.hide_aside(view);
        }
    }

    /// The file of an output isn't there any more, so its row promises less.
    pub fn output_is_gone(&mut self, call_id: &str) {
        if let Some(Item { body: Body::Tool(tool), rows, .. }) = self.tool(call_id)
            && let Detail::Output(printed) = &mut tool.detail
        {
            printed.file_is_gone();
            *rows = None;
        }
    }

    fn forget_old_output(&mut self) {
        while self.output.0 > MAX_OUTPUT
            && let Some(item) = self.items.get_mut(self.output.1)
        {
            self.output.1 += 1;
            if let Body::Tool(tool) = &mut item.body
                && let Detail::Output(printed) = &mut tool.detail
                && printed.text.len() > GLANCE
            {
                let before = printed.text.len();
                printed.forget(GLANCE);
                self.output.0 -= before - printed.text.len();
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
        let first = if self.anchor.is_none() { self.held(height) } else { from };
        self.held_at = self.anchor.is_none().then_some((first, self.size));
        self.collect(first, item, height)
    }

    /// Where the newest rows begin, but not above the place where they began before while a turn works: the rows of
    /// something that got shorter stay empty until the next ones come.
    fn held(&mut self, height: usize) -> Anchor {
        let newest = self.newest(height);
        let held = self.held_at.filter(|(_, size)| self.holds && *size == self.size);
        let Some((mut at, _)) = held.filter(|(at, _)| at.item < self.items.len()) else { return newest };
        if at.row >= self.height(at.item) {
            at = Anchor { item: at.item + 1, row: 0 };
        }
        if (at.item, at.row) <= (newest.item, newest.row) || at.item >= self.items.len() {
            return newest;
        }
        let left: usize = (at.item..self.items.len()).map(|item| self.height(item)).sum();
        // So much of the window that somebody wonders what is missing.
        let empty = height.saturating_sub(left.saturating_sub(at.row));
        if empty > (height / 3).max(LIVE_PREVIEW + 1) { newest } else { at }
    }

    /// The newest rows, wherever somebody reads meanwhile.
    pub fn tail(&mut self, width: usize, height: usize) -> Vec<Row<'_>> {
        let size = std::mem::replace(&mut self.size, (width, height));
        self.fold();
        let first = self.newest(height);
        self.size = size;
        self.collect(first, self.items.len(), height)
    }

    /// The person has changed what is shown, so the rows may go where they belong.
    pub fn let_go(&mut self) {
        self.held_at = None;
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
            Line { text: String::new(), runs: Vec::new(), skip: 0, wrapped: None, fill: TEXT, sign: None };
        for index in first.item..end {
            let skip = if index == first.item { first.row } else { 0 };
            let gap = self.gap_before(index);
            for row in skip..gap {
                rows.push(Row { row, line: &BLANK, since: None, item: index, undo: None, moment: None });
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
            let (Moment::Proved { since } | Moment::WentBack { since, .. }) = moment;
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

    /// The last prompt, and what was said to it so far.
    pub fn last_exchange(&self) -> Option<(String, String)> {
        let at = self.items.iter().rposition(|item| item.body.is_prompt())?;
        let Body::Prompt { text, .. } = &self.items[at].body else { return None };
        let said = self.items[at..].iter().rev().find_map(|item| match &item.body {
            Body::Answer(document) => Some(document.source().trim()).filter(|said| !said.is_empty()),
            _ => None,
        });
        Some((text.clone(), said.unwrap_or_default().to_owned()))
    }

    /// What the tool that runs now does: `Reading`.
    pub fn at_work(&self) -> Option<&'static str> {
        self.items.iter().rev().take(256).find_map(|item| match &item.body {
            Body::Tool(tool) if tool.is_running() && !tool.is_own => Some(match tool.verb.as_str() {
                "Read" => "Reading",
                "Edit" | "Write" => "Editing",
                "Find" | "Search" | "Web" | "Fetch" => "Searching",
                "Run" => "Running a command",
                _ => "Working",
            }),
            _ => None,
        })
    }

    /// The files that were read or changed last, the newest first and each once.
    pub fn files_in_hand(&self, most: usize) -> Vec<String> {
        let mut files: Vec<String> = Vec::new();
        for item in self.items.iter().rev() {
            if let Body::Tool(tool) = &item.body
                && matches!(tool.verb.as_str(), "Read" | "Edit" | "Write")
                && files.len() < most
                && !files.contains(&tool.object)
            {
                files.push(tool.object.clone());
            }
        }
        files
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

    /// A call that printed or changed something.
    pub fn call(&self, item: usize) -> Option<&Tool> {
        match &self.items.get(item)?.body {
            Body::Tool(tool) if !matches!(tool.detail, Detail::None) => Some(tool),
            _ => None,
        }
    }

    /// Where all of them stand.
    pub fn calls(&self) -> impl Iterator<Item = usize> {
        (0..self.items.len()).filter(|item| self.call(*item).is_some())
    }

    pub fn call_beside(&self, from: usize, to: Direction) -> Option<usize> {
        let is_one = |index: &usize| self.call(*index).is_some();
        match to {
            Direction::Up => (0..from.min(self.items.len())).rev().find(is_one),
            Direction::Down => (from + 1..self.items.len()).find(is_one),
        }
    }

    /// The call to show when somebody wants to read more: of those before their eyes (`seen`) the last that
    /// says there is more, or else the newest that doesn't show all it has.
    pub fn call_to_read(&self, seen: &[usize]) -> Option<usize> {
        let all = self.view == View::Verbose;
        let is_cut = |item: &&usize| self.call(**item).is_some_and(|tool| tool.is_cut(all));
        let has_more = |item: &usize| self.call(*item).is_some_and(|tool| tool.has_more(all, self.size.0));
        seen.iter().filter(is_cut).max().copied().or_else(|| (0..self.items.len()).rev().find(has_more))
    }

    pub fn prompt(&self, from: usize, to: Direction) -> Option<usize> {
        let is_prompt = |index: &usize| self.items[*index].body.is_prompt();
        match to {
            Direction::Up => (0..from.min(self.items.len())).rev().find(is_prompt),
            Direction::Down => (from + 1..self.items.len()).find(is_prompt),
        }
    }

    pub fn is_prompt(&self, item: usize) -> bool {
        self.items.get(item).is_some_and(|item| item.body.is_prompt())
    }

    /// The prompt of the turn that `item` belongs to, when `item` comes after it, and how many parts of the
    /// turn stand between the two.
    pub fn above(&self, item: usize) -> Option<(String, usize)> {
        if self.items.get(item)?.body.is_prompt() {
            return None;
        }
        let from = self.prompt(item, Direction::Up)?;
        let Body::Prompt { text, .. } = &self.items[from].body else { return None };
        let parts = self.items[from + 1..item].iter().filter(|item| !item.is_hidden).count();
        Some((text::prose(text.trim()).replace('\n', " "), parts))
    }

    /// What the turn that goes on has changed so far, or else the last one that changed something.
    pub fn changed(&self, works: bool) -> Option<FileCount> {
        let mut files = Vec::new();
        let now = self.items.iter().rev().take_while(|item| works && !item.body.is_prompt());
        for item in now {
            if let Body::Tool(tool) = &item.body
                && let Detail::Diff(diff) = &tool.detail
                && tool.state == State::Done
                && !files.contains(&&diff.path)
            {
                files.push(&diff.path);
            }
        }
        if !files.is_empty() {
            return Some(FileCount { changed: files.len() as u64, ..FileCount::default() });
        }
        self.items.iter().rev().find_map(|item| item.body.files())
    }

    /// The head of the window says what the last turn changed, or it can't.
    pub fn set_head(&mut self, has_head: bool) {
        // Only the last one is told, and the one before may have been.
        let receipts = self.items.iter_mut().rev().filter(|item| item.body.files().is_some());
        for (item, tells) in receipts.zip([has_head, false]) {
            item.tell(if tells { Told::Above } else { Told::Here });
        }
    }

    /// The last thing is the receipt of a turn that changed files.
    pub fn offers_undo(&self) -> bool {
        self.items.last().is_some_and(|item| item.body.files().is_some())
    }

    /// What was sent last, with what in it was pasted.
    pub fn last_prompt(&self) -> Option<Words> {
        self.items.iter().rev().find_map(|item| match &item.body {
            Body::Prompt { text, brought, .. } => Some(Words::with(text.clone(), brought.clone())),
            _ => None,
        })
    }

    /// The prompts of the session, each with its number, the newest first.
    pub fn prompts(&self) -> impl Iterator<Item = (u64, &str)> {
        self.items.iter().rev().filter_map(|item| match &item.body {
            Body::Prompt { text, .. } => Some((item.seq, text.as_str())),
            _ => None,
        })
    }

    /// Where a turn stands that is named by any of its prompts, or without a number the last one whose changes are
    /// still there.
    pub fn turn(&self, turn: Option<usize>) -> Found {
        let mut spans = Vec::new();
        let (mut open, mut prompts, mut is_named, mut has_edits) = (None, 0, false, false);
        for item in &self.items {
            match &item.body {
                Body::Prompt { .. } => {
                    open.get_or_insert(item.seq);
                    prompts += 1;
                    is_named |= turn == Some(prompts);
                }
                Body::Tool(tool) => has_edits |= matches!(tool.detail, Detail::Diff(_)),
                Body::Receipt { receipt, told, .. } => {
                    let has_changes = has_edits || receipt.files != FileCount::default();
                    if let Some(from) = open.take()
                        && (is_named || turn.is_none() && has_changes)
                    {
                        spans.push(((from, Some(item.seq)), has_changes && *told == Told::Undone));
                    }
                    (is_named, has_edits) = (false, false);
                }
                _ => {}
            }
        }
        if let Some(from) = open.filter(|_| is_named || turn.is_none() && has_edits) {
            spans.push(((from, None), false));
        }
        match spans.iter().rfind(|(_, is_undone)| !is_undone) {
            Some((span, _)) => Found::At(*span),
            None if spans.is_empty() => Found::Nothing,
            None => Found::Undone,
        }
    }

    /// The edits of a turn as they were made, one file each.
    pub fn edits_in(&self, (from, until): Span) -> Vec<Changed> {
        let mut files: Vec<Changed> = Vec::new();
        for item in &self.items {
            let is_in = item.seq >= from && until.is_none_or(|until| item.seq < until);
            let Body::Tool(tool) = &item.body else { continue };
            if let Detail::Diff(diff) = &tool.detail
                && is_in
                && !tool.call_id.is_empty()
            {
                let verb = if diff.removed == 0 && tool.verb == "Write" { "New" } else { "Edit" };
                // One file is one row, however often it was edited.
                match files.iter_mut().find(|file| file.diff.path == diff.path) {
                    Some(file) if !file.is_private => file.diff.follow(diff),
                    Some(_) => {}
                    None => files.push(Changed::new(verb, diff.clone(), false)),
                }
            }
        }
        files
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
        // From here on it is as the person wants it.
        self.peeked.take_if(|peeked| peeked.item == item);
        let Some(Item { body, rows, calls, is_unfolded, .. }) = self.items.get_mut(item) else {
            return false;
        };
        match body {
            Body::Prompt { open, .. } if calls.is_some() => {
                *is_unfolded = !*is_unfolded;
                (*open, *rows) = (*is_unfolded, None);
                self.fold();
                return true;
            }
            Body::Tool(tool) if !matches!(tool.detail, Detail::None) => {
                tool.open = Some(match tool.detail {
                    _ if all || tool.fold != Fold::Not => !tool.is_open(all),
                    // A change that is shown in part opens all the way first.
                    Detail::Diff(ref diff) if tool.open.is_none() => diff.len() > DIFF_PREVIEW,
                    Detail::Output(ref printed) if tool.open.is_none() && tool.is_own => {
                        printed.before(OWN_PREVIEW) != Hidden::Nothing
                    }
                    _ => !tool.is_open(all),
                });
            }
            Body::Prompt { told, open, .. } if all && !told.is_empty() => *open = !*open,
            Body::Thinking { open, .. } => *open = Some(!open.unwrap_or(all)),
            Body::Receipt { receipt, open, .. } if receipt::hides(receipt) => {
                *open = Some(!open.unwrap_or(all));
            }
            _ => return false,
        }
        *rows = None;
        true
    }

    /// Open an item for as long as a search shows a place in it. False when there is no more of it.
    fn peek(&mut self, item: usize) -> bool {
        let Some(Item { body, rows, is_hidden, .. }) = self.items.get_mut(item) else { return false };
        let open = match body {
            Body::Tool(tool) if !matches!(tool.detail, Detail::None) && tool.open != Some(true) => {
                tool.open.replace(true)
            }
            Body::Thinking { open, .. } if *open != Some(true) => open.replace(true),
            Body::Prompt { told, open, .. } if !told.is_empty() && !*open => {
                *open = true;
                Some(false)
            }
            _ => return false,
        };
        *rows = None;
        self.peeked = Some(Peeked { item, open, is_hidden: std::mem::take(is_hidden) });
        true
    }

    /// The search goes on or is over, so what it has opened is as it was before.
    pub fn close_peeked(&mut self) {
        let Some(peeked) = self.peeked.take() else { return };
        let Some(Item { body, rows, is_hidden, .. }) = self.items.get_mut(peeked.item) else { return };
        match body {
            Body::Tool(tool) => tool.open = peeked.open,
            Body::Thinking { open, .. } => *open = peeked.open,
            Body::Prompt { open, .. } => *open = false,
            _ => return,
        }
        (*rows, *is_hidden) = (None, peeked.is_hidden);
    }

    /// Show the place number `nth` of a word in an item, opening the item when it hides there. Gives its row.
    pub fn show_word(&mut self, item: usize, wanted: &str, nth: usize) -> Option<usize> {
        if self.peeked.as_ref().is_some_and(|peeked| peeked.item != item) {
            self.close_peeked();
        }
        let is_folded = self.view == View::Focus && self.items.get(item).is_some_and(|item| item.is_hidden);
        if let Some(prompt) = self.prompt(item, Direction::Up).filter(|_| is_folded) {
            self.toggle(prompt);
        }
        let place = |transcript: &mut Self| {
            transcript.height(item);
            let rows: Vec<Line> = transcript.items.get(item)?.rows().cloned().collect();
            Some(find::places(&rows, wanted)).filter(|places| !places.is_empty())
        };
        let mut places = place(self);
        // Some of it may be left out of its rows.
        if places.as_ref().is_none_or(|places| places.len() < self.places(item, wanted)) && self.peek(item) {
            places = place(self);
        }
        let Some(places) = places else {
            self.show(item);
            return None;
        };
        let row = places.row(nth.min(places.len() - 1))?;
        self.show_row(item, row);
        Some(self.gap_before(item) + row)
    }

    #[cfg(test)]
    fn holds(&self, item: usize, wanted: &str) -> bool {
        self.places(item, wanted) > 0
    }

    /// How often this stands in an item, also where the item doesn't show it. A thought that is over is no part of the
    /// conversation, unless the view has it.
    pub fn places(&self, item: usize, wanted: &str) -> usize {
        let count = |text: &str| search::count(text, wanted);
        self.items.get(item).map_or(0, |item| match &item.body {
            Body::Prompt { text, told, .. } => {
                // Words between the program and the model are shown only in this view.
                let is_shown = self.view == View::Verbose;
                count(text) + told.iter().filter(|_| is_shown).map(|told| count(told)).sum::<usize>()
            }
            Body::Thinking { .. } if item.is_hidden && self.view == View::Normal => 0,
            Body::Thinking { .. } | Body::Note { .. } | Body::Answer(_) => count(&item.words()),
            Body::Tool(tool) => {
                count(&tool.object)
                    + match &tool.detail {
                        Detail::None => 0,
                        Detail::Output(printed) => count(&printed.text),
                        Detail::Diff(diff) => diff.places(wanted),
                    }
            }
            Body::Receipt { .. } | Body::WentBack { .. } => 0,
            Body::Todos(todos) => todos.iter().map(|todo| count(&todo.text)).sum(),
        })
    }

    /// What an item is, in words, and its text as it was written.
    pub fn source(&self, item: usize) -> Option<(&'static str, String)> {
        let item = self.items.get(item)?;
        Some(match &item.body {
            Body::Prompt { .. } => ("the prompt", item.words().into_owned()),
            Body::Answer(_) => ("the answer", item.words().into_owned()),
            Body::Thinking { .. } => ("the thought", item.words().into_owned()),
            Body::Note { .. } => ("the line", item.words().into_owned()),
            Body::Tool(tool) => match &tool.detail {
                Detail::None => ("the line", tool.object.clone()),
                Detail::Output(printed) => ("the output", text::output(&printed.text).into_owned()),
                Detail::Diff(diff) => ("the change", diff.to_text()),
            },
            Body::Todos(todos) => {
                let line = |todo: &Todo| {
                    let mark = if todo.status == TodoStatus::Done { "x" } else { " " };
                    format!("- [{mark}] {}\n", todo.text)
                };
                ("the plan", todos.iter().map(line).collect())
            }
            Body::Receipt { receipt, ms, told, .. } => {
                let mut rows = Vec::new();
                receipt::rows(receipt, *ms, (true, *told), 80, &mut rows);
                ("the receipt", rows.iter().skip(1).map(|row| format!("{}\n", row.text)).collect())
            }
            Body::WentBack { back, .. } => ("the line", rows::went_back(back).text),
        })
    }

    /// The code in an answer, all blocks of it, exactly as written.
    pub fn code(&mut self, item: usize) -> Option<String> {
        let item = self.items.get_mut(item)?;
        item.read();
        match &item.body {
            Body::Answer(document) => document.code(),
            Body::Tool(tool) if tool.verb == "Run" => Some(tool.object.clone()),
            _ => None,
        }
    }

    /// The first web address or file that an item names.
    pub fn address(&mut self, item: usize) -> Option<String> {
        self.items.get(item)?;
        self.height(item);
        match &self.items[item].body {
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
            if matches!(item.body, Body::Thinking { .. }) {
                continue;
            }
            let Some((_, text)) = self.source(index) else { continue };
            let text = text.trim_end();
            match &item.body {
                Body::Prompt { .. } => {
                    out.extend(text.lines().map(|line| format!("> {line}\n")));
                }
                Body::Answer(_) | Body::Note { .. } | Body::WentBack { .. } | Body::Todos(_) => {
                    out.push_str(text)
                }
                Body::Thinking { .. } => {}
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

    /// What it thinks right now, or thought last.
    pub fn last_thought(&self) -> Option<&str> {
        let last = self
            .items
            .iter()
            .rfind(|item| matches!(&item.body, Body::Thinking { text, .. } if !text.trim().is_empty()))?;
        // Its end is what counts, and of an earlier session only the beginning is here.
        match &last.body {
            Body::Thinking { text, .. } if last.rest.is_none() => Some(text.trim()),
            _ => None,
        }
    }

    /// An agent has begun. The row of the call that asked for one with this name says who works on it. Of several with
    /// one name each is taken once, in their order. Gives the number of the event that the call came with.
    pub fn agent_began(&mut self, name: &str, worker: Worker) -> Option<u64> {
        let asks = |item: &Item| matches!(&item.body, Body::Tool(tool) if tool.verb == "Agent" && tool.object == name);
        let is_free = |item: &Item| matches!(&item.body, Body::Tool(tool) if tool.is_running() && tool.worker.is_none());
        // Those that were asked for together stand near the end.
        let near = self.items.len().saturating_sub(256);
        let next = self.items[near..].iter().position(|item| asks(item) && is_free(item)).map(|at| near + at);
        let at = next.or_else(|| self.items.iter().rposition(asks))?;
        let item = &mut self.items[at];
        if let Body::Tool(tool) = &mut item.body
            && tool.worker.is_none()
        {
            (tool.worker, item.rows) = (Some(worker), None);
        }
        Some(item.seq)
    }

    /// The names of the models are known now, by what requests call them.
    pub fn name_models(&mut self, titles: &HashMap<String, String>) {
        for item in &mut self.items {
            if let Body::Tool(tool) = &mut item.body
                && let Some(worker) = &mut tool.worker
                && let Some(title) = titles.get(&worker.model).filter(|title| **title != worker.title)
            {
                worker.title.clone_from(title);
                item.rows = None;
            }
        }
    }

    /// The answers with text from the last one back, and whether each is complete.
    pub fn answers(&self) -> impl Iterator<Item = (String, bool)> {
        self.items.iter().enumerate().rev().filter_map(|(index, item)| match &item.body {
            Body::Answer(document) if !document.source().trim().is_empty() => {
                Some((item.words().into_owned(), index < self.live_from))
            }
            _ => None,
        })
    }

    /// The same, as far as it is here. Asked for with every frame.
    pub fn said_last(&self) -> Option<&str> {
        self.items.iter().rev().find_map(|item| match &item.body {
            Body::Answer(document) => Some(document.source()).filter(|said| !said.trim().is_empty()),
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

    /// Blank rows before an item. Rows of the ledger stand together; a prompt opens a chapter.
    fn gap_before(&self, index: usize) -> usize {
        if self.items[index].is_hidden {
            return 0;
        }
        let Some(before) = self.before(index).map(|index| &self.items[index]) else { return 0 };
        let height = before.rows.as_ref().map_or(0, |(_, rows)| rows.len());
        rows::gap(&before.body, height, &self.items[index].body)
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

impl Item {
    fn tell(&mut self, now: Told) {
        if let Body::Receipt { told, .. } = &mut self.body
            && *told != now
        {
            (*told, self.rows) = (now, None);
        }
    }

    fn new(seq: u64, body: Body) -> Self {
        let (is_hidden, is_asked_for, is_unfolded) = (false, false, false);
        Self { seq, body, rest: None, rows: None, is_hidden, is_asked_for, calls: None, is_unfolded }
    }

    /// Have all its words here: somebody looks at them now.
    fn read(&mut self) {
        let Some(rest) = self.rest.take() else { return };
        match &mut self.body {
            Body::Answer(document) => *document = Document::new(&rest.words(self.seq, document.source())),
            Body::Thinking { text, .. } => *text = rest.words(self.seq, text),
            _ => return,
        }
        self.rows = None;
    }

    /// The same words, for a look that keeps nothing.
    fn words(&self) -> Cow<'_, str> {
        let words = match &self.body {
            Body::Answer(document) => document.source(),
            Body::Prompt { text, .. } | Body::Thinking { text, .. } | Body::Note { text, .. } => text,
            _ => "",
        };
        self.rest.as_ref().map_or(Cow::Borrowed(words), |rest| Cow::Owned(rest.words(self.seq, words)))
    }

    /// The usual view has no row for what was thought. While it is thought, the row that says what goes on has it. Nor
    /// has it one for a call that the model has sent again.
    fn hide_aside(&mut self, view: View) {
        let is_aside = match &self.body {
            Body::Thinking { .. } => true,
            Body::Tool(tool) => tool.no_call == Some(NoCall::Settled),
            _ => false,
        };
        self.is_hidden |= view == View::Normal && is_aside;
    }

    /// Lay out if needed, with `all` there is to see; returns the height.
    fn layout(&mut self, width: usize, all: bool) -> usize {
        self.read();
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
            Body::WentBack { back, since } => Some(Moment::WentBack { back: *back, since: *since }),
            _ => None,
        }
    }

    fn running_since(&self) -> Option<u64> {
        match &self.body {
            Body::Tool(tool) => tool.clock(),
            _ => None,
        }
    }
}

impl Body {
    fn is_prompt(&self) -> bool {
        matches!(self, Self::Prompt { .. })
    }

    /// Of a receipt: what the turn has changed, unless that was taken back.
    fn files(&self) -> Option<FileCount> {
        match self {
            Self::Receipt { told: Told::Undone, .. } => None,
            Self::Receipt { receipt, .. } => {
                Some(receipt.files).filter(|files| *files != FileCount::default())
            }
            _ => None,
        }
    }
}

/// The last sentence that is finished and says something. One that is still being written changes with every word.
/// `has_begin` when the text isn't the end of a longer one.
fn last_sentence(text: &str, has_begin: bool) -> Option<&str> {
    let says = |sentence: &&str| sentence.split_whitespace().count() >= 3 || sentence.chars().count() >= 16;
    let is_end = |(at, sign): &(usize, char)| match sign {
        '\n' | '。' | '！' | '？' => true,
        '.' | '!' | '?' => text[at + 1..].starts_with(char::is_whitespace),
        _ => false,
    };
    let mut ends = text.char_indices().rev().filter(is_end).map(|(at, sign)| at + sign.len_utf8());
    let mut end = ends.next()?;
    for before in ends {
        if let Some(sentence) = Some(text[before..end].trim()).filter(says) {
            return Some(sentence);
        }
        end = before;
    }
    Some(text[..end].trim()).filter(says).filter(|_| has_begin)
}

/// The parts of a prompt that the person wrote, without those the program puts beside them.
pub(crate) fn own_parts(parts: &[Part]) -> Vec<&Part> {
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
        Part::Text { text } => Some(without_marks(text)),
        _ => None,
    });
    notes.collect()
}

fn without_marks(text: &str) -> String {
    let text = text.trim_start_matches(PROGRAM_NOTE).trim();
    let text = text.trim_end_matches("</program-note>").trim();
    let note = text.lines().filter(|line| !is_mark(line)).collect::<Vec<_>>().join("\n");
    match note.strip_prefix("From a hook of the person: ") {
        Some(body) => format!("From a hook: {body}"),
        None => note,
    }
}

const REPORT: (&str, &str) = ("<agent-report", "</agent-report>");
/// Tells the model whose words a note is. A person sees that from where it stands.
const WHOSE: &str = "(This is from the program, not from the person.)";

/// A line of ours around what somebody else wrote.
fn is_mark(line: &str) -> bool {
    line == WHOSE || line == REPORT.1 || line.starts_with(REPORT.0) && line.ends_with('>')
}

/// What an agent reported. The facts, the marks and the advice around it are for the model.
pub fn report_of(text: &str) -> &str {
    let report = text.split_once(REPORT.0).and_then(|(_, rest)| Some(rest.split_once(">\n")?.1));
    match report {
        Some(report) => report.split_once(REPORT.1).map_or(report, |(report, _)| report).trim_end(),
        None => match text.rsplit_once("\n\nTo ") {
            Some((facts, advice)) if advice.contains("call Task") => facts,
            _ => text,
        },
    }
}

impl Tool {
    fn new(call: &ToolCall, title: &str, folder: &str) -> Self {
        let (verb, object) = describe(call, title, folder);
        Self {
            call_id: call.id.clone(),
            verb,
            object,
            state: State::Waiting,
            result: Line::default(),
            detail: Detail::None,
            refused: None,
            is_declined: false,
            answer: None,
            open: None,
            fold: Fold::Not,
            is_own: false,
            is_long: false,
            worker: None,
            script: None,
            no_call: None,
        }
    }

    /// Since when it has been working. While it waits for the person it isn't.
    pub fn clock(&self) -> Option<u64> {
        match self.state {
            State::Running { since } if self.answer.is_none() => Some(since),
            _ => None,
        }
    }

    /// A command, an agent, or a call of somebody's server, which has its name in front.
    fn can_go_on(&self) -> bool {
        matches!(&*self.verb, "Run" | "Agent") || self.verb == "Use" && self.object.contains(" › ")
    }

    fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    pub fn is_open(&self, all: bool) -> bool {
        let is_change = matches!(self.detail, Detail::Diff(_)) && self.fold == Fold::Not;
        // With a no only what the person wrote is there.
        let is_no = self.is_declined || self.answer.is_some_and(|answer| answer != "answered");
        let is_usually = self.is_own || is_change || is_no || self.state == State::Failed;
        self.open.unwrap_or(all || is_usually)
    }

    /// Not all that it printed or changed is in the conversation, or not all of each line.
    fn has_more(&self, all: bool, width: usize) -> bool {
        let margin = self.margin(width).width();
        let is_wide = |text: &str| {
            text.trim_end().rsplit('\n').take(OWN_PREVIEW).any(|line| text::width(line) + margin > width)
        };
        !self.is_open(all)
            || self.is_cut(all)
            || self.is_running()
            || matches!(&self.detail, Detail::Output(printed) if is_wide(&printed.text))
    }

    /// `Run cargo test`, or only the command when the person ran it.
    pub fn title(&self) -> String {
        if self.is_own { self.object.clone() } else { format!("{} {}", self.verb, self.object) }
    }

    /// Lines and bytes of what was printed or changed.
    pub fn size(&self) -> (usize, usize) {
        match &self.detail {
            Detail::None => (0, 0),
            Detail::Output(printed) => (printed.lines(), printed.text.len()),
            Detail::Diff(diff) => (diff.len(), 0),
        }
    }

    fn finish(&mut self, result: &ToolResult, ms: u64, display: Option<&Value>) {
        let has_begun = self.state != State::Waiting;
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
        let output = if self.verb == "Agent" { report_of(&output).to_owned() } else { output };
        let shown = |key: &str| display.and_then(|display| display.get(key)).and_then(Value::as_str);
        // What the model reads there also says how it goes on, and that is nothing for a person.
        let words = shown("words").map(str::to_owned);
        let output = words.unwrap_or(output);
        self.result = match shown("summary") {
            Some(summary) => {
                let is_new = summary.starts_with('+') && !summary.contains(' ');
                Line::new(&one_line(summary), if is_new { GOOD } else { SOFT })
            }
            None => self.summary(&output, ms),
        };
        if let Some(unified) = shown("diff") {
            let diff = Diff::parse(shown("path").unwrap_or(&self.object), unified);
            self.result = diff.summary();
            self.detail = Detail::Diff(diff);
        } else if !output.trim().is_empty() {
            // Shell output carries display data even on failure. Agents and MCP servers supply their own text.
            self.detail =
                if result.is_error && display.is_none() && !matches!(self.verb.as_str(), "Agent" | "Use") {
                    Detail::Output(Printed::message(&output))
                } else {
                    Detail::output(&output, display)
                };
        }
        let answer = self.answer.or((self.is_declined && result.is_error).then_some("declined"));
        if display.and_then(|display| display.get("never_ran")).is_some_and(|never| never == true) {
            let what = if self.verb == "Ask" { "asking again" } else { "trying again" };
            (self.state, self.result) = (State::Done, Line::new(what, SOFT));
            (self.no_call, self.detail) =
                (Some(NoCall::TriesAgain), Detail::Output(Printed::message(&output)));
        } else if display.and_then(|display| display.get("held_back")).is_some_and(|held| held == true) {
            // The person wanted to be read first, so nothing went wrong.
            (self.state, self.result, self.detail) = (State::Done, Line::new("not run", SOFT), Detail::None);
        } else if let Some(answer) = answer {
            (self.state, self.result) = (State::Done, Line::new(answer, SOFT));
            // What the model is told isn't for the person. Their own words are.
            let words = output.split_once("They said: ").filter(|_| result.is_error).map(|(_, words)| words);
            if answer != "answered" {
                self.detail = words.map_or(Detail::None, |words| Detail::output(words, None));
            }
        } else if let Some(reason) = &self.refused {
            self.result = Line::new("not allowed", BAD);
            self.detail = Detail::Output(Printed::message(reason));
        } else if display.and_then(|display| display.get("stopped")).is_some_and(|stopped| stopped == true) {
            // Somebody wanted that, so nothing went wrong.
            (self.state, self.result) = (State::Done, stopped(has_begun.then_some(ms)));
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
}

impl Detail {
    fn output(output: &str, display: Option<&Value>) -> Self {
        Self::Output(Printed::new(output, display))
    }

    fn size(&self) -> usize {
        match self {
            Self::Output(printed) => printed.text.len(),
            Self::None | Self::Diff(_) => 0,
        }
    }
}

/// What the person stopped, whoever had begun it. Without a time it hadn't begun.
fn stopped(ms: Option<u64>) -> Line {
    let words =
        ms.map_or("stopped before it ran".to_owned(), |ms| format!("stopped after {}", format::took(ms)));
    Line::new(&words, WARN)
}

/// The last `most` bytes, or a few less.
pub fn end_of(text: &str, most: usize) -> &str {
    let from = (text.len().saturating_sub(most)..=text.len()).find(|at| text.is_char_boundary(*at));
    &text[from.unwrap_or(0)..]
}

/// A command longer than this is in the session's file.
const LONGEST_SCRIPT: usize = 64 * 1024;

/// The command, when its first line isn't all of it.
fn script_of(command: &str) -> Option<String> {
    let command = command.trim();
    (command.contains('\n') && command.len() <= LONGEST_SCRIPT).then(|| command.to_owned())
}

pub fn one_line(text: &str) -> String {
    let text = text::exact(text.trim());
    match text.split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end().trim_end_matches('\\').trim_end()),
        None => text.into_owned(),
    }
}

/// What a tool does, in one word, and to what.
/// What changed, as a title and a row for each file.
pub fn changes(files: Vec<Changed>) -> (String, Vec<Tool>) {
    let sum = |count: fn(&Diff) -> usize| files.iter().map(|file| count(&file.diff)).sum::<usize>();
    let (added, removed) = (sum(|diff| diff.added), sum(|diff| diff.removed));
    let count = format::plural(files.len(), "file", "files");
    // A few lines are read at once. Many are a list to choose from.
    let is_open = added + removed <= MOST_OPEN;
    let row = |Changed { verb, diff, is_binary, is_private }: Changed| Tool {
        call_id: String::new(),
        verb: verb.to_owned(),
        object: diff.path.clone(),
        state: State::Done,
        result: match (is_private, is_binary) {
            (true, _) => Line::new("may hold secrets, not shown", SOFT),
            (_, true) => Line::new("not text", SOFT),
            _ => diff.summary(),
        },
        detail: if diff.hunks.is_empty() { Detail::None } else { Detail::Diff(diff) },
        refused: None,
        is_declined: false,
        answer: None,
        open: Some(is_open),
        fold: Fold::Not,
        is_own: false,
        is_long: false,
        worker: None,
        script: None,
        no_call: None,
    };
    (format!("{count}, +{added} −{removed}"), files.into_iter().map(row).collect())
}

/// What a plan is about: its first line with words, without the signs of a heading.
fn heading(plan: &str) -> String {
    let line = plan.lines().map(|line| line.trim_start_matches(['#', ' '])).find(|line| !line.is_empty());
    one_line(line.unwrap_or_default())
}

/// Which part of a file is wanted, in the words of the tool.
fn part_of(arguments: &Value) -> String {
    let number = |name: &str| arguments.get(name).and_then(Value::as_u64).filter(|number| *number > 0);
    match (arguments.get("pages").and_then(Value::as_str), number("offset"), number("limit")) {
        (Some(pages), ..) => format!(" pages {}", one_line(pages)),
        (None, Some(from), Some(count)) => format!(" lines {from}-{}", from.saturating_add(count - 1)),
        (None, Some(from), None) => format!(" from line {from}"),
        (None, None, _) => String::new(),
    }
}

/// In a session that works in `folder`.
pub fn describe(call: &ToolCall, title: &str, folder: &str) -> (String, String) {
    let arguments: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    let argument = |names: &[&str]| {
        names.iter().find_map(|name| arguments.get(name).and_then(Value::as_str)).map(one_line)
    };
    let (verb, object) = match call.name.as_str() {
        "Read" => ("Read", argument(&["file_path", "path"]).map(|path| path + &part_of(&arguments))),
        "Write" => ("Write", argument(&["file_path", "path"])),
        "Edit" => ("Edit", argument(&["file_path", "path"])),
        "Glob" => ("Find", argument(&["pattern"])),
        "Grep" => ("Search", argument(&["pattern"])),
        "Bash" => {
            let command = arguments.get("command").and_then(Value::as_str);
            ("Run", command.map(|command| one_line(without_cd(command, folder))))
        }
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
    use blinkcode_protocol::report::Check;

    use super::*;

    fn text(transcript: &mut Transcript) -> String {
        transcript.view(60, 100).iter().map(|row| format!("{}\n", row.line.text.trim_end())).collect()
    }

    /// While there is a goal, the line with which an agent ends its answer never comes to the screen, not even the
    /// begin of it. Without one everything stands there as it is.
    #[test]
    fn the_mark_of_a_goal_is_not_shown() {
        for (answer, shown, other) in [
            ("All pass.\n\n**GOAL: reached**", "All pass.", "GOAL"),
            ("Go on:\nG is the last letter\nG", "G is the last letter", "GOAL"),
        ] {
            let mut transcript = Transcript { hides_mark: true, ..Transcript::default() };
            for letter in answer.chars() {
                transcript.text_delta(&letter.to_string(), 0);
                let screen = text(&mut transcript);
                assert!(!screen.contains("**") && !screen.contains(other), "{screen}");
            }
            transcript.message(&Message::assistant(answer), 1);
            let screen = text(&mut transcript);
            assert!(screen.contains(shown) && !screen.contains(other), "{screen}");
            assert_eq!(screen.trim_end().ends_with('G'), answer.ends_with('G'), "{screen}");
        }
        let mut transcript = Transcript { hides_mark: true, ..Transcript::default() };
        transcript.message(&Message::assistant("GOAL: open"), 0);
        assert_eq!(text(&mut transcript).trim(), "");
        transcript.hides_mark = false;
        transcript.message(&Message::assistant("GOAL: open"), 0);
        assert_eq!(text(&mut transcript).trim(), "GOAL: open");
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
    fn a_row_and_a_receipt_leave_out_the_way_into_the_folder_of_the_session() {
        let mut transcript = Transcript::default();
        transcript.set_folder("/work/shop");
        let command = "cd /work/shop && make test";
        let arguments = serde_json::json!({"command": command}).to_string();
        let call = ToolCall { id: "c".into(), name: "Bash".into(), arguments };
        let access =
            Access::Execute { command: command.into(), cwd: "/work/shop".into(), unconfined_reason: None };
        transcript.tool_started(&call, &access, command, 1);
        let check =
            |command: &str| Check { command: command.into(), exit_code: 0, summary: None, duration_ms: None };
        let checks = vec![check(command), check("cd /work/other && make")];
        transcript.receipt(Receipt { checks, ..Receipt::default() }, 5, 6);
        let shown = text(&mut transcript);
        assert_eq!(shown.matches("make test").count(), 2, "{shown}");
        assert!(!shown.contains("/work/shop") && shown.contains("cd /work/other && make"), "{shown}");
    }

    #[test]
    fn an_empty_answer_says_so() {
        for answer in ["", "\n\n\n", "   "] {
            let mut transcript = Transcript::default();
            transcript.text_delta(answer, 0);
            transcript.message(&Message::assistant(answer), 1);
            assert_eq!(text(&mut transcript), "The model returned no answer\n");
        }
    }

    /// TUI-054
    #[test]
    fn an_open_fence_ends_with_its_message() {
        let mut transcript = Transcript::default();
        transcript.text_delta("```rust\nfn main() {", 0);
        transcript.message(&Message::assistant("```rust\nfn main() {"), 1);
        transcript.message(&Message::user("go on"), 2);
        assert_eq!(text(&mut transcript), "fn main() {\n\ngo on\n");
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
        transcript.show_word(60, "line 250", 0);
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
        assert!(!shown.contains("Sent to the model") && !shown.contains("The hook said no"), "{shown}");
        assert_eq!(transcript.told().collect::<Vec<_>>(), ["The hook said no\nand more"; 2]);
        let last = transcript.items.len() - 1;
        assert!(!transcript.holds(last, "hook said") && !transcript.toggle(last), "nothing to open");
        transcript.set_view(View::Verbose);
        assert!(transcript.holds(last, "hook said") && transcript.toggle(last));
        let opened = text(&mut transcript);
        assert_eq!(
            opened.matches("Sent to the model\n  The hook said no\n  and more\n").count(),
            2,
            "{opened}"
        );
        assert!(shown.contains("\ngo on\n") && !shown.contains("program-note"), "{shown}");
        // A view that leaves out the calls opens them with the same key.
        let call =
            ToolCall { id: "c".into(), name: "Read".into(), arguments: r#"{"file_path":"c.rs"}"#.into() };
        transcript.tool_started(&call, &Access::None, "", 0);
        transcript.toggle(last);
        transcript.set_view(View::Focus);
        assert!(!text(&mut transcript).contains("Sent to the model"));
        for is_open in [true, false] {
            assert!(transcript.toggle(last));
            let shown = text(&mut transcript);
            assert_eq!(shown.contains("c.rs"), is_open, "{shown}");
            assert!(!shown.contains("Sent to the model"), "{shown}");
        }
        transcript.set_view(View::Normal);
        assert!(!shown.contains("Be careful"), "{shown}");
        assert!(shown.starts_with("fix it\n") && shown.contains("<environment>\nmine"), "{shown}");
        assert!(shown.contains("Read        src/a.rs\n") && shown.contains("/work/shopping/b.rs"), "{shown}");
    }

    #[test]
    fn a_refused_call_says_why() {
        let mut transcript = Transcript::default();
        let call =
            ToolCall { id: "c".into(), name: "Bash".into(), arguments: r#"{"command":"make"}"#.into() };
        transcript.refused(&call, "A rule of your company forbids `make`");
        transcript.tool_finished("c", &ToolResult::error("c", "denied"), 0, None);
        let shown = text(&mut transcript);
        assert!(
            shown.contains("not allowed") && shown.contains("A rule of your company forbids make"),
            "{shown}"
        );
    }

    /// 3N4: the preview and the full page agree, including when the command itself failed.
    #[test]
    fn tool_errors_show_code_but_output_is_literal() {
        for (name, display, shown) in [
            ("Write", None, "Use p4 edit main.rs"),
            ("Bash", Some(serde_json::json!({"exit_code": 1})), "Use `p4 edit main.rs`"),
            ("mcp__local__test", None, "Use `p4 edit main.rs`"),
        ] {
            let call = ToolCall { id: "c".into(), name: name.into(), arguments: "{}".into() };
            let mut tool = Tool::new(&call, "", "");
            tool.finish(&ToolResult::error("c", "Use `p4 edit main.rs`"), 0, display.as_ref());
            let (mut preview, mut full) = (Vec::new(), Vec::new());
            tool.rows(80, false, &mut preview);
            tool.whole(80, &crate::app::Rest::NotAsked, &mut full);
            for lines in [preview, full] {
                assert!(lines.iter().any(|line| line.text.contains(shown)), "{name}: {lines:?}");
            }
        }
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
