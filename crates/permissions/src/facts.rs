//! From the tree to facts: what each simple command really gets.
//!
//! Variables set in the line are followed, `cd` too, functions are read where they are called,
//! and what can't be known stays marked as unknown in the word where it stands. Nothing after
//! this step looks at the text of the line again.

use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

use crate::{
    Places, paths,
    syntax::{
        Change, Compound, Dialect, Joint, Link, Node, Piece, Pieces, Read, Redirect, RedirectKind, Simple,
        Sum, Tree, parse, refuse,
    },
    table::{Kind, table},
};

const MOST_COMMANDS: usize = 300;
const MOST_CHOICES: usize = 64;
const DEEPEST_CALL: u32 = 8;

/// One word a program gets, after quotes are gone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Word {
    pub(crate) parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Text(String),
    Star,
    Question,
    Class(String),
    Unknown(Unknown),
}

/// What only the shell will know.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Unknown {
    /// How it stands in the line, such as `$name`.
    pub shown: String,
    /// It has no quotes around it, so it can become several words.
    pub splits: bool,
    /// Whatever it is, it is a number.
    pub number: bool,
    /// `$!`: the program that this line has put in the background, or nothing when there is none.
    pub child: bool,
    /// It comes from the person's environment, not from this line.
    pub inherited: bool,
    /// The shell stops before it is empty.
    pub never_empty: bool,
    /// The commands that print it.
    pub from: Option<Source>,
    /// It is one of these files.
    pub listed: Option<Listing>,
    /// `xargs` fills it in, and nothing says which files it can be.
    pub handed_over: bool,
}

impl Unknown {
    /// A command of the same line prints it.
    pub(crate) fn is_printed(&self) -> bool {
        self.shown.starts_with("$(") || self.shown.starts_with('`') || !self.inherited && self.from.is_some()
    }
}

/// Files of the project that a command lists for another one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Listing {
    /// The folders they are in, resolved.
    pub folders: Vec<PathBuf>,
    /// Files with keys can be among them.
    pub secrets: bool,
    /// Their names fit one of these patterns. Empty: any name.
    pub names: Vec<String>,
}

/// The first commands of a pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Source {
    pub pipe: usize,
    pub before: usize,
}

impl Word {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self { parts: vec![Part::Text(text.into())] }
    }

    /// The word when nothing in it is left to the shell.
    pub fn literal(&self) -> Option<&str> {
        match self.parts.as_slice() {
            [] => Some(""),
            [Part::Text(text)] => Some(text),
            _ => None,
        }
    }

    /// The known text at its start.
    pub(crate) fn start(&self) -> &str {
        match self.parts.first() {
            Some(Part::Text(text)) => text,
            _ => "",
        }
    }

    /// `x=$1` without quotes: what stands after a space in it is a word of its own, in some shells.
    fn can_be_several(&self) -> bool {
        self.parts.iter().any(|part| matches!(part, Part::Unknown(unknown) if unknown.splits))
    }

    pub(crate) fn unknown(&self) -> Option<&Unknown> {
        self.parts.iter().find_map(|part| match part {
            Part::Unknown(unknown) => Some(unknown),
            _ => None,
        })
    }

    pub(crate) fn is_pattern(&self) -> bool {
        self.parts.iter().any(|part| matches!(part, Part::Star | Part::Question | Part::Class(_)))
    }

    /// For a person: the word as far as it is known.
    pub fn shown(&self) -> String {
        let mut shown = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => shown.push_str(text),
                Part::Star => shown.push('*'),
                Part::Question => shown.push('?'),
                Part::Class(class) => shown.push_str(&format!("[{class}]")),
                Part::Unknown(unknown) => shown.push_str(&unknown.shown),
            }
        }
        shown
    }

    /// The same with one sign for each piece that nobody knows.
    pub(crate) fn shown_as(&self, unknown: &str) -> String {
        let known = |part: &Part| if let Part::Text(text) = part { text.clone() } else { unknown.to_owned() };
        self.parts.iter().map(known).collect()
    }

    fn add(&mut self, part: Part) {
        match (self.parts.last_mut(), part) {
            (Some(Part::Text(text)), Part::Text(more)) => text.push_str(&more),
            (_, part) => self.parts.push(part),
        }
    }

    /// Whether this name stands in it, alone or in code such as `'mytool rm; ls'`.
    pub(crate) fn names(&self, name: &str) -> bool {
        let of_a_word = |c: char| c.is_alphanumeric() || "_./:@%+,=~-".contains(c);
        self.parts.iter().any(
            |part| matches!(part, Part::Text(text) if text.split(|c| !of_a_word(c)).any(|word| word == name)),
        )
    }

    /// The word without its first `bytes` bytes of known text.
    pub(crate) fn after(&self, bytes: usize) -> Self {
        let mut word = Self::default();
        for (index, part) in self.parts.iter().enumerate() {
            match part {
                Part::Text(text) if index == 0 => {
                    if let Some(rest) = text.get(bytes..).filter(|rest| !rest.is_empty()) {
                        word.add(Part::Text(rest.to_owned()));
                    }
                }
                part => word.add(part.clone()),
            }
        }
        word
    }
}

/// Where a command stands in the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// What joins it to the command before.
    pub joint: Joint,
    pub reads_pipe: bool,
    pub feeds_pipe: bool,
    /// In `$(…)`, backticks or `<(…)`.
    pub substitution: bool,
    pub repeated: bool,
    /// Whether it runs depends on something before it.
    pub conditional: bool,
    /// In `( … )`, `{ … }`, a loop or a branch.
    pub block: bool,
    pub function: bool,
    pub background: bool,
}

impl Place {
    pub(crate) const START: Self = Self {
        joint: Joint::Start,
        reads_pipe: false,
        feeds_pipe: false,
        substitution: false,
        repeated: false,
        conditional: false,
        block: false,
        function: false,
        background: false,
    };
}

/// One simple command: a program and what it gets.
#[derive(Debug, Clone)]
pub struct CommandFacts {
    /// The program and its arguments. Empty when a line only sets variables or opens files.
    pub words: Vec<Word>,
    /// Variables set for this command, or for the rest of the line when there is no program.
    pub assignments: Vec<(String, Word)>,
    pub redirects: Vec<(RedirectKind, Word)>,
    pub place: Place,
    pub(crate) cwds: Cwds,
    /// Which pipe it is part of, and where in it.
    pub(crate) pipe: usize,
    pub(crate) stage: usize,
    pub(crate) input: Option<Source>,
    /// The functions that are defined beside it.
    pub(crate) functions: Arc<[String]>,
    /// Who reads the line it stands in.
    pub(crate) dialect: Dialect,
}

/// The folders a command may run in. `None`: nobody knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cwds(pub Option<Vec<PathBuf>>);

impl Cwds {
    pub(crate) fn one(folder: PathBuf) -> Self {
        Self(Some(vec![folder]))
    }

    fn or(&self, other: &Self) -> Self {
        let (Some(mine), Some(others)) = (&self.0, &other.0) else { return Self(None) };
        let mut all = mine.clone();
        for folder in others {
            if !all.contains(folder) {
                all.push(folder.clone());
            }
        }
        Self(if all.len() > 8 { None } else { Some(all) })
    }

    fn nowhere(&self) -> bool {
        self.0.as_ref().is_some_and(Vec::is_empty)
    }
}

/// Where the shell is after a command, if it worked and if it didn't. Empty: it isn't there any
/// more, as after `exit`.
struct After {
    done: Cwds,
    failed: Cwds,
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    /// One of these.
    Is(Vec<Word>),
    Number,
    /// The program in the background, by its number.
    Child,
    Unknown(Option<Source>),
}

pub(crate) struct Walk<'a> {
    places: &'a Places,
    dialect: Dialect,
    /// Another line can have set its variables.
    inside: bool,
    texts: Vec<Pieces>,
    variables: HashMap<String, Value>,
    /// After something that may have set any variable.
    lost: bool,
    /// What a trap can set at any moment from now on. `all`: every variable.
    wild: Names,
    /// Those that can't be set any more: a command that tries fails, and the old value stays.
    fixed: BTreeSet<String>,
    /// Each is defined once, for the whole line, so none can mean something else in one place.
    functions: HashMap<String, Rc<Node>>,
    called: BTreeSet<String>,
    /// The names of all of them. When there is one, nothing may change what functions there are.
    names: Arc<[String]>,
    /// What they can set, all together.
    effects: Rc<Effects>,
    /// What `$1` and so on stand for, inside a function.
    given: Option<Vec<Word>>,
    calls: u32,
    place: Place,
    pipe: usize,
    stage: usize,
    pipes: usize,
    input: Option<Source>,
    found: Vec<CommandFacts>,
}

/// The simple commands of a line, in the order they stand. `inside`: it is the text of a trap, or
/// for a shell that another line starts, so a variable it doesn't set can hold what that line gave it.
pub(crate) fn facts(tree: Tree, cwds: Cwds, places: &Places, inside: bool) -> Read<Vec<CommandFacts>> {
    let Tree { dialect, root, texts, functions: names } = tree;
    let functions = functions(&root, &names)?;
    let mut all = Names { dialect, ..Names::default() };
    functions.iter().for_each(|(_, body)| all.collect(body));
    let effects = Rc::new(Effects { names: names.iter().cloned().collect(), all });
    let mut walk = Walk {
        places,
        dialect,
        inside,
        texts,
        variables: HashMap::new(),
        lost: false,
        wild: Names::default(),
        fixed: BTreeSet::new(),
        effects,
        functions: HashMap::new(),
        called: BTreeSet::new(),
        names: names.clone().into(),
        given: None,
        calls: 0,
        place: Place::START,
        pipe: 0,
        stage: 0,
        pipes: 0,
        input: None,
        found: Vec::new(),
    };
    walk.visit(&root, &cwds)?;
    // One that nobody calls plainly may be called with anything: by the shell itself, or where its
    // name is only a word of something else, as in `time f x` and `trap 'f x' EXIT`.
    let mut open = functions;
    while let Some(at) = open.iter().position(|(name, _)| !walk.called.contains(*name) || walk.mentions(name))
    {
        let (_, body) = open.swap_remove(at);
        walk.lose();
        walk.place = Place { function: true, conditional: true, repeated: true, ..Place::START };
        walk.visit(body, &Cwds(None))?;
    }
    Ok(walk.found)
}

/// The functions of a line. Each has to stand once, in the outer list, where it is defined in any
/// case. A name with two meanings, or with one only in a branch, a loop, a pipe or a substitution,
/// can't be followed: shells differ in which of them keep it.
fn functions<'t>(root: &'t Node, names: &[String]) -> Read<Vec<(&'t str, &'t Node)>> {
    let links = match root {
        Node::List(links) => links.as_slice(),
        _ => &[],
    };
    let mut plain: Vec<(&'t str, &'t Node)> = Vec::new();
    for chain in chains(links) {
        let Some(Link { node: Node::Compound(compound, _), .. }) = chain.first() else { continue };
        let Compound::Function { name, body } = compound.as_ref() else { continue };
        // In the background it isn't defined for anybody else.
        if !is_in_background(chain) && !chain.iter().any(|link| may_part(&link.node)) {
            if plain.iter().any(|(before, _)| before == name) {
                return refuse(format!("it defines `{name}` twice"));
            }
            if is_called_by_the_shell(name) {
                return refuse(format!("it defines `{name}`, which a shell calls by itself"));
            }
            plain.push((name, body));
        }
    }
    if plain.len() != names.len() {
        return refuse("it defines a function where that can't be followed");
    }
    Ok(plain)
}

/// What stands between `;`, `&` and the ends of lines: commands that `&&` and `||` join.
fn chains(links: &[Link]) -> impl Iterator<Item = &[Link]> {
    links.chunk_by(|_, next| matches!(next.joint, Joint::And | Joint::Or))
}

/// `&` stands behind the last one, and counts for all.
fn is_in_background(chain: &[Link]) -> bool {
    chain.last().is_some_and(|link| link.background)
}

/// Whether some `sh` ends the chain here, because of `&>`, and runs it in the background.
fn may_part(node: &Node) -> bool {
    match node {
        Node::Simple(Simple { redirects, .. }) | Node::Compound(_, redirects) => {
            redirects.iter().any(|redirect| redirect.may_part)
        }
        Node::Pipe(parts) => parts.iter().any(may_part),
        Node::List(_) => false,
    }
}

/// `TRAPEXIT`, `chpwd`, `command_not_found_handle`.
fn is_called_by_the_shell(name: &str) -> bool {
    name.starts_with("TRAP")
        || name.starts_with("command_not_found_")
        || name.starts_with("zsh_directory_name")
        || ["chpwd", "precmd", "preexec", "periodic", "zshaddhistory", "zshexit"].contains(&name)
}

/// Lists in which Zsh keeps its functions, its aliases, and where each program is.
fn is_a_list_of_the_shell(name: &str) -> bool {
    const LISTS: [&str; 22] = [
        "aliases",
        "builtins",
        "cdpath",
        "commands",
        "fignore",
        "fpath",
        "functions",
        "galiases",
        "keymaps",
        "mailpath",
        "manpath",
        "module_path",
        "modules",
        "nameddirs",
        "options",
        "parameters",
        "path",
        "psvar",
        "saliases",
        "userdirs",
        "watch",
        "widgets",
    ];
    LISTS.contains(&name.trim_start_matches("dis_"))
}

/// What a shell calculates when it is set, and code can hide in a calculation: `b[$(…)]`. A test
/// asks the shells for more.
fn is_calculated(name: &str) -> bool {
    const NUMBERS: [&str; 41] = [
        "ARGC",
        "BASHPID",
        "BASH_SUBSHELL",
        "COLUMNS",
        "EGID",
        "EPOCHREALTIME",
        "EPOCHSECONDS",
        "ERRNO",
        "EUID",
        "FUNCNEST",
        "GID",
        "HISTCMD",
        "HISTSIZE",
        "HISTFILESIZE",
        "KEYTIMEOUT",
        "LINENO",
        "LINES",
        "LISTMAX",
        "LOGCHECK",
        "MAILCHECK",
        "OPTIND",
        "OPTERR",
        "PERIOD",
        "PPID",
        "RANDOM",
        "REPORTTIME",
        "SAVEHIST",
        "SECONDS",
        "SHLVL",
        "SRANDOM",
        "TMOUT",
        "TRY_BLOCK_ERROR",
        "TRY_BLOCK_INTERRUPT",
        "TTYIDLE",
        "UID",
        "BAUD",
        "DIRSTACKSIZE",
        "REPORTMEMORY",
        "ZLE_RPROMPT_INDENT",
        "ZSH_SUBSHELL",
        "status",
    ];
    NUMBERS.contains(&name)
}

impl Walk<'_> {
    /// A plain call is followed into the function, so its name isn't among the words of anything.
    fn mentions(&self, name: &str) -> bool {
        self.found.iter().any(|command| command.words.iter().any(|word| word.names(name)))
    }

    fn nothing_set(&self) -> Names {
        Names { dialect: self.dialect, functions: Some(Rc::clone(&self.effects)), ..Names::default() }
    }

    fn visit(&mut self, node: &Node, cwds: &Cwds) -> Read<After> {
        match node {
            Node::Simple(simple) => self.simple(simple, cwds),
            Node::Pipe(parts) => self.piped(parts, cwds),
            Node::List(links) => self.links(links, cwds),
            Node::Compound(compound, redirects) => {
                if !redirects.is_empty() {
                    let redirects = self.redirects(redirects, cwds)?;
                    self.note(Vec::new(), Vec::new(), redirects, cwds)?;
                }
                let input = self.input;
                if redirects.iter().any(|redirect| redirect.kind != RedirectKind::Write) {
                    self.input = None;
                }
                let after = self.compound(compound, cwds);
                self.input = input;
                if redirects.is_empty() || matches!(compound.as_ref(), Compound::Function { .. }) {
                    return after;
                }
                // Without the file nothing in it runs.
                let mut names = self.nothing_set();
                names.collect_compound(compound);
                self.forget_all(names);
                let end = after.map(|after| cwds.or(&after.done).or(&after.failed))?;
                Ok(After { done: end.clone(), failed: end })
            }
        }
    }

    fn links(&mut self, links: &[Link], cwds: &Cwds) -> Read<After> {
        let nowhere = || Cwds(Some(Vec::new()));
        let mut after = After { done: cwds.clone(), failed: nowhere() };
        for chain in chains(links) {
            let start = after.done.or(&after.failed);
            // Code that is never reached is judged as if it were.
            let start = if start.nowhere() { cwds.clone() } else { start };
            after = if is_in_background(chain) {
                self.aside(|walk| walk.chain(chain, &start))?;
                After { done: start, failed: nowhere() }
            } else {
                self.chain(chain, &start)?
            };
        }
        Ok(after)
    }

    /// Commands that `&&` and `||` join. What runs in the background is never one of them alone: it is the whole chain up
    /// to there, and nothing of what it does to the shell is left for whatever comes behind it.
    fn chain(&mut self, links: &[Link], cwds: &Cwds) -> Read<After> {
        let mut after = After { done: cwds.clone(), failed: Cwds(Some(Vec::new())) };
        let (mut unsure, mut before) = (BTreeSet::new(), self.nothing_set());
        let parted = links.iter().rposition(|link| may_part(&link.node));
        let outer = self.place;
        for (at, link) in links.iter().enumerate() {
            let start = match link.joint {
                Joint::And => after.done.clone(),
                Joint::Or => after.failed.clone(),
                Joint::Start | Joint::Then => cwds.clone(),
            };
            let start = if start.nowhere() { cwds.clone() } else { start };
            if link.joint == Joint::Or {
                self.forget(&std::mem::take(&mut unsure));
            }
            let depends = matches!(link.joint, Joint::And | Joint::Or);
            self.place = Place {
                joint: link.joint,
                conditional: outer.conditional || depends,
                background: outer.background
                    || is_in_background(links)
                    || parted.is_some_and(|last| at <= last),
                ..outer
            };
            let mut names = self.nothing_set();
            if depends {
                names.collect(&link.node);
            }
            let next = self.visit(&link.node, &start)?;
            if names.all && depends {
                self.lose();
            }
            if depends {
                unsure.extend(names.names);
            }
            after = match link.joint {
                Joint::And => After { failed: after.failed.or(&next.failed), done: next.done },
                Joint::Or => After { done: after.done.or(&next.done), failed: next.failed },
                Joint::Start | Joint::Then => next,
            };
            if parted.is_some() {
                before.collect(&link.node);
            }
            if may_part(&link.node) {
                // Done for the one `sh`, and not done for the other.
                self.forget_all(before.clone());
                let end = cwds.or(&after.done).or(&after.failed);
                after = After { done: end.clone(), failed: end };
            }
        }
        self.forget(&unsure);
        self.place = outer;
        Ok(after)
    }

    fn piped(&mut self, parts: &[Node], cwds: &Cwds) -> Read<After> {
        self.pipes += 1;
        let pipe = self.pipes;
        let outer = (self.place, self.pipe, self.stage, self.input);
        let mut last = cwds.clone();
        for (stage, part) in parts.iter().enumerate() {
            self.pipe = pipe;
            self.stage = stage;
            self.place.reads_pipe = stage > 0 || outer.0.reads_pipe;
            self.place.feeds_pipe = stage + 1 < parts.len() || outer.0.feeds_pipe;
            self.input = if stage > 0 { Some(Source { pipe, before: stage }) } else { outer.3 };
            let after = self.aside(|walk| walk.visit(part, cwds))?;
            last = after.done.or(&after.failed);
        }
        (self.place, self.pipe, self.stage, self.input) = outer;
        // Zsh runs the last part in the shell itself, so what it sets stays.
        let mut names = self.nothing_set();
        if let Some(part) = parts.last() {
            names.collect(part);
        }
        if names.all {
            self.lose();
        }
        self.forget(&names.names);
        let cwds = cwds.or(&last);
        Ok(After { done: cwds.clone(), failed: cwds })
    }

    /// Something in a shell of its own: what it sets is gone after it.
    fn aside<T>(&mut self, visit: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        let variables = self.variables.clone();
        let (lost, given) = (self.lost, self.given.clone());
        let result = visit(self);
        self.variables = variables;
        (self.lost, self.given) = (lost, given);
        result
    }

    fn compound(&mut self, compound: &Compound, cwds: &Cwds) -> Read<After> {
        let outer = self.place;
        self.place.block = true;
        let result = self.inside(compound, cwds);
        self.place = outer;
        result
    }

    fn inside(&mut self, compound: &Compound, cwds: &Cwds) -> Read<After> {
        let same = |cwds: Cwds| After { done: cwds.clone(), failed: cwds };
        match compound {
            Compound::Group(body) => self.visit(body, cwds),
            Compound::Subshell(body) => {
                self.aside(|walk| walk.visit(body, cwds))?;
                Ok(same(cwds.clone()))
            }
            Compound::Function { name, body } => {
                if table().command(name).is_some() {
                    // `time` and `trap` would start this one, and we would take it for the program.
                    self.note(
                        vec![Word::text("function"), Word::text(name.clone())],
                        Vec::new(),
                        Vec::new(),
                        cwds,
                    )?;
                }
                self.functions.insert(name.clone(), Rc::new(body.clone()));
                Ok(same(cwds.clone()))
            }
            Compound::Sum(parts) => {
                self.sum(parts, cwds)?;
                Ok(same(cwds.clone()))
            }
            Compound::Test(words) => {
                self.test(words, cwds)?;
                Ok(same(cwds.clone()))
            }
            Compound::If { arms, otherwise } => {
                self.place.conditional = true;
                let mut names = self.nothing_set();
                let mut end = cwds.clone();
                for (test, body) in arms {
                    names.collect(test);
                    names.collect(body);
                    let before = self.visit(test, cwds)?;
                    let start = if before.done.nowhere() { cwds.clone() } else { before.done.clone() };
                    end = end.or(&before.done).or(&before.failed);
                    let after = self.branch(body, &start)?;
                    end = end.or(&after.done).or(&after.failed);
                }
                if let Some(body) = otherwise {
                    names.collect(body);
                    let after = self.branch(body, cwds)?;
                    end = end.or(&after.done).or(&after.failed);
                }
                self.forget_all(names);
                Ok(same(end))
            }
            Compound::Case { word, arms } => {
                self.place.conditional = true;
                self.fill(word, cwds)?;
                let mut names = self.nothing_set();
                let mut end = cwds.clone();
                for (patterns, body) in arms {
                    for pattern in patterns {
                        self.fill(pattern, cwds)?;
                    }
                    names.collect(body);
                    let after = self.branch(body, cwds)?;
                    end = end.or(&after.done).or(&after.failed);
                }
                self.forget_all(names);
                Ok(same(end))
            }
            Compound::Loop { test, body } => {
                let mut names = self.nothing_set();
                names.collect(test);
                names.collect(body);
                self.repeated(names, cwds, |walk, cwds| {
                    let before = walk.visit(test, cwds)?;
                    let start = if before.done.nowhere() { cwds.clone() } else { before.done.clone() };
                    let after = walk.visit(body, &start)?;
                    Ok(before.done.or(&before.failed).or(&after.done).or(&after.failed))
                })
            }
            Compound::Count { header, body } => {
                self.sum(header, cwds)?;
                let mut names = self.nothing_set();
                names.collect(body);
                self.repeated(names, cwds, |walk, cwds| {
                    let after = walk.visit(body, cwds)?;
                    Ok(after.done.or(&after.failed))
                })
            }
            Compound::For { name, words, body } => {
                let mut values = Some(Vec::new());
                for word in words.iter().flatten() {
                    for word in self.fill(word, cwds)?.into_iter().flatten() {
                        // An unquoted unknown word can be several.
                        match (&mut values, word.unknown()) {
                            (Some(values), None) if values.len() < MOST_CHOICES => values.push(word),
                            _ => values = None,
                        }
                    }
                }
                let value = match (words, values) {
                    (Some(words), values) => match (self.only_source(words, cwds), values) {
                        (Some(value), _) => value,
                        (None, Some(values)) if !values.is_empty() => Value::Is(values),
                        _ => Value::Unknown(None),
                    },
                    (None, _) => Value::Unknown(None),
                };
                let mut names = self.nothing_set();
                names.collect(body);
                self.note(Vec::new(), vec![(name.clone(), Word::default())], Vec::new(), cwds)?;
                self.assign(name, value.clone())?;
                self.repeated(names, cwds, |walk, cwds| {
                    walk.set(name, value);
                    let after = walk.visit(body, cwds)?;
                    walk.set(name, Value::Unknown(None));
                    Ok(after.done.or(&after.failed))
                })
            }
        }
    }

    /// `for f in $(…)`, and `for i in {1..9}`: what the words have in common.
    fn only_source(&mut self, words: &[Pieces], _cwds: &Cwds) -> Option<Value> {
        let [word] = words else { return None };
        match word.as_slice() {
            [Piece::Number] => Some(Value::Number),
            [Piece::Command { script, quoted: false }] => {
                // `fill` has just visited it, so its pipe is the newest one of that length.
                Some(Value::Unknown(self.source_of(script)))
            }
            _ => None,
        }
    }

    fn branch(&mut self, body: &Node, cwds: &Cwds) -> Read<After> {
        self.aside(|walk| walk.visit(body, cwds))
    }

    fn repeated(
        &mut self,
        names: Names,
        cwds: &Cwds,
        visit: impl FnOnce(&mut Self, &Cwds) -> Read<Cwds>,
    ) -> Read<After> {
        self.place.repeated = true;
        self.place.conditional = true;
        // The second round starts with what the first one left.
        let moves = names.moves;
        let mut start = cwds.clone();
        if moves {
            start = Cwds(None);
        }
        let again = names.clone();
        self.forget_all(names);
        let end = visit(self, &start)?;
        self.forget_all(again);
        let end = cwds.or(&end);
        Ok(After { done: end.clone(), failed: end })
    }

    fn forget(&mut self, names: &BTreeSet<String>) {
        for name in names {
            self.set(name, Value::Unknown(None));
        }
    }

    fn forget_all(&mut self, names: Names) {
        if names.all {
            self.lose();
        }
        for name in names.names {
            // A counter stays a number, however often it goes round.
            let counts = !names.texts.contains(&name)
                && match self.variables.get(&name) {
                    Some(Value::Number) => true,
                    Some(Value::Is(words)) => words.iter().all(is_number),
                    _ => false,
                };
            self.set(&name, if counts { Value::Number } else { Value::Unknown(None) });
        }
    }

    fn lose(&mut self) {
        self.lost = true;
        self.given = None;
        self.variables.clear();
    }

    /// One of the few ways to set a variable that all shells agree about.
    fn assign(&mut self, name: &str, value: Value) -> Read<()> {
        if self.fixed.contains(name) {
            return refuse(format!("it sets `{name}` again, after it was made read-only"));
        }
        self.may_hold(name, &value)?;
        self.set(name, value);
        Ok(())
    }

    /// `readonly x`
    fn fix(&mut self, name: &str) -> Read<()> {
        if self.place.repeated || self.calls > 0 {
            return refuse(format!("it makes `{name}` read-only where that can happen twice"));
        }
        self.fixed.insert(name.to_owned());
        Ok(())
    }

    /// Some variables are calculated by the shell when they are set. Those have to be numbers.
    fn may_hold(&self, name: &str, value: &Value) -> Read<()> {
        let is_known = match value {
            Value::Number => true,
            Value::Is(words) => words.iter().all(is_number),
            Value::Child | Value::Unknown(_) => false,
        };
        if is_calculated(name) && !is_known {
            return refuse(format!(
                "it sets `{name}` to something that isn't a known number, and the shell would run code hidden there"
            ));
        }
        Ok(())
    }

    fn set(&mut self, name: &str, value: Value) {
        self.variables.insert(name.to_owned(), value);
    }

    // ---- Words

    /// What a word can become: one entry for each choice. `None` inside: it vanishes.
    fn fill(&mut self, pieces: &Pieces, cwds: &Cwds) -> Read<Vec<Option<Word>>> {
        let mut choices: Vec<(Word, bool)> = vec![(Word::default(), false)];
        for piece in pieces {
            let (options, stays) = self.piece(piece, cwds)?;
            if let [parts] = options.as_slice() {
                for (word, kept) in &mut choices {
                    parts.iter().cloned().for_each(|part| word.add(part));
                    *kept |= stays;
                }
                continue;
            }
            if choices.len() * options.len() > MOST_CHOICES {
                return refuse("its variables can stand for too many things");
            }
            choices = choices
                .iter()
                .flat_map(|(word, kept)| {
                    options.iter().map(move |parts| {
                        let mut word = word.clone();
                        parts.iter().cloned().for_each(|part| word.add(part));
                        (word, *kept || stays)
                    })
                })
                .collect();
        }
        Ok(choices.into_iter().map(|(word, kept)| (kept || !word.parts.is_empty()).then_some(word)).collect())
    }

    /// The choices for one piece, and whether it keeps a word there though it is empty.
    fn piece(&mut self, piece: &Piece, cwds: &Cwds) -> Read<(Vec<Vec<Part>>, bool)> {
        let unknown = |shown: &str, quoted: bool, from: Option<Source>| {
            vec![vec![Part::Unknown(Unknown {
                shown: shown.into(),
                splits: !quoted,
                from,
                ..Unknown::default()
            })]]
        };
        let number = || {
            vec![vec![Part::Unknown(Unknown {
                shown: "(a number)".into(),
                number: true,
                ..Unknown::default()
            })]]
        };
        Ok(match piece {
            Piece::Text { text, quoted } => {
                let parts = if text.is_empty() { Vec::new() } else { vec![Part::Text(text.clone())] };
                (vec![parts], *quoted)
            }
            Piece::Star => (vec![vec![Part::Star]], true),
            Piece::Question => (vec![vec![Part::Question]], true),
            Piece::Class(class) => (vec![vec![Part::Class(class.clone())]], true),
            Piece::Home => match self.home() {
                Some(home) => (vec![vec![Part::Text(home)]], true),
                None => (unknown("~", true, None), true),
            },
            Piece::Open | Piece::Comma | Piece::Close => {
                let text = match piece {
                    Piece::Open => "{",
                    Piece::Comma => ",",
                    _ => "}",
                };
                (vec![vec![Part::Text(text.into())]], true)
            }
            Piece::Number => (number(), true),
            Piece::Sum(parts) => {
                self.sum(parts, cwds)?;
                (number(), true)
            }
            Piece::Unknown { quoted } => (unknown("…", *quoted, None), true),
            Piece::Below(place) => {
                let text = self.texts.get(*place).cloned().unwrap_or_default();
                let text = self.fill(&text, cwds)?;
                (vec![text.into_iter().flatten().flat_map(|word| word.parts).collect()], true)
            }
            Piece::Process(script) => {
                self.nested(script, cwds)?;
                (
                    vec![vec![Part::Unknown(Unknown {
                        shown: "<(…)".into(),
                        // A file only this command can see.
                        number: true,
                        ..Unknown::default()
                    })]],
                    true,
                )
            }
            Piece::Command { script, quoted } => {
                let first = self.found.len();
                self.nested(script, cwds)?;
                let printed = self.printed(first, cwds);
                match printed {
                    Some(Value::Number) => (number(), true),
                    Some(Value::Is(words)) => (words.into_iter().map(|word| word.parts).collect(), *quoted),
                    _ => (unknown("$(…)", *quoted, self.source_of(script)), *quoted),
                }
            }
            Piece::Variable { name, quoted, change } => return self.variable(name, *quoted, change, cwds),
        })
    }

    fn variable(
        &mut self,
        name: &str,
        quoted: bool,
        change: &Change,
        cwds: &Cwds,
    ) -> Read<(Vec<Vec<Part>>, bool)> {
        let never_empty = matches!(change, Change::Guarded(_));
        let unknown =
            Unknown { shown: format!("${name}"), splits: !quoted, never_empty, ..Unknown::default() };
        let value = match change {
            Change::None => self.value(name, cwds),
            Change::Length => Some(Value::Number),
            Change::Default(inside) => {
                self.fill(inside, cwds)?;
                self.value(name, cwds)
                    .filter(|value| matches!(value, Value::Is(words) if words.iter().all(|word| !word.parts.is_empty())))
                    .or(Some(Value::Unknown(None)))
            }
            Change::Guarded(inside) | Change::Other(inside) => {
                self.fill(inside, cwds)?;
                Some(Value::Unknown(None))
            }
        };
        let part = match value {
            None => Part::Unknown(Unknown { inherited: true, ..unknown }),
            Some(Value::Unknown(from)) => Part::Unknown(Unknown { from, ..unknown }),
            Some(Value::Number) => Part::Unknown(Unknown { number: true, splits: false, ..unknown }),
            Some(Value::Child) => Part::Unknown(Unknown { child: true, ..unknown }),
            Some(Value::Is(words)) => {
                let words = words.into_iter().map(|word| {
                    let as_it_is = quoted
                        || word.parts.iter().all(|part| match part {
                            // Without quotes the shell cuts it at spaces and reads patterns in it.
                            Part::Text(text) => !text.contains([' ', '\t', '\n', '*', '?', '[', '\\']),
                            _ => true,
                        });
                    if as_it_is { word.parts } else { vec![Part::Unknown(unknown.clone())] }
                });
                return Ok((words.collect(), quoted));
            }
        };
        Ok((vec![vec![part]], quoted))
    }

    /// `None`: this line doesn't set it, so it comes from the environment.
    fn value(&self, name: &str, cwds: &Cwds) -> Option<Value> {
        self.set_here(name, cwds).or_else(|| self.inside.then_some(Value::Unknown(None)))
    }

    fn set_here(&self, name: &str, cwds: &Cwds) -> Option<Value> {
        if self.wild.all || self.wild.names.contains(name) {
            return Some(Value::Unknown(None));
        }
        if let Some(value) = self.variables.get(name) {
            return Some(value.clone());
        }
        // Those of a call are new, whatever was lost before it.
        let is_given = self.given.is_some() && name.chars().all(|c| c.is_ascii_digit() || "@*".contains(c));
        if self.lost && !is_given {
            return Some(Value::Unknown(None));
        }
        let text = |text: String| Some(Value::Is(vec![Word::text(text)]));
        match name {
            "PWD" => match cwds.0.as_deref() {
                Some([folder]) => text(folder.to_string_lossy().into_owned()),
                _ => Some(Value::Unknown(None)),
            },
            "HOME" => self.places.home.as_ref().and_then(|home| text(home.to_string_lossy().into_owned())),
            "OLDPWD" | "_" => Some(Value::Unknown(None)),
            "!" => Some(Value::Child),
            _ if name.chars().all(|c| c.is_ascii_digit()) => {
                let given = self.given.as_ref()?;
                let index: usize = name.parse().ok()?;
                match index.checked_sub(1).map(|index| given.get(index)) {
                    Some(Some(word)) => Some(Value::Is(vec![word.clone()])),
                    Some(None) => Some(Value::Is(vec![Word::default()])),
                    None => Some(Value::Unknown(None)),
                }
            }
            "@" | "*" => match self.given.as_deref() {
                Some([word]) => Some(Value::Is(vec![word.clone()])),
                Some([]) => Some(Value::Is(vec![Word::default()])),
                Some(_) => Some(Value::Unknown(None)),
                None => None,
            },
            _ => None,
        }
    }

    fn home(&self) -> Option<String> {
        if self.wild.all || self.wild.names.contains("HOME") {
            return None;
        }
        match self.variables.get("HOME") {
            None if !self.lost => self.places.home.as_ref().map(|home| home.to_string_lossy().into_owned()),
            Some(Value::Is(words)) => match words.as_slice() {
                [word] => word.literal().map(str::to_owned),
                _ => None,
            },
            _ => None,
        }
    }

    fn nested(&mut self, script: &Node, cwds: &Cwds) -> Read<()> {
        let outer = (self.place, self.pipe, self.stage);
        self.place.substitution = true;
        self.place.reads_pipe = false;
        self.place.feeds_pipe = false;
        let result = self.aside(|walk| walk.visit(script, cwds));
        (self.place, self.pipe, self.stage) = outer;
        result.map(|_| ())
    }

    /// The pipe whose output a substitution is. It was visited last, so it has the newest number.
    fn source_of(&self, script: &Node) -> Option<Source> {
        let node = only(script)?;
        match node {
            Node::Pipe(parts) => {
                let pipe = self.found.iter().rev().find(|found| found.stage + 1 == parts.len())?.pipe;
                Some(Source { pipe, before: parts.len() })
            }
            Node::Simple(_) => {
                let last = self.found.last()?;
                Some(Source { pipe: last.pipe, before: last.stage + 1 })
            }
            _ => None,
        }
    }

    /// What `$(…)` prints, when that is clear from its commands.
    fn printed(&self, first: usize, cwds: &Cwds) -> Option<Value> {
        let commands = &self.found[first.min(self.found.len())..];
        let last = commands.last()?;
        let words: Vec<&str> = last.words.iter().map(Word::literal).collect::<Option<_>>()?;
        let text = |path: PathBuf| Some(Value::Is(vec![Word::text(path.to_string_lossy())]));
        match words.as_slice() {
            ["wc", options @ ..] | ["grep", "-c", options @ ..]
                if commands.len() > 1
                    && last.place.reads_pipe
                    && options
                        .iter()
                        .skip(usize::from(words[0] == "grep"))
                        .all(|word| word.starts_with('-')) =>
            {
                Some(Value::Number)
            }
            ["date", "+%s"] | ["nproc"] | ["id", "-u" | "-g"] => Some(Value::Number),
            _ if commands.len() > 1 => None,
            ["pwd"] => match cwds.0.as_deref() {
                Some([folder]) => text(folder.clone()),
                _ => None,
            },
            ["git", "rev-parse", "--show-toplevel"] => match cwds.0.as_deref() {
                Some([folder]) => paths::repository(folder).and_then(text),
                _ => None,
            },
            ["mktemp"] | ["mktemp", "-d"] => text(self.places.temp().join("tmp.new")),
            _ => None,
        }
    }

    fn sum(&mut self, parts: &[Sum], cwds: &Cwds) -> Read<()> {
        let known = |value: Option<Value>| match value {
            None | Some(Value::Number | Value::Child) => true,
            Some(Value::Is(words)) => words.iter().all(is_number),
            Some(Value::Unknown(_)) => false,
        };
        for part in parts {
            let fine = match part {
                Sum::Name(name) => known(self.value(name, cwds)),
                Sum::Command(script) => {
                    let first = self.found.len();
                    self.nested(script, cwds)?;
                    self.printed(first, cwds) == Some(Value::Number)
                }
            };
            if !fine {
                return refuse(
                    "a value it calculates with isn't known, and the shell would run code hidden there",
                );
            }
        }
        for part in parts {
            if let Sum::Name(name) = part {
                self.set(name, Value::Number);
            }
        }
        Ok(())
    }

    fn test(&mut self, words: &[Pieces], cwds: &Cwds) -> Read<()> {
        let mut filled = Vec::new();
        for word in words {
            filled.push(self.fill(word, cwds)?);
        }
        let calculates = |word: &[Option<Word>]| {
            word.iter()
                .flatten()
                .any(|word| matches!(word.literal(), Some("-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge")))
        };
        let number = |word: Option<&Vec<Option<Word>>>| {
            word.is_none_or(|word| {
                word.iter().flatten().all(|word| {
                    is_number(word)
                        || word.unknown().is_some_and(|unknown| {
                            word.parts.len() == 1 && (unknown.inherited || unknown.number)
                        })
                })
            })
        };
        for (index, word) in filled.iter().enumerate() {
            if calculates(word)
                && !(number(index.checked_sub(1).and_then(|before| filled.get(before)))
                    && number(filled.get(index + 1)))
            {
                return refuse(
                    "a value it compares as a number isn't known, and the shell would run code hidden there",
                );
            }
            let asks_for_variable =
                word.iter().flatten().any(|word| matches!(word.literal(), Some("-v" | "-R")));
            if asks_for_variable
                && !filled
                    .get(index + 1)
                    .is_some_and(|word| word.iter().flatten().all(|word| word.literal().is_some_and(is_name)))
            {
                return refuse("which variable it looks at can't be followed");
            }
        }
        Ok(())
    }

    // ---- Commands

    fn redirects(&mut self, redirects: &[Redirect], cwds: &Cwds) -> Read<Vec<(RedirectKind, Word)>> {
        let mut all = Vec::new();
        for redirect in redirects {
            for target in self.fill(&redirect.target, cwds)? {
                all.push((redirect.kind, target.unwrap_or_default()));
            }
        }
        Ok(all)
    }

    fn note(
        &mut self,
        words: Vec<Word>,
        assignments: Vec<(String, Word)>,
        redirects: Vec<(RedirectKind, Word)>,
        cwds: &Cwds,
    ) -> Read<()> {
        if self.found.len() >= MOST_COMMANDS {
            return refuse("it holds too many commands");
        }
        self.found.push(CommandFacts {
            words,
            assignments,
            redirects,
            place: self.place,
            cwds: cwds.clone(),
            pipe: self.pipe,
            stage: self.stage,
            input: self.input,
            functions: Arc::clone(&self.names),
            dialect: self.dialect,
        });
        Ok(())
    }

    fn simple(&mut self, simple: &Simple, cwds: &Cwds) -> Read<After> {
        if self.place == (Place { joint: self.place.joint, ..Place::START })
            || !self.place.feeds_pipe && !self.place.reads_pipe
        {
            // Outside of a pipe each command counts as a pipe of its own.
            self.pipes += 1;
            self.pipe = self.pipes;
            self.stage = 0;
        }
        let (pipe, stage) = (self.pipe, self.stage);
        let mut lines: Vec<Vec<Word>> = vec![Vec::new()];
        for word in &simple.words {
            let choices = self.fill(word, cwds)?;
            if let [choice] = choices.as_slice() {
                lines.iter_mut().for_each(|line| line.extend(choice.clone()));
                continue;
            }
            if lines.len() * choices.len() > MOST_CHOICES {
                return refuse("its variables can stand for too many things");
            }
            lines = lines
                .iter()
                .flat_map(|line| {
                    choices.iter().map(move |choice| {
                        let mut line = line.clone();
                        line.extend(choice.clone());
                        line
                    })
                })
                .collect();
        }
        let mut assignments = Vec::new();
        for assignment in &simple.assignments {
            let values: Vec<Word> =
                self.fill(&assignment.value, cwds)?.into_iter().map(Option::unwrap_or_default).collect();
            let value = if assignment.untold { Value::Unknown(None) } else { value_of(&values) };
            self.may_hold(&assignment.name, &value)?;
            // `chpwd_functions=(f)`, `commands=(ls ./evil)`
            let name = assignment.name.as_str();
            if name.ends_with("_functions")
                || name == "argv"
                || assignment.untold && is_a_list_of_the_shell(name)
            {
                return refuse(format!("it sets `{name}`, with which the shell decides what runs"));
            }
            let shown = values.into_iter().next().unwrap_or_default();
            assignments.push((assignment.name.clone(), shown, value));
        }
        let redirects = self.redirects(&simple.redirects, cwds)?;
        (self.pipe, self.stage) = (pipe, stage);
        let set: Vec<(String, Word)> =
            assignments.iter().map(|(name, word, _)| (name.clone(), word.clone())).collect();
        let mut after: Option<After> = None;
        for line in lines {
            if line.is_empty() {
                // Only variables, for the rest of the line.
                for (name, _, value) in &assignments {
                    // Without the file of a redirection it isn't set.
                    let value = if redirects.is_empty() { value.clone() } else { Value::Unknown(None) };
                    self.assign(name, value)?;
                }
            }
            let next = self.run(line, set.clone(), redirects.clone(), cwds)?;
            after = Some(match after {
                None => next,
                Some(after) => {
                    After { done: after.done.or(&next.done), failed: after.failed.or(&next.failed) }
                }
            });
        }
        Ok(after.unwrap_or(After { done: cwds.clone(), failed: cwds.clone() }))
    }

    /// One command with its real words: what it does to the shell itself.
    fn run(
        &mut self,
        words: Vec<Word>,
        assignments: Vec<(String, Word)>,
        redirects: Vec<(RedirectKind, Word)>,
        cwds: &Cwds,
    ) -> Read<After> {
        let stays = || After { done: cwds.clone(), failed: cwds.clone() };
        let literal: Vec<Option<String>> =
            words.iter().map(|word| word.literal().map(str::to_owned)).collect();
        let program = literal.first().cloned().flatten().unwrap_or_default();
        if let Some(word) = hides_a_change(&literal) {
            return refuse(format!(
                "what it does to the shell stands behind `{word}`, and shells differ in what stays of that"
            ));
        }
        // `x=rm :` stays set in some shells, and `x=rm f` counts inside `f`.
        if !words.is_empty() && !is_a_program_of_its_own(literal[0].as_deref(), &self.names) {
            for (name, _) in &assignments {
                self.assign(name, Value::Unknown(None))?;
            }
        }
        let has_files = !redirects.is_empty();
        if let Some(body) = self.functions.get(&program).cloned() {
            self.called.insert(program);
            self.note(Vec::new(), assignments, redirects, cwds)?;
            return self.call(&body, words[1..].to_vec(), cwds);
        }
        self.note(words.clone(), assignments, redirects, cwds)?;
        // `time f x` calls the function in some shells, and nothing says what it does with `x`.
        if BEFORE_A_COMMAND.contains(&program.as_str())
            && self.names.iter().any(|name| words.iter().any(|word| word.names(name)))
        {
            let names = self.effects.all.clone();
            let end = if names.moves { Cwds(None) } else { cwds.clone() };
            self.forget_all(names);
            return Ok(After { done: end.clone(), failed: end });
        }
        // `command cd x` and `builtin cd x` are `cd x`.
        let skip = literal
            .iter()
            .take_while(|word| matches!(word.as_deref(), Some("command" | "builtin" | "--" | "-p")))
            .count();
        let (words, literal) = (&words[skip..], &literal[skip..]);
        let arguments = words.get(1..).unwrap_or_default();
        if !self.names.is_empty() && changes_functions(words, &self.functions) {
            return refuse("it can change what the functions in it are");
        }
        if self.dialect == Dialect::Sh
            && let Some(name) = literal.first().and_then(Option::as_deref)
            && SHELL.contains(&name)
            && !CHANGES_NOTHING.contains(&name)
            && !IN_EVERY_SH.contains(&name)
        {
            return refuse(format!("`{name}` isn't a command of every `sh`"));
        }
        match literal.first().and_then(Option::as_deref) {
            Some("cd" | "pushd") => {
                let mut targets = arguments
                    .iter()
                    .filter(|word| !matches!(word.literal(), Some("-L" | "-P" | "-e" | "-q" | "--")));
                let target = targets.next().cloned();
                let extra = targets.next().is_some();
                let done = match (target.as_ref().map(Word::literal), cwds.0.as_deref()) {
                    _ if extra => Cwds(None),
                    (None, _) => self.home().map_or(Cwds(None), |home| Cwds::one(home.into())),
                    (Some(Some(text)), Some(folders))
                        if !text.starts_with(['-', '+']) && !text.is_empty() =>
                    {
                        let led: Option<Vec<_>> =
                            folders.iter().map(|folder| paths::cd(folder, text)).collect();
                        Cwds(led.map(|led| led.concat()))
                    }
                    _ => Cwds(None),
                };
                // Into a folder that is there it goes, unless something before could remove it.
                let there = |folders: &Vec<PathBuf>| folders.iter().all(|folder| folder.join(".").is_dir());
                let sure = done.0.as_ref().is_some_and(|folders| !folders.is_empty() && there(folders));
                let failed = if sure && !has_files && self.only_reads_so_far() {
                    Cwds(Some(Vec::new()))
                } else {
                    cwds.clone()
                };
                Ok(After { done, failed })
            }
            Some("popd") => Ok(After { done: Cwds(None), failed: cwds.clone() }),
            Some("exit" | "return" | "exec")
                if literal.len() > 1 || literal[0].as_deref() != Some("exec") =>
            {
                Ok(After { done: Cwds(Some(Vec::new())), failed: Cwds(Some(Vec::new())) })
            }
            // `exec 2>&1`: only the redirects stay.
            Some("exec") => Ok(stays()),
            Some("eval") => self.evaluate(arguments, cwds),
            Some("trap") => {
                self.trap(arguments)?;
                Ok(stays())
            }
            Some("source" | ".") => {
                self.lose();
                Ok(After { done: Cwds(None), failed: Cwds(None) })
            }
            Some(program @ ("export" | "declare" | "typeset" | "local" | "readonly")) => {
                let options: Vec<&str> =
                    arguments.iter().map(Word::start).filter(|word| word.starts_with(['-', '+'])).collect();
                if options.iter().any(|option| option.contains(['i', 'E', 'F'])) {
                    // `declare -i a='b[$(…)]'`, and every `a=…` after it.
                    return refuse(
                        "it makes a variable a number, and the shell would run code hidden in its values",
                    );
                }
                let fixes = program == "readonly" || options.iter().any(|option| option.contains('r'));
                // Dash has no `declare`, and `local` is an error outside of a function.
                let is_plain =
                    matches!(program, "export" | "readonly") || program == "local" && self.calls > 0;
                for word in arguments {
                    let start = word.start();
                    if start.starts_with(['-', '+']) {
                        continue;
                    }
                    let Some((name, _)) = start.split_once('=') else {
                        match word.literal() {
                            Some(name) if fixes => self.fix(name)?,
                            Some(name) if program != "export" => self.assign(name, Value::Unknown(None))?,
                            Some(_) => {}
                            None => return refuse("which variable it sets can't be followed"),
                        }
                        continue;
                    };
                    let value = word.after(start.find('=').map_or(0, |at| at + 1));
                    let is_told = is_plain && options.is_empty() && !has_files && !start.contains("+=");
                    let value = if is_told { value_of(&[value]) } else { Value::Unknown(None) };
                    let name = name.trim_end_matches('+');
                    self.assign(name, value)?;
                    if fixes {
                        self.fix(name)?;
                    }
                }
                Ok(stays())
            }
            Some("read") => {
                let from = self.input;
                let names: Vec<&str> = arguments
                    .iter()
                    .filter_map(Word::literal)
                    .filter(|word| !word.starts_with('-') && is_name(word))
                    .collect();
                // A line cut into several values isn't a file name any more.
                let from = from.filter(|_| names.len() == 1);
                for name in names {
                    self.assign(name, Value::Unknown(from))?;
                }
                self.set("REPLY", Value::Unknown(from));
                Ok(stays())
            }
            Some("printf" | "wait")
                if literal[1..].iter().any(|word| {
                    word.as_deref().is_none_or(|word| word.starts_with("-v") || word.starts_with("-p"))
                }) =>
            {
                self.lose();
                Ok(stays())
            }
            Some("mapfile" | "readarray" | "getopts" | "unset" | "let" | "shift" | "set") => {
                let options_only = arguments.iter().all(|word| {
                    word.literal().is_some_and(|word| {
                        word.starts_with(['-', '+']) && word != "--" || word == "pipefail"
                    })
                });
                if literal[0].as_deref() != Some("set") || !options_only {
                    self.lose();
                }
                Ok(stays())
            }
            // What the others do to the shell isn't followed.
            Some(name) if SHELL.contains(&name) && !CHANGES_NOTHING.contains(&name) => {
                self.lose();
                Ok(After { done: Cwds(None), failed: Cwds(None) })
            }
            _ => Ok(stays()),
        }
    }

    fn only_reads_so_far(&self) -> bool {
        self.found.iter().all(|command| {
            let writes = command
                .redirects
                .iter()
                .any(|(kind, _)| matches!(kind, RedirectKind::Write | RedirectKind::Both));
            let program = command.words.first().map(Word::literal);
            !writes
                && match program {
                    None => true,
                    Some(None) => false,
                    Some(Some(name)) => table().command(name).is_some_and(|entry| {
                        matches!(entry.kind, Kind::Any | Kind::Mild)
                            || matches!(name, "cd" | "pwd" | "set" | "ls")
                    }),
                }
        })
    }

    fn call(&mut self, body: &Rc<Node>, given: Vec<Word>, cwds: &Cwds) -> Read<After> {
        if self.calls >= DEEPEST_CALL {
            return refuse("a function in it calls itself");
        }
        let outer = (self.given.replace(given), self.place);
        self.calls += 1;
        self.place.function = true;
        let result = self.visit(body, cwds);
        self.calls -= 1;
        (self.given, self.place) = outer;
        let after = result?;
        // What it sets can be local, or stand behind a `return`.
        let mut names = self.nothing_set();
        names.collect(body);
        self.forget_all(names);
        // `return` ends the function, not the line.
        let end = cwds.or(&after.done).or(&after.failed);
        Ok(After { done: end.clone(), failed: end })
    }

    /// It runs later, in this shell: at its end, or before any command from now on.
    fn trap(&mut self, arguments: &[Word]) -> Read<()> {
        let mut arguments = arguments.iter().filter(|word| word.literal() != Some("--"));
        let Some(text) = arguments.next().and_then(Word::literal) else { return Ok(()) };
        if text.is_empty() || text.starts_with('-') {
            return Ok(());
        }
        // Text that can't be read is a question of its own, by whoever judges the trap.
        let Ok(tree) = parse(text, self.dialect) else { return Ok(()) };
        let at_the_end =
            self.calls == 0 && arguments.all(|word| matches!(word.literal(), Some("EXIT" | "0")));
        if !at_the_end {
            let mut names = self.nothing_set();
            names.collect(&tree.root);
            if names.moves {
                return refuse("it sets a trap that can change the folder at any moment");
            }
            self.wild.all |= names.all;
            self.wild.names.extend(names.names);
        }
        if !self.names.is_empty() {
            // With its functions, and with whatever is set by then.
            let given = self.given.take();
            let result = self.aside(|walk| {
                walk.lose();
                walk.evaluate(&[Word::text(text)], &Cwds(None))
            });
            self.given = given;
            result?;
        }
        Ok(())
    }

    /// `eval` with known text is the same as writing that text.
    fn evaluate(&mut self, arguments: &[Word], cwds: &Cwds) -> Read<After> {
        let text: Option<Vec<&str>> = arguments.iter().map(Word::literal).collect();
        let Some(text) = text else {
            self.lose();
            return Ok(After { done: Cwds(None), failed: Cwds(None) });
        };
        if self.calls >= DEEPEST_CALL {
            return refuse("it is nested too deeply");
        }
        let tree = parse(&text.join(" "), self.dialect)?;
        if !tree.functions.is_empty() {
            return refuse("it defines a function where that can't be followed");
        }
        let texts = std::mem::replace(&mut self.texts, tree.texts);
        self.calls += 1;
        let after = self.visit(&tree.root, cwds);
        self.calls -= 1;
        self.texts = texts;
        after
    }
}

fn value_of(values: &[Word]) -> Value {
    if values.iter().any(|word| word.unknown().is_some()) {
        return match values {
            [word] => match word.parts.as_slice() {
                [Part::Unknown(unknown)] if unknown.number => Value::Number,
                [Part::Unknown(unknown)] if unknown.child => Value::Child,
                [Part::Unknown(unknown)] => Value::Unknown(unknown.from),
                _ => Value::Unknown(None),
            },
            _ => Value::Unknown(None),
        };
    }
    Value::Is(values.to_vec())
}

fn is_number(word: &Word) -> bool {
    word.literal().is_some_and(|text| {
        let digits = text.trim_start_matches('-');
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
    }) || matches!(word.parts.as_slice(), [Part::Unknown(Unknown { number: true, .. })])
}

pub(crate) fn is_name(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(|c: char| c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether a command of the shell itself can add, change, export or take away a function, or call
/// one with a name we don't see. Only what is known not to is fine.
fn changes_functions(words: &[Word], functions: &HashMap<String, Rc<Node>>) -> bool {
    const FINE: [&str; 34] = [
        ":", "true", "false", "echo", "printf", "print", "pwd", "cd", "pushd", "popd", "dirs", "test", "[",
        "exit", "return", "break", "continue", "shift", "read", "wait", "jobs", "kill", "times", "umask",
        "ulimit", "getopts", "let", "eval", "type", "which", "whence", "where", "exec", "trap",
    ];
    let Some(program) = words.first().and_then(Word::literal) else { return false };
    let is_option = |word: &str| word.starts_with(['-', '+']);
    match program {
        "export" | "readonly" | "declare" | "typeset" | "local" => words[1..].iter().any(|word| {
            // `name="$1"` is no option, whatever it holds.
            (!word.start().contains('=') || word.can_be_several())
                && word
                    .literal()
                    .is_none_or(|word| is_option(word) && !word[1..].chars().all(|c| "aAr".contains(c)))
        }),
        "set" => words[1..].iter().any(|word| {
            word.literal().is_none_or(|word| {
                is_option(word) && word != "--" && !word[1..].chars().all(|c| "euxEo".contains(c))
                    || ["allexport", "keyword"].contains(&word)
            })
        }),
        "unset" => words[1..]
            .iter()
            .any(|word| word.literal().is_none_or(|word| is_option(word) || functions.contains_key(word))),
        name => SHELL.contains(&name) && !FINE.contains(&name),
    }
}

/// Whether this is a program that gets variables of its own, and not the shell itself.
fn is_a_program_of_its_own(name: Option<&str>, functions: &[String]) -> bool {
    name.is_some_and(|name| {
        !SHELL.contains(&name)
            && !BEFORE_A_COMMAND.contains(&name)
            && !functions.iter().any(|function| function == name)
    })
}

/// `time x=rm`, `exec eval "$x"`: words that run what follows in the shell itself, in some shells.
/// `command` and `builtin` do so in all of them, and are followed.
const BEFORE_A_COMMAND: [&str; 7] = ["time", "exec", "nocorrect", "noglob", "-", "coproc", "repeat"];

/// Such a word before something that changes the shell. Nobody can say then what holds after it.
fn hides_a_change(words: &[Option<String>]) -> Option<&str> {
    let mut before = None;
    let mut rest = words;
    while let Some((Some(word), more)) = rest.split_first() {
        if BEFORE_A_COMMAND.contains(&word.as_str()) {
            before = before.or(Some(word.as_str()));
        } else if !["command", "builtin"].contains(&word.as_str()) {
            break;
        }
        let options = more
            .iter()
            .take_while(|word| word.as_deref().is_some_and(|word| word.starts_with('-') && word != "-"));
        rest = &more[options.count()..];
    }
    let word = rest.first()?.as_deref()?;
    let sets = word.split_once('=').is_some_and(|(name, _)| is_name(name.trim_end_matches('+')));
    let changes = SHELL.contains(&word) && !CHANGES_NOTHING.contains(&word);
    before.filter(|_| sets || changes)
}

/// Commands of the shell that leave variables, folder and functions as they are.
const CHANGES_NOTHING: [&str; 38] = [
    ":", "true", "false", "echo", "echotc", "echoti", "pwd", "test", "[", "exit", "return", "break",
    "continue", "bye", "logout", "suspend", "type", "which", "whence", "where", "jobs", "times", "kill",
    "umask", "ulimit", "limit", "unlimit", "bg", "fg", "disown", "caller", "help", "history", "fc", "log",
    "dirs", "printf", "wait",
];

/// Those that change the shell, and are part of whatever `sh` is. The others do nothing in some of them.
const IN_EVERY_SH: [&str; 17] = [
    ".", "alias", "cd", "command", "eval", "exec", "export", "getopts", "hash", "local", "read", "readonly",
    "set", "shift", "trap", "unalias", "unset",
];

/// Commands that are part of Bash, Zsh or `sh`. A test asks the shells for theirs.
const SHELL: [&str; 112] = [
    "alias",
    "autoload",
    "bg",
    "bind",
    "bindkey",
    "break",
    "builtin",
    "bye",
    "caller",
    "cd",
    "chdir",
    "command",
    "compadd",
    "comparguments",
    "compcall",
    "compctl",
    "compdescribe",
    "compfiles",
    "compgen",
    "compgroups",
    "complete",
    "compopt",
    "compquote",
    "compset",
    "comptags",
    "comptry",
    "compvalues",
    "continue",
    "declare",
    "dirs",
    "disable",
    "disown",
    "echo",
    "echotc",
    "echoti",
    "emulate",
    "enable",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "float",
    "functions",
    "getln",
    "getopts",
    "hash",
    "help",
    "history",
    "integer",
    "jobs",
    "kill",
    "let",
    "limit",
    "local",
    "log",
    "logout",
    "mapfile",
    "noglob",
    "popd",
    "print",
    "printf",
    "private",
    "pushd",
    "pushln",
    "pwd",
    "r",
    "read",
    "readarray",
    "readonly",
    "rehash",
    "return",
    "sched",
    "set",
    "setopt",
    "shift",
    "shopt",
    "source",
    "suspend",
    "test",
    "times",
    "trap",
    "true",
    "ttyctl",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unfunction",
    "unhash",
    "unlimit",
    "unset",
    "unsetopt",
    "vared",
    "wait",
    "whence",
    "where",
    "which",
    "zcompile",
    "zformat",
    "zle",
    "zmodload",
    "zparseopts",
    "zregexparse",
    "zstyle",
    "[",
    ".",
    ":",
    "-",
];

/// The one command or pipe a script is made of.
fn only(node: &Node) -> Option<&Node> {
    match node {
        Node::List(links) => match links.as_slice() {
            [link] if !link.background => only(&link.node),
            _ => None,
        },
        Node::Simple(_) | Node::Pipe(_) => Some(node),
        Node::Compound(..) => None,
    }
}

/// What the functions of a line are called, and what they can set, all together.
struct Effects {
    names: BTreeSet<String>,
    all: Names,
}

/// The variables something may set, found without running it.
#[derive(Clone, Default)]
struct Names {
    dialect: Dialect,
    functions: Option<Rc<Effects>>,
    names: BTreeSet<String>,
    /// Those of them that get something else than a number.
    texts: BTreeSet<String>,
    /// It can set any variable.
    all: bool,
    /// It changes the folder.
    moves: bool,
}

impl Names {
    fn collect(&mut self, node: &Node) {
        match node {
            Node::Simple(simple) => self.simple(simple),
            Node::Pipe(parts) => parts.iter().for_each(|part| self.collect(part)),
            Node::List(links) => links.iter().for_each(|link| self.collect(&link.node)),
            Node::Compound(compound, _) => self.collect_compound(compound),
        }
    }

    fn collect_compound(&mut self, compound: &Compound) {
        match compound {
            Compound::Group(body) => self.collect(body),
            // It is a shell of its own.
            Compound::Subshell(_) => {}
            Compound::Function { .. } => self.all = true,
            Compound::For { name, body, .. } => {
                self.add(name);
                self.collect(body);
            }
            Compound::Count { header, body } => {
                self.sum(header);
                self.collect(body);
            }
            Compound::Loop { test, body } => {
                self.collect(test);
                self.collect(body);
            }
            Compound::If { arms, otherwise } => {
                for (test, body) in arms {
                    self.collect(test);
                    self.collect(body);
                }
                if let Some(body) = otherwise {
                    self.collect(body);
                }
            }
            Compound::Case { arms, .. } => arms.iter().for_each(|(_, body)| self.collect(body)),
            Compound::Sum(parts) => self.sum(parts),
            Compound::Test(_) => {}
        }
    }

    /// One that gets something else than a number.
    fn add(&mut self, name: &str) {
        self.names.insert(name.to_owned());
        self.texts.insert(name.to_owned());
    }

    /// A calculation leaves numbers behind.
    fn sum(&mut self, parts: &[Sum]) {
        self.names.extend(parts.iter().filter_map(|part| match part {
            Sum::Name(name) => Some(name.clone()),
            Sum::Command(_) => None,
        }));
    }

    fn anything(&mut self) {
        self.all = true;
        self.moves = true;
    }

    fn simple(&mut self, simple: &Simple) {
        if simple.words.is_empty() {
            for assignment in &simple.assignments {
                self.names.insert(assignment.name.clone());
                let number = match assignment.value.as_slice() {
                    [Piece::Sum(_)] | [Piece::Number] => true,
                    [Piece::Text { text, .. }] => text.parse::<i64>().is_ok(),
                    _ => false,
                };
                if !number || assignment.untold {
                    self.texts.insert(assignment.name.clone());
                }
            }
            return;
        }
        let texts: Vec<Option<String>> = simple.words.iter().map(plain).collect();
        let Some(program) = &texts[0] else { return self.anything() };
        let functions = self.functions.clone();
        let is_function = functions.as_ref().is_some_and(|functions| functions.names.contains(program));
        if is_function || !is_a_program_of_its_own(Some(program), &[]) {
            simple.assignments.iter().for_each(|assignment| self.add(&assignment.name));
        }
        match program.as_str() {
            _ if is_function => {
                let Some(functions) = functions else { return };
                self.names.extend(functions.all.names.iter().cloned());
                self.texts.extend(functions.all.texts.iter().cloned());
                self.all |= functions.all.all;
                self.moves |= functions.all.moves;
            }
            "read" | "export" | "declare" | "typeset" | "local" | "readonly" => {
                for text in &texts[1..] {
                    match text {
                        Some(text) => self.add(text.split(['=', '+']).next().unwrap_or_default()),
                        None => self.all = true,
                    }
                }
                self.add("REPLY");
            }
            "cd" | "pushd" | "popd" => self.moves = true,
            "printf" | "wait" => {
                self.all |= texts[1..].iter().any(|text| {
                    text.as_deref().is_none_or(|text| text.starts_with("-v") || text.starts_with("-p"))
                });
            }
            "trap" => match texts.get(1).cloned().flatten().map(|text| parse(&text, self.dialect)) {
                Some(Ok(tree)) => self.collect(&tree.root),
                Some(Err(_)) | None => self.anything(),
            },
            "mapfile" | "readarray" | "getopts" | "unset" | "let" | "set" | "shift" => self.all = true,
            name if SHELL.contains(&name) && !CHANGES_NOTHING.contains(&name) => self.anything(),
            _ => {}
        }
    }
}

/// The text of a word at its start, up to the first piece that isn't text.
fn plain(pieces: &Pieces) -> Option<String> {
    let mut text = String::new();
    for piece in pieces {
        match piece {
            Piece::Text { text: more, .. } => text.push_str(more),
            _ if text.contains('=') => break,
            _ => return None,
        }
    }
    Some(text)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use std::{path::Path, process::Command};

    use super::*;

    /// What this shell prints for a line, word by word. Nothing where the shell isn't there.
    fn ask(shell: &str, line: &str) -> Vec<String> {
        if !Path::new(shell).is_file() {
            return Vec::new();
        }
        let output = Command::new(shell).args(["-c", line]).output().unwrap();
        String::from_utf8_lossy(&output.stdout).split_whitespace().map(str::to_owned).collect()
    }

    /// The names are those of the shells themselves, so a new version tells us what is missing.
    #[test]
    fn no_shell_has_a_name_we_do_not_know() {
        let own = [
            ask("/bin/bash", "compgen -b"),
            ask("/bin/zsh", "print -l -- ${(k)builtins} ${(k)dis_builtins}"),
        ];
        let missing: Vec<&String> =
            own.iter().flatten().filter(|name| !SHELL.contains(&name.as_str())).collect();
        assert!(missing.is_empty(), "commands of a shell: {missing:?}");
        assert!(own[0].len() > 50, "Bash told us its commands");

        let numbers = [
            ask(
                "/bin/bash",
                "for n in $(compgen -v); do case $(declare -p $n 2>/dev/null) in \
                 declare\\ -i*) echo $n;; esac; done",
            ),
            ask(
                "/bin/zsh",
                "zmodload zsh/datetime; for n in ${(k)parameters}; do \
                 [[ ${parameters[$n]} == (integer|float)* && $n == [A-Za-z]* ]] && print $n; done",
            ),
        ];
        let missing: Vec<&String> = numbers.iter().flatten().filter(|name| !is_calculated(name)).collect();
        assert!(missing.is_empty(), "variables that hold a number: {missing:?}");
        assert!(numbers[0].len() > 2, "Bash told us its numbers: {:?}", numbers[0]);

        let lists = ask(
            "/bin/zsh",
            "for n in ${(k)parameters}; do [[ ${parameters[$n]} == (array|association)*special* && \
             ${parameters[$n]} != *readonly* && $n == [a-z]* ]] && print $n; done",
        );
        let missing: Vec<&String> = lists
            .iter()
            .filter(|name| !is_a_list_of_the_shell(name))
            .filter(|name| !["argv", "dirstack", "historywords", "pipestatus"].contains(&name.as_str()))
            .collect();
        assert!(missing.is_empty(), "lists of Zsh: {missing:?}");
    }
}
