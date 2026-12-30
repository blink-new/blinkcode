//! `/connect`: a list of providers, a key or an address to type, and a list of models. It knows
//! nothing about any provider: each step goes to the program, and what comes back is the next page.

use blinkcode_protocol::Secret;

use crate::{
    areas::Area,
    field::Field,
    input::{Code, Key},
    pick::{Entry, Pick, Picked},
    question::Panel,
    style::{SOFT, TEXT},
    text::{self, Line, wrap},
};

/// What the person did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Open,
    /// The value of an entry.
    Take(String),
    /// An address, an example or settings. There may be a key in it.
    Read(Secret),
    Key(Secret),
    /// They left, also in the middle of a look at an address.
    Close,
}

/// What the program shows next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    List {
        title: String,
        words: String,
        entries: Vec<Entry>,
        /// An address can be typed or pasted here as well.
        takes_text: bool,
    },
    Key {
        title: String,
        words: String,
    },
    /// The address again, to correct it.
    Address {
        title: String,
        words: String,
        text: String,
    },
    /// Blink itself, with the browser.
    SignIn,
    /// Over, with a sentence, and with the model to go on with.
    Done {
        words: String,
        model: Option<String>,
    },
}

enum Input {
    List { pick: Pick, entries: Vec<Entry>, takes_text: bool },
    Key(Field),
    Address(Field),
}

pub struct Connect {
    title: String,
    words: String,
    input: Input,
    /// The step the program works on. An answer to an earlier one comes too late.
    pub asked: u64,
    is_waiting: bool,
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
pub enum Did {
    Nothing,
    Leave,
    Step(Step),
}

const TYPED: &str = "typed:";

impl Connect {
    pub fn open(asked: u64) -> Self {
        let mut pick = Pick::default();
        pick.is_waiting = true;
        Self {
            title: "Connect a provider".into(),
            words: String::new(),
            input: Input::List { pick, entries: Vec::new(), takes_text: true },
            asked,
            is_waiting: true,
        }
    }

    /// The next page. The last two of [`Page`] are for the screen around this one.
    pub fn show(&mut self, page: Page) {
        self.is_waiting = false;
        match page {
            Page::List { title, words, entries, takes_text } => {
                let mut pick = Pick::default();
                pick.set(entries.clone());
                (self.title, self.words) = (title, words);
                self.input = Input::List { pick, entries, takes_text };
            }
            Page::Key { title, words } => {
                (self.title, self.words) = (title, words);
                self.input = Input::Key(Field::hidden());
            }
            Page::Address { title, words, text } => {
                (self.title, self.words) = (title, words);
                self.input = Input::Address(Field::with(&text));
            }
            Page::SignIn | Page::Done { .. } => {}
        }
    }

    pub fn wait(&mut self, asked: u64) {
        (self.asked, self.is_waiting) = (asked, true);
    }

    pub fn key(&mut self, key: Key) -> Did {
        if self.is_waiting {
            return if key.code == Code::Escape { Did::Leave } else { Did::Nothing };
        }
        match &mut self.input {
            Input::List { pick, .. } => {
                let before = pick.filter().to_owned();
                let picked = pick.key(key);
                if pick.filter() != before {
                    self.offer_what_was_typed();
                }
                picked.map_or(Did::Nothing, taken)
            }
            Input::Key(field) | Input::Address(field)
                if key.code != Code::Enter && key.code != Code::Escape =>
            {
                field.key(key);
                Did::Nothing
            }
            // Back to the list, which is where the person came from.
            Input::Key(_) | Input::Address(_) if key.code == Code::Escape => Did::Step(Step::Open),
            Input::Key(field) | Input::Address(field) if field.is_empty() => Did::Nothing,
            Input::Key(field) => Did::Step(Step::Key(field.take())),
            Input::Address(field) => Did::Step(Step::Read(field.take())),
        }
    }

    /// What is pasted into the list is an address or an example, and is read at once. It is never
    /// drawn, because an example can have a key in it.
    pub fn paste(&mut self, pasted: &str) -> Did {
        if self.is_waiting {
            return Did::Nothing;
        }
        match &mut self.input {
            Input::List { pick, takes_text, .. } => {
                if *takes_text && (pasted.contains(['/', '{', '\n', ' ']) || is_address(pasted.trim())) {
                    return Did::Step(Step::Read(Secret::new(pasted)));
                }
                pick.paste(pasted);
                self.offer_what_was_typed();
            }
            Input::Key(field) | Input::Address(field) => {
                if !field.paste(pasted) {
                    self.words = "That is too long to be meant. Nothing was pasted.".into();
                }
            }
        }
        Did::Nothing
    }

    pub fn click(&mut self, at: usize) -> Did {
        match &self.input {
            Input::List { pick, .. } if !self.is_waiting => pick.click(at).map_or(Did::Nothing, taken),
            _ => Did::Nothing,
        }
    }

    /// An address that is typed letter by letter is an entry of its own under what fits.
    fn offer_what_was_typed(&mut self) {
        let Input::List { pick, entries, takes_text: true } = &mut self.input else { return };
        let typed = pick.filter().trim().to_owned();
        let mut all = entries.clone();
        if is_address(&typed) {
            all.push(Entry {
                group: "This address".into(),
                value: format!("{TYPED}{typed}"),
                label: typed,
                detail: String::new(),
                is_marked: false,
            });
        }
        pick.set(all);
    }

    pub fn rows(&self, width: usize, height: usize) -> Panel {
        let none = Line::default();
        let mut head = vec![Line::new(&text::shorten(&self.title, width), TEXT.bold())];
        if !self.words.is_empty() {
            wrap(&Line::new(&text::prose(&self.words), TEXT), width, &none, &none, &mut head);
        }
        // The list, or the line to write in, is worth more than the end of a long sentence.
        head.truncate(height.saturating_sub(6).max(1));
        head.push(none);
        let top = head.len();
        let mut panel = if self.is_waiting {
            let wait = Panel { rows: vec![Line::new("Looking …   esc stop", SOFT)], ..Panel::default() };
            match &self.input {
                Input::List { pick, .. } if pick.is_waiting => pick.rows(width, height.saturating_sub(top)),
                _ => wait,
            }
        } else {
            match &self.input {
                Input::List { pick, .. } => pick.rows(width, height.saturating_sub(top)),
                Input::Key(field) => one_line(field, width, "Paste the key   enter go on   esc back"),
                Input::Address(field) => one_line(field, width, "An address   enter go on   esc back"),
            }
        };
        panel.mark = panel.mark.map(|row| row + top);
        panel.cursor = panel.cursor.map(|(col, row)| (col, row + top));
        panel.areas = panel.areas.into_iter().map(|area: Area| area.moved(0, top)).collect();
        head.append(&mut panel.rows);
        panel.rows = head;
        panel
    }
}

fn taken(picked: Picked) -> Did {
    match picked {
        Picked::Leave => Did::Leave,
        Picked::Take(value) => Did::Step(match value.strip_prefix(TYPED) {
            Some(text) => Step::Read(Secret::new(text)),
            None => Step::Take(value),
        }),
    }
}

fn one_line(field: &Field, width: usize, hint: &str) -> Panel {
    let (line, col) = field.row(width, hint);
    Panel { rows: vec![line], cursor: Some((col, 0)), ..Panel::default() }
}

/// `llm.example.com`, `localhost:8000` or anything with a scheme, and no name of a provider.
fn is_address(text: &str) -> bool {
    let has_shape = text.contains("://")
        || text.starts_with("localhost")
        || text.split(['/', ':']).next().is_some_and(|host| host.contains('.') && !host.ends_with('.'))
        || text.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    has_shape && !text.contains(char::is_whitespace) && text.len() > 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Connect {
        let entry = |group: &str, label: &str| Entry {
            group: group.into(),
            label: label.into(),
            detail: "a key".into(),
            value: label.to_lowercase(),
            is_marked: false,
        };
        let mut connect = Connect::open(1);
        connect.show(Page::List {
            title: "Connect a provider".into(),
            words: "Paste an address or a curl example, or choose.".into(),
            entries: vec![entry("Blink", "Blink"), entry("Others", "OpenAI")],
            takes_text: true,
        });
        connect
    }

    fn typed(connect: &mut Connect, text: &str) {
        text.chars().for_each(|c| assert_eq!(connect.key(Key::new(Code::Char(c))), Did::Nothing));
    }

    fn text(connect: &Connect) -> String {
        connect.rows(60, 16).rows.iter().map(|row| format!("{}\n", row.text)).collect()
    }

    const ENTER: Key = Key::new(Code::Enter);

    #[test]
    fn an_address_can_be_typed_where_the_list_is() {
        let mut connect = list();
        assert_eq!(connect.key(ENTER), Did::Step(Step::Take("blink".into())), "Blink is chosen already");
        typed(&mut connect, "llm.acme.example");
        assert!(text(&connect).contains("This address"), "{}", text(&connect));
        assert_eq!(connect.key(ENTER), Did::Step(Step::Read(Secret::new("llm.acme.example"))));
    }

    #[test]
    fn a_pasted_example_is_read_at_once_and_never_drawn() {
        let mut connect = list();
        let example = "curl https://a.example/v1/chat/completions -H 'Authorization: Bearer sk-1'";
        assert_eq!(connect.paste(example), Did::Step(Step::Read(Secret::new(example))));
        assert!(!text(&connect).contains("sk-1"));
        assert_eq!(connect.paste("openai"), Did::Nothing, "a name only narrows the list");
        assert_eq!(connect.key(ENTER), Did::Step(Step::Take("openai".into())));
    }

    #[test]
    fn a_key_is_hidden_and_escape_goes_back_to_the_list() {
        let mut connect = list();
        connect.show(Page::Key { title: "OpenAI".into(), words: "It wants a key.".into() });
        assert_eq!(connect.key(ENTER), Did::Nothing, "nothing was typed");
        connect.paste("sk-secret");
        assert!(!text(&connect).contains("sk-secret"));
        assert_eq!(connect.key(ENTER), Did::Step(Step::Key(Secret::new("sk-secret"))));
        assert_eq!(connect.key(Key::new(Code::Escape)), Did::Step(Step::Open));
    }

    #[test]
    fn while_it_looks_only_escape_counts() {
        let mut connect = list();
        connect.wait(2);
        assert_eq!((connect.key(ENTER), connect.click(0)), (Did::Nothing, Did::Nothing));
        assert_eq!(connect.key(Key::new(Code::Escape)), Did::Leave);
    }

    #[test]
    fn it_fits_a_small_window() {
        let mut connect = list();
        for page in [
            None,
            Some(Page::Key { title: "A very long name of a provider".into(), words: "word ".repeat(80) }),
            Some(Page::Address { title: "x".into(), words: String::new(), text: "a".repeat(300) }),
        ] {
            page.into_iter().for_each(|page| connect.show(page));
            for (width, height) in [(76, 18), (36, 10), (20, 8)] {
                let panel = connect.rows(width, height);
                assert!(panel.rows.len() <= height, "{width}x{height}");
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{width}x{height}");
                assert!(panel.cursor.is_some_and(|(_, row)| row < panel.rows.len()));
            }
        }
    }

    #[test]
    fn names_are_no_addresses() {
        for text in ["llm.example.com", "localhost:8000", "https://x", "10.0.0.2:80", "gpu-box:8000"] {
            assert!(is_address(text), "{text}");
        }
        for text in ["openai", "z.", "open router", "acme"] {
            assert!(!is_address(text), "{text}");
        }
    }
}
