//! Turns a skill or command into what the model gets: arguments filled in, and shell lines
//! taken apart so that the engine can ask for each and run it.
//!
//! **Arguments:** `$ARGUMENTS` is the text as typed. `$1` is the first argument, `$2` the next;
//! in a text that uses `$0`, that one is the first. `$ARGUMENTS[0]` always counts from zero, and
//! `$name` works for names the front matter lists. `\$1` stays `$1`. So do sums of money, and
//! `$1` in an awk program. Without any placeholder the arguments go at the end.
//!
//! **An argument never becomes a command.** A shell line gets it through an environment
//! variable, and a shell doesn't read the content of a variable as code.

use std::path::Path;

use crate::{
    Config, Level, Plugin, Skill,
    files::{self, Unread},
    front, guide, text,
};

const LARGEST: u64 = 256 * 1024;

/// What a skill's text may refer to.
#[derive(Debug, Clone, Copy, Default)]
pub struct FillContext<'a> {
    /// What the person or the model wrote behind the name.
    pub args: &'a str,
    pub session_id: &'a str,
    pub effort: &'a str,
}

/// A skill ready to run. Join the parts, with the output of a shell line in its place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filled {
    pub parts: Vec<FilledPart>,
    /// Files the text names with `@`, to attach like those in a prompt.
    pub files: Vec<String>,
    /// Its rules for tools, with the folders they name filled in.
    pub allow: Vec<String>,
    /// The same of what a yes of the person named.
    pub approved: Option<Vec<String>>,
    pub deny: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilledPart {
    Text(String),
    /// Ask and run it like any other command, and only once the person pressed Enter.
    Shell {
        command: String,
        /// The arguments. Pass them in the environment of the command.
        env: Vec<(String, String)>,
        /// `powershell`, or the usual shell.
        shell: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FillError {
    #[error("The skill {0} was removed.")]
    Gone(String),
    #[error("The skill {name} can't be used: {why}")]
    Broken { name: String, why: String },
}

impl Config {
    /// Reads a skill's text as it is now and fills it in. Runs nothing.
    pub fn fill(
        &self,
        skill: &Skill,
        plugin: Option<&Plugin>,
        context: FillContext<'_>,
    ) -> Result<Filled, FillError> {
        let name = &skill.entry.name;
        if skill.entry.origin.level == Level::BuiltIn {
            let text = guide::text(self, context.args);
            return Ok(Filled { parts: vec![FilledPart::Text(text)], ..Filled::default() });
        }
        let broken = |why: String| FillError::Broken { name: name.clone(), why };
        let content = files::read(&skill.entry.origin.file, LARGEST).map_err(|error| match error {
            Unread::Missing => FillError::Gone(name.clone()),
            Unread::Unusable(why) => broken(why),
        })?;
        if content.is_cut() {
            return Err(broken(format!(
                "it is larger than {} KB. Put parts of it in files beside it",
                LARGEST / 1024
            )));
        }
        let (whole, _) = text::decode(&content.bytes).map_err(broken)?;
        let read = front::read(&whole);
        if let Some(fault) = read.fault {
            return Err(broken(format!("line {}: {}", fault.line, fault.message)));
        }
        let body = text::show_hidden(read.body.trim()).0;
        let path = |path: &Path| path.display().to_string();
        let mut variables = vec![
            ("SKILL_DIR", path(&skill.folder)),
            ("PROJECT_DIR", path(&self.project().root)),
            ("SESSION_ID", context.session_id.to_owned()),
            ("EFFORT", context.effort.to_owned()),
        ];
        if let Some(plugin) = plugin {
            variables.push(("PLUGIN_ROOT", path(&plugin.folder)));
            variables.push(("PLUGIN_DATA", path(&plugin.data)));
        }
        let rules = |rules: &[String]| rules.iter().map(|rule| with_folders(rule, &variables)).collect();
        let (allow, deny) = (rules(&skill.allowed_tools), rules(&skill.disallowed_tools));
        let approved = skill.approved.as_deref().map(rules);
        Ok(Filled { allow, approved, deny, ..fill(&body, skill, context.args, &variables) })
    }
}

/// A rule can name the skill's own script. Arguments never get into a rule.
fn with_folders(rule: &str, variables: &[(&'static str, String)]) -> String {
    variables.iter().fold(rule.to_owned(), |rule, (name, value)| {
        ["CLAUDE", "BLINKCODE"]
            .iter()
            .fold(rule, |rule, prefix| rule.replace(&format!("${{{prefix}_{name}}}"), value))
    })
}

struct Filler<'a> {
    raw: &'a str,
    args: Vec<String>,
    names: &'a [String],
    variables: &'a [(&'static str, String)],
    /// What `$1` or `$0` counts from.
    base: usize,
    /// The largest `$N` that is a placeholder and not money.
    last: Option<usize>,
    used: bool,
}

/// One `$…` in the text.
struct Mark {
    length: usize,
    value: String,
    /// `$ARGUMENTS` splits into words in a shell line, like the text it stands for.
    all: bool,
    number: bool,
}

fn fill(body: &str, skill: &Skill, raw: &str, variables: &[(&'static str, String)]) -> Filled {
    let numbers = numbers_in(body);
    let base = usize::from(!numbers.contains(&0));
    // `$1 $2 … $5`: only numbers that count up from the first are placeholders.
    let last = (base..10).take_while(|number| numbers.contains(number)).last();
    let mut filler = Filler {
        raw,
        args: split_args(raw),
        names: &skill.argument_names,
        variables,
        base,
        last,
        used: false,
    };
    let mut parts = Vec::new();
    let mut from = 0;
    for (range, command) in shell_lines(body) {
        parts.push(FilledPart::Text(filler.text(&body[from..range.start])));
        let (command, env) = filler.command(command, skill.shell.as_deref() == Some("powershell"));
        parts.push(FilledPart::Shell { command, env, shell: skill.shell.clone() });
        from = range.end;
    }
    let mut end = filler.text(&body[from..]);
    if !filler.used && !raw.trim().is_empty() {
        end.push_str(&format!("\n\nArguments: {}", raw.trim()));
    }
    parts.push(FilledPart::Text(end));
    parts.retain(|part| !matches!(part, FilledPart::Text(text) if text.is_empty()));
    Filled { parts, files: files_in(body), ..Filled::default() }
}

impl Filler<'_> {
    /// Reads the placeholder at the start of `rest`, which begins with `$`.
    fn mark(&self, rest: &str) -> Option<Mark> {
        let after = &rest[1..];
        let word = |text: &str| {
            text.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_').unwrap_or(text.len())
        };
        if let Some(inner) = after.strip_prefix('{') {
            let end = inner.find('}')?;
            let name =
                inner[..end].strip_prefix("CLAUDE_").or_else(|| inner[..end].strip_prefix("BLINKCODE_"))?;
            let (_, value) = self.variables.iter().find(|(known, _)| *known == name)?;
            return Some(Mark { length: end + 3, value: value.clone(), all: false, number: false });
        }
        let end = word(after);
        let name = &after[..end];
        if name == "ARGUMENTS" {
            let index = after[end..].strip_prefix('[').and_then(|inner| {
                let close = inner.find(']')?;
                Some((inner[..close].parse::<usize>().ok()?, close + 2))
            });
            return Some(match index {
                Some((index, more)) => Mark {
                    length: 1 + end + more,
                    value: self.args.get(index).cloned().unwrap_or_default(),
                    all: false,
                    number: false,
                },
                None => Mark { length: 1 + end, value: self.raw.to_owned(), all: true, number: false },
            });
        }
        if let Some(number) = number_at(rest) {
            if self.last.is_none_or(|last| number > last) || number < self.base {
                return None;
            }
            let value = self.args.get(number - self.base).cloned().unwrap_or_default();
            return Some(Mark { length: 2, value, all: false, number: true });
        }
        let index = self.names.iter().position(|known| known == name)?;
        Some(Mark {
            length: 1 + end,
            value: self.args.get(index).cloned().unwrap_or_default(),
            all: false,
            number: false,
        })
    }

    /// Fills in text, in one pass: an argument that holds `$2` stays as it was typed.
    fn text(&mut self, text: &str) -> String {
        let code = text::code_ranges(text);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while let Some(next) = text[at..].find('$').map(|next| at + next) {
            let mark = self.mark(&text[next..]);
            let escaped = mark.is_some() && text[at..next].ends_with('\\');
            let start = code.iter().find(|range| range.contains(&next)).map(|range| range.start);
            let program = start.is_some_and(|start| in_program(&text[start..next]));
            match mark {
                Some(mark) if escaped => {
                    out.push_str(&text[at..next - 1]);
                    out.push_str(&text[next..next + mark.length]);
                    at = next + mark.length;
                }
                Some(mark) if !(mark.number && program) => {
                    out.push_str(&text[at..next]);
                    out.push_str(&mark.value);
                    self.used = true;
                    at = next + mark.length;
                }
                _ => {
                    out.push_str(&text[at..=next]);
                    at = next + 1;
                }
            }
        }
        out + &text[at..]
    }

    /// Fills in a shell line: each argument becomes a variable of its own.
    fn command(&mut self, line: &str, powershell: bool) -> (String, Vec<(String, String)>) {
        let mut out = String::new();
        let mut env: Vec<(String, String)> = Vec::new();
        let mut at = 0;
        while let Some(next) = line[at..].find('$').map(|next| at + next) {
            let mark = self.mark(&line[next..]).filter(|mark| !(mark.number && in_program(&line[..next])));
            let Some(mark) = mark else {
                out.push_str(&line[at..=next]);
                at = next + 1;
                continue;
            };
            if line[at..next].ends_with('\\') {
                out.push_str(&line[at..next + mark.length]);
                at = next + mark.length;
                continue;
            }
            out.push_str(&line[at..next]);
            self.used = true;
            let name = match env.iter().find(|(_, value)| *value == mark.value) {
                Some((name, _)) => name.clone(),
                None => {
                    let name = format!("BLINKCODE_ARG_{}", env.len() + 1);
                    env.push((name.clone(), mark.value));
                    name
                }
            };
            // Even if this takes the wrong quotes for the right ones, a variable is never run.
            out.push_str(&match (powershell, quotes_at(&line[..next])) {
                (true, None) => format!("$env:{name}"),
                (true, Some('"')) => format!("$($env:{name})"),
                (_, Some('\'')) if powershell => format!("' + $env:{name} + '"),
                (_, Some('\'')) => format!("'\"${{{name}}}\"'"),
                (_, None) if !mark.all => format!("\"${{{name}}}\""),
                _ => format!("${{{name}}}"),
            });
            at = next + mark.length;
        }
        out.push_str(&line[at..]);
        (out, env)
    }
}

/// `$3`, but not `$10`, `$1.50` or `$3,000`.
fn number_at(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let digit = *bytes.get(1).filter(|byte| byte.is_ascii_digit())?;
    let next = bytes.get(2).copied().unwrap_or(b' ');
    let money = matches!(next, b'.' | b',') && bytes.get(3).is_some_and(u8::is_ascii_digit);
    (!next.is_ascii_alphanumeric() && next != b'_' && !money).then(|| usize::from(digit - b'0'))
}

fn numbers_in(body: &str) -> Vec<usize> {
    let code = text::code_ranges(body);
    body.match_indices('$')
        .filter(|(at, _)| !body[..*at].ends_with('\\'))
        .filter(|(at, _)| !code.iter().any(|range| range.contains(at) && in_program(&body[range.start..*at])))
        .filter_map(|(at, _)| number_at(&body[at..]))
        .collect()
}

/// The quote that is open at the end of a shell line.
fn quotes_at(line: &str) -> Option<char> {
    let mut open = None;
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        match (open, letter) {
            (Some('\''), '\'') | (Some('"'), '"') => open = None,
            (None, '\'' | '"') => open = Some(letter),
            (None | Some('"'), '\\') => {
                letters.next();
            }
            _ => {}
        }
    }
    open
}

/// Inside `'{ … '`, as in `awk '{print $1}'`: there `$1` belongs to that program.
fn in_program(line: &str) -> bool {
    let line = line.rsplit('\n').next().unwrap_or(line);
    let Some(start) = (quotes_at(line) == Some('\'')).then(|| line.rfind('\'')).flatten() else {
        return false;
    };
    let inner = &line[start..];
    inner.matches('{').count() > inner.matches('}').count()
}

/// Every `` !`command` `` and every block that starts with ```` ```! ````.
fn shell_lines(body: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut found = Vec::new();
    for range in text::code_ranges(body) {
        let code = &body[range.clone()];
        if code.trim_start().starts_with("```") {
            let Some((first, rest)) = code.split_once('\n') else { continue };
            if first.trim() == "```!" {
                let inner = rest.trim_end();
                let inner = inner.strip_suffix("```").unwrap_or(inner).trim();
                found.push((range, inner));
            }
        } else if let Some(before) = body[..range.start].strip_suffix('!') {
            let fresh = before.chars().next_back().is_none_or(char::is_whitespace);
            let inner = code.trim_matches('`').trim();
            if fresh && !inner.is_empty() {
                found.push((range.start - 1..range.end, inner));
            }
        }
    }
    found
}

/// Files named with `@` outside code, for the caller to look up and attach.
fn files_in(body: &str) -> Vec<String> {
    crate::instructions::names_in(body).into_iter().filter(|name| !name.contains('$')).collect()
}

/// Splits what was typed into arguments. Quotes hold words together only where a word begins,
/// so `don't break this` is three words and loses nothing.
pub fn split_args(typed: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut letters = typed.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        if letter.is_whitespace() {
            continue;
        }
        if matches!(letter, '"' | '\'')
            && let Some(end) = closing(&typed[at + 1..], letter)
        {
            let inner = &typed[at + 1..at + 1 + end];
            args.push(if letter == '"' { inner.replace("\\\"", "\"") } else { inner.to_owned() });
            while letters.next_if(|(next, _)| *next <= at + 1 + end).is_some() {}
            continue;
        }
        // `@"docs/My Plan.md"` names one file.
        if letter == '@'
            && let Some(rest) = typed[at + 1..].strip_prefix('"')
            && let Some(end) = closing(rest, '"')
        {
            args.push(format!("@{}", &rest[..end]));
            while letters.next_if(|(next, _)| *next <= at + 2 + end).is_some() {}
            continue;
        }
        let mut word = String::new();
        let mut next = Some(letter);
        while let Some(letter) = next {
            if letter == '\\' && letters.peek().is_some_and(|(_, after)| after.is_whitespace()) {
                word.extend(letters.next().map(|(_, space)| space));
            } else {
                word.push(letter);
            }
            next = letters.next_if(|(_, after)| !after.is_whitespace()).map(|(_, after)| after);
        }
        args.push(word);
    }
    args
}

/// Where a quote ends: at the same sign before a space or the end.
fn closing(rest: &str, quote: char) -> Option<usize> {
    rest.match_indices(quote).map(|(at, _)| at).find(|at| {
        !rest[..*at].ends_with('\\') && rest[at + 1..].chars().next().is_none_or(char::is_whitespace)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(body: &str, args: &str) -> Vec<FilledPart> {
        let skill = Skill { argument_names: vec!["topic".into()], ..Skill::default() };
        fill(body, &skill, args, &[("SKILL_DIR", "/s".into())]).parts
    }

    fn text(body: &str, args: &str) -> String {
        match &filled(body, args)[..] {
            [FilledPart::Text(text)] => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// AGENT-377, AGENT-378.
    #[test]
    fn arguments_are_split_as_people_mean_them() {
        assert_eq!(split_args("\"a b\" 'c\"d' e\\ f\nnext"), ["a b", "c\"d", "e f", "next"]);
        assert_eq!(split_args("don't break \"this"), ["don't", "break", "\"this"]);
        assert_eq!(split_args("  "), [""; 0]);
        assert_eq!(split_args("'' é \"한 글\""), ["", "é", "한 글"]);
    }

    /// AGENT-386.
    #[test]
    fn a_quoted_file_is_one_argument() {
        assert_eq!(split_args("@\"docs/My Plan.md\" quickly"), ["@docs/My Plan.md", "quickly"]);
        assert_eq!(split_args("@\"open quickly"), ["@\"open", "quickly"]);
        assert_eq!(split_args("@a.md @"), ["@a.md", "@"]);
    }

    /// CC-661, AGENT-377, AGENT-383.
    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(
            text("$1|$2|$ARGUMENTS|$ARGUMENTS[1]|$topic|${CLAUDE_SKILL_DIR}", "\"a b\" c"),
            "a b|c|\"a b\" c|c|a b|/s"
        );
        assert_eq!(text("$0|$1", "a b"), "a|b");
        assert_eq!(text("say $1", "'$2 $ARGUMENTS' x"), "say $2 $ARGUMENTS");
        assert_eq!(text("$1 and $2", "a"), "a and ");
        assert_eq!(text("do it", "now please"), "do it\n\nArguments: now please");
        assert_eq!(text("do it", ""), "do it");
        assert_eq!(text("${HOME} $UNKNOWN $", "x"), "${HOME} $UNKNOWN $\n\nArguments: x");
    }

    /// AGENT-379: money, awk and escaped signs stay.
    #[test]
    fn other_dollars_stay() {
        let body = "costs $10, $5, $1.50 and $3,000 for $1; `awk '{print $1}'`, `git show $1`, $$ and \\$1";
        assert_eq!(
            text(body, "x"),
            "costs $10, $5, $1.50 and $3,000 for x; `awk '{print $1}'`, `git show x`, $$ and $1"
        );
    }

    #[test]
    fn shell_lines_are_found_and_nothing_else_is() {
        let parts = filled("a !`git status` b\n```!\nls\npwd\n```\n`!no` x!`no` ```\n!`no\n", "");
        let commands: Vec<_> = parts
            .iter()
            .filter_map(|part| match part {
                FilledPart::Shell { command, .. } => Some(command.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(commands, ["git status", "ls\npwd"]);
        assert_eq!(filled("```sh\n!`rm -rf x`\n```", "").len(), 1);
    }

    /// AGENT-380: whatever an argument holds, and whatever quotes stand around its place, a
    /// real shell takes it as text.
    #[cfg(unix)]
    #[test]
    fn an_argument_is_never_run() {
        let folder = tempfile::tempdir().unwrap();
        let evils = [
            "x; touch pwned",
            "$(touch pwned)",
            "`touch pwned`",
            "'; touch pwned; '",
            "\"; touch pwned; \"",
            "a\ntouch pwned",
            "\\",
            "| touch pwned",
        ];
        let lines = [
            "printf '%s' $1",
            "printf '%s' \"$1\"",
            "printf '%s' '$1'",
            "printf '%s' \"$(printf '%s' $1)\"",
            "printf '%s' $ARGUMENTS",
            "printf '%s' '$ARGUMENTS'",
            "printf '%s' \"it's $1\"",
            "printf '%s' \\\"$1",
            "cat <<E\n$1\nE",
        ];
        for evil in evils {
            for line in lines {
                let typed = format!("\"{}\"", evil.replace('"', "\\\""));
                for args in [evil.to_owned(), typed] {
                    let parts = filled(&format!("!`{line}`"), &args);
                    let [FilledPart::Shell { command, env, .. }] = &parts[..] else { continue };
                    std::process::Command::new("sh")
                        .arg("-c")
                        .arg(command)
                        .envs(env.clone())
                        .current_dir(folder.path())
                        .output()
                        .unwrap();
                    assert!(!folder.path().join("pwned").exists(), "{line} with {args}: {command}");
                }
            }
        }
        let run = |line: &str, args: &str| {
            let parts = filled(&format!("!`{line}`"), args);
            let [FilledPart::Shell { command, env, .. }, ..] = &parts[..] else { panic!("{parts:?}") };
            let out =
                std::process::Command::new("sh").arg("-c").arg(command).envs(env.clone()).output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(run("printf '%s|' '$1' \"$2\" $1", "\"a b\" c"), "a b|c|a b|");
        assert_eq!(run("printf '%s|' $ARGUMENTS", "-a -b"), "-a|-b|");
        assert_eq!(run("echo 'x y' | awk '{print $1}'", "z"), "x\n");
    }

    #[test]
    fn any_text_is_survived() {
        let body = "é$1 !`é $ARGUMENTS '` ${CLAUDE_é} $ARGUMENTS[é] \\$é `$1` ```!\n$é";
        for cut in (0..=body.len()).filter(|at| body.is_char_boundary(*at)) {
            filled(&body[..cut], "é 'é");
            filled(&body[cut..], "\"é");
        }
    }
}
