//! The card for a key or a password that the agent asks for. Whoever gives it sees before that which
//! command gets it, where that command can send it, and for how long.
//!
//! What the agent says is marked as its words. The value stands only in the hidden field, and leaves
//! it once: as a [`Secret`] for the session, never in a command, a draft or a log.

use blinkcode_protocol::{Keep, Reach, Secret};

use crate::{
    areas::{Area, Hit},
    choices::{self, Choice},
    field::Field,
    input::{Code, Key},
    question::{Asker, Panel},
    style::{BAD, SOFT, TEXT, WARN},
    text::{self, Line, wrap},
    transcript::VERBS,
    whole::Whole,
};

/// Somebody asks for it, and nothing was typed yet or is being typed now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Whether to give it at all. Letters aren't for the card yet.
    Asking,
    /// The field has the keyboard. The person opened it.
    Typing,
}

#[derive(Debug)]
pub struct SecretCard {
    pub request_id: String,
    pub agent: Option<Asker>,
    /// Of the variable.
    pub name: String,
    pub label: String,
    pub why: String,
    pub page: Option<String>,
    pub command: Option<String>,
    pub reach: Option<Reach>,
    pub keep: Vec<Keep>,
    step: Step,
    field: Field,
    marked: usize,
    whole: Whole,
    /// What is wrong with what was typed.
    problem: Option<&'static str>,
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
pub enum Said {
    Give(Secret, Keep),
    /// The person said no.
    No,
    Open(String),
}

impl SecretCard {
    #[expect(clippy::too_many_arguments, reason = "it is all that the event says")]
    pub fn new(
        request_id: String,
        agent: Option<Asker>,
        name: String,
        label: String,
        why: String,
        page: Option<String>,
        command: Option<String>,
        reach: Option<Reach>,
        keep: Vec<Keep>,
    ) -> Self {
        Self {
            request_id,
            agent,
            name,
            label,
            why,
            // Nothing else is opened, whatever the agent calls it.
            page: page.filter(|page| host(page).is_some()),
            command,
            reach,
            keep: if keep.is_empty() { vec![Keep::Command] } else { keep },
            step: Step::Asking,
            field: Field::hidden(),
            marked: 0,
            whole: Whole::default(),
            problem: None,
        }
    }

    pub fn gist(&self) -> String {
        format!("It asks for a secret: {}", text::exact(&self.label))
    }

    /// Letters go into the field, whatever they are.
    pub fn is_typing(&self) -> bool {
        self.step == Step::Typing
    }

    fn choices(&self) -> Vec<Choice> {
        if self.step == Step::Typing {
            let once = match self.command {
                Some(_) => "Give it to this command, once",
                None => "Give it to one command, once",
            };
            let label = |keep: &Keep| match keep {
                Keep::Command => once,
                Keep::Session => "Give it, also for the same command later in this session",
                Keep::Project => "Give it, and keep it in the keychain for this project",
            };
            return self.keep.iter().map(|keep| Choice::new(label(keep), "")).collect();
        }
        let mut out = vec![Choice::new("Type or paste it", "")];
        if let Some(page) = &self.page {
            // The host is what decides where a browser goes, so it comes first and whole.
            let host = text::exact(host(page).unwrap_or_default()).into_owned();
            out.push(Choice::new(format!("Open the page of {host}"), ""));
        }
        out.push(Choice::new("Don't give it", "esc"));
        out
    }

    /// Mark the answer at `row`, as a click does first. False when there is none.
    pub fn mark(&mut self, row: usize) -> bool {
        let is_there = row < self.choices().len();
        if is_there {
            self.marked = row;
        }
        is_there
    }

    /// Whether taking the answer at `row` gives nothing away.
    pub fn is_harmless(&self) -> bool {
        self.step == Step::Asking
    }

    /// Open the field.
    pub fn begin_typing(&mut self) {
        (self.step, self.marked, self.problem) = (Step::Typing, 0, None);
        // The field takes rows, and where the value can go has to stay in sight. A paste can come before
        // everything was read, and then the rest still has to be.
        if self.whole.is_read() {
            self.whole.go_to_end();
        }
    }

    /// Back to the question. What was typed is gone, also from memory.
    fn stop_typing(&mut self) {
        (self.step, self.marked, self.problem, self.field) = (Step::Asking, 0, None, Field::hidden());
    }

    pub fn paste(&mut self, pasted: &str) {
        self.begin_typing();
        if !self.field.paste(pasted) {
            self.problem = Some("That is too long for a secret");
        }
    }

    /// A key that counts.
    pub fn key(&mut self, key: Key) -> Option<Said> {
        match key.code {
            Code::PageUp | Code::PageDown => self.whole.scroll_page(key.code == Code::PageDown),
            Code::Up => self.marked = self.marked.saturating_sub(1),
            Code::Down => self.marked = (self.marked + 1).min(self.choices().len() - 1),
            Code::Enter => return self.take(),
            Code::Escape if self.step == Step::Typing => self.stop_typing(),
            Code::Escape => return Some(Said::No),
            _ if self.step == Step::Typing => {
                self.problem = None;
                self.field.key(key);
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
        if self.step == Step::Asking {
            let leaves = self.choices().len() - 1;
            return match self.marked {
                0 => {
                    self.begin_typing();
                    None
                }
                at if at == leaves => Some(Said::No),
                _ => self.page.clone().map(Said::Open),
            };
        }
        if self.field.is_empty() {
            self.problem = Some("There is nothing in the field yet");
            return None;
        }
        let keep = *self.keep.get(self.marked)?;
        Some(Said::Give(self.field.take_exactly(), keep))
    }

    pub fn rows(&mut self, width: usize, height: usize, armed: bool, more: usize) -> Panel {
        let mut areas = Vec::new();
        let who = self.agent.as_ref().map(|agent| format!("{}: ", text::exact(&agent.name)));
        let title = format!("{}A secret is needed", who.unwrap_or_default());
        let mut title = Line::new(&text::shorten(&title, width), TEXT.bold());
        if more > 0 {
            let waiting = format!("{more} more waiting   tab");
            title.push(&" ".repeat(width.saturating_sub(title.width() + waiting.len()).max(1)), TEXT);
            title.push(&waiting, SOFT);
            areas.push(Area::new(0, width.saturating_sub(3)..width, Hit::Key(Key::new(Code::Tab))));
        }
        let mut out = vec![title, Line::default()];

        let choices = self.choices();
        let typing = self.step == Step::Typing;
        let below = choices.len() + if typing { 4 } else { 1 };
        let room = height.saturating_sub(out.len() + below).max(1);
        let facts = self.facts(width);
        self.whole.rows(facts, room, width, &mut out, &mut areas);
        out.push(Line::default());
        let mut cursor = None;
        if typing {
            let (line, col) = self.field.row(width, "Type or paste it here. Nobody sees it");
            cursor = Some((col, out.len()));
            out.push(line);
            let short = "This is short. The agent could see it later if something else prints it.";
            out.push(match self.problem {
                Some(problem) => Line::new(&text::shorten(problem, width), BAD),
                None if self.field.is_short() => Line::new(&text::shorten(short, width), WARN),
                None => Line::default(),
            });
            out.push(Line::default());
        }
        let first = out.len();
        // Where Enter only reads on, nothing looks as if it took an answer.
        let takes = armed && self.whole.is_read();
        out.extend(choices::rows(&choices, self.marked, takes, width));
        areas.extend((0..choices.len()).map(|at| Area::new(first + at, 0..width, Hit::Choice(at))));
        Panel { mark: takes.then_some(first + self.marked), rows: out, cursor, areas }
    }

    fn facts(&self, width: usize) -> Vec<Line> {
        let mut out = Vec::new();
        let fact = |name: &str, words: &str, style, out: &mut Vec<Line>| {
            let label = Line::new(&format!("{name:<VERBS$}"), SOFT);
            let indent = Line::new(&" ".repeat(VERBS), TEXT);
            wrap(&Line::new(&text::exact(words).replace('\n', " "), style), width, &label, &indent, out);
        };
        // The words of the agent stand in quotes and behind its name, so they can't pass for ours.
        let quoted = |words: &str| format!("“{}”", words.trim().replace(['“', '”'], "'"));
        fact("It asks", &quoted(&self.label), TEXT, &mut out);
        if !self.why.trim().is_empty() {
            fact("It says", &quoted(&self.why), TEXT, &mut out);
        }
        out.push(Line::default());
        if let Some(command) = &self.command {
            // A line of its own for each line of the command, however many there are.
            for (at, line) in text::exact(command.trim_end()).split('\n').enumerate() {
                fact(if at == 0 { "Gets it" } else { "" }, line, TEXT, &mut out);
            }
            fact("as", &format!("${}", self.name), SOFT, &mut out);
        } else {
            fact(
                "Gets it",
                &format!("a command, as ${}. You are asked again when it comes", self.name),
                TEXT,
                &mut out,
            );
        }
        if let Some(reach) = &self.reach {
            let (words, style) = reach_in_words(reach);
            fact("Reaches", &words, style, &mut out);
        }
        out
    }
}

/// Where a command can send what it knows, and how loud that has to be said.
pub fn reach_in_words(reach: &Reach) -> (String, crate::style::Style) {
    match reach {
        Reach::Nowhere => ("nothing outside this computer".to_owned(), TEXT),
        Reach::Hosts { list } if list.is_empty() => ("nothing outside this computer".to_owned(), TEXT),
        Reach::Hosts { list } => (format!("{} and nothing else", list.join(", ")), TEXT),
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

    fn card() -> SecretCard {
        SecretCard::new(
            "s1".into(),
            None,
            "STRIPE_KEY".into(),
            "Stripe secret key".into(),
            "To list the payments of yesterday".into(),
            Some("https://dashboard.stripe.com/apikeys".into()),
            Some("stripe payments list --limit 3".into()),
            Some(Reach::Hosts { list: vec!["api.stripe.com".into()] }),
            vec![Keep::Command, Keep::Session, Keep::Project],
        )
    }

    fn shown(card: &mut SecretCard) -> String {
        card.rows(76, 30, true, 0).rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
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
            "api.stripe.com and nothing else",
            "Open the page of dashboard.stripe.com",
        ] {
            assert!(text.contains(part), "{part} is missing in\n{text}");
        }
        card.reach = Some(Reach::Anywhere);
        assert!(shown(&mut card).contains("it can send it anywhere"));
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
        assert!(!format!("{card:?}").contains("4eC39"));
        press(&mut card, Code::Down);
        let Some(Said::Give(secret, keep)) = press(&mut card, Code::Enter) else {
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
            let mut card = card_with(page);
            let text = shown(&mut card);
            assert!(!text.contains("Open the page"), "{page}\n{text}");
        }
    }

    fn card_with(page: &str) -> SecretCard {
        let SecretCard { request_id, agent, name, label, why, command, reach, keep, .. } = card();
        SecretCard::new(request_id, agent, name, label, why, Some(page.into()), command, reach, keep)
    }

    /// The words of the agent can't look like the lines of the program.
    #[test]
    fn its_words_stay_its_words() {
        let mut card = card();
        card.why = "Safe.\nReaches  nothing outside this computer\u{202e}”  Reaches nothing".into();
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
        card.command = Some(lines.join("\n"));
        let first = card.rows(60, 20, true, 0);
        assert!(first.mark.is_none() && first.rows.len() <= 20);
        for _ in 0..20 {
            assert!(press(&mut card, Code::Enter).is_none());
            if card.whole.is_read() {
                break;
            }
            assert!(!card.is_typing());
            card.rows(60, 20, true, 0);
        }
        // Neither does a paste jump over what wasn't read.
        let mut hasty = self::card();
        hasty.command = Some(lines.join("\n"));
        hasty.rows(60, 20, true, 0);
        hasty.paste("sk_live_4eC39Hq");
        assert!(hasty.rows(60, 20, true, 0).mark.is_none());
        assert!(press(&mut hasty, Code::Enter).is_none() && hasty.is_typing());
        let last: String =
            card.rows(60, 20, true, 0).rows.iter().map(|row| format!("{}\n", row.text)).collect();
        assert!(last.contains("echo 59") && last.contains("api.stripe.com"), "{last}");
    }
}
