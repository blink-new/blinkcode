//! The part between two `---` lines at the top of a Markdown file.
//!
//! It is YAML in name, and people write it by hand: `description: My agent: reviews code [A-1]`
//! is not valid YAML and is clear all the same. So this reads the small part of YAML these
//! files use, keeps every value as text, and lets the wanted type decide what it means. There
//! are no aliases, so no file can unfold into gigabytes.

use crate::jsonc::{Fault, Kind, Member, Node};

const LARGEST: usize = 64 * 1024;
const DEEPEST: usize = 12;

#[derive(Debug, Default)]
pub(crate) struct Front<'a> {
    /// `None` when the file has no such part.
    pub node: Option<Node>,
    pub body: &'a str,
    /// Why it can't be used. A file with a fault is not loaded, rather than with wrong rights.
    pub fault: Option<Fault>,
}

struct Line<'a> {
    number: u32,
    indent: usize,
    text: &'a str,
}

pub(crate) fn read(text: &str) -> Front<'_> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut number = 0;
    let mut at = 0;
    let mut lines: Option<Vec<Line<'_>>> = None;
    for raw in text.split_inclusive('\n') {
        number += 1;
        at += raw.len();
        let line = raw.trim_end();
        match &mut lines {
            None if line.is_empty() => {}
            None if line == "---" => lines = Some(Vec::new()),
            None => return Front { body: text, fault: hidden_front(text, number), node: None },
            Some(lines) if line == "---" || line == "..." => {
                return match block(lines, &mut 0, 0, 0) {
                    Ok(node) => Front { node: Some(node), body: &text[at..], fault: None },
                    Err(fault) => Front { node: None, body: &text[at..], fault: Some(fault) },
                };
            }
            Some(_) if at > LARGEST => {
                return failed(number, "The part between the `---` lines is larger than 64 KB.");
            }
            Some(lines) => {
                let body = line.trim_start_matches(' ');
                lines.push(Line { number, indent: line.len() - body.len(), text: body });
            }
        }
    }
    match lines {
        Some(_) => failed(1, "The `---` in the first line has no second `---` that ends it."),
        None => Front { body: text, ..Front::default() },
    }
}

fn failed<'a>(line: u32, message: &str) -> Front<'a> {
    Front { node: None, body: "", fault: Some(Fault { line, message: message.into() }) }
}

/// A comment above the first `---` makes the whole part plain text. That is never meant.
fn hidden_front(text: &str, number: u32) -> Option<Fault> {
    let mut lines = text.lines().skip(number as usize - 1).take(8);
    let first = lines.next()?;
    let comment = first.starts_with('#') || first.starts_with("<!--");
    let found = lines.any(|line| line.trim_end() == "---")
        && text.lines().take(24).any(|line| line.starts_with("name:") || line.starts_with("description:"));
    (comment && found)
        .then(|| Fault { line: number, message: "Nothing may stand above the first `---`.".into() })
}

fn fault<T>(line: &Line<'_>, message: impl Into<String>) -> Result<T, Fault> {
    Err(Fault { line: line.number, message: message.into() })
}

fn is_empty(line: &Line<'_>) -> bool {
    line.text.is_empty() || line.text.starts_with('#')
}

fn node(kind: Kind, line: u32) -> Node {
    Node { line, ..Node::new(kind) }
}

/// Reads the lines that are indented by at least `indent`.
fn block(lines: &[Line<'_>], at: &mut usize, indent: usize, depth: usize) -> Result<Node, Fault> {
    let mut members: Vec<Member> = Vec::new();
    let mut items = Vec::new();
    let start = lines.get(*at).map_or(1, |line| line.number);
    let mut own = None;
    while let Some(line) = lines.get(*at) {
        if is_empty(line) {
            *at += 1;
            continue;
        }
        if line.text.starts_with('\t') {
            return fault(line, "This line starts with a tab. Use spaces.");
        }
        if line.indent < indent {
            break;
        }
        if depth > DEEPEST {
            return fault(line, "This is nested too deep.");
        }
        if line.indent != *own.get_or_insert(line.indent) {
            return fault(line, "This line is indented differently from the ones above.");
        }
        if line.text == "-" || line.text.starts_with("- ") {
            if !members.is_empty() {
                return fault(line, "A list item stands where `key: value` was expected.");
            }
            items.push(item(lines, at, depth)?);
        } else {
            if !items.is_empty() {
                // A list may stand at the same depth as its key; the next key ends it.
                break;
            }
            let Some((key, rest)) = key_of(line.text) else {
                return fault(line, "This is not `key: value`.");
            };
            if let Some(there) = members.iter().find(|member| member.key == key) {
                return fault(line, format!("`{key}` is here twice, also on line {}.", there.line));
            }
            let value = value(lines, at, rest, depth)?;
            members.push(Member { key, start: 0, line: line.number, value });
        }
    }
    Ok(node(if items.is_empty() { Kind::Object(members) } else { Kind::List(items) }, start))
}

fn item(lines: &[Line<'_>], at: &mut usize, depth: usize) -> Result<Node, Fault> {
    let line = &lines[*at];
    let rest = line.text[1..].trim_start();
    // `- key: value` begins an object whose other keys stand under this one.
    if key_of(rest).is_some() && !rest.starts_with(['"', '\'', '[', '{']) {
        let shift = line.indent + (line.text.len() - rest.len());
        let mut inner = vec![Line { number: line.number, indent: shift, text: rest }];
        *at += 1;
        while let Some(next) = lines.get(*at).filter(|next| is_empty(next) || next.indent >= shift) {
            inner.push(Line { number: next.number, indent: next.indent, text: next.text });
            *at += 1;
        }
        return block(&inner, &mut 0, shift, depth + 1);
    }
    value(lines, at, rest, depth)
}

/// The value behind a key or a dash, and the lines under it that belong to it.
fn value(lines: &[Line<'_>], at: &mut usize, rest: &str, depth: usize) -> Result<Node, Fault> {
    let line = &lines[*at];
    *at += 1;
    if rest.is_empty() || rest.starts_with('#') {
        let next = lines[*at..].iter().find(|next| !is_empty(next));
        // `description:` and its text under it, which may well hold a colon further on.
        let is_text = |next: &&Line<'_>| {
            next.indent > line.indent
                && next.text != "-"
                && !next.text.starts_with("- ")
                && key_of(next.text).is_none()
        };
        if next.is_some_and(|next| is_text(&next)) {
            let words = under(lines, at, line.indent);
            return Ok(node(scalar(words.trim(), line.number, 0), line.number));
        }
        return match next {
            Some(next)
                if next.indent > line.indent
                    || next.indent == line.indent
                        && next.text.starts_with("- ")
                        && !line.text.starts_with("- ") =>
            {
                block(lines, at, next.indent, depth + 1)
            }
            _ => Ok(node(Kind::Null, line.number)),
        };
    }
    if let Some(folded) =
        rest.strip_prefix(['|', '>']).filter(|style| style.trim_end().len() <= 2 && !style.starts_with(' '))
    {
        let keep_lines = rest.starts_with('|');
        let mut text = String::new();
        let mut own = None;
        while let Some(next) = lines.get(*at).filter(|next| next.text.is_empty() || next.indent > line.indent)
        {
            if !next.text.is_empty() {
                let own = *own.get_or_insert(next.indent);
                text.extend(std::iter::repeat_n(' ', next.indent.saturating_sub(own)));
                text.push_str(next.text);
            }
            text.push(if keep_lines || next.text.is_empty() { '\n' } else { ' ' });
            *at += 1;
        }
        let text = if folded.contains('+') { text } else { text.trim_end().to_owned() };
        return Ok(node(Kind::Text(text), line.number));
    }
    let text = rest.to_owned() + &under(lines, at, line.indent);
    Ok(node(scalar(&text, line.number, 0), line.number))
}

/// The words of the lines that go on with the one before them.
fn under(lines: &[Line<'_>], at: &mut usize, indent: usize) -> String {
    let mut text = String::new();
    while let Some(next) = lines.get(*at).filter(|next| is_empty(next) || next.indent > indent) {
        if !is_empty(next) {
            text.push(' ');
            text.push_str(next.text);
        }
        *at += 1;
    }
    text
}

/// Splits `key: value`. A key is one word or stands in quotes.
fn key_of(text: &str) -> Option<(String, &str)> {
    let (key, rest) = match text.strip_prefix(['"', '\'']) {
        Some(inner) => {
            let end = inner.find(text.chars().next()?)?;
            (&inner[..end], inner[end + 1..].trim_start().strip_prefix(':')?)
        }
        None => text.split_once(':')?,
    };
    let key = key.trim_end();
    let fits = !key.is_empty() && !key.contains(['{', '[', ',']) && key.split(' ').count() <= 3;
    (fits && (rest.is_empty() || rest.starts_with([' ', '\t']))).then(|| (key.to_owned(), rest.trim()))
}

/// One value on one line. What only looks like a list or a quote stays the text it is.
fn scalar(text: &str, line: u32, depth: usize) -> Kind {
    let text = without_comment(text.trim());
    if matches!(text, "null" | "~" | "") {
        return Kind::Null;
    }
    quoted(text).or_else(|| flow(text, line, depth)).unwrap_or_else(|| Kind::Text(text.to_owned()))
}

fn quoted(text: &str) -> Option<Kind> {
    if let Some(inner) = text.strip_prefix('\'')?.strip_suffix('\'').filter(|_| text.len() > 1) {
        let single = inner.replace("''", "\u{0}");
        return (!single.contains('\'')).then(|| Kind::Text(single.replace('\u{0}', "'")));
    }
    None
}

fn double_quoted(text: &str) -> Option<Kind> {
    let parsed = crate::jsonc::parse(text);
    match parsed.root?.kind {
        Kind::Text(text) if parsed.faults.is_empty() => Some(Kind::Text(text)),
        _ => None,
    }
}

/// `[a, b]` and `{a: b}`.
fn flow(text: &str, line: u32, depth: usize) -> Option<Kind> {
    if text.starts_with('"') {
        return double_quoted(text);
    }
    if depth > DEEPEST {
        return None;
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')) {
        let parts = split(inner)?;
        return Some(Kind::List(
            parts.iter().map(|part| node(scalar(part, line, depth + 1), line)).collect(),
        ));
    }
    let inner = text.strip_prefix('{')?.strip_suffix('}')?;
    let mut members = Vec::new();
    for part in split(inner)? {
        let (key, rest) = key_of(part.trim())?;
        members.push(Member { key, start: 0, line, value: node(scalar(rest, line, depth + 1), line) });
    }
    Some(Kind::Object(members))
}

/// Splits at commas outside brackets and quotes. `None` when a bracket closes too early, as in
/// `[a] [b]`, which is text.
fn split(text: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let (mut depth, mut from, mut quote) = (0i32, 0, None);
    for (at, letter) in text.char_indices() {
        match (quote, letter) {
            (Some(open), _) => quote = (letter != open).then_some(open),
            (None, '"' | '\'') if text[from..at].trim().is_empty() => quote = Some(letter),
            (None, '[' | '{' | '(') => depth += 1,
            (None, ']' | '}' | ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    if !text[from..].trim().is_empty() {
        parts.push(&text[from..]);
    }
    (depth == 0 && quote.is_none()).then_some(parts)
}

/// Cuts a ` # comment`, but not inside quotes.
fn without_comment(text: &str) -> &str {
    if text.starts_with(['"', '\'']) {
        let open = &text[..1];
        return match text[1..].rfind(open).map(|end| end + 2) {
            Some(end) if text[end..].trim_start().starts_with('#') => &text[..end],
            _ => text,
        };
    }
    text.find(" #").map_or(text, |at| text[..at].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn value_of(text: &str) -> Value {
        let front = read(text);
        assert_eq!(front.fault, None, "{text}");
        front.node.map_or(Value::Null, |node| node.to_value())
    }

    /// AGENT-346: read as the person meant it, with either kind of line end.
    #[test]
    fn a_colon_in_a_description_is_text() {
        let text = "---\nname: a\ndescription: My agent: reviews code [ref: A-1]\n---\nBody\n";
        let wanted = json!({"name": "a", "description": "My agent: reviews code [ref: A-1]"});
        assert_eq!(value_of(text), wanted);
        assert_eq!(value_of(&text.replace('\n', "\r\n")), wanted);
        assert_eq!(read(text).body, "Body\n");
    }

    /// AGENT-347: text stays text.
    #[test]
    fn words_that_yaml_changes_stay_words() {
        let text = "---\nname: on\nb: 123\nhint: [scope: full|quick]\nmodel: null\ntools: read, grep\nc: `x` y\nd: @a\ne: *b\nf: [a] [b]\ng: 'it''s' # no\nh: \"a\\nb\"\ni: \"open\n---\n";
        assert_eq!(
            value_of(text),
            json!({
                "name": "on", "b": "123", "hint": ["scope: full|quick"], "model": null, "tools": "read, grep",
                "c": "`x` y", "d": "@a", "e": "*b", "f": "[a] [b]", "g": "it's", "h": "a\nb", "i": "\"open"
            })
        );
    }

    #[test]
    fn lists_objects_and_long_text() {
        let text = "---\ntools:\n- a\n- b\npaths:\n  - \"x/*.{a,b}\"\nhooks:\n  PreToolUse:\n    - matcher: Bash\n      hooks:\n        - type: command\n          command: ./x.sh\nd: >\n  one\n  two\ne: |\n  a\n    b\nf: first\n  second\ng: {a: [1, 2], b: c}\n---\n";
        assert_eq!(
            value_of(text),
            json!({
                "tools": ["a", "b"], "paths": ["x/*.{a,b}"],
                "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "./x.sh"}]}]},
                "d": "one two", "e": "a\n  b", "f": "first second", "g": {"a": ["1", "2"], "b": "c"}
            })
        );
    }

    /// AGENT-346: long texts stand under their key, with and without quotes, and with colons.
    #[test]
    fn a_value_can_begin_on_the_next_line() {
        let text = "---\nname: a\ndescription:\n  React patterns that scale. Use when: refactoring\n  components: all of them.\n\nb:\n  \"quoted: yes\"\nmetadata:\n  author: x\ntools:\n  - a\nc:\nd: e\n---\n";
        assert_eq!(
            value_of(text),
            json!({
                "name": "a",
                "description": "React patterns that scale. Use when: refactoring components: all of them.",
                "b": "quoted: yes", "metadata": {"author": "x"}, "tools": ["a"], "c": null, "d": "e"
            })
        );
    }

    /// AGENT-348, AGENT-349: a fault names its line.
    #[test]
    fn faults_name_the_line() {
        for (text, line, part) in [
            ("---\na: 1\na: 2\n---\n", 3, "twice"),
            ("---\na:\n\tb: 1\n---\n", 3, "tab"),
            ("---\na: 1\nbody", 1, "no second"),
            ("---\na: 1\nnonsense\n---\n", 3, "key: value"),
            ("# note\n---\nname: x\n---\n", 1, "above"),
        ] {
            let fault = read(text).fault.unwrap_or_else(|| panic!("{text}"));
            assert_eq!(fault.line, line, "{text}");
            assert!(fault.message.contains(part), "{}", fault.message);
        }
        assert_eq!(value_of("\u{feff}\n\n---\na: b\n---\n"), json!({"a": "b"}));
        assert!(read("# Title\n\ntext\n").node.is_none());
    }

    /// AGENT-352: nothing unfolds, and nothing nests without end.
    #[test]
    fn hostile_files_are_refused_quickly() {
        let start = std::time::Instant::now();
        let laughs: String = (0..9).map(|n| format!("a{n}: &a{n} [*a, *a, *a]\n")).collect();
        read(&format!("---\n{laughs}---\n"));
        read(&format!("---\na: {}\n---\n", "[".repeat(60_000)));
        let steps: String = (0..300).map(|n| format!("{}a:\n", " ".repeat(n))).collect();
        assert!(read(&format!("---\n{steps}---\n")).fault.is_some());
        assert!(read(&format!("---\n{}", "a: b\n".repeat(10_000_000))).fault.is_some());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn any_damage_is_survived() {
        let text = "---\na: \"é\"\nb:\n  - x: [é, {y: 'z'}]\n    w: |\n      t\n- q\n---\né";
        for cut in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            for junk in ["", "\"", "'", "[", "- ", ":", "\n", "\t", "é", "{", "|"] {
                read(&format!("{}{junk}{}", &text[..cut], &text[cut..]));
            }
        }
    }
}
