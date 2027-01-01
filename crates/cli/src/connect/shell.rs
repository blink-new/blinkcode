//! The words of a command line, for sh, cmd and PowerShell. Nothing is run or filled in.

use std::{iter::Peekable, str::Chars};

/// One command with what was written into it with `<<`.
#[derive(Debug, Default, PartialEq)]
pub struct Command {
    pub words: Vec<String>,
    pub input: Option<String>,
}

/// Every command in a text. A `#` starts a comment, `$ ` and `> ` before a line are a prompt.
pub fn commands(text: &str) -> Vec<Command> {
    let text: Vec<&str> = text
        .lines()
        .map(|line| {
            let start = line.trim_start();
            ["$ ", "> ", "% ", "PS> "].iter().find_map(|prompt| start.strip_prefix(prompt)).unwrap_or(line)
        })
        .collect();
    let text = text.join("\n");
    let mut reader =
        Reader { chars: text.chars().peekable(), done: Vec::new(), now: Command::default(), ends: None };
    reader.read();
    reader.done
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    done: Vec<Command>,
    now: Command,
    /// The word that ends the text of `<<`, which starts on the next line.
    ends: Option<String>,
}

impl Reader<'_> {
    fn read(&mut self) {
        while let Some(&c) = self.chars.peek() {
            match c {
                '\n' => {
                    self.chars.next();
                    if let Some(end) = self.ends.take() {
                        self.now.input = Some(self.until(&end));
                    }
                    self.finish();
                }
                ';' | '|' | '&' => {
                    self.chars.next();
                    self.finish();
                }
                '#' => while self.chars.next_if(|c| *c != '\n').is_some() {},
                '<' => self.input(),
                c if c.is_whitespace() => drop(self.chars.next()),
                _ => {
                    if let Some(word) = self.word() {
                        self.now.words.push(word);
                    }
                }
            }
        }
        self.finish();
    }

    fn finish(&mut self) {
        if !self.now.words.is_empty() {
            self.done.push(std::mem::take(&mut self.now));
        }
    }

    fn input(&mut self) {
        let mut signs = 0;
        while self.chars.next_if_eq(&'<').is_some() {
            signs += 1;
        }
        self.chars.next_if_eq(&'-');
        while self.chars.next_if(|c| *c == ' ').is_some() {}
        let word = self.word();
        match signs {
            2 => self.ends = word,
            3 => self.now.input = word,
            _ => {}
        }
    }

    fn until(&mut self, end: &str) -> String {
        let mut text = String::new();
        loop {
            let mut line = String::new();
            while let Some(c) = self.chars.next_if(|c| *c != '\n') {
                line.push(c);
            }
            let more = self.chars.next().is_some();
            if line.trim() == end {
                return text;
            }
            text.push_str(&line);
            text.push('\n');
            if !more {
                return text;
            }
        }
    }

    /// `None` for the end of a line that goes on.
    fn word(&mut self) -> Option<String> {
        let (mut word, mut any) = (String::new(), false);
        while let Some(&c) = self.chars.peek() {
            match c {
                '\\' | '^' | '`' => {
                    self.chars.next();
                    if self.goes_on() {
                        if any {
                            return Some(word);
                        }
                        continue;
                    }
                    any = true;
                    match (c, self.chars.peek().copied()) {
                        // A command inside back quotes is left as what it is.
                        ('`', _) => word.push_str(&format!("$({})", self.quoted('`'))),
                        (_, Some(next)) => {
                            self.chars.next();
                            word.push(next);
                        }
                        _ => {}
                    }
                }
                '\'' => {
                    self.chars.next();
                    any = true;
                    word.push_str(&self.quoted('\''));
                }
                '"' => {
                    self.chars.next();
                    any = true;
                    word.push_str(&self.in_double_quotes());
                }
                '$' => {
                    self.chars.next();
                    any = true;
                    if self.chars.next_if_eq(&'\'').is_some() {
                        word.push_str(&self.with_escapes());
                    } else {
                        word.push('$');
                        word.push_str(&self.in_brackets());
                    }
                }
                c if c.is_whitespace() || [';', '|', '&', '<'].contains(&c) => break,
                // An address may have a query without quotes around it.
                _ => {
                    any = true;
                    word.push(c);
                    self.chars.next();
                }
            }
        }
        any.then_some(word)
    }

    /// Whether the sign just read ended the line. Copying often leaves a space after it.
    fn goes_on(&mut self) -> bool {
        let mut ahead = self.chars.clone();
        let next = ahead.find(|c| *c != ' ' && *c != '\t' && *c != '\r');
        if next == Some('\n') || (next.is_none() && self.chars.peek().is_none()) {
            self.chars = ahead;
            return true;
        }
        false
    }

    fn quoted(&mut self, end: char) -> String {
        self.chars.by_ref().take_while(|c| *c != end).collect()
    }

    fn in_double_quotes(&mut self) -> String {
        let mut text = String::new();
        while let Some(c) = self.chars.next() {
            match c {
                '"' => break,
                '\\' => match self.chars.next() {
                    Some('\n') | None => {}
                    Some(c @ ('"' | '\\' | '$' | '`')) => text.push(c),
                    Some(c) => text.extend(['\\', c]),
                },
                '$' => {
                    text.push('$');
                    text.push_str(&self.in_brackets());
                }
                c => text.push(c),
            }
        }
        text
    }

    /// All of `(…)` after a `$`, with the brackets and quotes inside it.
    fn in_brackets(&mut self) -> String {
        let mut text = String::new();
        if self.chars.peek() != Some(&'(') {
            return text;
        }
        let mut open = 0;
        for c in self.chars.by_ref() {
            text.push(c);
            match c {
                '(' => open += 1,
                ')' => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
        }
        text
    }

    /// `$'…'`, where `\n` and `'` are written with a backslash.
    fn with_escapes(&mut self) -> String {
        let mut text = String::new();
        while let Some(c) = self.chars.next() {
            match c {
                '\'' => break,
                '\\' => match self.chars.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    // JSON has the same form for these, and the body is JSON.
                    Some('u') => text.push_str("\\u"),
                    Some(c) => text.push(c),
                    None => {}
                },
                c => text.push(c),
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Vec<String>> {
        commands(text).into_iter().map(|command| command.words).collect()
    }

    #[test]
    fn words_are_those_of_a_shell() {
        for (text, expected) in [
            (r#"curl a  'b c' "d \"e\"" f\ g"#, vec![vec!["curl", "a", "b c", "d \"e\"", "f g"]]),
            ("curl a \\\n  -d 'x\ny' | jq .", vec![vec!["curl", "a", "-d", "x\ny"], vec!["jq", "."]]),
            ("curl a \\  \n -X POST", vec![vec!["curl", "a", "-X", "POST"]]),
            ("curl a ^\n -X POST", vec![vec!["curl", "a", "-X", "POST"]]),
            ("curl a `\n -X POST", vec![vec!["curl", "a", "-X", "POST"]]),
            ("$ curl a # why\n$ ls", vec![vec!["curl", "a"], vec!["ls"]]),
            ("curl a \\", vec![vec!["curl", "a"]]),
            (r#"curl -H "K: $(print "a b") c""#, vec![vec!["curl", "-H", r#"K: $(print "a b") c"#]]),
            (r"curl -d $'it\'s'", vec![vec!["curl", "-d", "it's"]]),
            (r#"curl -d '{"a":"'"$X"'"}'"#, vec![vec!["curl", "-d", r#"{"a":"$X"}"#]]),
            ("curl 'never closed", vec![vec!["curl", "never closed"]]),
        ] {
            assert_eq!(words(text), expected, "{text}");
        }
    }

    #[test]
    fn a_body_can_stand_below_the_command() {
        let all = commands("curl a -d @- <<'EOF'\n{\"model\": \"m\"}\nEOF\nls");
        assert_eq!(all[0].words, ["curl", "a", "-d", "@-"]);
        assert_eq!(all[0].input.as_deref(), Some("{\"model\": \"m\"}\n"));
        assert_eq!(all[1].words, ["ls"]);
    }
}
