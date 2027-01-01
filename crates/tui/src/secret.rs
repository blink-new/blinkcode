//! The card for a key or a password that the agent asks for. Whoever gives it sees before that which
//! command gets it, where that command can send it, and for how long.
//!
//! What the agent says is marked as its words. The value stands only in the hidden field, and leaves
//! it once: as a [`Secret`] for the session, never in a command, a draft or a log.

use std::{borrow::Cow, path::PathBuf};

use blinkcode_protocol::{Keep, Reach, Secret};

use crate::{
    areas::{Area, Hit},
    choices::{self, Choice},
    field::Field,
    input::{Code, Key},
    look::{frame, signs},
    question::{Asker, Panel, with_waiting},
    style::{BAD, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
    whole::{Whole, with_hint},
};

const HINT: &str = " Type or paste it here";
const FILLED: &str = "Something is in it";
const NO_LENGTH: &str = "Its length isn't shown";
const SHORT: &str = "This is short. The agent could see it later if something else prints it";
const EMPTY: &str = "There is nothing in the field yet";
const TOO_LONG: &str = "That is too long for a secret, so nothing was pasted";
const NOT_TEXT: &str = "This has a character in it that no variable can hold";
const CHOOSE: &str = "Choose for how long";
const CHOOSE_FIRST: &str = "Choose first for how long it may have it";
/// How often the title, the field and the answers have a blank row between them, and the rows of the keys.
const GAPS: usize = 2;
const KEYS: usize = 2;

/// What the agent asks for, as the event says it.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    /// Of the variable.
    pub name: String,
    pub label: String,
    pub why: String,
    pub page: Option<String>,
    /// The whole command that gets it, as it will run.
    pub command: Option<String>,
    /// Where it runs. The yes counts there and nowhere else.
    pub cwd: Option<PathBuf>,
    pub reach: Option<Reach>,
    /// Why the rules ask about that command. The yes here answers this too.
    pub reason: Option<String>,
    pub destructive: bool,
    pub keep: Vec<Keep>,
}

#[derive(Debug)]
pub struct SecretCard {
    pub request_id: String,
    pub agent: Option<Asker>,
    wanted: Wanted,
    /// The field, once the person has opened it. Letters aren't for the card before.
    field: Option<Field>,
    /// The marked row. None while the person has to choose one before Enter gives anything.
    marked: Option<usize>,
    whole: Whole,
    /// What is wrong with what was typed.
    problem: Option<Cow<'static, str>>,
}

/// A value on its way to the session. Nothing that writes down what the screen does shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Given(pub Secret);

impl std::fmt::Debug for Given {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Given(hidden)")
    }
}

/// A row of the card, or a few that belong together.
struct Fact {
    rows: Vec<Line>,
    /// What of it has to be in sight while the value can be given, also in the smallest window. Empty when it can go.
    least: Vec<Line>,
    /// The ones with the highest go first.
    rank: u8,
}

/// What came of a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    Give(Given, Keep),
    /// The person said no.
    No,
    Open(String),
}

impl SecretCard {
    pub fn new(request_id: String, agent: Option<Asker>, wanted: Wanted) -> Self {
        let mut wanted = wanted;
        // Nothing else is opened, whatever the agent calls it.
        wanted.page = wanted.page.filter(|page| host(page).is_some());
        if wanted.keep.is_empty() {
            wanted.keep.push(Keep::Command);
        }
        Self {
            request_id,
            agent,
            wanted,
            field: None,
            marked: Some(0),
            whole: Whole::default(),
            problem: None,
        }
    }

    /// The last frame is on the terminal. True when the end of the command is there for the first time.
    pub fn shown(&mut self) -> bool {
        self.whole.shown()
    }

    pub fn is_end_new(&self) -> bool {
        self.whole.is_end_new()
    }

    pub fn end_is_in_frame(&self) -> bool {
        self.whole.end_is_in_frame()
    }

    /// Letters go into the field, whatever they are.
    pub fn is_typing(&self) -> bool {
        self.field.is_some()
    }

    /// The command can destroy something, or send the secret wherever it wants. Then Enter alone gives nothing.
    fn is_risky(&self) -> bool {
        self.wanted.destructive || self.wanted.reach == Some(Reach::Anywhere)
    }

    fn choices(&self) -> Vec<Choice> {
        if self.is_typing() {
            // Without a command nothing runs after the yes, so no answer may sound like that.
            let has_command = self.wanted.command.is_some();
            let label = |keep: &Keep| match (keep, has_command) {
                (Keep::Command, true) => "Give it to this command, once",
                (Keep::Session, true) => "Give it to this command until this session ends",
                (Keep::Project, true) => {
                    "Give it to this command in this project, and keep it in the keychain"
                }
                (Keep::Command, false) => "Keep it for one command",
                (Keep::Session, false) => "Keep it until this session ends",
                (Keep::Project, false) => "Keep it in the keychain, for this project",
            };
            return self.wanted.keep.iter().map(|keep| Choice::new(label(keep), "")).collect();
        }
        let mut out = vec![Choice::new("Type or paste it here", "")];
        if let Some(page) = &self.wanted.page {
            // The host is what decides where a browser goes, so it comes first and whole.
            let host = text::exact(host(page).unwrap_or_default()).into_owned();
            out.push(Choice::new(format!("Open the page of {host}"), ""));
        }
        out.push(Choice::new("Don't give it", "esc"));
        out
    }

    /// Mark the row that was clicked. False when there is none.
    pub fn mark(&mut self, row: usize) -> bool {
        let is_there = row < self.choices().len();
        if is_there {
            (self.marked, self.problem) = (Some(row), None);
        }
        is_there
    }

    pub fn begin_typing(&mut self) {
        if self.field.is_none() {
            self.field = Some(Field::secret());
            (self.marked, self.problem) = ((!self.is_risky()).then_some(0), None);
            // The field takes rows, and where the value can go has to stay in sight. A paste can come before
            // everything was read, and then the rest still has to be.
            if self.whole.is_read() {
                self.whole.go_to_end();
            }
        }
    }

    pub fn paste(&mut self, pasted: &str) {
        self.begin_typing();
        let fits = self.field.as_mut().is_some_and(|field| field.paste(pasted));
        self.problem = (!fits).then_some(TOO_LONG.into());
    }

    /// The session didn't take it, so the card stays, with an empty field.
    pub fn was_refused(&mut self, why: String) {
        self.begin_typing();
        self.problem = Some(why.into());
    }

    /// A key that counts. The value is in the answer and nowhere else afterwards.
    pub fn key(&mut self, key: Key) -> Option<Said> {
        let last = self.choices().len() - 1;
        match key.code {
            Code::PageUp | Code::PageDown => self.whole.scroll_page(key.code == Code::PageDown),
            Code::Up => {
                (self.marked, self.problem) = (Some(self.marked.map_or(0, |at| at.saturating_sub(1))), None)
            }
            Code::Down => {
                (self.marked, self.problem) = (Some(self.marked.map_or(0, |at| (at + 1).min(last))), None)
            }
            Code::Enter => return self.take(),
            // What was typed is gone, also from memory.
            Code::Escape if self.is_typing() => {
                (self.field, self.marked, self.problem) = (None, Some(0), None);
            }
            Code::Escape => return Some(Said::No),
            _ if let Some(field) = &mut self.field => {
                self.problem = None;
                field.key(key);
            }
            // Nobody knows what a secret begins with, so no letter and no number means anything else here.
            Code::Char(_) if !(key.ctrl || key.alt) => {
                self.begin_typing();
                return self.key(key);
            }
            _ => {}
        }
        None
    }

    /// Enter only reads on: before the end of the command was on the screen, and while somebody reads it again.
    fn reads_on(&self) -> bool {
        !self.whole.is_read() || self.is_typing() && !self.whole.is_at_end()
    }

    /// Take the marked answer, once all was read.
    pub fn take(&mut self) -> Option<Said> {
        if self.reads_on() {
            self.whole.scroll_page(true);
            return None;
        }
        let leaves = self.choices().len() - 1;
        let Some(field) = &mut self.field else {
            return match self.marked {
                Some(at) if at == leaves => Some(Said::No),
                Some(0) => {
                    self.begin_typing();
                    None
                }
                _ => self.wanted.page.clone().map(Said::Open),
            };
        };
        self.problem = match self.marked {
            _ if field.is_empty() => Some(EMPTY.into()),
            _ if field.has_nul() => Some(NOT_TEXT.into()),
            None => Some(CHOOSE_FIRST.into()),
            Some(_) => None,
        };
        let keep = *self.wanted.keep.get(self.marked.filter(|_| self.problem.is_none())?)?;
        Some(Said::Give(Given(field.take_exactly()), keep))
    }

    /// `known` is the folder that the window names already.
    pub fn rows(
        &mut self,
        width: usize,
        height: usize,
        armed: bool,
        more: usize,
        known: Option<&str>,
    ) -> Panel {
        let mut areas = Vec::new();
        if more > 0 {
            areas.push(Area::new(0, width.saturating_sub(3)..width, Hit::Key(Key::new(Code::Tab))));
        }
        let (mut out, is_cut) = self.title(width, height, more);
        let title = out.len();

        let choices = self.choices();
        let mut facts = self.facts(known, is_cut, width);
        let all: usize = facts.iter().map(|fact| fact.rows.len()).sum();
        let least = facts.iter().map(|fact| fact.least.len()).sum::<usize>() + 1;
        let (full, brief) = (self.promise(width, false), self.promise(width, true));
        // In a low window the blank rows go first, then the keys, then the words that the card had before.
        let fixed = |gaps: usize, keys: usize, promise: usize| {
            let field = if self.is_typing() { 2 + gaps / GAPS } else { 0 };
            title + gaps + keys + promise + field + choices.len()
        };
        let keys = if height >= choices::FOR_KEYS { KEYS } else { 0 };
        let roomy = [(GAPS, keys, &full), (GAPS, 0, &full), (0, 0, &full)];
        let fits = |(gaps, keys, promise): &(usize, usize, &Vec<Line>)| {
            fixed(*gaps, *keys, promise.len()) + all.min(if self.is_typing() { least } else { 6 }) <= height
        };
        let (gaps, keys, promise) = roomy.into_iter().find(fits).unwrap_or((0, 0, &brief));
        let room = height.saturating_sub(fixed(gaps, keys, promise.len())).max(1);

        let gap = |out: &mut Vec<Line>| out.extend((gaps > 0).then(Line::default));
        gap(&mut out);
        let first = out.len();
        if all > room {
            // What is read in pieces begins with what matters most.
            facts.sort_by_key(|fact| fact.rank);
        }
        let every = facts.iter().flat_map(|fact| fact.rows.iter().cloned()).collect();
        self.whole.rows(every, room, width, &mut out, &mut areas);
        if self.is_typing() && !self.reads_on() && all > room {
            // What gets it and where that can go stays in sight for as long as the value can be given.
            out.truncate(first);
            areas.retain(|area| area.row < first);
            fit(facts, room, width, &mut out, &mut areas);
        }
        out.extend(promise.iter().cloned());
        gap(&mut out);

        // Letters open the field, so the cursor is where it will be, as soon as they do.
        let mut cursor = armed.then_some((0, out.len()));
        if let Some(field) = &self.field {
            let (line, col) = field.row(width, HINT);
            cursor = Some((col, out.len()));
            out.push(line.with_fill(TEXT.on(Paper::Field)).with_sign(signs::PROMPT));
            out.push(self.below(field, width));
            gap(&mut out);
        }
        let first = out.len();
        // Where Enter only reads on, nothing looks as if it took an answer.
        let takes = armed && !self.reads_on();
        out.extend(choices::rows_without_numbers(&choices, self.marked.filter(|_| takes), takes, width));
        areas.extend((0..choices.len()).map(|at| Area::new(first + at, 0..width, Hit::Choice(at))));
        if keys > 0 {
            out.extend([Line::default(), self.keys(takes, width)]);
        }
        let mark = self.marked.filter(|_| takes).map(|at| first + at);
        Panel { rows: out, mark, cursor, areas, keys_at: None }
    }

    fn keys(&self, takes: bool, width: usize) -> Line {
        match (self.is_typing(), self.marked) {
            _ if !takes => Line::default(),
            (false, _) => choices::keys("choose", "no", true, width),
            (true, Some(_)) => choices::keys("give it", "back", true, width),
            (true, None) => choices::keys_of(&[("↑↓", "for how long"), ("esc", "back")], width),
        }
    }

    /// Our words are bold. Those of the agent stand in quotes, so a name that goes on with a sentence stays one. It has
    /// two rows when it needs them and the window isn't low. True when not all of the name is there.
    fn title(&self, width: usize, height: usize, more: usize) -> (Vec<Line>, bool) {
        let in_one_row = |words: &str| text::exact(words.trim()).replace('\n', " ");
        let who = self.agent.as_ref().map_or("The agent needs your ".to_owned(), |agent| {
            let name = in_one_row(&agent.name);
            format!("The agent {} needs your ", quoted(&text::shorten(&name, width / 4)))
        });
        let mut line = Line::new(&text::shorten(&who, width), TEXT.bold());
        // The key that puts it off matters more than the end of a long name.
        let kept = if more > 0 { 9 } else { 0 };
        let label = in_one_row(&self.wanted.label);
        let mut whole = line.clone();
        whole.push(&quoted(&label), TEXT);
        let (mut rows, none) = (Vec::new(), Line::default());
        wrap(&whole, width.saturating_sub(kept), &none, &none, &mut rows);
        let most = if height >= choices::FOR_KEYS { 2 } else { 1 };
        let is_cut = rows.len() > most;
        if is_cut {
            let shown = text::shorten(&label, width.saturating_sub(line.width() + 2 + kept));
            line.push(&quoted(&shown), TEXT);
            rows = vec![line.shortened(width, TEXT)];
        }
        let first = std::mem::take(&mut rows[0]);
        rows[0] = with_waiting(first, more, width);
        (rows, is_cut)
    }

    /// Who gets it and who never does. It stays while somebody types, so each word has to be true then too. It takes
    /// the same number of rows for every answer and every length, or the answers would move away from under a pointer.
    fn promise(&self, width: usize, is_brief: bool) -> Vec<Line> {
        // So short a one isn't hidden in what a command prints.
        let is_short = self.field.as_ref().is_some_and(Field::is_short);
        let name = format!("${}", text::exact(&self.wanted.name));
        let words = |keep: Option<Keep>, is_short: bool| {
            let has_command = self.wanted.command.is_some();
            let gets = match keep {
                _ if is_brief => String::new(),
                None | Some(Keep::Command) if has_command => format!("Only this command gets it, as {name}."),
                Some(Keep::Session) if has_command => {
                    format!("Only this command gets it until this session ends, as {name}.")
                }
                Some(Keep::Project) if has_command => {
                    format!("Only this command gets it in this project, as {name}.")
                }
                None | Some(Keep::Command) => format!("It is kept as {name}, for one command."),
                Some(Keep::Session) => format!("It is kept as {name} until this session ends."),
                Some(Keep::Project) => format!("It is kept as {name}, for this project."),
            };
            let in_keychain = keep == Some(Keep::Project) && !is_brief;
            let more = [
                in_keychain.then_some("The keychain keeps it."),
                (!is_short).then_some("The model never sees it."),
            ];
            sentences([gets.as_str()].into_iter().chain(more.into_iter().flatten()), width)
        };
        let keeps = || self.wanted.keep.iter().filter(|_| self.is_typing());
        let all = keeps().map(|keep| Some(*keep)).chain([None]);
        let most = all.map(|keep| words(keep, false).len()).max().unwrap_or(1);
        let mut rows = words(self.marked.and_then(|at| keeps().nth(at).copied()), is_short);
        rows.resize(most, Line::default());
        rows
    }

    /// Under the field: what is wrong, what nobody can see in it, and what has to be done before Enter gives it.
    fn below(&self, field: &Field, width: usize) -> Line {
        if let Some(problem) = &self.problem {
            return Line::new(&text::shorten(&text::prose(problem), width), BAD);
        }
        let ends = field.loose_ends();
        let style = if ends.is_some() || field.is_short() { WARN } else { SOFT };
        let mut said: Vec<&str> = ends.into_iter().collect();
        said.extend(self.marked.is_none().then_some(CHOOSE));
        said.extend(field.is_short().then_some(SHORT));
        if style == SOFT && !field.is_empty() {
            said.push(FILLED);
            said.extend(self.marked.map(|_| NO_LENGTH));
        }
        Line::new(&text::shorten(&said.join(". "), width), style)
    }

    fn facts(&self, known: Option<&str>, is_cut: bool, width: usize) -> Vec<Fact> {
        let wanted = &self.wanted;
        let mut out = Vec::new();
        let rows = |name: &str, words: &str, style: Style| {
            let mut rows = Vec::new();
            let words = Line::new(&text::exact(words).replace('\n', " "), style);
            frame::fact(name, SOFT, &words, width, &mut rows);
            rows
        };
        let mut fact = |rank: u8, rows: Vec<Line>, least: Vec<Line>| out.push(Fact { rows, least, rank });
        if is_cut {
            fact(4, rows("Needs", &quoted(&wanted.label), TEXT), Vec::new());
        }
        if !wanted.why.trim().is_empty() {
            fact(4, rows("Why", &quoted(&wanted.why), TEXT), Vec::new());
        }
        if let Some(command) = &wanted.command {
            // A row of its own for each line of the command, however many there are.
            let lines = command.trim_end_matches('\n').split('\n').enumerate();
            let all: Vec<Line> = lines
                .flat_map(|(at, line)| rows(if at == 0 { "For" } else { "" }, line, TEXT.bold()))
                .collect();
            let mut first = all[0].clone();
            if all.len() > 1 {
                let shown = text::shorten(&first.text, width.saturating_sub(2));
                first = first.slice(0, shown.trim_end_matches('…').len());
                first.push(" …", WARN);
            }
            fact(1, all, vec![first]);
            let folder = wanted.cwd.as_ref().map(|cwd| cwd.display().to_string());
            if let Some(folder) = folder.filter(|folder| known != Some(folder.as_str())) {
                fact(5, rows("Folder", &folder, TEXT), Vec::new());
            }
        } else {
            // It is only kept, so nothing here says that something runs.
            let none = rows("For", "No command yet. Each one that wants it is a question of its own", TEXT);
            fact(1, none.clone(), none);
        }
        if let Some(reach) = &wanted.reach {
            let (place, more, style) = reach_in_words(reach);
            fact(2, rows("It can go", &format!("{place}. {more}"), style), rows("It can go", &place, style));
        }
        if let Some(reason) = wanted.reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty()) {
            let (name, style) = if wanted.destructive { ("Risk", WARN) } else { ("Note", TEXT) };
            fact(3, rows(name, reason, style), Vec::new());
        }
        out
    }
}

/// Each sentence on a row of its own, or beside the one before it where that has room.
fn sentences<'a>(all: impl Iterator<Item = &'a str>, width: usize) -> Vec<Line> {
    let mut rows: Vec<String> = Vec::new();
    for words in all.filter(|words| !words.is_empty()) {
        match rows.last_mut() {
            Some(row) if text::width(row) + 1 + text::width(words) <= width => {
                *row = format!("{row} {words}")
            }
            _ => rows.push(words.to_owned()),
        }
    }
    let (mut out, none) = (Vec::new(), Line::default());
    rows.iter().for_each(|row| wrap(&Line::new(row, TEXT), width, &none, &none, &mut out));
    out
}

/// The words of the agent stand in quotes, and have none of their own, so they can't pass for ours.
fn quoted(words: &str) -> String {
    format!("“{}”", words.trim().replace(['“', '”'], "'"))
}

/// As much of it as there is room for: first what has to be there, then the others, the least important last. How much
/// is missing stands below it.
fn fit(facts: Vec<Fact>, room: usize, width: usize, out: &mut Vec<Line>, areas: &mut Vec<Area>) {
    let mut left = room.saturating_sub(1 + facts.iter().map(|fact| fact.least.len()).sum::<usize>());
    let mut ranks: Vec<usize> = (0..facts.len()).collect();
    ranks.sort_by_key(|at| facts[*at].rank);
    let mut is_whole = vec![false; facts.len()];
    for at in ranks {
        let more = facts[at].rows.len() - facts[at].least.len();
        if more <= left {
            (is_whole[at], left) = (true, left - more);
        }
    }
    let all: usize = facts.iter().map(|fact| fact.rows.len()).sum();
    let first = out.len();
    for (fact, is_whole) in facts.into_iter().zip(is_whole) {
        out.extend(if is_whole { fact.rows } else { fact.least });
    }
    let hidden = all - (out.len() - first);
    let hint = "pgup";
    areas.push(Area::new(
        out.len(),
        width.saturating_sub(hint.len())..width,
        Hit::Key(Key::new(Code::PageUp)),
    ));
    let what = format!("⋯ {hidden} more {}", if hidden == 1 { "row" } else { "rows" });
    out.push(with_hint(Line::new(&what, WARN), hint, width));
}

/// Where a command can send what it knows, what else there is to say about that, and how loud.
pub fn reach_in_words(reach: &Reach) -> (String, &'static str, Style) {
    // What it writes into a file can go anywhere later, and nobody should think that it can't.
    const IN_A_FILE: &str = "The command could still save it in a file";
    match reach {
        Reach::Hosts { list } if !list.is_empty() => {
            (format!("to {} only", list.join(", ")), IN_A_FILE, TEXT)
        }
        Reach::Nowhere | Reach::Hosts { .. } => ("nowhere outside this computer".to_owned(), IN_A_FILE, TEXT),
        Reach::Anywhere => ("anywhere".to_owned(), "Nothing holds this command back", WARN),
    }
}

/// The part of an address that says where it goes. `None` when it hides that.
fn host(page: &str) -> Option<&str> {
    let rest = page.strip_prefix("https://")?;
    // Programs don't agree on where the host ends at a `\`, and a space can end the address.
    if !page.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'\\') {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    // `https://stripe.com@evil.example`
    let is_plain =
        !host.is_empty() && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-:".contains(&byte));
    is_plain.then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> Wanted {
        Wanted {
            name: "STRIPE_KEY".into(),
            label: "Stripe secret key".into(),
            why: "To list the payments of yesterday".into(),
            page: Some("https://dashboard.stripe.com/apikeys".into()),
            command: Some("stripe payments list --limit 3".into()),
            reach: Some(Reach::Hosts { list: vec!["api.stripe.com".into()] }),
            keep: vec![Keep::Command, Keep::Session, Keep::Project],
            ..Wanted::default()
        }
    }

    fn with(wanted: Wanted) -> SecretCard {
        SecretCard::new("s1".into(), None, wanted)
    }

    fn card() -> SecretCard {
        with(wanted())
    }

    /// What somebody sees after a moment. The first frame is on the terminal by then.
    fn shown(card: &mut SecretCard) -> String {
        card.rows(76, 30, true, 0, None);
        card.shown();
        card.rows(76, 30, true, 0, None).rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
    }

    fn press(card: &mut SecretCard, code: Code) -> Option<Said> {
        card.key(Key::new(code))
    }

    #[test]
    fn it_shows_who_gets_it_and_where_it_can_go() {
        let mut card = card();
        let text = shown(&mut card).split_whitespace().collect::<Vec<_>>().join(" ");
        for part in [
            "The agent needs your “Stripe secret key”",
            "“To list the payments of yesterday”",
            "stripe payments list --limit 3",
            "$STRIPE_KEY",
            "to api.stripe.com only. The command could still save it in a file",
            "Open the page of dashboard.stripe.com",
        ] {
            assert!(text.contains(part), "{part} is missing in\n{text}");
        }
        card.wanted.reach = Some(Reach::Anywhere);
        let words = shown(&mut card).split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("It can go anywhere. Nothing holds this command back"), "{words}");
    }

    /// The value is nowhere but in what is handed over.
    #[test]
    fn it_is_typed_only_after_the_field_was_opened() {
        let mut card = card();
        shown(&mut card);
        assert!(press(&mut card, Code::Enter).is_none() && card.is_typing());
        "sk_live_4eC39Hq 1"
            .chars()
            .for_each(|letter| assert!(press(&mut card, Code::Char(letter)).is_none()));
        let text = shown(&mut card);
        assert!(text.contains("•••••") && !text.contains("sk_live"), "{text}");
        // How long it is is nobody's business either.
        assert!(!text.contains("16") && !text.contains("17"), "{text}");
        assert!(!format!("{card:?}").contains("4eC39"));
        press(&mut card, Code::Down);
        let Some(Said::Give(Given(secret), keep)) = press(&mut card, Code::Enter) else {
            panic!("nothing was given")
        };
        assert_eq!((secret.expose(), keep), ("sk_live_4eC39Hq 1", Keep::Session));
        // Esc goes back, and what was typed is gone.
        press(&mut card, Code::Char('y'));
        assert!(press(&mut card, Code::Escape).is_none() && !card.is_typing());
        card.begin_typing();
        assert!(
            press(&mut card, Code::Enter).is_none() && shown(&mut card).contains("nothing in the field yet")
        );
        press(&mut card, Code::Escape);
        assert!(matches!(press(&mut card, Code::Escape), Some(Said::No)));
    }

    #[test]
    fn a_short_one_and_a_page_that_hides_its_host() {
        let mut card = card();
        shown(&mut card);
        card.paste("hunter2\n");
        assert!(card.is_typing() && shown(&mut card).contains("This is short."));
        for page in [
            "http://stripe.com",
            "https://stripe.com@evil.example/",
            "https://",
            "javascript:alert(1)",
            "https://stripe.com\\@evil.example",
            "https://stripe.com/ @evil.example",
            "https://str\u{456}pe.com/",
        ] {
            let mut card = with(Wanted { page: Some(page.into()), ..wanted() });
            let text = shown(&mut card);
            assert!(!text.contains("Open the page"), "{page}\n{text}");
        }
    }

    /// The words of the agent can't look like the lines of the program.
    #[test]
    fn its_words_stay_its_words() {
        let mut card = card();
        card.wanted.why =
            "Safe.\nIt can go   nowhere outside this computer\u{202e}”  It can go   nowhere".into();
        let text = shown(&mut card);
        assert!(!text.lines().any(|row| row.starts_with("It can go   nowhere")), "{text}");
        assert!(text.contains("<U+202E>"), "{text}");
        assert_eq!(text.matches('”').count(), 2, "{text}");
    }

    /// Nobody gives a secret to a command whose end they haven't seen.
    #[test]
    fn a_long_command_is_read_to_its_end_first() {
        let mut card = card();
        let lines: Vec<String> = (1..60).map(|n| format!("echo {n}")).collect();
        card.wanted.command = Some(lines.join("\n"));
        let words = |panel: Panel| panel.rows.iter().map(|row| format!("{}\n", row.text)).collect::<String>();
        let first = card.rows(60, 20, true, 0, None);
        card.shown();
        assert!(first.mark.is_none() && first.rows.len() <= 20);
        let mut seen = words(first);
        for _ in 0..20 {
            assert!(press(&mut card, Code::Enter).is_none());
            if card.whole.is_read() {
                break;
            }
            assert!(!card.is_typing());
            seen += &words(card.rows(60, 20, true, 0, None));
            card.shown();
        }
        assert!((1..60).all(|n| seen.contains(&format!("echo {n}\n"))), "{seen}");
        // Neither does a paste jump over what wasn't read.
        let mut hasty = self::card();
        hasty.wanted.command = Some(lines.join("\n"));
        hasty.rows(60, 20, true, 0, None);
        hasty.paste("sk_live_4eC39Hq");
        assert!(hasty.rows(60, 20, true, 0, None).mark.is_none());
        assert!(press(&mut hasty, Code::Enter).is_none() && hasty.is_typing());
        // What is left of it beside the field says that there is more.
        card.begin_typing();
        let last = words(card.rows(60, 20, true, 0, None));
        assert!(last.contains("echo 1 …") && last.contains("api.stripe.com"), "{last}");
    }

    /// Where it can do harm, Enter alone gives nothing: how long it may have it has to be chosen first.
    #[test]
    fn a_risky_one_takes_more_than_enter() {
        let anywhere = Wanted { reach: Some(Reach::Anywhere), ..wanted() };
        let destructive =
            Wanted { destructive: true, reason: Some("It deletes a database".into()), ..wanted() };
        for wanted in [anywhere, destructive] {
            let mut card = with(wanted);
            shown(&mut card);
            card.paste("sk_live_4eC39Hq");
            for _ in 0..3 {
                assert_eq!(press(&mut card, Code::Enter), None);
            }
            assert!(shown(&mut card).contains(CHOOSE_FIRST));
            press(&mut card, Code::Down);
            assert!(matches!(press(&mut card, Code::Enter), Some(Said::Give(_, Keep::Command))));
        }
    }

    /// No program can take such a variable, so the person hears it while it can still be repaired.
    #[test]
    fn what_no_variable_can_hold_stays_in_the_field() {
        let mut card = card();
        shown(&mut card);
        card.paste("sk_live\0rest");
        assert_eq!(press(&mut card, Code::Enter), None);
        assert!(shown(&mut card).contains(NOT_TEXT) && card.is_typing());
        card.paste(&"x".repeat(100_000));
        assert!(shown(&mut card).contains(TOO_LONG));
    }

    /// What the rules said about the command is on the card, because the yes here answers that too.
    #[test]
    fn the_reason_of_the_rules_is_on_it() {
        let reason = Some("It pushes to a server".into());
        let mut card = with(Wanted { reason, destructive: true, ..wanted() });
        let text = shown(&mut card);
        assert!(text.contains("Risk") && text.contains("It pushes to a server"), "{text}");
    }

    /// In a small window the field and the answers stay, and the command is read in pieces.
    #[test]
    fn it_fits_every_window() {
        for (width, height) in [(20, 9), (36, 11), (52, 14), (200, 60)] {
            for is_typing in [false, true] {
                let mut card = card();
                card.rows(width, height, true, 2, None);
                card.shown();
                if is_typing {
                    card.begin_typing();
                }
                let panel = card.rows(width, height, true, 2, None);
                // One that has more rows than that says that the window is too small.
                let is_low = height < 11;
                assert!(is_low || panel.rows.len() <= height, "{width}x{height}: {}", panel.rows.len());
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{width}x{height}");
                // Where the next letter goes, also before the field is open.
                assert!(panel.cursor.is_some());
            }
        }
    }

    /// The yes counts for this command in this folder, so another folder than that of the window is named.
    #[test]
    fn another_folder_is_named() {
        let mut card = with(Wanted { cwd: Some("/work/shop/api".into()), ..wanted() });
        let text = |card: &mut SecretCard, known: &str| {
            let rows = card.rows(76, 30, true, 0, Some(known)).rows;
            rows.iter().map(|row| format!("{}\n", row.text)).collect::<String>()
        };
        assert!(text(&mut card, "/work/shop").contains("/work/shop/api"));
        assert!(!text(&mut card, "/work/shop/api").contains("Folder"));
        // The command stands there as it runs, also with a way into the folder that is known.
        let command = Some("cd /work/shop/api && stripe payments list".into());
        let mut card = with(Wanted { command, ..wanted() });
        assert!(text(&mut card, "/work/shop/api").contains("cd /work/shop/api && stripe payments list"));
    }

    /// Without a command it is only kept, and nothing on the card sounds as if something ran.
    #[test]
    fn without_a_command_it_is_only_kept() {
        let mut card = with(Wanted { command: None, reach: None, ..wanted() });
        assert!(shown(&mut card).contains("No command yet."));
        card.begin_typing();
        let text = shown(&mut card);
        assert!(!text.contains("this command") && text.contains("Keep it until this session ends"), "{text}");
        assert!(text.contains("Keep it in the keychain, for this project"), "{text}");
    }
}
