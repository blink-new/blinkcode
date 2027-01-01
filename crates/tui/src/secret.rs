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
    text::{self, Line},
    whole::Whole,
};

const HINT: &str = " Type or paste it here. Nobody sees it";
const SHORT: &str = "This is short. The agent could see it later if something else prints it.";
const EMPTY: &str = "There is nothing in the field yet";
const TOO_LONG: &str = "That is too long for a secret, so nothing was pasted";
const NOT_TEXT: &str = "This has a character in it that no variable can hold";
const CHOOSE_FIRST: &str = "Choose first for how long it may have it";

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
        let mut out = vec![Choice::new("Type or paste it", "")];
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
            Code::Char(digit @ '1'..='9') if !(key.ctrl || key.alt) => {
                if self.mark(digit as usize - '1' as usize) {
                    return self.take();
                }
            }
            _ => {}
        }
        None
    }

    /// Take the marked answer. Before the end of the command was on the screen it only reads on.
    pub fn take(&mut self) -> Option<Said> {
        if !self.whole.is_read() {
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
        let who = self.agent.as_ref().map(|agent| format!("{}: ", text::exact(&agent.name)));
        let title = format!("{}A secret is needed", who.unwrap_or_default());
        let title = Line::new(&text::shorten(&title, width), TEXT.bold());
        let mut out = vec![with_waiting(title, more, width), Line::default()];
        let mut areas = Vec::new();
        if more > 0 {
            areas.push(Area::new(0, width.saturating_sub(3)..width, Hit::Key(Key::new(Code::Tab))));
        }

        let choices = self.choices();
        let field = if self.is_typing() { 3 } else { 0 };
        let has_keys = height >= choices::FOR_KEYS;
        let below = 1 + field + choices.len() + if has_keys { 2 } else { 0 };
        let room = height.saturating_sub(out.len() + below).max(1);
        let facts = self.facts(known, width);
        self.whole.rows(facts, room, width, &mut out, &mut areas);
        out.push(Line::default());
        let mut cursor = None;
        if let Some(field) = &self.field {
            let (line, col) = field.row(width, HINT);
            cursor = Some((col, out.len()));
            out.push(line.with_fill(TEXT.on(Paper::Field)).with_sign(signs::PROMPT));
            out.push(match &self.problem {
                Some(problem) => Line::new(&text::shorten(&text::prose(problem), width), BAD),
                None if field.is_short() => Line::new(&text::shorten(SHORT, width), WARN),
                None => Line::default(),
            });
            out.push(Line::default());
        }
        let first = out.len();
        // Where Enter only reads on, nothing looks as if it took an answer.
        let takes = armed && self.whole.is_read();
        out.extend(choices::rows(&choices, self.marked.unwrap_or(usize::MAX), takes, width));
        areas.extend((0..choices.len()).map(|at| Area::new(first + at, 0..width, Hit::Choice(at))));
        let keys = match (self.is_typing(), self.marked) {
            _ if !takes => Line::default(),
            (false, _) => choices::keys("choose", "no", true, width),
            (true, Some(_)) => choices::keys("give it", "back", true, width),
            (true, None) => choices::keys_of(&[("↑↓", "for how long"), ("esc", "back")], width),
        };
        choices::end(&mut out, keys, height);
        let mark = self.marked.filter(|_| takes).map(|at| first + at);
        Panel { rows: out, mark, cursor, areas, keys_at: None }
    }

    fn facts(&self, known: Option<&str>, width: usize) -> Vec<Line> {
        let wanted = &self.wanted;
        let mut out = Vec::new();
        let mut fact = |name: &str, words: &str, style: Style| {
            let words = Line::new(&text::exact(words).replace('\n', " "), style);
            frame::fact(name, SOFT, &words, width, &mut out);
        };
        // The words of the agent stand in quotes and behind its name, so they can't pass for ours.
        let quoted = |words: &str| format!("“{}”", words.trim().replace(['“', '”'], "'"));
        fact("It asks", &quoted(&wanted.label), TEXT);
        if !wanted.why.trim().is_empty() {
            fact("It says", &quoted(&wanted.why), TEXT);
        }
        if let Some(command) = &wanted.command {
            // A row of its own for each line of the command, however many there are.
            for (at, line) in command.trim_end_matches('\n').split('\n').enumerate() {
                fact(if at == 0 { "Gets it" } else { "" }, line, TEXT.bold());
            }
            let folder = wanted.cwd.as_ref().map(|cwd| cwd.display().to_string());
            if let Some(folder) = folder.filter(|folder| known != Some(folder.as_str())) {
                fact("Folder", &folder, TEXT);
            }
            fact("As", &format!("${}", wanted.name), TEXT);
        } else {
            // It is only kept, so nothing here says that something runs.
            fact("Gets it", "No command yet. Each one that wants it is a question of its own", TEXT);
            fact("As", &format!("${}", wanted.name), TEXT);
        }
        if let Some(reach) = &wanted.reach {
            let (words, style) = reach_in_words(reach);
            fact("Reaches", &words, style);
        }
        if let Some(reason) = wanted.reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty()) {
            fact(
                if wanted.destructive { "Risk" } else { "Why" },
                reason,
                if wanted.destructive { WARN } else { TEXT },
            );
        }
        out
    }
}

/// Where a command can send what it knows, and how loud that has to be said.
pub fn reach_in_words(reach: &Reach) -> (String, Style) {
    match reach {
        // What it writes into a file can go anywhere later, and nobody should think that it can't.
        Reach::Hosts { list } if !list.is_empty() => {
            let hosts = list.join(", ");
            (format!("{hosts} only. The command could still save it in a file"), TEXT)
        }
        Reach::Nowhere | Reach::Hosts { .. } => {
            ("nothing outside this computer. The command could still save it in a file".to_owned(), TEXT)
        }
        Reach::Anywhere => {
            ("everything. Nothing holds this command, so it can send it anywhere".to_owned(), WARN)
        }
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
        let text = shown(&mut card);
        for part in [
            "“Stripe secret key”",
            "“To list the payments of yesterday”",
            "stripe payments list --limit 3",
            "$STRIPE_KEY",
            "api.stripe.com only. The command could still save it in a file",
            "Open the page of dashboard.stripe.com",
        ] {
            assert!(text.contains(part), "{part} is missing in\n{text}");
        }
        card.wanted.reach = Some(Reach::Anywhere);
        let words = shown(&mut card).split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("so it can send it anywhere"), "{words}");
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
        card.wanted.why = "Safe.\nReaches  nothing outside this computer\u{202e}”  Reaches nothing".into();
        let text = shown(&mut card);
        assert!(!text.lines().any(|row| row.starts_with("Reaches  nothing")), "{text}");
        assert!(text.contains("<U+202E>"), "{text}");
        assert_eq!(text.matches('”').count(), 2, "{text}");
    }

    /// Nobody gives a secret to a command whose end they haven't seen.
    #[test]
    fn a_long_command_is_read_to_its_end_first() {
        let mut card = card();
        let lines: Vec<String> = (1..60).map(|n| format!("echo {n}")).collect();
        card.wanted.command = Some(lines.join("\n"));
        let first = card.rows(60, 20, true, 0, None);
        card.shown();
        assert!(first.mark.is_none() && first.rows.len() <= 20);
        for _ in 0..20 {
            assert!(press(&mut card, Code::Enter).is_none());
            if card.whole.is_read() {
                break;
            }
            assert!(!card.is_typing());
            card.rows(60, 20, true, 0, None);
            card.shown();
        }
        // Neither does a paste jump over what wasn't read.
        let mut hasty = self::card();
        hasty.wanted.command = Some(lines.join("\n"));
        hasty.rows(60, 20, true, 0, None);
        hasty.paste("sk_live_4eC39Hq");
        assert!(hasty.rows(60, 20, true, 0, None).mark.is_none());
        assert!(press(&mut hasty, Code::Enter).is_none() && hasty.is_typing());
        let last: String =
            card.rows(60, 20, true, 0, None).rows.iter().map(|row| format!("{}\n", row.text)).collect();
        assert!(last.contains("echo 59") && last.contains("api.stripe.com"), "{last}");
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
        for (width, height) in [(20, 9), (40, 10), (60, 14), (200, 60)] {
            for is_typing in [false, true] {
                let mut card = card();
                card.rows(width, height, true, 2, None);
                card.shown();
                if is_typing {
                    card.begin_typing();
                }
                let panel = card.rows(width, height, true, 2, None);
                assert!(panel.rows.len() <= height.max(11), "{width}x{height}: {}", panel.rows.len());
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{width}x{height}");
                assert_eq!(panel.cursor.is_some(), is_typing);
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
