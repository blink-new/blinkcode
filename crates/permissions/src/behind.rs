//! The places that a text for PowerShell or cmd names, and the programs that it starts, as in
//! `powershell -Command "Get-Content C:\keys\a.txt; curl example.com"`. Nobody here reads these languages whole, so what
//! is found counts for a refusal or a question, and never for a permission.

use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    PowerShell,
    Cmd,
}

/// The language of this program, by its name without a folder.
pub(crate) fn language(program: &str) -> Option<Language> {
    let lower = program.to_lowercase();
    match lower.strip_suffix(".exe").unwrap_or(&lower) {
        "powershell" | "pwsh" | "pwsh-preview" => Some(Language::PowerShell),
        "cmd" => Some(Language::Cmd),
        _ => None,
    }
}

/// A file or a folder. `true`: it is changed.
pub(crate) type Named = (String, bool);

/// The first word of a statement and those behind it. The program stands without its folder and without `.exe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Started {
    pub words: Vec<String>,
    /// The pipe it is in, and its place there.
    pub pipe: usize,
    pub stage: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Found {
    pub names: BTreeSet<Named>,
    pub commands: Vec<Started>,
}

/// What `powershell` or `cmd` is told when it gets these words, `home` being the home folder. `UNKNOWN` stands for what
/// only the shell before it knows.
pub(crate) fn in_words(language: Language, words: &[String], home: Option<&str>) -> Found {
    let mut reader = Reader::new(language, home);
    reader.program(language, words, 0);
    reader.found
}

/// The same for a whole line in this language.
pub(crate) fn in_line(language: Language, line: &str, home: Option<&str>) -> Found {
    let mut reader = Reader::new(language, home);
    reader.read(line, 0);
    reader.found
}

pub(crate) const UNKNOWN: char = '\0';
/// A text in a text in a text.
const DEEPEST: u32 = 4;
/// Nobody writes so many by hand, and each is looked up.
const MOST: usize = 500;
const MOST_COMMANDS: usize = 100;
/// They stand before the command that they start.
const IN_FRONT: [&str; 4] = ["call", "do", "else", "return"];

/// Which words of a command it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Changes {
    Nothing,
    First,
    Last,
    All,
}

/// Commands that change files, by all of their names in both languages.
const CHANGES: [(&[&str], Changes); 3] = [
    (
        &[
            "set-content",
            "sc",
            "add-content",
            "ac",
            "clear-content",
            "clc",
            "out-file",
            "tee-object",
            "tee",
            "new-item",
            "ni",
            "export-csv",
            "epcsv",
            "export-clixml",
            "set-itemproperty",
            "sp",
            "set-acl",
        ],
        Changes::First,
    ),
    (&["copy-item", "cpi", "cp", "copy", "xcopy", "robocopy"], Changes::Last),
    (
        &[
            "remove-item",
            "ri",
            "rm",
            "rmdir",
            "rd",
            "del",
            "erase",
            "move-item",
            "mi",
            "mv",
            "move",
            "rename-item",
            "rni",
            "ren",
            "rename",
            "mkdir",
            "md",
        ],
        Changes::All,
    ),
];

const MOVES: [&str; 6] = ["cd", "chdir", "sl", "set-location", "pushd", "push-location"];
/// The parameter in front of a file that is written, whatever the command is.
const WRITTEN: [&str; 4] = ["destination", "outfile", "outputpath", "filepath"];
/// The parameter in front of what `Changes::First` is about.
const PATHS: [&str; 5] = ["path", "literalpath", "filepath", "pspath", "name"];

#[derive(Debug, Clone, Default)]
struct Text {
    text: String,
    /// At least a part of it stands in quotes.
    is_quoted: bool,
}

#[derive(Debug, Clone)]
enum Mark {
    Word(Text),
    /// `>`: the next word is written.
    Into,
}

struct Reader {
    language: Language,
    /// With `/`, also on Windows.
    home: Option<String>,
    variables: HashMap<String, String>,
    /// Where it went, after where it began.
    folders: Vec<String>,
    /// How many pipes there were.
    pipes: usize,
    /// What it reads is run, and not only a text in quotes.
    runs: bool,
    found: Found,
}

impl Reader {
    fn new(language: Language, home: Option<&str>) -> Self {
        let home = home.map(|home| home.replace('\\', "/").trim_start_matches("//?/").to_owned());
        let (variables, folders) = (HashMap::new(), Vec::new());
        Self { language, home, variables, folders, pipes: 0, runs: true, found: Found::default() }
    }

    /// The words that one of these programs gets: options first, and then a text.
    fn program(&mut self, language: Language, words: &[String], depth: u32) {
        let mut at = 0;
        while let Some(word) = words.get(at) {
            let value = words.get(at + 1).map(String::as_str).unwrap_or_default();
            at += 1;
            if language == Language::Cmd {
                // Git's Bash makes a folder of `/c`, so many write `//c`.
                let Some(option) = word.strip_prefix('/').map(|rest| rest.trim_start_matches('/')) else {
                    at -= 1;
                    break;
                };
                if option.to_lowercase().starts_with(['c', 'k', 'r']) {
                    // `/cdir` is `/c dir`.
                    let glued = option.chars().skip(1).collect::<String>();
                    let text = [std::slice::from_ref(&glued), &words[at..]].concat().join(" ");
                    return self.inside(language, &text, depth);
                }
                continue;
            }
            let Some(option) = word.strip_prefix(['-', '/']).map(str::to_lowercase) else {
                at -= 1;
                break;
            };
            let is = |name: &str| !option.is_empty() && name.starts_with(&option);
            if option == "ec" || is("encodedcommand") {
                let text = decoded(value).unwrap_or_default();
                self.inside(language, &text, depth);
                at += 1;
            } else if option == "cwa" || is("command") || option.starts_with("commandw") {
                break;
            } else if is("file") {
                // What a script does nobody knows. Its name and its words count as they are.
                return words[at..].iter().for_each(|word| self.name(word, false));
            } else if option == "wd" || is("workingdirectory") && option.starts_with("wo") {
                self.name(value, false);
                self.go(value);
                at += 1;
            } else if ["ex", "ep", "w", "v", "in", "if", "o", "of", "config", "settings", "custom", "psc"]
                .iter()
                .any(|start| option.starts_with(start))
            {
                at += 1;
            }
        }
        self.inside(language, &words[at.min(words.len())..].join(" "), depth);
    }

    /// A text of its own. Its variables and folders are as good as ours, for a name too many only refuses.
    fn inside(&mut self, language: Language, text: &str, depth: u32) {
        if depth < DEEPEST {
            let outer = std::mem::replace(&mut self.language, language);
            self.read(text, depth + 1);
            self.language = outer;
        }
    }

    /// The same for a text in quotes, which only some commands run.
    fn in_quotes(&mut self, command: &str, text: &str, depth: u32) {
        let outer = self.runs;
        self.runs &= ["iex", "invoke-expression"].contains(&command);
        self.inside(self.language, text, depth);
        self.runs = outer;
    }

    fn read(&mut self, text: &str, depth: u32) {
        let letters: Vec<char> = text.chars().collect();
        let is_powershell = self.language == Language::PowerShell;
        let (mut at, mut word, mut marks) = (0, None::<Text>, Vec::new());
        let mut assigned = None;
        let (mut place, mut is_called) = ((self.next_pipe(), 0), false);
        while let Some(&letter) = letters.get(at) {
            at += 1;
            match letter {
                '\'' | '‘' | '’' | '‚' | '‛' if is_powershell => {
                    let (inner, end) = quoted(&letters, at, &['\'', '‘', '’', '‚', '‛']);
                    at = end;
                    let word = word.get_or_insert_default();
                    word.is_quoted = true;
                    word.text.push_str(&inner);
                }
                '"' | '“' | '”' | '„' if is_powershell || letter == '"' => {
                    let ends: &[char] = if is_powershell { &['"', '“', '”', '„'] } else { &['"'] };
                    let (inner, end) = quoted(&letters, at, ends);
                    at = end;
                    let inner = self.filled(&inner);
                    let word = word.get_or_insert_default();
                    word.is_quoted = true;
                    word.text.push_str(&inner);
                }
                '`' if is_powershell => {
                    let next = letters.get(at).copied().filter(|next| !next.is_whitespace());
                    at += 1;
                    word.get_or_insert_default().text.extend(next);
                }
                '^' if !is_powershell => {
                    let next = letters.get(at).copied().filter(|next| !next.is_whitespace());
                    at += 1;
                    word.get_or_insert_default().text.extend(next);
                }
                '$' if is_powershell => {
                    let (name, end) = variable(&letters, at);
                    let after = letters[end..].iter().position(|next| !next.is_whitespace());
                    let after = after.map(|more| end + more);
                    let sets = |at: &usize| letters[*at] == '=' && letters.get(at + 1) != Some(&'=');
                    if let Some(equals) = after.filter(sets).filter(|_| word.is_none() && marks.is_empty()) {
                        assigned = Some(name);
                        at = equals + 1;
                        continue;
                    }
                    at = end;
                    let value = self.value(&name);
                    word.get_or_insert_default().text.push_str(&value);
                }
                '%' if !is_powershell => {
                    let end = letters[at..].iter().position(|next| *next == '%').map(|more| at + more);
                    let name: String = letters[at..end.unwrap_or(at)].iter().collect();
                    if name.is_empty() || name.contains(char::is_whitespace) {
                        word.get_or_insert_default().text.push(UNKNOWN);
                        continue;
                    }
                    at = end.unwrap_or(at) + 1;
                    let value = self.value(&name);
                    word.get_or_insert_default().text.push_str(&value);
                }
                '>' => {
                    // `2>`
                    let is_number = |word: &Text| word.text.chars().all(|c| c.is_ascii_digit() || c == '*');
                    marks.extend(word.take().filter(|word| !is_number(word)).map(Mark::Word));
                    while letters.get(at) == Some(&'>') {
                        at += 1;
                    }
                    if letters.get(at) == Some(&'&') {
                        at += 2;
                        continue;
                    }
                    marks.push(Mark::Into);
                }
                ';' | '|' | '&' | '(' | ')' | '{' | '}' | '\n' | '\r' => {
                    marks.extend(word.take().map(Mark::Word));
                    self.started(&marks, assigned.is_some(), is_called, place);
                    self.statement(&mut marks, assigned.take(), depth);
                    let is_pipe = letter == '|' && letters.get(at) != Some(&'|');
                    place = if is_pipe { (place.0, place.1 + 1) } else { (self.next_pipe(), 0) };
                    // `& 'C:\x\curl.exe'` starts what stands in the quotes.
                    is_called = letter == '&';
                }
                ',' | '<' => marks.extend(word.take().map(Mark::Word)),
                '=' if !is_powershell => marks.extend(word.take().map(Mark::Word)),
                _ if letter.is_whitespace() => marks.extend(word.take().map(Mark::Word)),
                _ => word.get_or_insert_default().text.push(letter),
            }
        }
        marks.extend(word.take().map(Mark::Word));
        self.started(&marks, assigned.is_some(), is_called, place);
        self.statement(&mut marks, assigned.take(), depth);
    }

    fn next_pipe(&mut self) -> usize {
        self.pipes += 1;
        self.pipes
    }

    /// Takes down the command of a statement. `is_called`: an `&` stands before it.
    fn started(&mut self, marks: &[Mark], is_assigned: bool, is_called: bool, (pipe, stage): (usize, usize)) {
        let mut words: Vec<&Text> = Vec::new();
        let mut marks = marks.iter();
        while let Some(mark) = marks.next() {
            match mark {
                Mark::Word(word) => words.push(word),
                // Where the output goes is no word of the command.
                Mark::Into => drop(marks.next()),
            }
        }
        let in_front = |word: &&Text| IN_FRONT.contains(&word.text.to_lowercase().as_str());
        let mut words = words.into_iter().skip_while(in_front).peekable();
        let Some(first) = words.next() else { return };
        // `$p = 'x'` and `'x' | sort` start nothing.
        let is_text = self.language == Language::PowerShell && first.is_quoted && !is_called;
        if is_text || is_assigned && words.peek().is_none() && first.is_quoted {
            return;
        }
        let name = first.text.trim_start_matches('@').rsplit(['/', '\\']).next().unwrap_or_default();
        let is_exe = name.to_lowercase().ends_with(".exe");
        let name = if is_exe { &name[..name.len() - 4] } else { name };
        if name.is_empty() || !self.runs || self.found.commands.len() >= MOST_COMMANDS {
            return;
        }
        let mut words: Vec<String> = words.map(|word| word.text.clone()).collect();
        words.insert(0, name.to_owned());
        // Windows starts the same program for `CURL`, also from WSL.
        if name.chars().any(char::is_uppercase) {
            let small = [vec![name.to_lowercase()], words[1..].to_vec()].concat();
            self.found.commands.push(Started { words: small, pipe, stage });
        }
        self.found.commands.push(Started { words, pipe, stage });
    }

    /// One command with its words. `assigned`: the variable that gets what it gives.
    fn statement(&mut self, marks: &mut Vec<Mark>, assigned: Option<String>, depth: u32) {
        let marks = std::mem::take(marks);
        let words: Vec<&Text> = marks
            .iter()
            .filter_map(|mark| if let Mark::Word(word) = mark { Some(word) } else { None })
            .collect();
        let Some(first) = words.first() else { return };
        if let Some(name) = assigned.filter(|_| words.len() == 1) {
            self.variables.insert(name.to_lowercase(), first.text.clone());
        }
        let command = first.text.to_lowercase();
        if let Some(language) = language(command.rsplit(['/', '\\']).next().unwrap_or(&command)) {
            let words: Vec<String> = words[1..].iter().map(|word| word.text.clone()).collect();
            return self.program(language, &words, depth);
        }
        let changes = CHANGES.iter().find(|(names, _)| names.contains(&command.as_str()));
        let changes = changes.map_or(Changes::Nothing, |(_, changes)| *changes);
        let is_option = |word: &Text| !word.is_quoted && self.is_option(&word.text);
        let last = words.iter().rposition(|word| !is_option(word)).unwrap_or_default();
        let (mut parameter, mut is_written) = (None::<String>, false);
        // How many words that are no options came, and how many words in all.
        let (mut plain, mut all) = (0, 0);
        let mut folder = None;
        for mark in &marks {
            let Mark::Word(word) = mark else {
                is_written = true;
                continue;
            };
            let place = all;
            all += 1;
            if self.language == Language::PowerShell && !word.is_quoted && self.is_option(&word.text) {
                // `-Path:x`
                let (name, value) = word.text.split_once(':').unwrap_or((&word.text, ""));
                let name = name.trim_start_matches('-').to_lowercase();
                if !value.is_empty() {
                    self.name(value, WRITTEN.contains(&name.as_str()) || changes == Changes::All);
                }
                parameter = Some(name);
                continue;
            }
            if !word.is_quoted && self.is_option(&word.text) {
                continue;
            }
            let before = parameter.take();
            let is = |names: &[&str]| before.as_deref().is_some_and(|name| names.contains(&name));
            let is_path = before.is_none() && plain == 1 || is(&PATHS);
            let changed = match changes {
                Changes::Nothing => false,
                Changes::First => place > 0 && is_path,
                Changes::Last => place > 0 && place == last && !is(&PATHS),
                Changes::All => place > 0,
            };
            self.name(&word.text, std::mem::take(&mut is_written) || changed || is(&WRITTEN));
            if plain == 1 && MOVES.contains(&command.as_str()) {
                folder = Some(word.text.clone());
            }
            plain += 1;
            let is_code = |c: char| c.is_whitespace() || ";|&()'\"".contains(c);
            if word.is_quoted && word.text.contains(is_code) {
                self.in_quotes(&command, &word.text, depth);
            }
        }
        if let Some(folder) = folder {
            self.go(&folder);
        }
    }

    /// `-Recurse`, and for cmd `/s` and `/a:h`.
    fn is_option(&self, text: &str) -> bool {
        match self.language {
            Language::PowerShell => {
                text.strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
            }
            Language::Cmd => text
                .strip_prefix('/')
                .is_some_and(|rest| rest.chars().count() < 3 || rest.chars().nth(1) == Some(':')),
        }
    }

    fn value(&self, name: &str) -> String {
        let name = name.to_lowercase();
        if let Some(value) = self.variables.get(&name) {
            return value.clone();
        }
        let is_home = ["home", "env:home", "env:userprofile", "userprofile"].contains(&name.as_str());
        if let Some(home) = self.home.as_ref().filter(|_| is_home) {
            return home.clone();
        }
        if ["pwd", "cd"].contains(&name.as_str()) { ".".into() } else { UNKNOWN.to_string() }
    }

    /// The text between two `"`, with the variables in it.
    fn filled(&self, text: &str) -> String {
        let sign = if self.language == Language::PowerShell { '$' } else { '%' };
        let letters: Vec<char> = text.chars().collect();
        let (mut out, mut at) = (String::new(), 0);
        while let Some(&letter) = letters.get(at) {
            at += 1;
            if letter != sign {
                out.push(letter);
                continue;
            }
            let (name, end) = if sign == '$' {
                variable(&letters, at)
            } else {
                let end = letters[at..].iter().position(|next| *next == '%').map_or(at, |more| at + more);
                (letters[at..end].iter().collect(), (end + 1).min(letters.len()))
            };
            at = end;
            out.push_str(&self.value(&name));
        }
        out
    }

    fn go(&mut self, folder: &str) {
        let Some(folder) = self.cleaned(folder) else { return };
        let below = self.folders.iter().filter(|_| !is_whole(&folder));
        let mut folders: Vec<String> = below.map(|above| format!("{above}/{folder}")).collect();
        folders.push(folder);
        self.folders.extend(folders.into_iter().filter(|folder| folder.len() < 4096));
        self.folders.truncate(MOST / 10);
    }

    /// Takes down a name, as seen from each folder in which it can be meant.
    fn name(&mut self, text: &str, is_written: bool) {
        if self.found.names.len() >= MOST {
            return;
        }
        let parts = [Some(text), text.split_once('=').map(|(_, value)| value)];
        let names: Vec<String> = parts.into_iter().flatten().filter_map(|text| self.cleaned(text)).collect();
        for name in names {
            let below = self.folders.iter().filter(|_| !is_whole(&name));
            let mut all: Vec<String> = below.map(|folder| format!("{folder}/{name}")).collect();
            all.push(name);
            for name in all {
                self.found.names.extend(is_written.then(|| (name.clone(), true)));
                self.found.names.insert((name, false));
            }
        }
    }

    /// The name as a path, or nothing when it is none or nobody knows all of it.
    fn cleaned(&self, text: &str) -> Option<String> {
        let text = text.trim();
        // `Microsoft.PowerShell.Core\FileSystem::C:\x`
        let text = text.to_lowercase().find("filesystem::").map_or(text, |at| &text[at + 12..]);
        let name = text.replace('\\', "/");
        let name = name.strip_prefix("//?/").unwrap_or(&name);
        if name.is_empty() || name.contains([UNKNOWN, '\n']) || name.starts_with('-') || name.contains("://")
        {
            return None;
        }
        Some(match name.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with('/')) {
            Some(rest) => format!("{}{rest}", self.home.as_ref()?),
            None => name.to_owned(),
        })
    }
}

/// Whether it says itself where it begins.
fn is_whole(name: &str) -> bool {
    name.starts_with('/') || name.chars().nth(1) == Some(':')
}

/// The text up to the quote that ends it, and where it goes on. Two quotes stand for one.
fn quoted(letters: &[char], from: usize, ends: &[char]) -> (String, usize) {
    let (mut text, mut at) = (String::new(), from);
    while let Some(letter) = letters.get(at) {
        at += 1;
        if *letter == '`' && ends.contains(&'"') {
            text.extend(letters.get(at));
            at += 1;
        } else if !ends.contains(letter) {
            text.push(*letter);
        } else if letters.get(at).is_some_and(|next| ends.contains(next)) {
            text.push(*letter);
            at += 1;
        } else {
            break;
        }
    }
    (text, at.min(letters.len()))
}

/// The name of a variable whose `$` stands before `from`, and where it goes on.
fn variable(letters: &[char], from: usize) -> (String, usize) {
    if letters.get(from) == Some(&'{') {
        let end = letters[from..].iter().position(|letter| *letter == '}').map(|more| from + more);
        let end = end.unwrap_or(letters.len());
        return (letters[(from + 1).min(end)..end].iter().collect(), (end + 1).min(letters.len()));
    }
    let of_a_name = |letter: &char| letter.is_alphanumeric() || *letter == '_';
    let mut end = from + letters[from..].iter().take_while(|letter| of_a_name(letter)).count();
    // `$env:HOME`
    if letters.get(end) == Some(&':') && letters.get(end + 1).is_some_and(of_a_name) {
        end += 1 + letters[end + 1..].iter().take_while(|letter| of_a_name(letter)).count();
    }
    (letters[from..end].iter().collect(), end)
}

/// The text behind `-EncodedCommand`: Base64 of UTF-16.
fn decoded(text: &str) -> Option<String> {
    let value = |letter: u8| {
        Some(u32::from(match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        }))
    };
    let mut bytes = Vec::new();
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let bits = four.iter().try_fold(0, |bits, letter| Some(bits << 6 | value(*letter)?))?;
        let bits = bits << (6 * (4 - four.len()));
        bytes.extend_from_slice(&bits.to_be_bytes()[1..four.len()]);
    }
    let pairs: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    Some(String::from_utf16_lossy(&pairs))
}
