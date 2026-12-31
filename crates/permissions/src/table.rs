//! Reads `commands.txt`, the table of what commands do. Its first lines explain the format.

use std::{collections::HashMap, sync::LazyLock};

use crate::glob::Pattern;

static TABLE: LazyLock<Table> = LazyLock::new(|| Table::read(include_str!("commands.txt")));

pub(crate) fn table() -> &'static Table {
    &TABLE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Reads,
    Mild,
    Any,
    Writes,
    Runs,
    Network,
    Other,
    Sub,
}

/// How a command that needs the network reaches other computers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Way {
    /// These, over HTTPS.
    Hosts(Vec<&'static str>),
    /// Those in its words, or in the settings of the repository.
    Address,
    /// A database, at this port unless its words name another one.
    Database(u16),
    // The others lead out of the sandbox.
    /// It needs this login, which the sandbox hides.
    Login(&'static str),
    /// It speaks something else than HTTP.
    Direct,
    /// What it installs is for the whole computer.
    Wide,
    /// Cargo's folder, which all projects share.
    Crates,
}

/// What of the project a command starts by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Starts {
    Nothing,
    /// The hooks that this command of Git starts.
    Hooks(&'static str),
    /// What a compose file says.
    Compose,
    /// In words that go on after "it would also run".
    This(&'static str),
}

#[derive(Debug, Clone)]
pub(crate) struct Command {
    pub kind: Kind,
    /// Shows names and sizes only.
    pub names: bool,
    pub outside: bool,
    pub net: bool,
    pub arguments: Arguments,
    pub options: HashMap<&'static str, Flag>,
}

#[derive(Debug, Clone)]
pub(crate) enum Arguments {
    /// Read by a function of this name.
    Code(&'static str),
    List {
        list: Vec<Argument>,
        /// One of these must be given.
        only_with: Vec<&'static str>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Argument {
    pub what: What,
    pub times: Times,
    /// It isn't there when one of these options is given.
    pub unless: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Times {
    Once,
    Maybe,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    Text,
    Number,
    Read,
    Write,
    /// A revision of Git, or a path.
    Revision,
    /// The folder it works in.
    Folder,
    /// A text, or behind `@` a file.
    Data,
    /// `name=text`, and behind `name=@` or `name=<` files.
    Form,
    /// A file here to read, or one on another computer.
    From,
    /// The same, to write.
    To,
    /// The command to start.
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    Nothing,
    One(What),
    /// A value only when it is joined to the option.
    Joined,
    /// Two values.
    Two(What),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Flag {
    pub takes: Takes,
    /// It starts another program, or changes which one runs.
    pub starts: bool,
    /// With it, the arguments are written.
    pub writes: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Destroys {
    pub always: bool,
    pub words: Vec<Pattern>,
    pub why: &'static str,
}

/// Files of a project that can name a program for a command that only reads.
#[derive(Debug)]
pub(crate) struct Names {
    pub files: Vec<&'static str>,
    /// What stands in a line that names one. Without any, the file being there is enough.
    pub words: Vec<&'static str>,
}

#[derive(Debug, Default)]
pub(crate) struct Table {
    commands: HashMap<&'static str, Command>,
    destroys: HashMap<&'static str, Vec<Destroys>>,
    names: Vec<Names>,
    /// Which of `names` count for a command.
    named_for: HashMap<&'static str, Vec<usize>>,
    ways: HashMap<&'static str, Way>,
    uploads: Vec<&'static str>,
    starts: HashMap<&'static str, Starts>,
    /// Variables that change nothing about what runs, and those that do.
    harmless: Vec<Pattern>,
    decisive: Vec<Pattern>,
    /// What couldn't be read. A test holds this at none.
    pub problems: Vec<String>,
}

impl Table {
    /// The longest entry for these words: `git log` before `git`.
    pub(crate) fn command(&self, name: &str) -> Option<&Command> {
        self.commands.get(name)
    }

    /// What destroys something in `path`, the program and its commands in order.
    pub(crate) fn destroys(&self, path: &[&str]) -> impl Iterator<Item = &Destroys> {
        beginnings(path).flat_map(|name| self.destroys.get(name.as_str()).into_iter().flatten())
    }

    /// How `path` reaches other computers, by the longest entry for it. `None`: nobody can say before
    /// it runs.
    pub(crate) fn way(&self, path: &[&str]) -> Option<&Way> {
        let names: Vec<String> = beginnings(path).collect();
        names.iter().rev().find_map(|name| self.ways.get(name.as_str()))
    }

    /// Whether this host, or one that it lies below, takes files from anybody who has an account there.
    pub(crate) fn takes_uploads(&self, host: &str) -> bool {
        self.uploads.iter().any(|known| {
            host == *known || host.strip_suffix(known).is_some_and(|before| before.ends_with('.'))
        })
    }

    /// What of the project `path` starts, by the longest entry for it.
    pub(crate) fn starts(&self, path: &[&str]) -> Starts {
        let names: Vec<String> = beginnings(path).collect();
        let found = names.iter().rev().find_map(|name| self.starts.get(name.as_str()));
        found.copied().unwrap_or(Starts::Nothing)
    }

    /// The way of exactly this name.
    pub(crate) fn way_of(&self, name: &str) -> Option<&Way> {
        self.ways.get(name)
    }

    /// The files that can name a program for `path`, those for its longest beginning first.
    pub(crate) fn named_for(&self, path: &[&str]) -> impl Iterator<Item = &Names> {
        let names: Vec<String> = beginnings(path).collect();
        names
            .into_iter()
            .rev()
            .flat_map(|name| self.named_for.get(name.as_str()).into_iter().flatten())
            .map(|index| &self.names[*index])
    }

    /// Whether setting this variable can change which program runs, or what a program does
    /// beyond what the project itself decides.
    pub(crate) fn is_decisive(&self, variable: &str) -> bool {
        let one_of = |patterns: &[Pattern]| patterns.iter().any(|pattern| pattern.matches(variable, false));
        !one_of(&self.harmless) && one_of(&self.decisive)
    }

    fn read(text: &'static str) -> Self {
        let mut table = Self::default();
        let mut groups: HashMap<&'static str, HashMap<&'static str, Flag>> = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("# ") || line == "#" {
                continue;
            }
            let read = if let Some(names) = line.strip_prefix("$! ") {
                table.decisive.extend(names.split_whitespace().map(Pattern::read));
                Ok(())
            } else if let Some(names) = line.strip_prefix("$ ") {
                table.harmless.extend(names.split_whitespace().map(Pattern::read));
                Ok(())
            } else if let Some(rest) = line.strip_prefix("! ") {
                table.read_destroys(rest)
            } else if let Some(rest) = line.strip_prefix("< ") {
                table.read_names(rest)
            } else if let Some(hosts) = line.strip_prefix(">> ") {
                table.uploads.extend(hosts.split_whitespace());
                Ok(())
            } else if let Some(rest) = line.strip_prefix("+ ") {
                table.read_starts(rest)
            } else if let Some(rest) = line.strip_prefix("> ") {
                table.read_way(rest)
            } else if let Some((name, options)) = line.split_once(" = ").filter(|_| line.starts_with('%')) {
                read_options(options, &groups).map(|options| {
                    groups.insert(name.trim(), options);
                })
            } else {
                table.read_command(line, &groups)
            };
            if let Err(problem) = read {
                table.problems.push(format!("{problem}: {line}"));
            }
        }
        table
    }

    fn read_destroys(&mut self, line: &'static str) -> Result<(), String> {
        let [names, words, why] = columns(line)[..] else { return Err("three columns are needed".into()) };
        let destroys = Destroys {
            always: words == "*",
            // A star at the end stands for the rest of a word.
            words: words.split_whitespace().map(Pattern::read).collect(),
            why,
        };
        for name in names.split(',') {
            self.destroys.entry(name.trim()).or_default().push(destroys.clone());
        }
        Ok(())
    }

    fn read_way(&mut self, line: &'static str) -> Result<(), String> {
        let [names, kind, words] = columns(line)[..] else { return Err("three columns are needed".into()) };
        let way = match kind {
            "hosts" => Way::Hosts(words.split_whitespace().collect()),
            "address" => Way::Address,
            "database" => Way::Database(words.parse().map_err(|_| "a port is needed".to_owned())?),
            "login" => Way::Login(words),
            "direct" => Way::Direct,
            "wide" => Way::Wide,
            "crates" => Way::Crates,
            _ => return Err("an unknown way".into()),
        };
        for name in names.split(',') {
            if self.ways.insert(name.trim(), way.clone()).is_some() {
                return Err(format!("the way of `{}` stands there twice", name.trim()));
            }
        }
        Ok(())
    }

    fn read_starts(&mut self, line: &'static str) -> Result<(), String> {
        let [names, what] = columns(line)[..] else { return Err("two columns are needed".into()) };
        let starts = match what.strip_prefix("hooks of git ") {
            Some(command) => Starts::Hooks(command),
            None if what == "nothing" => Starts::Nothing,
            None if what == "compose" => Starts::Compose,
            None => Starts::This(what),
        };
        for name in names.split(',') {
            if self.starts.insert(name.trim(), starts).is_some() {
                return Err(format!("what `{}` starts stands there twice", name.trim()));
            }
        }
        Ok(())
    }

    fn read_names(&mut self, line: &'static str) -> Result<(), String> {
        let [commands, files, words] = columns(line)[..] else {
            return Err("three columns are needed".into());
        };
        for name in commands.split(',') {
            self.named_for.entry(name.trim()).or_default().push(self.names.len());
        }
        self.names.push(Names {
            files: files.split_whitespace().collect(),
            words: words.split_whitespace().collect(),
        });
        Ok(())
    }

    fn read_command(
        &mut self,
        line: &'static str,
        groups: &HashMap<&'static str, HashMap<&'static str, Flag>>,
    ) -> Result<(), String> {
        let columns = columns(line);
        let (names, kinds) = match columns[..] {
            [names, kinds, ..] if columns.len() <= 4 => (names, kinds),
            _ => return Err("two to four columns are needed".into()),
        };
        let arguments = columns.get(2).copied().unwrap_or_default();
        let options = columns.get(3).copied().unwrap_or_default();
        let mut kinds = kinds.split_whitespace();
        let kind = match kinds.next() {
            Some("reads") => Kind::Reads,
            Some("mild") => Kind::Mild,
            Some("any") => Kind::Any,
            Some("writes") => Kind::Writes,
            Some("runs") => Kind::Runs,
            Some("network") => Kind::Network,
            Some("other") => Kind::Other,
            Some("sub") => Kind::Sub,
            _ => return Err("an unknown kind".into()),
        };
        let mut command = Command {
            kind,
            names: false,
            outside: false,
            net: kind == Kind::Network,
            arguments: read_arguments(arguments)?,
            options: read_options(options, groups)?,
        };
        for word in kinds {
            match word {
                "names" => command.names = true,
                "outside" => command.outside = true,
                "net" => command.net = true,
                _ => return Err(format!("an unknown word `{word}`")),
            }
        }
        for name in names.split(',') {
            if self.commands.insert(name.trim(), command.clone()).is_some() {
                return Err(format!("`{}` is listed twice", name.trim()));
            }
        }
        Ok(())
    }
}

/// `git`, `git stash` and `git stash list`.
fn beginnings(path: &[&str]) -> impl Iterator<Item = String> {
    (1..=path.len().min(4)).map(|length| path[..length].join(" "))
}

fn columns(line: &'static str) -> Vec<&'static str> {
    line.split('|').map(str::trim).collect()
}

fn read_arguments(text: &'static str) -> Result<Arguments, String> {
    if let Some(name) = text.strip_prefix('@') {
        return Ok(Arguments::Code(name));
    }
    let mut list = Vec::new();
    let mut only_with = Vec::new();
    for token in text.split_whitespace() {
        let mut with = token.split('+');
        let mut unless = with.next().unwrap_or_default().split('/');
        only_with.extend(with);
        let word = unless.next().unwrap_or_default();
        let (word, times) = match (word.strip_suffix('*'), word.strip_suffix('?')) {
            (Some(word), _) => (word, Times::Any),
            (_, Some(word)) => (word, Times::Maybe),
            _ => (word, Times::Once),
        };
        if word == "none" {
            continue;
        }
        list.push(Argument { what: read_what(word)?, times, unless: unless.collect() });
    }
    if list.iter().filter(|argument| argument.times == Times::Any).count() > 1 {
        return Err("only one argument can stand for many".into());
    }
    Ok(Arguments::List { list, only_with })
}

fn read_what(word: &str) -> Result<What, String> {
    Ok(match word {
        "text" => What::Text,
        "num" => What::Number,
        "read" => What::Read,
        "write" => What::Write,
        "rev" => What::Revision,
        "cwd" => What::Folder,
        "data" => What::Data,
        "form" => What::Form,
        "from" => What::From,
        "to" => What::To,
        "cmd" => What::Command,
        _ => return Err(format!("an unknown word `{word}`")),
    })
}

fn read_options(
    text: &'static str,
    groups: &HashMap<&'static str, HashMap<&'static str, Flag>>,
) -> Result<HashMap<&'static str, Flag>, String> {
    let mut options = HashMap::new();
    let plain = Flag { takes: Takes::Nothing, starts: false, writes: false };
    for token in text.split_whitespace() {
        if token.starts_with('%') {
            let group = groups.get(token).ok_or_else(|| format!("an unknown group {token}"))?;
            options.extend(group.iter().map(|(name, flag)| (*name, *flag)));
            continue;
        }
        if !token.starts_with(['-', '_']) {
            return Err(format!("`{token}` is no option"));
        }
        let end = token.find(['=', '[', '!']).unwrap_or(token.len());
        let (name, rest) = token.split_at(end);
        let flag = match rest {
            "" => plain,
            "!" => Flag { starts: true, ..plain },
            "!write" => Flag { writes: true, ..plain },
            "=" => Flag { takes: Takes::One(What::Text), ..plain },
            "=!" => Flag { takes: Takes::One(What::Text), starts: true, ..plain },
            "==" => Flag { takes: Takes::Two(What::Text), ..plain },
            "==read" => Flag { takes: Takes::Two(What::Read), ..plain },
            "[=]" => Flag { takes: Takes::Joined, ..plain },
            "[=]!" => Flag { takes: Takes::Joined, starts: true, ..plain },
            _ => match rest.strip_prefix('=') {
                Some(what) => Flag { takes: Takes::One(read_what(what)?), ..plain },
                None => return Err(format!("`{token}` can't be read")),
            },
        };
        let is_cluster = token.starts_with('-') && !token.starts_with("--") && name.chars().count() > 2;
        if !is_cluster {
            options.insert(name, flag);
        } else if rest.is_empty() {
            for letter in letters(name) {
                options.insert(letter, plain);
            }
        } else {
            return Err(format!("`{token}` holds several letters and a value"));
        }
    }
    Ok(options)
}

/// `-abc` as `a`, `b` and `c`. Single letters are kept without their dash.
fn letters(cluster: &'static str) -> impl Iterator<Item = &'static str> {
    cluster.char_indices().skip(1).map(|(at, c)| &cluster[at..at + c.len_utf8()])
}

impl Command {
    /// The entry for a long option, with its dashes.
    pub(crate) fn long(&self, name: &str) -> Option<Flag> {
        if name.starts_with("--") {
            return self.options.get(name).copied();
        }
        let name = name.strip_prefix('-')?;
        // `-name` stands as `_name` in the table.
        self.options.iter().find(|(known, _)| known.strip_prefix('_') == Some(name)).map(|(_, flag)| *flag)
    }

    /// The entry for a single letter.
    pub(crate) fn short(&self, letter: char) -> Option<Flag> {
        let mut bytes = [0; 5];
        bytes[0] = b'-';
        let length = letter.encode_utf8(&mut bytes[1..]).len();
        let with_dash = std::str::from_utf8(&bytes[..=length]).ok()?;
        self.options.get(with_dash).or_else(|| self.options.get(&with_dash[1..])).copied()
    }

    pub(crate) fn takes_numbers(&self) -> bool {
        self.short('#').is_some()
    }

    pub(crate) fn has_single_dash_names(&self) -> bool {
        self.options.keys().any(|name| name.starts_with('_'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_table_can_be_read() {
        assert_eq!(table().problems, Vec::<String>::new());
        assert!(table().commands.len() > 800, "{}", table().commands.len());
        for name in table().named_for.keys() {
            assert!(table().commands.contains_key(name), "`{name}` is no command of the table");
        }
    }

    #[test]
    fn options_are_found_in_each_spelling() {
        let sort = table().command("sort").unwrap();
        assert_eq!(sort.short('o').unwrap().takes, Takes::One(What::Write));
        assert_eq!(sort.long("--output").unwrap().takes, Takes::One(What::Write));
        assert!(sort.long("--compress-program").unwrap().starts);
        assert!(sort.short('n').is_some() && sort.short('Q').is_none() && sort.long("--outp").is_none());
        assert!(table().command("go list").unwrap().long("-json").is_some());
        assert!(table().command("head").unwrap().takes_numbers());
    }

    #[test]
    fn variables_that_change_what_runs() {
        for name in
            ["PATH", "LD_PRELOAD", "GIT_SSH_COMMAND", "NODE_OPTIONS", "PAGER", "RUSTC_WRAPPER", "HTTPS_PROXY"]
        {
            assert!(table().is_decisive(name), "{name}");
        }
        for name in ["NODE_ENV", "CI", "RUST_LOG", "FILE", "count", "LC_ALL", "MY_FLAG"] {
            assert!(!table().is_decisive(name), "{name}");
        }
    }
}
