//! JSON with comments, read so that every value knows its line, and changed so that
//! everything a person wrote around a value stays as it was.
//!
//! A broken file is read as far as it makes sense: whatever stands before and after a
//! mistake still counts, and each mistake is reported with its line.

use serde_json::{Map, Number, Value};

/// Deeper nesting than any real settings file has. Keeps the reader off the end of the stack.
const DEEPEST: usize = 64;
const MOST_FAULTS: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub line: u32,
    /// Which file it is from: an index into the list of sources.
    pub source: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Null,
    Bool(bool),
    Number(Number),
    Text(String),
    List(Vec<Node>),
    Object(Vec<Member>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Member {
    pub key: String,
    pub start: usize,
    pub line: u32,
    pub value: Node,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fault {
    pub line: u32,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Parsed {
    /// `None` for a file without any value.
    pub root: Option<Node>,
    /// The file could not be read as it was meant.
    pub faults: Vec<Fault>,
    /// Keys that are there twice. The values are joined, or the last one counts.
    pub doubles: Vec<Fault>,
}

impl Node {
    pub fn new(kind: Kind) -> Self {
        Self { kind, start: 0, end: 0, line: 0, source: usize::MAX }
    }

    pub fn from_value(value: &Value) -> Self {
        Self::new(match value {
            Value::Null => Kind::Null,
            Value::Bool(value) => Kind::Bool(*value),
            Value::Number(value) => Kind::Number(value.clone()),
            Value::String(value) => Kind::Text(value.clone()),
            Value::Array(items) => Kind::List(items.iter().map(Self::from_value).collect()),
            Value::Object(members) => Kind::Object(
                members
                    .iter()
                    .map(|(key, value)| Member {
                        key: key.clone(),
                        start: 0,
                        line: 0,
                        value: Self::from_value(value),
                    })
                    .collect(),
            ),
        })
    }

    pub fn to_value(&self) -> Value {
        match &self.kind {
            Kind::Null => Value::Null,
            Kind::Bool(value) => Value::Bool(*value),
            Kind::Number(value) => Value::Number(value.clone()),
            Kind::Text(value) => Value::String(value.clone()),
            Kind::List(items) => Value::Array(items.iter().map(Self::to_value).collect()),
            Kind::Object(members) => Value::Object(
                members
                    .iter()
                    .map(|member| (member.key.clone(), member.value.to_value()))
                    .collect::<Map<_, _>>(),
            ),
        }
    }

    pub fn members(&self) -> &[Member] {
        match &self.kind {
            Kind::Object(members) => members,
            _ => &[],
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.members().iter().find(|member| member.key == key).map(|member| &member.value)
    }

    /// Follows keys and list positions.
    pub fn at(&self, path: &[&str]) -> Option<&Node> {
        path.iter().try_fold(self, |node, part| match &node.kind {
            Kind::Object(_) => node.get(part),
            Kind::List(items) => items.get(part.parse::<usize>().ok()?),
            _ => None,
        })
    }

    pub fn set_source(&mut self, source: usize) {
        self.source = source;
        match &mut self.kind {
            Kind::List(items) => items.iter_mut().for_each(|item| item.set_source(source)),
            Kind::Object(members) => members.iter_mut().for_each(|member| member.value.set_source(source)),
            _ => {}
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Null => "null",
            Kind::Bool(_) => "true or false",
            Kind::Number(_) => "a number",
            Kind::Text(_) => "text",
            Kind::List(_) => "a list",
            Kind::Object(_) => "an object",
        }
    }
}

/// Joins what two members with the same key say. Lists and objects keep both, so a refusal
/// in the first one is not lost.
pub(crate) fn join_double(first: &mut Node, second: Node) {
    match (&mut first.kind, second.kind) {
        (Kind::List(items), Kind::List(more)) => items.extend(more),
        (Kind::Object(members), Kind::Object(more)) => {
            for member in more {
                match members.iter_mut().find(|there| there.key == member.key) {
                    Some(there) => join_double(&mut there.value, member.value),
                    None => members.push(member),
                }
            }
        }
        (_, kind) => {
            *first =
                Node { kind, start: second.start, end: second.end, line: second.line, source: second.source }
        }
    }
}

pub(crate) fn parse(text: &str) -> Parsed {
    let mut reader = Reader { text, bytes: text.as_bytes(), at: 0, line: 1, out: Parsed::default() };
    if text.starts_with('\u{feff}') {
        reader.at = 3;
    }
    reader.space();
    if reader.at < reader.bytes.len() {
        let root = reader.value(0);
        reader.space();
        if reader.at < reader.bytes.len() && root.is_some() && reader.out.faults.is_empty() {
            reader.fault("There is more text after the end of the settings. Only the first part counts.");
        }
        reader.out.root = root;
    }
    reader.out
}

struct Reader<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    line: u32,
    out: Parsed,
}

impl Reader<'_> {
    fn fault(&mut self, message: impl Into<String>) {
        if self.out.faults.len() < MOST_FAULTS {
            self.out.faults.push(Fault { line: self.line, message: message.into() });
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Skips spaces and comments.
    fn space(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b'\n' => {
                    self.line += 1;
                    self.at += 1;
                }
                b' ' | b'\t' | b'\r' => self.at += 1,
                b'/' if self.bytes.get(self.at + 1) == Some(&b'/') => {
                    while self.peek().is_some_and(|byte| byte != b'\n') {
                        self.at += 1;
                    }
                }
                b'/' if self.bytes.get(self.at + 1) == Some(&b'*') => {
                    let end = self.text[self.at + 2..].find("*/").map(|end| self.at + end + 4);
                    if end.is_none() {
                        self.fault("A comment starts here and never ends. Add `*/`.");
                    }
                    let end = end.unwrap_or(self.bytes.len());
                    self.line += count_lines(&self.bytes[self.at..end]);
                    self.at = end;
                }
                _ => return,
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        let (start, line) = (self.at, self.line);
        if depth > DEEPEST {
            self.fault(format!("This is nested more than {DEEPEST} levels deep."));
            self.at = self.bytes.len();
            return None;
        }
        let kind = match self.peek()? {
            b'{' => self.object(depth),
            b'[' => self.list(depth),
            b'"' => Kind::Text(self.string()?),
            _ => self.word()?,
        };
        Some(Node { kind, start, end: self.at, line, source: 0 })
    }

    fn object(&mut self, depth: usize) -> Kind {
        self.at += 1;
        let mut members: Vec<Member> = Vec::new();
        let mut first = true;
        while self.next_item(b'}', std::mem::take(&mut first)) {
            match self.member(depth) {
                Some(member) => match members.iter_mut().find(|there| there.key == member.key) {
                    Some(there) => {
                        let message =
                            format!("\"{}\" is here twice, also on line {}.", short(&member.key), there.line);
                        self.out.doubles.push(Fault { line: member.line, message });
                        join_double(&mut there.value, member.value);
                        (there.start, there.line) = (member.start, member.line);
                    }
                    None => members.push(member),
                },
                None => self.skip(),
            }
        }
        Kind::Object(members)
    }

    fn member(&mut self, depth: usize) -> Option<Member> {
        let (start, line) = (self.at, self.line);
        if self.peek() != Some(b'"') {
            self.fault("A key must stand in double quotes, such as \"model\".");
            return None;
        }
        let key = self.string()?;
        self.space();
        if self.peek() != Some(b':') {
            self.fault(format!("A colon is missing after \"{}\".", short(&key)));
            return None;
        }
        self.at += 1;
        self.space();
        if self.peek().is_none() {
            self.fault(format!("The file ends before the value of \"{}\".", short(&key)));
        }
        let value = self.value(depth + 1)?;
        Some(Member { key, start, line, value })
    }

    fn list(&mut self, depth: usize) -> Kind {
        self.at += 1;
        let mut items = Vec::new();
        let mut first = true;
        while self.next_item(b']', std::mem::take(&mut first)) {
            match self.value(depth + 1) {
                Some(item) => items.push(item),
                None => self.skip(),
            }
        }
        Kind::List(items)
    }

    /// Moves to the next item. False at the end of the list or object, which is then behind us.
    fn next_item(&mut self, close: u8, first: bool) -> bool {
        self.space();
        let mut commas = 0;
        while self.peek() == Some(b',') {
            commas += 1;
            self.at += 1;
            self.space();
        }
        let there = self.peek();
        if commas > usize::from(!first) {
            self.fault("There is a comma too many.");
        } else if commas == 0 && !first && !matches!(there, None | Some(b'}' | b']')) {
            self.fault("A comma is missing before this.");
        }
        match there {
            None => {
                self.fault(format!("The file ends too early: a `{}` is missing.", close as char));
                false
            }
            Some(byte) if byte == close => {
                self.at += 1;
                false
            }
            Some(byte @ (b'}' | b']')) => {
                // It belongs to something around this, so it stays where it is.
                self.fault(format!("Here should be `{}`, not `{}`.", close as char, byte as char));
                false
            }
            Some(_) => true,
        }
    }

    /// After a mistake: goes to the next comma or closing bracket of this list or object.
    fn skip(&mut self) {
        let mut depth = 0usize;
        loop {
            self.space();
            match self.peek() {
                None => return,
                Some(b',') if depth == 0 => return,
                Some(b'}' | b']') if depth == 0 => return,
                Some(b'}' | b']') => depth -= 1,
                Some(b'{' | b'[') => depth += 1,
                Some(b'"') => {
                    let faults = self.out.faults.len();
                    self.string();
                    self.out.faults.truncate(faults);
                    continue;
                }
                Some(_) => {}
            }
            self.at += 1;
        }
    }

    /// Text in double quotes. It must end on its own line; half a rule is no rule.
    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = String::new();
        let mut from = self.at;
        loop {
            match self.peek() {
                None | Some(b'\n') => {
                    self.fault("This text has no closing quote.");
                    return None;
                }
                Some(b'"') => {
                    out.push_str(&self.text[from..self.at]);
                    self.at += 1;
                    return Some(out);
                }
                Some(b'\\') => {
                    out.push_str(&self.text[from..self.at]);
                    self.at += 1;
                    self.escape(&mut out);
                    from = self.at;
                }
                Some(_) => self.at += 1,
            }
        }
    }

    fn escape(&mut self, out: &mut String) {
        let Some(letter) = self.text[self.at..].chars().next() else { return };
        if letter == '\n' {
            return;
        }
        self.at += letter.len_utf8();
        match letter {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            '"' | '\\' | '/' => out.push(letter),
            'u' => out.push(self.unicode()),
            other => {
                self.fault(format!("`\\{other}` has no meaning. Write `\\\\` for a backslash."));
                out.push('\\');
                out.push(other);
            }
        }
    }

    fn unicode(&mut self) -> char {
        let Some(first) = self.hex() else {
            self.fault("`\\u` needs four digits, such as `\\u00e9`.");
            return char::REPLACEMENT_CHARACTER;
        };
        if (0xD800..0xDC00).contains(&first) && self.text[self.at..].starts_with("\\u") {
            let back = self.at;
            self.at += 2;
            if let Some(second @ 0xDC00..=0xDFFF) = self.hex() {
                let code = 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                return char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
            }
            self.at = back;
        }
        char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER)
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.at += 4;
        u32::from_str_radix(digits, 16).ok()
    }

    /// `true`, `false`, `null` or a number.
    fn word(&mut self) -> Option<Kind> {
        let rest = &self.text[self.at..];
        let end = rest
            .find(|letter: char| {
                letter.is_whitespace() || matches!(letter, ',' | '}' | ']' | '{' | '[' | ':' | '"' | '/')
            })
            .unwrap_or(rest.len());
        let word = &rest[..end];
        let kind = match word {
            "true" => Kind::Bool(true),
            "false" => Kind::Bool(false),
            "null" => Kind::Null,
            _ => match word.parse::<Number>() {
                Ok(number) => Kind::Number(number),
                Err(_) => {
                    self.fault("Text must stand in double quotes, such as \"high\".");
                    return None;
                }
            },
        };
        self.at += end;
        Some(kind)
    }
}

fn count_lines(bytes: &[u8]) -> u32 {
    bytes.iter().filter(|byte| **byte == b'\n').count() as u32
}

/// Enough of a key to find it. A key can be anything, also a secret put in the wrong place.
fn short(key: &str) -> String {
    let start: String =
        key.chars().take(40).map(|letter| if letter.is_control() { '?' } else { letter }).collect();
    if start.len() < key.len() { format!("{start}…") } else { start }
}

/// One change to a settings file.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Sets a value and makes the objects around it.
    Set(Vec<String>, Value),
    Remove(Vec<String>),
    /// Adds to a list, unless it is there already.
    Add(Vec<String>, Value),
    /// Takes a value out of a list.
    Drop(Vec<String>, Value),
}

/// Makes a change and leaves every other character as it is.
pub(crate) fn edit(text: &str, change: &Edit) -> Result<String, String> {
    let parsed = parse(text);
    if let Some(fault) = parsed.faults.first() {
        return Err(format!("line {}: {}", fault.line, fault.message));
    }
    let Some(root) = parsed.root else {
        return match change {
            Edit::Set(..) | Edit::Add(..) => {
                let line = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
                edit(&format!("{text}{line}{{\n}}\n"), change)
            }
            Edit::Remove(_) | Edit::Drop(..) => Ok(text.to_owned()),
        };
    };
    if !matches!(root.kind, Kind::Object(_)) {
        return Err("the file doesn't hold an object: it must start with `{`".into());
    }
    let page = Page {
        text,
        unit: indent_unit(text, &root),
        newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
    };
    match change {
        Edit::Set(path, value) => page.set(&root, path, value),
        Edit::Remove(path) => Ok(page.remove(&root, path)),
        Edit::Add(path, value) => match find(&root, path) {
            Some(Node { kind: Kind::List(items), .. })
                if items.iter().any(|item| item.to_value() == *value) =>
            {
                Ok(text.to_owned())
            }
            Some(list @ Node { kind: Kind::List(items), .. }) => {
                let spans: Vec<_> = items.iter().map(|item| (item.start, item.end)).collect();
                Ok(page.insert(list, &spans, |page, indent| page.write(value, indent)))
            }
            _ => page.set(&root, path, &Value::Array(vec![value.clone()])),
        },
        Edit::Drop(path, value) => match find(&root, path) {
            Some(list @ Node { kind: Kind::List(items), .. }) => {
                let spans: Vec<_> = items.iter().map(|item| (item.start, item.end)).collect();
                match items.iter().position(|item| item.to_value() == *value) {
                    Some(index) => Ok(page.cut(list, &spans, index)),
                    None => Ok(text.to_owned()),
                }
            }
            _ => Ok(text.to_owned()),
        },
    }
}

fn find<'a>(root: &'a Node, path: &[String]) -> Option<&'a Node> {
    path.iter().try_fold(root, |node, key| node.get(key))
}

/// How far one level is indented in this file.
fn indent_unit(text: &str, root: &Node) -> String {
    let first = root.members().first().map(|member| indent_at(text, member.start)).unwrap_or_default();
    if first.is_empty() { "  ".into() } else { first }
}

/// The spaces before the first thing on the line that holds `at`.
fn indent_at(text: &str, at: usize) -> String {
    let line = text[..at].rfind('\n').map_or(0, |end| end + 1);
    text[line..at].chars().take_while(|letter| matches!(letter, ' ' | '\t')).collect()
}

struct Page<'a> {
    text: &'a str,
    unit: String,
    newline: &'static str,
}

impl Page<'_> {
    fn set(&self, root: &Node, path: &[String], value: &Value) -> Result<String, String> {
        let mut node = root;
        for (depth, key) in path.iter().enumerate() {
            let Kind::Object(members) = &node.kind else {
                // Something of another kind is in the way, such as `"screen": true`.
                return Ok(self.replace(node, &nest(&path[depth..], value)));
            };
            match members.iter().find(|member| member.key == *key) {
                Some(member) => node = &member.value,
                None => {
                    let spans: Vec<_> =
                        members.iter().map(|member| (member.start, member.value.end)).collect();
                    let inner = nest(&path[depth + 1..], value);
                    return Ok(self.insert(node, &spans, |page, indent| {
                        format!("{}: {}", Value::from(key.as_str()), page.write(&inner, indent))
                    }));
                }
            }
        }
        Ok(self.replace(node, value))
    }

    fn replace(&self, node: &Node, value: &Value) -> String {
        let new = self.write(value, &indent_at(self.text, node.start));
        format!("{}{new}{}", &self.text[..node.start], &self.text[node.end..])
    }

    fn write(&self, value: &Value, indent: &str) -> String {
        let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into());
        let mut out = String::new();
        for (index, line) in pretty.lines().enumerate() {
            let body = line.trim_start_matches(' ');
            if index > 0 {
                out.push_str(self.newline);
                out.push_str(indent);
                out.push_str(&self.unit.repeat((line.len() - body.len()) / 2));
            }
            out.push_str(body);
        }
        out
    }

    /// Adds something at the end of a list or object, behind any comment on the last line.
    fn insert(&self, around: &Node, items: &[(usize, usize)], new: impl Fn(&Self, &str) -> String) -> String {
        let text = self.text;
        let close = around.end - 1;
        let outer = indent_at(text, around.start);
        let Some(&(last_start, last_end)) = items.last() else {
            let inner = format!("{outer}{}", self.unit);
            let kept = text[around.start + 1..close].trim_end();
            let nl = self.newline;
            return format!(
                "{}{kept}{nl}{inner}{}{nl}{outer}{}",
                &text[..around.start + 1],
                new(self, &inner),
                &text[close..]
            );
        };
        if !text[around.start..close].contains('\n') {
            let comma = self.comma_after(last_end, close).unwrap_or(last_end);
            return format!("{}, {}{}", &text[..last_end], new(self, &outer), &text[comma..]);
        }
        let indent = indent_at(text, last_start);
        let comma = self.comma_after(last_end, close);
        let line_end = text[comma.unwrap_or(last_end)..close]
            .find('\n')
            .map_or(close, |at| comma.unwrap_or(last_end) + at);
        let line_end = if text[..line_end].ends_with('\r') { line_end - 1 } else { line_end };
        let (joint, tail) = if comma.is_some() { ("", ",") } else { (",", "") };
        let rest = &text[line_end..];
        let gap = if line_end == close { format!("{}{outer}", self.newline) } else { String::new() };
        format!(
            "{}{joint}{}{}{indent}{}{tail}{gap}{rest}",
            &text[..last_end],
            &text[last_end..line_end],
            self.newline,
            new(self, &indent)
        )
    }

    fn remove(&self, root: &Node, path: &[String]) -> String {
        let Some((key, above)) = path.split_last() else { return self.text.to_owned() };
        let Some(node) = find(root, above) else { return self.text.to_owned() };
        let members = node.members();
        let spans: Vec<_> = members.iter().map(|member| (member.start, member.value.end)).collect();
        match members.iter().position(|member| member.key == *key) {
            Some(index) => self.cut(node, &spans, index),
            None => self.text.to_owned(),
        }
    }

    fn cut(&self, around: &Node, items: &[(usize, usize)], index: usize) -> String {
        let text = self.text;
        let (start, end) = items[index];
        let limit = items.get(index + 1).map_or(around.end - 1, |next| next.0);
        let comma = self.comma_after(end, limit);
        let mut head = text[..start].to_owned();
        let mut from = comma.unwrap_or(end);
        // Without a comma behind it, it was the last one, and the comma before it has to go.
        if comma.is_none() && index > 0 {
            let before = items[index - 1].1;
            if let Some(after) = self.comma_after(before, start) {
                let gap = &text[after..start];
                head = format!(
                    "{}{}",
                    &text[..after - 1],
                    if gap.trim_matches(' ').is_empty() { "" } else { gap }
                );
            }
        }
        // A line that held nothing else goes with it.
        let line_rest = text[from..limit].find('\n').map(|at| from + at);
        let alone = head[head.rfind('\n').map_or(0, |at| at + 1)..].trim().is_empty() && head.contains('\n');
        if let (true, Some(line_end)) = (alone, line_rest) {
            let rest = text[from..line_end].trim();
            if rest.is_empty() || rest.starts_with("//") {
                head.truncate(head.rfind('\n').unwrap_or(0));
                if head.ends_with('\r') {
                    head.pop();
                }
                from = if text[..line_end].ends_with('\r') { line_end - 1 } else { line_end };
            }
        } else if comma.is_some() {
            from += text[from..limit].len() - text[from..limit].trim_start_matches([' ', '\t']).len();
        }
        format!("{head}{}", &text[from..])
    }

    /// The place behind the comma that follows `from`, past spaces and comments.
    fn comma_after(&self, from: usize, limit: usize) -> Option<usize> {
        let mut reader = Reader {
            text: self.text,
            bytes: self.text.as_bytes(),
            at: from,
            line: 0,
            out: Parsed::default(),
        };
        reader.space();
        (reader.at < limit && reader.peek() == Some(b',')).then_some(reader.at + 1)
    }
}

fn nest(path: &[String], value: &Value) -> Value {
    path.iter().rev().fold(value.clone(), |inner, key| Value::Object(Map::from_iter([(key.clone(), inner)])))
}

/// JSON with comments and trailing commas, as people write it. For files of other programs: one
/// mistake in it, and none of it is given.
pub fn read_json(text: &str) -> Result<Value, String> {
    let parsed = parse(text);
    if let Some(fault) = parsed.faults.first() {
        return Err(format!("line {}: {}", fault.line, fault.message.trim_end_matches('.')));
    }
    parsed.root.map(|root| root.to_value()).ok_or_else(|| "it is empty".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn value(text: &str) -> Value {
        parse(text).root.unwrap().to_value()
    }

    fn set(path: &str, value: Value) -> Edit {
        Edit::Set(path.split('.').map(str::to_owned).collect(), value)
    }

    fn add(path: &str, value: Value) -> Edit {
        Edit::Add(path.split('.').map(str::to_owned).collect(), value)
    }

    #[test]
    fn comments_and_trailing_commas_are_fine() {
        let parsed = parse(
            "\u{feff}// hi\n{ /* a\n */ \"a\": [1, 2,], \"b\": {\"c\": \"\\u00e9\\ud83d\\ude00\"}, }\n",
        );
        assert_eq!(parsed.faults, []);
        let root = parsed.root.unwrap();
        assert_eq!(root.to_value(), json!({"a": [1, 2], "b": {"c": "é😀"}}));
        assert_eq!(root.get("a").unwrap().line, 3);
    }

    /// AGENT-447: a cut-off file keeps every rule that was written whole.
    #[test]
    fn a_cut_off_file_keeps_what_was_whole() {
        let text = "{\"permissions\": {\"deny\": [\"Read(.env)\", \"Bash(git push:*)\", \"Read(sec";
        let parsed = parse(text);
        assert!(!parsed.faults.is_empty());
        assert_eq!(
            parsed.root.unwrap().to_value(),
            json!({"permissions": {"deny": ["Read(.env)", "Bash(git push:*)"]}})
        );
    }

    #[test]
    fn what_stands_after_a_mistake_still_counts() {
        for (text, expected) in [
            ("{\"a\": 1 \"b\": 2}", json!({"a": 1, "b": 2})),
            ("{\"a\": high, \"b\": 2}", json!({"b": 2})),
            ("{a: {\"x\": [1]}, \"b\": 2}", json!({"b": 2})),
            ("{\"a\": [1, 2}, \"b\": 2}", json!({"a": [1, 2]})),
            ("{\"a\" 1, \"b\": 2}", json!({"b": 2})),
            ("{\"a\": ,\"b\": 2}", json!({"b": 2})),
            ("{", json!({})),
        ] {
            let parsed = parse(text);
            assert!(!parsed.faults.is_empty(), "{text}");
            assert_eq!(parsed.root.unwrap().to_value(), expected, "{text}");
        }
    }

    /// STATE-127: a key that is there twice loses nothing and is reported.
    #[test]
    fn a_double_key_joins_lists_and_takes_the_last_word() {
        let parsed = parse("{\"m\": \"safe\", \"deny\": [\"a\"],\n\"m\": \"other\", \"deny\": [\"b\"]}");
        assert_eq!(parsed.doubles.len(), 2);
        assert_eq!(parsed.doubles[0].line, 2);
        assert_eq!(parsed.root.unwrap().to_value(), json!({"m": "other", "deny": ["a", "b"]}));
    }

    #[test]
    fn nesting_has_a_limit() {
        let parsed = parse(&"[".repeat(100_000));
        assert!(!parsed.faults.is_empty() && parsed.faults.len() <= MOST_FAULTS);
    }

    /// Whatever is cut or changed, reading ends and never panics.
    #[test]
    fn any_damage_is_survived() {
        let text =
            "{\"a\": [1, {\"b\": \"x\\u00e9é\"}, null], // c\n \"d\": {\"e\": -1.5e3, /* x */ \"f\": [[]]}}";
        for cut in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            parse(&text[..cut]);
            parse(&text[cut..]);
            for junk in ["\"", "}", "]", ",", "{", "/*", "\\", ":", "\n", "é", "\0"] {
                parse(&format!("{}{junk}{}", &text[..cut], &text[cut..]));
            }
        }
    }

    /// STATE-124: a change keeps comments, order, unknown keys and line ends.
    #[test]
    fn a_change_leaves_the_rest_alone() {
        let text = "// mine\n{\n    \"model\": \"a\", // the good one\n    \"later\": {\"x\": 1},\n    // rules\n    \"permissions\": {\n        \"allow\": [\n            \"Bash(ls)\" // safe\n        ]\n    }\n}\n";
        assert_eq!(edit(text, &set("model", json!("b"))).unwrap(), text.replace("\"a\"", "\"b\""));
        assert_eq!(
            edit(text, &add("permissions.allow", json!("Bash(pwd)"))).unwrap(),
            text.replace("\"Bash(ls)\" // safe\n", "\"Bash(ls)\", // safe\n            \"Bash(pwd)\"\n")
        );
        assert_eq!(
            edit(text, &set("screen.theme", json!("dark"))).unwrap(),
            text.replace(
                "        ]\n    }\n}\n",
                "        ]\n    },\n    \"screen\": {\n        \"theme\": \"dark\"\n    }\n}\n"
            )
        );
        let windows = text.replace('\n', "\r\n");
        let changed = edit(&windows, &set("screen.theme", json!("dark"))).unwrap();
        assert_eq!(changed.replace("\r\n", "").matches('\n').count(), 0);
    }

    #[test]
    fn small_files_stay_small() {
        assert_eq!(edit("", &set("a", json!(1))).unwrap(), "{\n  \"a\": 1\n}\n");
        assert_eq!(edit("{}", &set("a", json!(1))).unwrap(), "{\n  \"a\": 1\n}");
        assert_eq!(edit("{\"a\": 1}", &set("b", json!(2))).unwrap(), "{\"a\": 1, \"b\": 2}");
        assert_eq!(edit("{\"a\": [1]}", &add("a", json!(1))).unwrap(), "{\"a\": [1]}");
        assert_eq!(edit("// x", &set("a", json!(1))).unwrap(), "// x\n{\n  \"a\": 1\n}\n");
        assert!(edit("{\"a\": }", &set("b", json!(2))).is_err());
        assert!(edit("[]", &set("b", json!(2))).is_err());
    }

    #[test]
    fn removing_takes_the_comma_and_the_line() {
        let text = "{\n  \"a\": 1,\n  \"b\": 2, // gone\n  \"c\": 3\n}\n";
        let remove = |key: &str| edit(text, &Edit::Remove(vec![key.into()])).unwrap();
        assert_eq!(remove("a"), "{\n  \"b\": 2, // gone\n  \"c\": 3\n}\n");
        assert_eq!(remove("b"), "{\n  \"a\": 1,\n  \"c\": 3\n}\n");
        assert_eq!(value(&remove("c")), json!({"a": 1, "b": 2}));
        assert_eq!(remove("x"), text);
        let drop = Edit::Drop(vec!["a".into()], json!(2));
        assert_eq!(edit("{\"a\": [1, 2, 3]}", &drop).unwrap(), "{\"a\": [1, 3]}");
        assert_eq!(edit("{\"a\": [1, 2]}", &drop).unwrap(), "{\"a\": [1]}");
        assert_eq!(edit("{\"a\": [2]}", &drop).unwrap(), "{\"a\": []}");
    }

    /// Every edit of every shape of file gives a file that reads back as the wanted value.
    #[test]
    fn an_edited_file_reads_back() {
        let texts = [
            "{}",
            "{ }",
            "{\n}",
            "{ // c\n}",
            "{\"a\":{}}",
            "{\"a\":{\"b\":1}}",
            "{\"a\": {\"b\": 1,}, }",
            "{\n\t\"a\": {\n\t\t\"b\": 1\n\t}\n}",
            "{\"a\": 5}",
            "{\n  \"a\": {\"b\": 1} // , {\n}",
            "{\n  \"a\": {\"b\": 1}, /* , */\n}",
            "{\"l\": [\n1,\n2 /* x */\n]}",
            "{\"l\": [1, 2,\n]}",
            "{\"l\": []}",
        ];
        for text in texts {
            let changed = edit(text, &set("a.b", json!({"n": [1, {"x": "y"}]}))).unwrap();
            assert_eq!(value(&changed)["a"]["b"], json!({"n": [1, {"x": "y"}]}), "{text}\n{changed}");
            let mut wanted = value(text);
            let changed = edit(text, &add("l", json!("new"))).unwrap();
            assert_eq!(parse(&changed).faults, [], "{text}\n{changed}");
            match wanted.get_mut("l") {
                Some(Value::Array(list)) => list.push(json!("new")),
                _ => wanted["l"] = json!(["new"]),
            }
            assert_eq!(value(&changed), wanted, "{text}\n{changed}");
            for item in [json!(1), json!(2)] {
                let changed = edit(text, &Edit::Drop(vec!["l".into()], item.clone())).unwrap();
                assert_eq!(parse(&changed).faults, [], "{text}\n{changed}");
            }
            let changed = edit(text, &Edit::Remove(vec!["a".into()])).unwrap();
            assert_eq!(parse(&changed).faults, [], "{text}\n{changed}");
            assert!(value(&changed).get("a").is_none(), "{text}\n{changed}");
        }
    }
}
