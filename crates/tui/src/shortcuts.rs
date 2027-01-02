//! Keys of the person's own choice, from a file such as
//! `{"ctrl+e": "editor", "ctrl+k ctrl+t": "/theme dark", "ctrl+s": null}`.

use serde::de::{Deserializer as _, MapAccess, Visitor};

use crate::{
    foreign_keys,
    input::{Code, Key},
};

/// How long the next key of a shortcut of several keys may take.
const NEXT_MS: u64 = 3_000;

/// Something a key does, as the file calls it, with the key it has at first. What people read is
/// [`crate::app::key_name`].
pub const ACTIONS: &[(&str, &str)] = &[
    ("send", "enter"),
    ("send-now", "ctrl+enter"),
    ("send-later", "tab"),
    ("commands", "ctrl+p"),
    ("mode", "shift+tab"),
    ("model", "alt+p"),
    ("effort", "alt+t"),
    ("agents", "ctrl+t"),
    ("stop-agents", "alt+x"),
    ("steps", "alt+s"),
    ("view", "alt+o"),
    ("read", "ctrl+o"),
    ("editor", "ctrl+g"),
    ("history", "ctrl+r"),
    ("background", "ctrl+b"),
    ("aside", "ctrl+s"),
    ("new-line", "ctrl+j"),
    ("take-back", "ctrl+_"),
    ("redraw", "ctrl+l"),
    ("pause", "ctrl+z"),
];

const LATER: &str = "send-later";
const NEW_LINE: &str = "new-line";
const SENDS: [&str; 3] = ["send", "send-now", LATER];
/// What [`LATER`] is, wherever it is bound to.
pub const SEND_LATER: Key = Key { ctrl: true, alt: true, ..Key::new(Code::Enter) };

/// They stop, leave, send and close, everywhere. Without them there would be no way out. The
/// last three are other names of Enter, Tab and Backspace.
const RESERVED: [&str; 7] = ["ctrl+c", "ctrl+d", "enter", "esc", "ctrl+m", "ctrl+i", "ctrl+h"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// The key that does this from the beginning.
    Press(Key),
    Command(String),
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Own {
    keys: Vec<Key>,
    target: Target,
    /// As it is written in the file.
    does: String,
}

impl Own {
    fn breaks_with_enter(&self) -> bool {
        self.keys == [Key::new(Code::Enter)] && self.does == NEW_LINE
    }

    fn sends_without_enter(&self) -> bool {
        self.keys != [Key::new(Code::Enter)] && SENDS.contains(&&*self.does)
    }
}

/// What became of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// Go on with this one.
    Key(Key),
    Command(String),
    /// More keys belong to it: which ones, and what they do.
    Wait(Vec<(String, String)>),
    Nothing,
}

#[derive(Debug, Default)]
pub struct Shortcuts {
    own: Vec<Own>,
    waiting: Vec<Key>,
    until: u64,
}

impl Shortcuts {
    /// Every line that can't hold is left out and named.
    pub fn read(text: &str) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let entries = match (foreign_keys::read(text), entries(text)) {
            (Some(theirs), _) => {
                problems.extend(theirs.problem());
                theirs.entries
            }
            (None, Ok(entries)) => entries,
            (None, Err(error)) => {
                return (Self::default(), vec![format!("Your keys can't be read: {error}")]);
            }
        };
        let mut own: Vec<Own> = Vec::new();
        let may_break = entries.iter().any(|(name, does)| sends_without_enter(name, does.as_deref()));
        for (name, does) in entries {
            match line(&name, does.as_deref(), may_break) {
                Ok(new) => match own.iter().find(|other| collide(&other.keys, &new.keys)) {
                    Some(other) => problems.push(format!(
                        "{name} and {} can't both hold, so {name} is left out",
                        shown(&other.keys)
                    )),
                    None => own.push(new),
                },
                Err(why) => problems.push(format!("{name}: {why}")),
            }
        }
        (Self { own, ..Self::default() }, problems)
    }

    /// The keys that send, as the person has them in Claude Code, and Enter as a new line when another one sends. What
    /// their own file says about one of them is nearer, and the rest of that file is about things that are different
    /// here.
    pub fn also_send_with(&mut self, theirs: &str) {
        let theirs = foreign_keys::read(theirs).map(|theirs| theirs.entries).unwrap_or_default();
        let known: Vec<String> = self.own.iter().map(|own| own.does.clone()).collect();
        for (name, does) in theirs {
            let breaks = does.as_deref() == Some(NEW_LINE) && is_enter(&name);
            let is_for_sending = |does: &String| breaks || SENDS.contains(&&**does) && !known.contains(does);
            let Some(does) = does.filter(is_for_sending) else { continue };
            if let Ok(new) = line(&name, Some(&does), true)
                && !self.own.iter().any(|other| collide(&other.keys, &new.keys))
            {
                self.own.push(new);
            }
        }
        if !self.own.iter().any(|own| own.sends_without_enter()) {
            self.own.retain(|own| !own.breaks_with_enter());
        }
    }

    /// Enter writes a new line, and another key sends.
    pub fn breaks_with_enter(&self) -> bool {
        self.own.iter().any(Own::breaks_with_enter)
    }

    pub fn press(&mut self, key: Key, now: u64) -> Taken {
        if now > self.until {
            self.waiting.clear();
        }
        let pressed: Vec<Key> = self.waiting.iter().copied().chain([bare(key)]).collect();
        let fits: Vec<&Own> = self.own.iter().filter(|own| own.keys.starts_with(&pressed)).collect();
        if let Some(own) = fits.iter().find(|own| own.keys.len() == pressed.len()) {
            self.waiting.clear();
            return match &own.target {
                Target::Press(target) => Taken::Key(Key { repeat: key.repeat, burst: key.burst, ..*target }),
                Target::Command(command) => Taken::Command(command.clone()),
                Target::Nothing => Taken::Nothing,
            };
        }
        if !fits.is_empty() {
            let next = fits.iter().map(|own| (shown(&own.keys[pressed.len()..]), own.does.clone())).collect();
            (self.waiting, self.until) = (pressed, now + NEXT_MS);
            return Taken::Wait(next);
        }
        // Nothing begins like this, so the key is what it always was.
        if std::mem::take(&mut self.waiting).is_empty() { Taken::Key(key) } else { Taken::Nothing }
    }

    /// Something else came in between.
    pub fn forget_waiting(&mut self) {
        self.waiting.clear();
    }

    /// The keys that do this now, the person's own ones first.
    pub fn keys_of(&self, action: &str) -> String {
        let default = ACTIONS.iter().find(|(name, _)| *name == action).map(|(_, key)| *key);
        let own = self.own.iter().filter(|own| own.does == action).map(|own| shown(&own.keys));
        let is_free =
            |key: &&str| key_named(key).is_ok_and(|key| !self.own.iter().any(|own| own.keys[0] == key));
        own.chain(default.filter(is_free).map(str::to_owned)).collect::<Vec<_>>().join(", ")
    }

    /// What the person set up, for the help.
    pub fn own(&self) -> impl Iterator<Item = (String, &str)> {
        self.own.iter().map(|own| (shown(&own.keys), own.does.as_str()))
    }
}

/// The name of a key that may get a new meaning, or why it can't.
pub fn may_change(key: Key) -> Result<String, String> {
    let name = shown(&[bare(key)]);
    if RESERVED.contains(&name.as_str()) {
        return Err(format!("{name} always does the same, so that there is a way out"));
    }
    if matches!(key.code, Code::Char(_)) && !key.ctrl && !key.alt {
        return Err("A letter alone is for writing. Hold ctrl or alt with it".to_owned());
    }
    Ok(name)
}

/// Whether the file has keys that can be taken out. One that nobody can read has.
pub fn has_own(text: &str) -> Result<bool, String> {
    is_ours(text)?;
    Ok(!text.trim().is_empty() && entries(text).map_or(true, |entries| !entries.is_empty()))
}

/// The file of another program is never written to.
fn is_ours(text: &str) -> Result<(), String> {
    foreign_keys::read(text).map_or(Ok(()), |theirs| {
        Err(format!("your keys are in the form of {}, so change them in that file", theirs.from))
    })
}

/// The file with one more line. Another own key of the same action goes away.
pub fn with(text: &str, key: &str, action: &str) -> Result<String, String> {
    is_ours(text)?;
    let mut entries = if text.trim().is_empty() { Vec::new() } else { entries(text)? };
    entries.retain(|(name, does)| name != key && does.as_deref() != Some(action));
    entries.push((key.to_owned(), Some(action.to_owned())));
    let json = |text: &str| serde_json::Value::from(text).to_string();
    let lines: Vec<_> = entries
        .iter()
        .map(|(name, does)| format!("  {}: {}", json(name), does.as_deref().map_or("null".to_owned(), json)))
        .collect();
    Ok(format!("{{\n{}\n}}\n", lines.join(",\n")))
}

fn is_enter(name: &str) -> bool {
    key_named(name.trim()).is_ok_and(|key| key == Key::new(Code::Enter))
}

fn sends_without_enter(name: &str, does: Option<&str>) -> bool {
    !is_enter(name) && does.is_some() && line(name, does, false).is_ok_and(|own| own.sends_without_enter())
}

/// `may_break`: another key sends, so Enter may begin a new line.
fn line(name: &str, does: Option<&str>, may_break: bool) -> Result<Own, String> {
    let keys = name.split_whitespace().map(key_named).collect::<Result<Vec<_>, _>>()?;
    let first = *keys.first().ok_or("no key is named")?;
    // Enter sends, unless another key does. When, is the person's choice.
    let is_choice = matches!(does, Some("send-now" | LATER)) || may_break && does == Some(NEW_LINE);
    if !(keys == [Key::new(Code::Enter)] && is_choice) {
        may_change(first)?;
    }
    let target = match does {
        None => Target::Nothing,
        Some(command) if command.starts_with('/') => Target::Command(command.to_owned()),
        Some(action) => {
            let known = ACTIONS.iter().find(|(name, _)| *name == action);
            let (_, key) = known.ok_or_else(|| {
                let names: Vec<_> = ACTIONS.iter().map(|(name, _)| *name).collect();
                format!("there is no action {action}. There are {}, and any /command", names.join(", "))
            })?;
            // Tab has other meanings where nothing works. This one is only about what was written.
            Target::Press(if action == LATER { SEND_LATER } else { key_named(key)? })
        }
    };
    Ok(Own { keys, target, does: does.unwrap_or("nothing").to_owned() })
}

/// One of them is the beginning of the other, or both are the same.
fn collide(a: &[Key], b: &[Key]) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// Keys in the order of the file, a key that stands there twice included.
fn entries(text: &str) -> Result<Vec<(String, Option<String>)>, String> {
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<(String, Option<String>)>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("an object such as {\"ctrl+e\": \"editor\"}")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = map.next_entry()? {
                out.push(entry);
            }
            Ok(out)
        }
    }
    serde_json::Deserializer::from_str(text).deserialize_map(Entries).map_err(|error| error.to_string())
}

/// The key alone, however it was pressed. A capital letter is the letter with Shift.
fn bare(key: Key) -> Key {
    let (code, shift) = match key.code {
        Code::Char(letter) if letter.is_ascii_uppercase() => (Code::Char(letter.to_ascii_lowercase()), true),
        // Which sign Shift makes is the keyboard's business.
        Code::Char(letter) if !letter.is_ascii_lowercase() => (Code::Char(letter), false),
        code => (code, key.shift),
    };
    Key { code, shift, repeat: false, burst: false, ..key }
}

const NAMES: [(&str, Code); 14] = [
    ("enter", Code::Enter),
    ("esc", Code::Escape),
    ("tab", Code::Tab),
    ("backspace", Code::Backspace),
    ("delete", Code::Delete),
    ("up", Code::Up),
    ("down", Code::Down),
    ("left", Code::Left),
    ("right", Code::Right),
    ("home", Code::Home),
    ("end", Code::End),
    ("pageup", Code::PageUp),
    ("pagedown", Code::PageDown),
    ("space", Code::Char(' ')),
];

/// What other programs call them.
const OTHER_NAMES: [(&str, Code); 2] = [("return", Code::Enter), ("escape", Code::Escape)];

/// `ctrl+shift+k`
fn key_named(name: &str) -> Result<Key, String> {
    let lower = name.to_lowercase();
    let (before, last) = match lower.strip_suffix('+') {
        // `ctrl++`
        Some(before) if !before.is_empty() => (before.trim_end_matches('+'), "+"),
        _ => lower.rsplit_once('+').unwrap_or(("", &lower)),
    };
    let mut letters = last.chars();
    let code = match (letters.next(), letters.next()) {
        (Some(only), None) => Code::Char(only),
        _ => match NAMES.iter().chain(&OTHER_NAMES).find(|(name, _)| *name == last) {
            Some((_, code)) => *code,
            None => last
                .strip_prefix('f')
                .and_then(|number| number.parse().ok())
                .filter(|number| (1..=24).contains(number))
                .map(Code::Function)
                .ok_or_else(|| format!("there is no key {last}"))?,
        },
    };
    let mut key = Key::new(code);
    for part in before.split('+').filter(|part| !part.is_empty()) {
        match part {
            "ctrl" | "control" => key.ctrl = true,
            "alt" | "option" | "opt" | "meta" => key.alt = true,
            "shift" => key.shift = true,
            other => return Err(format!("there is no {other} to hold")),
        }
    }
    Ok(bare(key))
}

fn shown(keys: &[Key]) -> String {
    let one = |key: &Key| {
        let mut out = String::new();
        for (is_held, name) in [(key.ctrl, "ctrl+"), (key.alt, "alt+"), (key.shift, "shift+")] {
            out.push_str(if is_held { name } else { "" });
        }
        match key.code {
            Code::Function(number) => out.push_str(&format!("f{number}")),
            code => match (NAMES.iter().find(|(_, named)| *named == code), code) {
                (Some((name, _)), _) => out.push_str(name),
                (None, Code::Char(letter)) => out.push(letter),
                (None, _) => {}
            },
        }
        out
    };
    keys.iter().map(one).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        key_named(name).unwrap()
    }

    #[test]
    fn every_action_has_a_key_and_its_name_is_read_back() {
        for (name, default) in ACTIONS {
            assert_eq!(shown(&[key(default)]), *default);
            assert_eq!(Shortcuts::default().keys_of(name), *default);
        }
        for name in ["ctrl++", "alt+space", "f12", "ctrl+shift+k", "alt+/"] {
            assert_eq!(shown(&[key(name)]), name);
        }
        assert_eq!(bare(Key { alt: true, ..Key::new(Code::Char('K')) }), key("alt+shift+k"));
    }

    #[test]
    fn a_key_does_what_the_file_says() {
        let (mut own, problems) = Shortcuts::read(r#"{"ctrl+e": "editor", "f5": "/usage", "ctrl+s": null}"#);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(own.press(key("ctrl+e"), 0), Taken::Key(key("ctrl+g")));
        assert_eq!(own.press(key("f5"), 0), Taken::Command("/usage".into()));
        assert_eq!(own.press(key("ctrl+s"), 0), Taken::Nothing);
        assert_eq!(own.press(key("ctrl+g"), 0), Taken::Key(key("ctrl+g")), "the first key still works");
        assert_eq!((own.keys_of("editor").as_str(), own.keys_of("aside").as_str()), ("ctrl+e, ctrl+g", ""));
    }

    /// A file of another agent, as it is, or as a link to it.
    #[test]
    fn the_files_of_other_agents_work_as_they_are() {
        let claude = r#"{"bindings": [{"context": "Chat", "bindings": {
            "ctrl+e": "chat:externalEditor", "opt+escape": "chat:stash", "enter": "chat:newline"}}]}"#;
        let (mut own, problems) = Shortcuts::read(claude);
        assert_eq!(own.press(key("ctrl+e"), 0), Taken::Key(key("ctrl+g")));
        assert_eq!(own.press(key("alt+esc"), 0), Taken::Key(key("ctrl+s")));
        assert!(problems.len() == 1 && problems[0].contains("enter always does the same"), "{problems:?}");
        let (mut own, problems) = Shortcuts::read(r#"{"keybinds": {"session.new": "<leader>n"}}"#);
        assert_eq!(problems, Vec::<String>::new());
        assert!(matches!(own.press(key("ctrl+x"), 0), Taken::Wait(_)));
        assert_eq!(own.press(key("n"), 10), Taken::Command("/new".into()));
        // They stay theirs: we never write into them.
        assert!(with(claude, "f5", "model").unwrap_err().contains("in the form of Claude Code"));
    }

    /// Lines of Claude Code's own file count for the keys that send, unless ours says something about them.
    #[test]
    fn the_keys_that_send_come_along() {
        let theirs = r#"{"bindings": [{"context": "Chat", "bindings": {"enter": "chat:queueSubmit",
            "alt+n": "chat:sendNow", "ctrl+e": "chat:externalEditor", "ctrl+enter": "chat:submit"}}]}"#;
        let (mut own, _) = Shortcuts::read("");
        own.also_send_with(theirs);
        assert_eq!(own.press(key("enter"), 0), Taken::Key(SEND_LATER));
        assert_eq!(own.press(key("alt+n"), 0), Taken::Key(key("ctrl+enter")));
        assert_eq!(own.press(key("ctrl+enter"), 0), Taken::Key(key("enter")));
        assert_eq!(own.press(key("ctrl+e"), 0), Taken::Key(key("ctrl+e")), "only those");
        let (mut own, _) = Shortcuts::read(r#"{"f5": "send-now", "enter": "send-later"}"#);
        own.also_send_with(theirs);
        assert_eq!(own.press(key("alt+n"), 0), Taken::Key(key("alt+n")));
        assert_eq!(own.press(key("f5"), 0), Taken::Key(key("ctrl+enter")));
        own.also_send_with("no file");
    }

    /// Many write with Enter and send with Ctrl+Enter. Without a key that sends, Enter stays what it is.
    #[test]
    fn enter_writes_a_new_line_when_another_key_sends() {
        let theirs = |more: &str| {
            format!(
                r#"{{"bindings": [{{"context": "Chat", "bindings": {{"enter": "chat:newline"{more}}}}}]}}"#
            )
        };
        let after = |ours: &str, theirs: &str| {
            let (mut own, problems) = Shortcuts::read(ours);
            own.also_send_with(theirs);
            (own.press(key("enter"), 0), own.press(key("ctrl+enter"), 0), own.breaks_with_enter(), problems)
        };
        let (line, sends, none) = (Taken::Key(key("ctrl+j")), Taken::Key(key("enter")), Vec::<String>::new());
        let both = theirs(r#", "ctrl+enter": "chat:submit""#);
        let changed = (line.clone(), sends.clone(), true, none.clone());
        assert_eq!(after("{}", &both), changed);
        // The same as a file of ours, and as a link to theirs.
        assert_eq!(after(&both, ""), changed);
        assert_eq!(after(r#"{"enter": "new-line", "ctrl+enter": "send"}"#, ""), changed);
        let usual = Taken::Key(key("ctrl+enter"));
        assert_eq!(after("{}", &theirs("")), (sends.clone(), usual, false, none));
        let (enter, _, breaks, problems) = after(r#"{"enter": "new-line"}"#, "");
        assert!(enter == sends && !breaks && problems[0].contains("always does the same"), "{problems:?}");
    }

    /// CC-872, F-0647: at one second and not at four, and the possible next keys are named.
    #[test]
    fn several_keys_in_a_row() {
        let text = r#"{"ctrl+k ctrl+t": "/theme dark", "ctrl+k m": "model"}"#;
        let (mut own, _) = Shortcuts::read(text);
        let next =
            vec![("ctrl+t".to_owned(), "/theme dark".to_owned()), ("m".to_owned(), "model".to_owned())];
        assert_eq!(own.press(key("ctrl+k"), 0), Taken::Wait(next));
        assert_eq!(own.press(key("ctrl+t"), 1_000), Taken::Command("/theme dark".into()));
        own.press(key("ctrl+k"), 2_000);
        assert_eq!(own.press(key("m"), 6_000), Taken::Key(key("m")), "too late, so it is a letter");
        own.press(key("ctrl+k"), 7_000);
        assert_eq!(own.press(key("x"), 7_100), Taken::Nothing, "it was meant for the shortcut");
    }

    #[test]
    fn what_cannot_hold_is_refused_and_named() {
        let text = r#"{"ctrl+c": "editor", "e": "editor", "ctrl+e": "fly", "hyper+e": "editor", "ctrl+k": "model",
                       "ctrl+k ctrl+t": "agents", "ctrl+k": "read", "ctrl+b": "read"}"#;
        let (own, problems) = Shortcuts::read(text);
        let wanted = [
            "way out",
            "for writing",
            "no action fly",
            "no hyper",
            "ctrl+k ctrl+t and ctrl+k",
            "ctrl+k and ctrl+k",
        ];
        assert_eq!(problems.len(), wanted.len(), "{problems:#?}");
        for (problem, wanted) in problems.iter().zip(wanted) {
            assert!(problem.contains(wanted), "{problem}");
        }
        assert_eq!(own.own().map(|(keys, _)| keys).collect::<Vec<_>>(), ["ctrl+k", "ctrl+b"]);
        assert!(Shortcuts::read("{oops").1[0].contains("line 1"));
    }

    #[test]
    fn a_new_key_takes_the_place_of_the_one_before() {
        let text = with("", "ctrl+e", "editor").unwrap();
        assert_eq!(text, "{\n  \"ctrl+e\": \"editor\"\n}\n");
        let text = with(&text, "f5", "/usage").unwrap();
        let text = with(&text, "alt+e", "editor").unwrap();
        assert_eq!(text, "{\n  \"f5\": \"/usage\",\n  \"alt+e\": \"editor\"\n}\n");
    }
}
