//! A shell line as a tree.
//!
//! Commands run in Bash, Zsh or `sh`, whichever is there, so this reader is strict on purpose:
//! it accepts what all of them read in one way, and refuses the rest with a reason. A refusal
//! is a question to the person, never a guess. `tests/shells.rs` compares it with real shells.
//!
//! What only Bash and Zsh have is read only where one of them runs the line: see [`Dialect`].

use blinkcode_protocol::hides;
use thiserror::Error;

use crate::facts::is_name;

/// Longer lines are asked about: nobody can check them at a glance.
const MOST_CHARACTERS: usize = 10_000;
const DEEPEST: u32 = 32;
const MOST_WORDS_FROM_BRACES: usize = 64;

/// Why a line can't be read. Said to a person, after "It can't be checked: ".
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct Unreadable(pub(crate) String);

pub(crate) type Read<T> = Result<T, Unreadable>;

pub(crate) fn refuse<T>(why: impl Into<String>) -> Read<T> {
    Err(Unreadable(why.into()))
}

/// Who reads the text. dash and BusyBox take `ls &>x evil` for two commands, and Bash for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dialect {
    /// Bash or Zsh.
    #[default]
    Bash,
    /// Whatever `sh` is on this computer: dash, BusyBox, or Bash under that name. So only what they all
    /// read in the same way.
    Sh,
}

impl Dialect {
    /// Of a shell by the name of its program.
    pub(crate) fn of(name: &str) -> Self {
        if matches!(name, "bash" | "zsh") { Self::Bash } else { Self::Sh }
    }
}

/// What stands between a command and the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joint {
    Start,
    /// `&&`
    And,
    /// `||`
    Or,
    /// `;`, a new line, or `&`
    Then,
}

#[derive(Debug, Clone)]
pub(crate) struct Link {
    pub joint: Joint,
    pub node: Node,
    pub background: bool,
}

#[derive(Debug, Clone)]
pub(crate) enum Node {
    Simple(Simple),
    Pipe(Vec<Node>),
    List(Vec<Link>),
    Compound(Box<Compound>, Vec<Redirect>),
}

#[derive(Debug, Clone)]
pub(crate) enum Compound {
    Group(Node),
    Subshell(Node),
    For {
        name: String,
        words: Option<Vec<Pieces>>,
        body: Node,
    },
    /// `for ((…))`
    Count {
        header: Vec<Sum>,
        body: Node,
    },
    /// `while` and `until`
    Loop {
        test: Node,
        body: Node,
    },
    If {
        arms: Vec<(Node, Node)>,
        otherwise: Option<Node>,
    },
    Case {
        word: Pieces,
        arms: Vec<(Vec<Pieces>, Node)>,
    },
    Function {
        name: String,
        body: Node,
    },
    /// `[[ … ]]`
    Test(Vec<Pieces>),
    /// `(( … ))`
    Sum(Vec<Sum>),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Simple {
    pub assignments: Vec<Assignment>,
    pub words: Vec<Pieces>,
    pub redirects: Vec<Redirect>,
}

#[derive(Debug, Clone)]
pub(crate) struct Assignment {
    pub name: String,
    pub value: Pieces,
    /// `name=(…)`, or `name+=…`: what it holds after that isn't followed.
    pub untold: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Redirect {
    pub kind: RedirectKind,
    pub target: Pieces,
    /// `&>` for an `sh`. Some end the command in front of it there and run it in the background.
    pub may_part: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectKind {
    Read,
    Write,
    Both,
    /// Text given in the line itself, with `<<` or `<<<`.
    Text,
}

pub(crate) type Pieces = Vec<Piece>;

/// A part of a word, after quotes are gone and before anything is filled in.
#[derive(Debug, Clone)]
pub(crate) enum Piece {
    Text {
        text: String,
        quoted: bool,
    },
    Star,
    Question,
    /// What stands between `[` and `]`.
    Class(String),
    /// `~` where the shell puts the home folder.
    Home,
    Open,
    Comma,
    Close,
    Variable {
        name: String,
        quoted: bool,
        change: Change,
    },
    Command {
        script: Box<Node>,
        quoted: bool,
    },
    /// `<(…)` or `>(…)`
    Process(Box<Node>),
    Sum(Vec<Sum>),
    /// A number nobody knows yet, such as `$?`.
    Number,
    Unknown {
        quoted: bool,
    },
    /// The text of `<<`, by its place in [`Tree::texts`].
    Below(usize),
}

#[derive(Debug, Clone)]
pub(crate) enum Change {
    None,
    /// `${name:-…}`
    Default(Pieces),
    Length,
    /// `${name:?…}`: the shell stops when it is empty.
    Guarded(Pieces),
    /// Everything else in `${…}`; the pieces may hold commands.
    Other(Pieces),
}

/// What a calculation uses. The shell runs code hidden in a variable's value here, so every
/// one of these must be known to be a number.
#[derive(Debug, Clone)]
pub(crate) enum Sum {
    Name(String),
    Command(Node),
}

#[derive(Debug, Clone)]
pub(crate) struct Tree {
    pub dialect: Dialect,
    pub root: Node,
    pub texts: Vec<Pieces>,
    /// The name of every function that is defined anywhere in it, each time.
    pub functions: Vec<String>,
}

pub(crate) fn parse(source: &str, dialect: Dialect) -> Read<Tree> {
    let text: Vec<char> = source.chars().collect();
    if text.len() > MOST_CHARACTERS {
        return refuse(format!("it is longer than {MOST_CHARACTERS} characters"));
    }
    if text.ends_with(&['\\', '\n']) {
        return refuse("it ends with a joined line and nothing behind it");
    }
    let mut previous = ' ';
    for &c in &text {
        if c.is_control() && c != '\n' && c != '\t' {
            return refuse(format!("it holds the control character U+{:04X}", c as u32));
        }
        if hides(c, previous) {
            return refuse(format!(
                "it holds the invisible character U+{:04X}, which makes it look different from what runs",
                c as u32
            ));
        }
        previous = c;
    }
    let mut parser = Parser {
        dialect,
        text,
        at: 0,
        depth: 0,
        waiting: Vec::new(),
        texts: Vec::new(),
        functions: Vec::new(),
        lines: 0,
    };
    let root = parser.list(&[])?;
    if parser.peek().is_some() {
        return refuse(format!("`{}` stands where no command can end", parser.here()));
    }
    if !parser.waiting.is_empty() {
        return refuse("the text after `<<` is missing");
    }
    Ok(Tree { dialect, root, texts: parser.texts, functions: parser.functions })
}

struct Waiting {
    end: String,
    literal: bool,
    tabs: bool,
    place: usize,
}

struct Parser {
    dialect: Dialect,
    text: Vec<char>,
    at: usize,
    depth: u32,
    waiting: Vec<Waiting>,
    texts: Vec<Pieces>,
    functions: Vec<String>,
    /// How many new lines were passed, to see whether a substitution holds one.
    lines: usize,
}

const RESERVED: [&str; 19] = [
    "if", "then", "elif", "else", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "{",
    "}", "!", "function", "select", "coproc",
];

impl Parser {
    /// Everything that `sh` doesn't have goes through here.
    fn only_in_bash(&self, what: &str) -> Read<()> {
        match self.dialect {
            Dialect::Bash => Ok(()),
            Dialect::Sh => refuse(format!("not every `sh` reads `{what}` as Bash does")),
        }
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.text.get(self.at + ahead).copied()
    }

    fn here(&self) -> String {
        self.text[self.at.min(self.text.len())..].iter().take(12).collect()
    }

    fn starts(&self, what: &str) -> bool {
        what.chars().enumerate().all(|(index, c)| self.peek_at(index) == Some(c))
    }

    fn eat(&mut self, what: &str) -> bool {
        let found = self.starts(what);
        if found {
            self.at += what.chars().count();
        }
        found
    }

    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        if self.depth >= DEEPEST {
            return refuse("it is nested too deeply");
        }
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        result
    }

    /// Spaces, joined lines and comments.
    fn blanks(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t') => self.at += 1,
                Some('\\') if self.peek_at(1) == Some('\n') => self.at += 2,
                Some('#') if self.at_word_start() => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                _ => return,
            }
        }
    }

    fn at_word_start(&self) -> bool {
        // After a joined line the word goes on, and shells differ about `#` there.
        self.at == 0
            || matches!(self.text[self.at - 1], ' ' | '\t' | ';' | '&' | '|' | '(' | ')')
            || (self.text[self.at - 1] == '\n' && !(self.at > 1 && self.text[self.at - 2] == '\\'))
    }

    fn new_line(&mut self) -> Read<()> {
        self.at += 1;
        self.lines += 1;
        for waiting in std::mem::take(&mut self.waiting) {
            self.text_below(waiting)?;
        }
        Ok(())
    }

    fn blanks_and_lines(&mut self) -> Read<()> {
        loop {
            self.blanks();
            if self.peek() != Some('\n') {
                return Ok(());
            }
            self.new_line()?;
        }
    }

    /// The reserved word at this place, when there is one.
    fn reserved(&self) -> Option<&'static str> {
        RESERVED.into_iter().find(|word| {
            self.starts(word)
                && self
                    .peek_at(word.len())
                    .is_none_or(|c| matches!(c, ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>'))
        })
    }

    fn expect(&mut self, word: &'static str) -> Read<()> {
        self.blanks_and_lines()?;
        if self.reserved() == Some(word) {
            self.at += word.len();
            return Ok(());
        }
        refuse(format!("`{word}` is missing before `{}`", self.here()))
    }

    /// Commands up to one of the words in `end`, a closing bracket, or the end.
    fn list(&mut self, end: &[&str]) -> Read<Node> {
        self.deeper(|parser| parser.links(end))
    }

    fn links(&mut self, end: &[&str]) -> Read<Node> {
        let mut links = Vec::new();
        let mut joint = Joint::Start;
        loop {
            self.blanks_and_lines()?;
            let done = match self.peek() {
                None | Some(')') => true,
                Some(';') if end.contains(&";;") && (self.starts(";;") || self.starts(";&")) => true,
                _ => self.reserved().is_some_and(|word| end.contains(&word)),
            };
            if done {
                if matches!(joint, Joint::And | Joint::Or) {
                    return refuse("a command is missing at its end");
                }
                return Ok(Node::List(links));
            }
            let node = self.pipe()?;
            self.blanks();
            let mut background = false;
            let next = if self.eat("&&") {
                Joint::And
            } else if self.eat("||") {
                Joint::Or
            } else if self.starts(";;") || self.starts(";&") || self.eat(";") {
                Joint::Then
            } else if self.peek() == Some('&') {
                self.at += 1;
                if matches!(self.peek(), Some('|' | '!')) {
                    return refuse("shells read `&|` and `&!` in different ways");
                }
                background = true;
                Joint::Then
            } else if matches!(self.peek(), None | Some('\n' | ')')) {
                Joint::Then
            } else {
                return refuse(format!("`{}` stands where a command should end", self.here()));
            };
            links.push(Link { joint, node, background });
            joint = next;
        }
    }

    fn pipe(&mut self) -> Read<Node> {
        if self.reserved() == Some("!") {
            self.at += 1;
            self.blanks();
        }
        let mut parts = vec![self.command()?];
        loop {
            self.blanks();
            if self.starts("||") || !self.eat("|") {
                break;
            }
            if self.eat("&") {
                self.only_in_bash("|&")?;
            }
            self.blanks_and_lines()?;
            parts.push(self.command()?);
        }
        Ok(match parts.len() {
            1 => parts.remove(0),
            _ => Node::Pipe(parts),
        })
    }

    fn command(&mut self) -> Read<Node> {
        let compound = match self.reserved() {
            Some("{") => {
                self.at += 1;
                let body = self.list(&["}"])?;
                self.expect("}")?;
                Compound::Group(body)
            }
            Some("if") => self.conditional()?,
            Some(word @ ("while" | "until")) => {
                self.at += word.len();
                let test = self.list(&["do"])?;
                Compound::Loop { test, body: self.body()? }
            }
            Some("for") => self.for_loop()?,
            Some("case") => self.case()?,
            Some("function") => {
                self.only_in_bash("function")?;
                self.at += "function".len();
                self.blanks();
                let name = self.plain_name()?;
                self.blanks();
                if self.eat("(") {
                    self.blanks();
                    if !self.eat(")") {
                        return refuse("the start of a function is incomplete");
                    }
                }
                self.function(name)?
            }
            Some(word) => return refuse(format!("`{word}` stands where a command should start")),
            None if self.starts("((") => {
                self.only_in_bash("((")?;
                self.at += 2;
                Compound::Sum(self.sum("))")?)
            }
            None if self.peek() == Some('(') => {
                self.at += 1;
                let body = self.list(&[])?;
                if !self.eat(")") {
                    return refuse("a bracket is not closed");
                }
                Compound::Subshell(body)
            }
            None if self.starts("[[") && matches!(self.peek_at(2), Some(' ' | '\t' | '\n')) => {
                self.only_in_bash("[[")?;
                self.at += 2;
                Compound::Test(self.test()?)
            }
            None => return self.simple(),
        };
        let mut redirects = Vec::new();
        loop {
            self.blanks();
            match self.redirect()? {
                Some(found) => redirects.extend(found),
                None => return Ok(Node::Compound(Box::new(compound), redirects)),
            }
        }
    }

    fn body(&mut self) -> Read<Node> {
        self.expect("do")?;
        let body = self.list(&["done"])?;
        self.expect("done")?;
        Ok(body)
    }

    fn conditional(&mut self) -> Read<Compound> {
        self.at += 2;
        let mut arms = Vec::new();
        loop {
            let test = self.list(&["then"])?;
            self.expect("then")?;
            let body = self.list(&["elif", "else", "fi"])?;
            arms.push((test, body));
            match self.reserved() {
                Some("elif") => self.at += 4,
                Some("else") => {
                    self.at += 4;
                    let otherwise = self.list(&["fi"])?;
                    self.expect("fi")?;
                    return Ok(Compound::If { arms, otherwise: Some(otherwise) });
                }
                _ => {
                    self.expect("fi")?;
                    return Ok(Compound::If { arms, otherwise: None });
                }
            }
        }
    }

    fn for_loop(&mut self) -> Read<Compound> {
        self.at += 3;
        self.blanks();
        if self.eat("((") {
            self.only_in_bash("for ((")?;
            let mut header = self.sum(";")?;
            header.extend(self.sum(";")?);
            header.extend(self.sum("))")?);
            self.blanks();
            self.eat(";");
            return Ok(Compound::Count { header, body: self.body()? });
        }
        let name = self.plain_name()?;
        self.blanks_and_lines()?;
        let mut words = None;
        if self.reserved() == Some("in") {
            self.at += 2;
            words = Some(self.words_to_end()?);
        } else {
            self.eat(";");
        }
        Ok(Compound::For { name, words, body: self.body()? })
    }

    fn words_to_end(&mut self) -> Read<Vec<Pieces>> {
        let mut words = Vec::new();
        loop {
            self.blanks();
            match self.peek() {
                Some(';') => {
                    self.at += 1;
                    return Ok(words);
                }
                Some('\n') => return Ok(words),
                Some('&' | '|' | '(' | ')') | None => return refuse("a list of words is not finished"),
                Some('<' | '>') if self.peek_at(1) != Some('(') => {
                    return refuse("a list of words is not finished");
                }
                Some(_) => words.extend(braces(self.word()?, self.dialect)?),
            }
        }
    }

    fn case(&mut self) -> Read<Compound> {
        self.at += 4;
        self.blanks();
        let word = self.word()?;
        self.expect("in")?;
        let mut arms = Vec::new();
        loop {
            self.blanks_and_lines()?;
            if self.reserved() == Some("esac") {
                self.at += 4;
                return Ok(Compound::Case { word, arms });
            }
            self.eat("(");
            let mut patterns = Vec::new();
            loop {
                self.blanks();
                if self.peek().is_none_or(|c| "&|;<>()\n".contains(c)) {
                    return refuse("a pattern of `case` is missing");
                }
                patterns.push(self.word()?);
                self.blanks();
                if self.eat(")") {
                    break;
                }
                if !self.eat("|") {
                    return refuse("a pattern of `case` is not finished");
                }
            }
            let body = self.list(&["esac", ";;"])?;
            if self.eat(";;&") || !self.eat(";;") && self.eat(";&") {
                self.only_in_bash(";&")?;
            }
            arms.push((patterns, body));
        }
    }

    fn function(&mut self, name: String) -> Read<Compound> {
        self.blanks_and_lines()?;
        let is_compound = self.peek() == Some('(') || matches!(self.reserved(), Some("{"));
        if !is_compound {
            return refuse("the body of a function is missing");
        }
        // One level deeper than its parts, so that `f() { f() { …` ends.
        let body = self.deeper(Self::command)?;
        if let Node::Compound(_, redirects) = &body
            && redirects.iter().any(|redirect| redirect.may_part)
        {
            return refuse("for some `sh` a command ends at `&>`, and then there is no such function");
        }
        self.functions.push(name.clone());
        Ok(Compound::Function { name, body })
    }

    fn plain_name(&mut self) -> Read<String> {
        let name: String =
            self.text[self.at..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            return refuse(format!("a name is missing before `{}`", self.here()));
        }
        self.at += name.len();
        Ok(name)
    }

    /// The words of `[[ … ]]`, without its operators for grouping.
    fn test(&mut self) -> Read<Vec<Pieces>> {
        let mut words = Vec::new();
        loop {
            self.blanks_and_lines()?;
            if self.starts("]]") && self.peek_at(2).is_none_or(|c| c.is_whitespace() || ";&|)<>".contains(c))
            {
                self.at += 2;
                return Ok(words);
            }
            if self.eat("&&") || self.eat("||") || self.eat("(") || self.eat(")") {
                words.push(vec![Piece::Text { text: "&&".into(), quoted: false }]);
                continue;
            }
            if self.starts("<(") || self.starts(">(") {
                return refuse("a command inside `[[ ]]` can't be followed");
            }
            if self.eat("<") || self.eat(">") {
                continue;
            }
            if self.starts("=~") && matches!(self.peek_at(2), Some(' ' | '\t')) {
                self.at += 2;
                self.blanks();
                self.expression()?;
                continue;
            }
            match self.peek() {
                None | Some(';' | '&' | '|') => return refuse("`[[` is not closed"),
                Some(_) => words.push(self.word()?),
            }
        }
    }

    /// The right side of `=~`: brackets and bars belong to it.
    fn expression(&mut self) -> Read<()> {
        let mut open = 0u32;
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' if open == 0 => return Ok(()),
                '\n' | '`' | ';' | '&' | '<' | '>' => break,
                '$' if self.peek_at(1) == Some('(') || self.peek_at(1) == Some('{') => break,
                '\\' => self.at += 1,
                '\'' | '"' => {
                    self.word()?;
                    continue;
                }
                '(' => open += 1,
                ')' if open == 0 => return Ok(()),
                ')' => open -= 1,
                _ => {}
            }
            self.at += 1;
        }
        refuse("a pattern after `=~` can't be followed")
    }

    /// A calculation up to `end`, which is eaten.
    fn sum(&mut self, end: &str) -> Read<Vec<Sum>> {
        let mut parts = Vec::new();
        let mut open = 0u32;
        loop {
            if open == 0 && self.eat(end) {
                return Ok(parts);
            }
            let Some(c) = self.peek() else { return refuse("a calculation is not closed") };
            match c {
                '(' => open += 1,
                ')' if open == 0 => return refuse("a calculation is not closed"),
                ')' => open -= 1,
                '$' if self.starts("$((") => {
                    self.at += 3;
                    parts.extend(self.deeper(|parser| parser.sum("))"))?);
                    continue;
                }
                '$' if self.starts("$(") => {
                    let script = self.substitution()?;
                    parts.push(Sum::Command(script));
                    continue;
                }
                '$' => {
                    self.at += 1;
                    let braced = self.eat("{");
                    if !braced && matches!(self.peek(), Some('#' | '?' | '$')) {
                        self.at += 1;
                        continue;
                    }
                    parts.push(Sum::Name(self.plain_name()?));
                    if braced && !self.eat("}") {
                        return refuse("a calculation with a changed variable can't be followed");
                    }
                    continue;
                }
                c if c.is_ascii_digit() => {
                    while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '#') {
                        self.at += 1;
                    }
                    continue;
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    parts.push(Sum::Name(self.plain_name()?));
                    continue;
                }
                ' ' | '\t' | '+' | '-' | '*' | '/' | '%' | '<' | '>' | '=' | '!' | '&' | '|' | '^' | '~'
                | '?' | ':' | ',' => {}
                _ => return refuse("a calculation in it can't be followed"),
            }
            self.at += 1;
        }
    }

    fn simple(&mut self) -> Read<Node> {
        let mut simple = Simple::default();
        loop {
            self.blanks();
            if let Some(found) = self.redirect()? {
                simple.redirects.extend(found);
                continue;
            }
            match self.peek() {
                None | Some('\n' | ';' | '&' | '|' | ')') => break,
                // What stands behind the file is a command of its own for some.
                _ if simple.redirects.iter().any(|redirect| redirect.may_part) => {
                    return refuse(
                        "for some `sh` a command ends at `&>`, and another one begins behind the file",
                    );
                }
                Some('(') => {
                    return self.maybe_function(simple);
                }
                _ => {}
            }
            if simple.words.is_empty()
                && let Some(assignment) = self.assignment()?
            {
                simple.assignments.push(assignment);
                continue;
            }
            let word = self.word()?;
            if matches!(self.peek(), Some('<' | '>')) && names_a_descriptor(&word) {
                return refuse("`{name}>` can't be followed");
            }
            simple.words.extend(braces(word, self.dialect)?);
        }
        if simple.words.is_empty() && simple.assignments.is_empty() && simple.redirects.is_empty() {
            return refuse(format!("a command is missing before `{}`", self.here()));
        }
        Ok(Node::Simple(simple))
    }

    fn maybe_function(&mut self, simple: Simple) -> Read<Node> {
        let name = match simple.words.as_slice() {
            [word] if simple.assignments.is_empty() && simple.redirects.is_empty() => match word.as_slice() {
                [Piece::Text { text, quoted: false }] => Some(text.clone()),
                _ => None,
            },
            _ => None,
        };
        self.at += 1;
        self.blanks();
        match name {
            Some(name) if self.eat(")") => {
                if !is_name(&name) {
                    self.only_in_bash(&format!("{name}()"))?;
                }
                Ok(Node::Compound(Box::new(self.function(name)?), Vec::new()))
            }
            _ => refuse("shells read a bracket in this place in different ways"),
        }
    }

    fn assignment(&mut self) -> Read<Option<Assignment>> {
        let name: String =
            self.text[self.at..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Ok(None);
        }
        let after = self.at + name.len();
        let mut untold = false;
        let start = match (self.text.get(after), self.text.get(after + 1)) {
            (Some('='), _) => after + 1,
            (Some('+'), Some('=')) => {
                self.only_in_bash("+=")?;
                untold = true;
                after + 2
            }
            (Some('['), _) => {
                // `a[…]=`: the shell calculates what is in the brackets.
                let rest: String = self.text[after..].iter().take_while(|c| !c.is_whitespace()).collect();
                return if rest.contains('=') { refuse("a value of a list is set") } else { Ok(None) };
            }
            _ => return Ok(None),
        };
        self.at = start;
        if self.eat("(") {
            self.only_in_bash("=(")?;
            let mut value = Vec::new();
            loop {
                self.blanks_and_lines()?;
                match self.peek() {
                    Some(')') => break,
                    None | Some('(' | ';' | '&' | '|') => return refuse("a list is not closed"),
                    Some('<' | '>') if self.peek_at(1) != Some('(') => return refuse("a list is not closed"),
                    Some('[') => return refuse("a value of a list is set"),
                    Some(_) => value.extend(self.word()?),
                }
            }
            self.at += 1;
            return Ok(Some(Assignment { name, value, untold: true }));
        }
        let value = self.word_in(Place::Value)?;
        Ok(Some(Assignment { name, value, untold }))
    }

    /// One redirection. `&>` writes both outputs to one file.
    fn redirect(&mut self) -> Read<Option<Vec<Redirect>>> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let numbered = self.at > start;
        if self.starts("<(") || self.starts(">(") {
            if numbered {
                return refuse("shells read a number before `<(` in different ways");
            }
            return Ok(None);
        }
        let may_part = self.dialect == Dialect::Sh && !numbered && self.starts("&>");
        let kind = if !numbered && (self.eat("&>>") || self.eat("&>")) {
            RedirectKind::Write
        } else if self.eat("<<<") {
            self.only_in_bash("<<<")?;
            RedirectKind::Text
        } else if self.eat("<<") {
            return self.text_ahead().map(|text| Some(vec![text]));
        } else if self.eat("<>") {
            RedirectKind::Both
        } else if self.eat("<&") || self.eat(">&") {
            let writes = self.text[self.at - 2] == '>';
            self.blanks();
            let target: String =
                self.text[self.at..].iter().take_while(|c| c.is_ascii_digit() || **c == '-').collect();
            let ends = self
                .peek_at(target.len())
                .is_none_or(|c| matches!(c, ' ' | '\t' | '\n' | ';' | '&' | '|' | ')' | '<' | '>'));
            if !target.is_empty() && ends {
                self.at += target.len();
                return Ok(Some(Vec::new()));
            }
            if !writes || numbered {
                return refuse("where an output goes can't be followed");
            }
            self.only_in_bash(">&")?;
            RedirectKind::Write
        } else if self.eat(">>") || self.eat(">|") || self.eat(">") {
            RedirectKind::Write
        } else if self.eat("<") {
            RedirectKind::Read
        } else {
            self.at = start;
            return Ok(None);
        };
        self.blanks();
        match self.peek() {
            Some('!' | '|' | '&') => return refuse("shells read this redirection in different ways"),
            None | Some('\n' | ';' | '(' | ')') => return refuse("the file after `>` or `<` is missing"),
            Some('<' | '>') if self.peek_at(1) != Some('(') => {
                return refuse("the file after `>` or `<` is missing");
            }
            _ => {}
        }
        let target = self.word()?;
        if target.iter().any(|piece| matches!(piece, Piece::Open)) && kind != RedirectKind::Text {
            return refuse("shells read braces after `>` in different ways");
        }
        Ok(Some(vec![Redirect { kind, target, may_part }]))
    }

    fn text_ahead(&mut self) -> Read<Redirect> {
        let tabs = self.eat("-");
        self.blanks();
        let start = self.at;
        let word = self.word()?;
        let mut end = String::new();
        for piece in word {
            match piece {
                Piece::Text { text, .. } => end.push_str(&text),
                _ => return refuse("the word after `<<` can't be followed"),
            }
        }
        let literal = self.text[start..self.at].iter().any(|c| matches!(c, '\'' | '"' | '\\'));
        if end.is_empty() || end.contains('\n') {
            return refuse("the word after `<<` is missing");
        }
        let place = self.texts.len();
        self.texts.push(Vec::new());
        self.waiting.push(Waiting { end, literal, tabs, place });
        Ok(Redirect { kind: RedirectKind::Text, target: vec![Piece::Below(place)], may_part: false })
    }

    /// Reads the text of one `<<`, which starts right here.
    fn text_below(&mut self, waiting: Waiting) -> Read<()> {
        let start = self.at;
        loop {
            if self.at >= self.text.len() {
                return refuse(format!("the text after `<<` has no line `{}` at its end", waiting.end));
            }
            let begin = self.at;
            while self.peek().is_some_and(|c| c != '\n') {
                self.at += 1;
            }
            let mut line: &[char] = &self.text[begin..self.at];
            if waiting.tabs {
                while let [first, rest @ ..] = line
                    && *first == '\t'
                {
                    line = rest;
                }
            }
            if line.iter().copied().eq(waiting.end.chars()) {
                let body = &self.text[start..begin];
                // With an unquoted word, `\` joins lines, and shells look for the end at
                // different places then.
                if !waiting.literal && body.windows(2).any(|two| two == ['\\', '\n']) {
                    return refuse("the text after `<<` holds a line that goes on in the next");
                }
                let text = body.to_vec();
                self.texts[waiting.place] = if waiting.literal {
                    vec![Piece::Text { text: text.into_iter().collect(), quoted: true }]
                } else {
                    self.apart(text, |inner| inner.quoted(None))?
                };
                // The new line after the end belongs to the text.
                if self.peek().is_some() {
                    self.at += 1;
                    self.lines += 1;
                }
                // So that a comment or a word can start here.
                return Ok(());
            }
            if self.peek().is_some() {
                self.at += 1;
                self.lines += 1;
            }
        }
    }

    /// Reads other text with the same limits, and keeps the texts below it.
    fn apart<T>(&mut self, text: Vec<char>, read: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        if self.depth >= DEEPEST {
            return refuse("it is nested too deeply");
        }
        let mut inner = Self {
            dialect: self.dialect,
            text,
            at: 0,
            depth: self.depth + 1,
            waiting: Vec::new(),
            texts: std::mem::take(&mut self.texts),
            functions: std::mem::take(&mut self.functions),
            lines: 0,
        };
        let result = read(&mut inner)?;
        if inner.peek().is_some() || !inner.waiting.is_empty() {
            return refuse("a command inside it is not finished");
        }
        self.texts = inner.texts;
        self.functions = inner.functions;
        Ok(result)
    }

    fn word(&mut self) -> Read<Pieces> {
        self.word_in(Place::Argument)
    }

    fn word_in(&mut self, place: Place) -> Read<Pieces> {
        let mut pieces = Pieces::new();
        let start = self.at;
        while let Some(c) = self.peek() {
            let first = self.at == start;
            match c {
                ' ' | '\t' | '\n' | ';' | '&' | '|' | ')' => break,
                '<' | '>' if first && self.peek_at(1) == Some('(') => {
                    self.only_in_bash(&format!("{c}("))?;
                    self.at += 1;
                    let script = self.bracketed()?;
                    pieces.push(Piece::Process(Box::new(script)));
                }
                '<' | '>' => break,
                // Only `name()` may go on like this; the caller sees to it.
                '(' if !first => break,
                '(' => return refuse("shells read a bracket in this place in different ways"),
                // A real comment is gone by now. This one stands after a joined line.
                '#' if first && place == Place::Argument => {
                    return refuse("shells read `#` in this place in different ways");
                }
                '\\' => {
                    match self.peek_at(1) {
                        None => return refuse("it ends with a backslash"),
                        Some('\n') => {}
                        Some(c) => push(&mut pieces, c, true),
                    }
                    self.at += 2;
                }
                '\'' => {
                    self.at += 1;
                    let text: String = self.text[self.at..].iter().take_while(|c| **c != '\'').collect();
                    self.at += text.chars().count();
                    if !self.eat("'") {
                        return refuse("a quote is not closed");
                    }
                    pieces.push(Piece::Text { text, quoted: true });
                }
                '"' => {
                    self.at += 1;
                    let inside = self.quoted(Some('"'))?;
                    if inside.is_empty() {
                        pieces.push(Piece::Text { text: String::new(), quoted: true });
                    }
                    pieces.extend(inside);
                }
                '$' => pieces.push(self.dollar(false)?),
                '`' => pieces.push(self.backtick(false)?),
                '~' if first || (place == Place::Value && self.text[self.at - 1] == ':') => {
                    self.at += 1;
                    match self.peek() {
                        None | Some('/' | ' ' | '\t' | '\n' | ';' | '&' | '|' | ')' | ':') => {
                            pieces.push(Piece::Home);
                        }
                        _ => return refuse("it goes to the folder of another person"),
                    }
                }
                // Some shells fill in the home folder in these places, others don't.
                '~' if place == Place::Argument && matches!(self.text[self.at - 1], '{' | ',') => {
                    return refuse("shells read `~` between braces in different ways");
                }
                '~' if place == Place::Argument && matches!(self.text[self.at - 1], '=' | ':') => {
                    self.at += 1;
                    pieces.push(Piece::Unknown { quoted: true });
                }
                // Zsh replaces `=name` with the path of that program.
                '=' if first
                    && place == Place::Argument
                    && self.peek_at(1).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '/') =>
                {
                    self.at += 1;
                    pieces.push(Piece::Unknown { quoted: true });
                }
                '*' | '?' if place == Place::Argument => {
                    self.at += 1;
                    pieces.push(if c == '*' { Piece::Star } else { Piece::Question });
                }
                '[' if place == Place::Argument => match self.class()? {
                    Some(class) => pieces.push(Piece::Class(class)),
                    None => {
                        self.at += 1;
                        push(&mut pieces, '[', false);
                    }
                },
                '{' | ',' | '}' if place == Place::Argument => {
                    self.at += 1;
                    pieces.push(match c {
                        '{' => Piece::Open,
                        ',' => Piece::Comma,
                        _ => Piece::Close,
                    });
                }
                c if c.is_whitespace() || c == '\u{200c}' || c == '\u{200d}' => {
                    return refuse(format!(
                        "it holds the character U+{:04X}, which looks like a space or like nothing",
                        c as u32
                    ));
                }
                c => {
                    self.at += 1;
                    push(&mut pieces, c, false);
                }
            }
        }
        // BusyBox reads `&&` behind this word as a word too, wherever it stands.
        if matches!(pieces.as_slice(), [Piece::Text { text, quoted: false }] if text == "[[") {
            self.only_in_bash("[[")?;
        }
        Ok(pieces)
    }

    /// `[…]` as a pattern, or `None` when the bracket stands for itself.
    fn class(&mut self) -> Read<Option<String>> {
        let mut end = self.at + 1;
        if matches!(self.text.get(end), Some('!' | '^')) {
            end += 1;
        }
        if self.text.get(end) == Some(&']') {
            end += 1;
        }
        loop {
            match self.text.get(end) {
                None | Some(' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '/') => {
                    return Ok(None);
                }
                Some('\'' | '"' | '\\' | '$' | '`') => return refuse("a pattern with quotes in `[ ]`"),
                Some(']') => break,
                Some(_) => end += 1,
            }
        }
        let class: String = self.text[self.at + 1..end].iter().collect();
        if class.starts_with('^') {
            self.only_in_bash("[^")?;
        }
        self.at = end + 1;
        Ok(Some(class))
    }

    /// Text in double quotes, or below `<<` when `end` is `None`.
    fn quoted(&mut self, end: Option<char>) -> Read<Pieces> {
        let mut pieces = Pieces::new();
        loop {
            let Some(c) = self.peek() else {
                return if end.is_none() { Ok(pieces) } else { refuse("a quote is not closed") };
            };
            match c {
                c if Some(c) == end => {
                    self.at += 1;
                    return Ok(pieces);
                }
                '\\' => {
                    let next = self.peek_at(1);
                    match next {
                        Some('\n') => {}
                        Some(c) if matches!(c, '$' | '`' | '\\') || Some(c) == end => {
                            push(&mut pieces, c, true)
                        }
                        Some(c) => {
                            push(&mut pieces, '\\', true);
                            push(&mut pieces, c, true);
                        }
                        None if end.is_none() => {
                            push(&mut pieces, '\\', true);
                            self.at += 1;
                            continue;
                        }
                        None => return refuse("a quote is not closed"),
                    }
                    if next == Some('\n') {
                        self.lines += 1;
                    }
                    self.at += 2;
                }
                '$' => pieces.push(self.dollar(true)?),
                '`' => pieces.push(self.backtick(true)?),
                c => {
                    self.at += 1;
                    self.lines += usize::from(c == '\n');
                    push(&mut pieces, c, true);
                }
            }
        }
    }

    fn dollar(&mut self, quoted: bool) -> Read<Piece> {
        if self.starts("$((") {
            self.at += 3;
            return Ok(Piece::Sum(self.deeper(|parser| parser.sum("))"))?));
        }
        if self.starts("$(") {
            let script = Box::new(self.substitution()?);
            return Ok(Piece::Command { script, quoted });
        }
        self.at += 1;
        if self.starts("\\\n") {
            return refuse("it cuts a variable in two with a joined line");
        }
        let Some(c) = self.peek() else { return Ok(Piece::Text { text: "$".into(), quoted: true }) };
        match c {
            '{' => {
                self.at += 1;
                self.deeper(|parser| parser.braced(quoted))
            }
            '\'' if !quoted => {
                self.only_in_bash("$'")?;
                self.at += 1;
                self.escaped()
            }
            '"' if !quoted => refuse("shells read `$\"` in different ways"),
            '[' => refuse("shells read `$[` in different ways"),
            '#' | '?' | '$' => {
                if self.starts("${") {
                    return refuse("shells read a brace after two dollar signs in different ways");
                }
                self.at += 1;
                Ok(Piece::Number)
            }
            '=' | '~' | '^' | '+' => refuse(format!("shells read `${c}` in different ways")),
            // `$!` is empty when nothing runs in the background.
            '@' | '*' | '-' | '!' | '0'..='9' => {
                self.at += 1;
                Ok(Piece::Variable { name: c.to_string(), quoted, change: Change::None })
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let name = self.plain_name()?;
                if self.starts("\\\n") {
                    return refuse("it cuts a variable in two with a joined line");
                }
                // `$name[1]` is one value of a list in Zsh only.
                if self.peek() == Some('[') {
                    return refuse("shells read `$name[` in different ways");
                }
                // Bash makes `$xa $xb` of `$x{a,b}`.
                if self.peek() == Some('{') && !quoted {
                    return refuse("shells read `$name{` in different ways");
                }
                // `$name:h` changes the value in Zsh only.
                if self.peek() == Some(':') && self.peek_at(1).is_some_and(|c| c.is_ascii_alphabetic()) {
                    return refuse("shells read `$name:` in different ways");
                }
                Ok(Piece::Variable { name, quoted, change: Change::None })
            }
            _ => Ok(Piece::Text { text: "$".into(), quoted: true }),
        }
    }

    /// `$'…'`
    fn escaped(&mut self) -> Read<Piece> {
        let mut text = String::new();
        loop {
            let Some(c) = self.peek() else { return refuse("a quote is not closed") };
            self.at += 1;
            if c == '\'' {
                return Ok(Piece::Text { text, quoted: true });
            }
            if c != '\\' {
                text.push(c);
                continue;
            }
            let Some(c) = self.peek() else { return refuse("a quote is not closed") };
            self.at += 1;
            text.push(match c {
                'n' => '\n',
                't' => '\t',
                '\\' => '\\',
                '"' => '"',
                // Older shells end the text at `\'`, so what follows would run.
                _ => return refuse("shells read this escape in `$'…'` in different ways"),
            });
        }
    }

    /// What follows `${`.
    fn braced(&mut self, quoted: bool) -> Read<Piece> {
        if self.starts("#") && self.peek_at(1) != Some('}') {
            self.at += 1;
            let name = self.plain_name()?;
            if self.eat("[@]") || self.eat("[*]") {
                self.only_in_bash("[@]")?;
            }
            return if self.eat("}") {
                Ok(Piece::Variable { name, quoted, change: Change::Length })
            } else {
                refuse("a variable in it is changed in a way that can't be followed")
            };
        }
        let name = match self.peek() {
            Some(c) if c.is_ascii_digit() || matches!(c, '@' | '*' | '#' | '?') => {
                self.at += 1;
                c.to_string()
            }
            _ => self.plain_name()?,
        };
        let mut listed = false;
        if self.peek() == Some('[') {
            self.only_in_bash("${name[")?;
            let inside: String = self.text[self.at + 1..].iter().take_while(|c| **c != ']').collect();
            if inside != "@" && inside != "*" && !inside.chars().all(|c| c.is_ascii_digit()) {
                return refuse("which value of a list it uses can't be followed");
            }
            self.at += inside.chars().count() + 2;
            listed = true;
        }
        if self.eat("}") {
            let change = if listed { Change::Other(Vec::new()) } else { Change::None };
            return Ok(Piece::Variable { name, quoted, change });
        }
        let fills_in = self.starts(":-") || self.starts("-");
        if self.starts("^") || self.starts(",") {
            // Bash 3.2, which macOS has, leaves such a command out and goes on with the next one.
            return refuse("only newer versions of Bash can change the case of a variable");
        }
        let known = [":-", "-", ":+", "+", ":?", "?", "##", "#", "%%", "%", "//", "/", ":"];
        let Some(change) = known.into_iter().find(|change| self.starts(change)) else {
            return refuse("a variable in it is changed in a way that can't be followed");
        };
        if change.starts_with('/') || change == ":" {
            self.only_in_bash(&format!("${{name{change}"))?;
        }
        self.at += change.len();
        if change == ":" {
            let range: String = self.text[self.at..].iter().take_while(|c| **c != '}').collect();
            let is_plain = range.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | ' ' | '-'));
            // `${x:0:-1}` is one more thing that Bash 3.2 leaves out.
            let counts_back = range.split(':').nth(1).is_some_and(|length| length.contains('-'));
            if range.is_empty() || !is_plain || counts_back {
                return refuse("a variable in it is changed in a way that can't be followed");
            }
        }
        let mut inside = Pieces::new();
        loop {
            match self.peek() {
                None => return refuse("`${` is not closed"),
                Some('}') => {
                    self.at += 1;
                    break;
                }
                Some('\'' | '\\' | '{' | '(' | ')' | '<' | '>' | '~' | '\n') => {
                    return refuse("shells read quotes and brackets in `${…}` in different ways");
                }
                Some('"') if quoted => {
                    return refuse("shells read quotes and brackets in `${…}` in different ways");
                }
                Some('"') => {
                    self.at += 1;
                    inside.extend(self.quoted(Some('"'))?);
                }
                Some('$') => inside.push(self.dollar(quoted)?),
                Some('`') => inside.push(self.backtick(quoted)?),
                Some(c) => {
                    self.at += 1;
                    push(&mut inside, c, true);
                }
            }
        }
        let change = match change {
            _ if listed => Change::Other(inside),
            ":?" => Change::Guarded(inside),
            _ if fills_in => Change::Default(inside),
            _ => Change::Other(inside),
        };
        Ok(Piece::Variable { name, quoted, change })
    }

    /// `$( … )`, standing at the `$`.
    fn substitution(&mut self) -> Read<Node> {
        self.at += 1;
        self.bracketed()
    }

    /// `( … )` with a script of its own.
    fn bracketed(&mut self) -> Read<Node> {
        self.at += 1;
        let start = self.at;
        let outside = std::mem::take(&mut self.waiting);
        let lines = self.lines;
        let script = self.list(&[])?;
        if !self.eat(")") {
            return refuse("a bracket is not closed");
        }
        if !self.waiting.is_empty() || (!outside.is_empty() && self.lines != lines) {
            return refuse("shells look for the text after `<<` at different places here");
        }
        self.waiting = outside;
        if self.old_end(start).is_some_and(|end| end != self.at) {
            return refuse("older shells end the brackets of a nested command at another place");
        }
        Ok(script)
    }

    /// Where Bash 3.2, the one on every Mac, ends `$(`: it counts brackets and quotes, and knows
    /// nothing of comments, `case` and the text after `<<`. `None`: nowhere, so it runs nothing.
    fn old_end(&self, start: usize) -> Option<usize> {
        let mut at = start;
        let mut open = vec![')'];
        while let Some(&c) = self.text.get(at) {
            at += 1;
            let end = *open.last()?;
            match c {
                '\\' if end != '\'' => at += 1,
                c if c == end => {
                    open.pop();
                    if open.is_empty() {
                        return Some(at);
                    }
                }
                _ if end == '\'' => {}
                '\'' if end != '"' => open.push('\''),
                '"' => open.push('"'),
                '`' => open.push('`'),
                '(' if end != '"' || self.text.get(at.wrapping_sub(2)) == Some(&'$') => open.push(')'),
                _ => {}
            }
        }
        None
    }

    fn backtick(&mut self, quoted: bool) -> Read<Piece> {
        self.at += 1;
        let mut inside = Vec::new();
        loop {
            let Some(c) = self.peek() else { return refuse("a backtick is not closed") };
            self.at += 1;
            match c {
                '`' => break,
                '\\' => match self.peek() {
                    Some(c @ ('$' | '`' | '\\')) => {
                        inside.push(c);
                        self.at += 1;
                    }
                    // In double quotes, shells differ about `\"` between backticks.
                    Some('"') if quoted => return refuse("shells read `\\\"` between backticks differently"),
                    _ => inside.push('\\'),
                },
                c => inside.push(c),
            }
        }
        let script = Box::new(self.apart(inside, |inner| inner.list(&[]))?);
        Ok(Piece::Command { script, quoted })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Argument,
    /// After `name=`: no patterns and no braces, and `~` also after a colon.
    Value,
}

fn push(pieces: &mut Pieces, c: char, quote: bool) {
    match pieces.last_mut() {
        Some(Piece::Text { text, quoted }) if *quoted == quote => text.push(c),
        _ => pieces.push(Piece::Text { text: c.into(), quoted: quote }),
    }
}

fn names_a_descriptor(word: &Pieces) -> bool {
    matches!(word.as_slice(), [Piece::Open, .., Piece::Close])
}

/// `{a,b}` as the words it stands for.
fn braces(mut pieces: Pieces, dialect: Dialect) -> Read<Vec<Pieces>> {
    let mut open = 0i32;
    let mut lonely = false;
    for piece in &pieces {
        open += match piece {
            Piece::Open => 1,
            Piece::Close => -1,
            _ => 0,
        };
        lonely |= open < 0;
        open = open.max(0);
    }
    let has = |wanted: fn(&Piece) -> bool| pieces.iter().any(wanted);
    if (lonely || open > 0)
        && has(|piece| matches!(piece, Piece::Open))
        && has(|piece| matches!(piece, Piece::Comma))
    {
        return refuse("shells read braces that aren't closed in different ways");
    }
    let mut from = 0;
    while let Some(open) = pieces[from..].iter().position(|piece| matches!(piece, Piece::Open)) {
        let open = from + open;
        let Some((commas, close)) = matching(&pieces, open) else {
            pieces[open] = Piece::Text { text: "{".into(), quoted: false };
            from = open + 1;
            continue;
        };
        let goes_on = matches!(pieces.get(close + 1), Some(Piece::Text { text, quoted: false })
            if text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        let ends_in_a_name =
            commas.iter().chain([&close]).any(|end| matches!(pieces[end - 1], Piece::Variable { .. }));
        if goes_on && ends_in_a_name {
            return refuse("shells read `{$name,…}` with more text behind it in different ways");
        }
        let choices: Vec<Pieces> = if commas.is_empty() {
            match range(&pieces[open + 1..close]) {
                Some(range) => range,
                None => {
                    pieces[open] = Piece::Text { text: "{".into(), quoted: false };
                    pieces[close] = Piece::Text { text: "}".into(), quoted: false };
                    from = open + 1;
                    continue;
                }
            }
        } else {
            let mut start = open + 1;
            let ends = commas.iter().copied().chain([close]);
            ends.map(|end| pieces[std::mem::replace(&mut start, end + 1)..end].to_vec()).collect()
        };
        if dialect == Dialect::Sh {
            return refuse("not every `sh` reads `{a,b}` as Bash does");
        }
        let mut words = Vec::new();
        for choice in choices {
            let mut word = pieces[..open].to_vec();
            word.extend(choice);
            word.extend_from_slice(&pieces[close + 1..]);
            if word.is_empty() {
                return refuse("shells read braces with an empty choice in different ways");
            }
            words.extend(braces(word, dialect)?);
            if words.len() > MOST_WORDS_FROM_BRACES {
                return refuse("its braces stand for too many words");
            }
        }
        return Ok(words);
    }
    let mut word = Pieces::new();
    for piece in pieces {
        let piece = match piece {
            Piece::Comma => Piece::Text { text: ",".into(), quoted: false },
            Piece::Close => Piece::Text { text: "}".into(), quoted: false },
            piece => piece,
        };
        match (word.last_mut(), piece) {
            (Some(Piece::Text { text, quoted: false }), Piece::Text { text: more, quoted: false }) => {
                text.push_str(&more);
            }
            (_, piece) => word.push(piece),
        }
    }
    Ok(if word.is_empty() { Vec::new() } else { vec![word] })
}

/// The commas of these braces, and where they close.
fn matching(pieces: &[Piece], open: usize) -> Option<(Vec<usize>, usize)> {
    let mut depth = 0u32;
    let mut commas = Vec::new();
    for (index, piece) in pieces.iter().enumerate().skip(open + 1) {
        match piece {
            Piece::Open => depth += 1,
            Piece::Close if depth == 0 => return Some((commas, index)),
            Piece::Close => depth -= 1,
            Piece::Comma if depth == 0 => commas.push(index),
            _ => {}
        }
    }
    None
}

/// `1..9` and `a..e`
fn range(pieces: &[Piece]) -> Option<Vec<Pieces>> {
    let [Piece::Text { text, quoted: false }] = pieces else { return None };
    let ends: Vec<&str> = text.split("..").collect();
    let ([from, to] | [from, to, _]) = ends.as_slice() else { return None };
    if ends.iter().all(|end| end.parse::<i64>().is_ok()) {
        return Some(vec![vec![Piece::Number]]);
    }
    let letter = |end: &str| {
        let mut letters = end.chars();
        letters.next().filter(|c| c.is_ascii_alphabetic() && letters.next().is_none())
    };
    let (from, to) = (letter(from)?, letter(to)?);
    if ends.len() == 3 || from.is_ascii_uppercase() != to.is_ascii_uppercase() {
        return Some(vec![vec![Piece::Unknown { quoted: false }]]);
    }
    let word = |c: char| vec![Piece::Text { text: c.into(), quoted: false }];
    Some(if from <= to { (from..=to).map(word).collect() } else { (to..=from).rev().map(word).collect() })
}
