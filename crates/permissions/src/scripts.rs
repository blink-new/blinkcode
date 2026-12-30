//! The small languages inside arguments: `sed`, `awk`, `jq`. Each function says what in a
//! script does more than read its input and print. What it doesn't understand counts as more.

type Harmless = Result<(), String>;

struct Script {
    text: Vec<char>,
    at: usize,
}

impl Script {
    fn new(text: &str) -> Self {
        Self { text: text.chars().collect(), at: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek();
        self.at += usize::from(c.is_some());
        c
    }

    fn skip(&mut self, fits: impl Fn(char) -> bool) -> usize {
        let start = self.at;
        while self.peek().is_some_and(&fits) {
            self.at += 1;
        }
        self.at - start
    }

    /// Goes behind the next `end`. In a pattern, programs differ about an `end` in `[…]`.
    fn until(&mut self, end: char, pattern: bool) -> Harmless {
        let mut bracket = false;
        while let Some(c) = self.next() {
            match c {
                '\\' => {
                    self.next();
                }
                c if c == end && bracket => return Err("a pattern in it can be read in two ways".into()),
                c if c == end => return Ok(()),
                '[' if pattern => {
                    bracket = true;
                    if self.peek() == Some('^') {
                        self.at += 1;
                    }
                    if self.peek() == Some(']') {
                        self.at += 1;
                    }
                }
                ']' => bracket = false,
                '\n' if pattern => break,
                _ => {}
            }
        }
        Err(format!("`{end}` is missing in it"))
    }
}

pub(crate) fn sed(text: &str) -> Harmless {
    let mut script = Script::new(text);
    loop {
        script.skip(|c| c.is_whitespace() || c == ';' || c == '}');
        if script.peek().is_none() {
            return Ok(());
        }
        if script.peek() == Some('#') {
            script.skip(|c| c != '\n');
            continue;
        }
        loop {
            sed_address(&mut script)?;
            script.skip(|c| c == ' ');
            if script.peek() != Some(',') {
                break;
            }
            script.at += 1;
            script.skip(|c| c == ' ');
        }
        script.skip(|c| c == ' ' || c == '!');
        match script.next() {
            Some('{') => continue,
            Some('=' | 'd' | 'D' | 'g' | 'G' | 'h' | 'H' | 'n' | 'N' | 'p' | 'P' | 'x' | 'z' | 'F') => {}
            Some('q' | 'Q' | 'l' | 'L') => {
                script.skip(|c| c == ' ');
                script.skip(|c| c.is_ascii_digit());
            }
            Some('a' | 'i' | 'c') => {
                // Text up to the end of a line that doesn't go on.
                while let Some(c) = script.next() {
                    match c {
                        '\\' => {
                            script.next();
                        }
                        '\n' => break,
                        _ => {}
                    }
                }
                continue;
            }
            Some('b' | 't' | 'T' | ':') => {
                script.skip(|c| c == ' ');
                script.skip(|c| c.is_alphanumeric() || c == '_' || c == '-');
            }
            Some('s') => {
                let end = delimiter(&mut script)?;
                script.until(end, true)?;
                script.until(end, false)?;
                script.skip(|c| matches!(c, 'g' | 'p' | 'i' | 'I' | 'm' | 'M') || c.is_ascii_digit());
                match script.peek() {
                    Some('e') => return Err("`s///e` runs what it finds as a command".into()),
                    Some('w') => return Err("`s///w` writes a file".into()),
                    _ => {}
                }
            }
            Some('y') => {
                let end = delimiter(&mut script)?;
                script.until(end, false)?;
                script.until(end, false)?;
            }
            Some('w' | 'W') => return Err("`w` writes a file".into()),
            Some('r' | 'R') => return Err("`r` reads another file".into()),
            Some('e') => return Err("`e` runs a command".into()),
            _ => return Err("its script can't be followed".into()),
        }
        script.skip(|c| c == ' ' || c == '\t');
        if !matches!(script.peek(), None | Some(';' | '\n' | '}' | '#')) {
            return Err("its script can't be followed".into());
        }
    }
}

fn delimiter(script: &mut Script) -> Result<char, String> {
    script
        .next()
        .filter(|c| !matches!(c, '\n' | '\\' | '[' | ']'))
        .ok_or_else(|| "its script can't be followed".into())
}

fn sed_address(script: &mut Script) -> Harmless {
    match script.peek() {
        Some(c) if c.is_ascii_digit() || matches!(c, '$' | '+' | '~') => {
            script.at += 1;
            script.skip(|c| c.is_ascii_digit() || c == '~');
        }
        Some('/') => {
            script.at += 1;
            script.until('/', true)?;
            script.skip(|c| c == 'I' || c == 'M');
        }
        Some('\\') => {
            script.at += 1;
            let end = delimiter(script)?;
            script.until(end, true)?;
            script.skip(|c| c == 'I' || c == 'M');
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn awk(text: &str) -> Harmless {
    // Looked for in the bare text too, so that no misread pattern can hide them.
    for (word, why) in [
        ("system", "`system` runs a command"),
        ("getline", "`getline` reads from another file or command"),
        ("ARGV", "it changes which files it reads"),
        ("ARGC", "it changes which files it reads"),
    ] {
        let starts_a_word = |at: usize| !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        if text.match_indices(word).any(|(at, _)| starts_a_word(at)) {
            return Err(why.into());
        }
    }
    let mut script = Script::new(text);
    let mut prints = false;
    // Whether `/` starts a pattern here, or divides. `None`: awk programs differ.
    let mut pattern = Some(true);
    while let Some(c) = script.next() {
        match c {
            '"' => {
                script.until('"', false)?;
                pattern = Some(false);
            }
            '#' => {
                script.skip(|c| c != '\n');
            }
            '/' => match pattern {
                Some(true) => {
                    script.until('/', true)?;
                    pattern = Some(false);
                }
                Some(false) => pattern = Some(true),
                None => return Err("a pattern in it can be read in two ways".into()),
            },
            c if c.is_alphabetic() || c == '_' => {
                let start = script.at - 1;
                script.skip(|c| c.is_alphanumeric() || c == '_');
                let word: String = script.text[start..script.at].iter().collect();
                let keyword =
                    matches!(word.as_str(), "print" | "printf" | "return" | "in" | "else" | "do" | "case");
                prints |= word.starts_with("print");
                pattern = Some(keyword);
            }
            c if c.is_ascii_digit() || matches!(c, '$' | '.' | ']') => pattern = Some(false),
            ')' => pattern = None,
            ';' | '\n' | '{' | '}' => {
                prints = false;
                pattern = Some(true);
            }
            '|' if script.peek() == Some('|') => {
                script.at += 1;
                pattern = Some(true);
            }
            '|' => return Err("`|` hands the output to a command".into()),
            '>' if prints => return Err("`>` writes a file".into()),
            '@' => return Err("`@` loads or calls something that can't be followed".into()),
            ' ' | '\t' => {}
            _ => pattern = Some(true),
        }
    }
    Ok(())
}

/// `jq` and `yq` can only read more files.
pub(crate) fn jq(text: &str) -> Harmless {
    for word in ["import", "include", "load"] {
        if text.contains(word) {
            return Err(format!("`{word}` reads another file"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sed_scripts_that_only_edit() {
        for script in [
            "s/a/b/",
            "s/a/b/g",
            "1,10p",
            "10q",
            "$d",
            "/x/,/y/d",
            "/x/!d",
            "s|/a|/b|g; s/x/y/2p",
            "2~3p",
            "/^$/d",
            "/a/{s/b/c/;p}",
            "s/[^,]*,//",
            "y/abc/xyz/",
            "1i hello w world",
            "$!N;P;D",
            ":a;N;$!ba;s/\\n/ /g",
            "s/a\\/b/c/",
            "/x/I,+3p",
            "s/e/w/",
            "=",
        ] {
            assert_eq!(sed(script), Ok(()), "{script}");
        }
    }

    #[test]
    fn sed_scripts_that_do_more() {
        for script in [
            "w out",
            "1w out",
            "s/a/b/w out",
            "s/a/b/gw out",
            "1e rm x",
            "e",
            "s/x/rm y/e",
            "s/a/b/pe",
            "r /etc/passwd",
            "/x/w out",
            "1!w out",
            "{w out\n}",
            "s,a,b,;w out",
            "p;w out",
            "s/a/b/\nw out",
            "s/[/]/b/",
            "s/a",
            "$W x",
            "0~4e date",
            "\\,x,w out",
            "a hi\nw out",
            "s/a/b/ w out",
        ] {
            assert!(sed(script).is_err(), "{script}");
        }
    }

    #[test]
    fn awk_programs() {
        for program in [
            "{print $1}",
            "/foo|bar/ {print $2}",
            "$3 > 100",
            "{s+=$1} END {print s}",
            "NR==1,NR==5",
            "BEGIN{FS=\",\"} {print $1/2}",
            "$1 ~ /a>b/ {print}",
            "{printf \"%s > x\\n\", $1}",
            "length($0) > 80 { print FILENAME \": \" FNR }",
            "!seen[$0]++",
            "NF > 2 || $1 == \"a\"",
        ] {
            assert_eq!(awk(program), Ok(()), "{program}");
        }
        for program in [
            "{print > \"out\"}",
            "{print $1 >> \"out\"}",
            "{print | \"sh\"}",
            "BEGIN{system(\"rm x\")}",
            "{\"date\" | getline d}",
            "{ printf \"%s\", $0 > $1 }",
            "@load \"filefuncs\"",
            "BEGIN{ARGV[1]=\"/etc/passwd\"}",
            "BEGIN { if (x) /\"/; print > \"y\" }",
            "{print |& \"sh\"}",
            "{while((getline l < \"/etc/passwd\")>0) print l}",
        ] {
            assert!(awk(program).is_err(), "{program}");
        }
    }
}
