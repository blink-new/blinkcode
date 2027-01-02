//! Checks what a file says against what the settings can be. A wrong value is left out and
//! reported, and everything else still counts.
//!
//! **A typo never switches off a refusal.** Settings that only ever protect (`Who::Anyone`
//! inside `permissions`, `sandbox` and `budget`) are special: a slightly misspelled key is
//! read as the one that was meant, and what can't be understood at all is reported as
//! [`Severity::Unsafe`], which makes the whole program careful.

use crate::{
    HeldBack, HookGroup, McpEntry,
    effect::is_retired,
    jsonc::{Kind, Member, Node, join_double},
    merge::{LOCKS, take, take_locks},
    origin::{Level, Origin, Problem, Severity},
    runs::{Line, line_of_status, line_of_variable, lines_of_hook, lines_of_server},
    secrets::hide_secrets,
    settings::Settings,
    shape::{Choice, Field, Merge, Shape, Shaped, Who},
    trust::{Trust, fingerprint},
};

/// The parts of the settings that hold refusals and limits.
pub(crate) const GUARDS: &[&str] = &["permissions", "sandbox", "budget", "policy"];

pub(crate) struct Check<'a> {
    pub origin: Origin,
    /// Another tool's file: keys we don't know are none of our business.
    pub foreign: bool,
    /// Front matter, where every value is text, a list may be written with commas, and keys of
    /// other programs are no mistake.
    pub loose: bool,
    pub trust: Option<&'a Trust>,
    pub problems: Vec<Problem>,
    pub held: Vec<HeldBack>,
    /// Inside something that is trusted or held back as a whole.
    whole: bool,
    /// How many values were left out.
    wrong: usize,
}

impl<'a> Check<'a> {
    pub fn new(origin: Origin, trust: Option<&'a Trust>) -> Self {
        Self {
            origin,
            foreign: false,
            loose: false,
            trust,
            problems: Vec::new(),
            held: Vec::new(),
            whole: false,
            wrong: 0,
        }
    }

    pub fn settings(&mut self, root: Node) -> Node {
        if !matches!(root.kind, Kind::Object(_)) {
            let message = format!("The file must hold an object, `{{ … }}`, not {}.", root.kind_name());
            self.report(Severity::Unsafe, root.line, message);
            return Node { kind: Kind::Object(Vec::new()), ..root };
        }
        let root = if self.foreign { root } else { with_our_locks(root) };
        self.object(root, fields_of(&Settings::SHAPE), "")
    }

    pub fn object(&mut self, node: Node, fields: &'static [Field], path: &str) -> Node {
        let Kind::Object(members) = node.kind else { return node };
        let mut kept: Vec<Member> = Vec::with_capacity(members.len());
        for mut member in members {
            // It stays in the file's own values, where whoever says what has no effect finds it.
            if !self.foreign && is_retired(&join(path, &member.key)) {
                kept.push(member);
                continue;
            }
            let Some(field) = self.field(&mut member, fields, path) else { continue };
            let key = join(path, field.key);
            if !self.may_set(field, &key, &member) {
                continue;
            }
            if matches!(member.value.kind, Kind::Null) && !matches!(field.shape, Shape::Any) {
                continue;
            }
            let outer = self.whole;
            self.whole |= field.who == Who::Trusted && !is_group(field);
            let value = self.value(member.value, &field.shape, &key, field.who);
            self.whole = outer;
            let Some(value) = value else { continue };
            let Some(value) = self.gate(value, field, &key) else { continue };
            // A misspelled key can stand beside the right one.
            match kept.iter_mut().find(|there| there.key == field.key) {
                Some(there) => join_double(&mut there.value, value),
                None => kept.push(Member { key: field.key.into(), value, ..member }),
            }
        }
        Node { kind: Kind::Object(kept), ..node }
    }

    /// Finds the field a key means, and reports a key that means nothing.
    fn field(&mut self, member: &mut Member, fields: &'static [Field], path: &str) -> Option<&'static Field> {
        if let Some(field) = fields.iter().find(|field| field.key == member.key) {
            return Some(field);
        }
        let key = member.key.clone();
        if path.is_empty() && (key == "$schema" || key.starts_with("//")) {
            return None;
        }
        let near = nearest(&key, fields.iter().map(|field| field.key))
            .and_then(|near| fields.iter().find(|field| field.key == near));
        let guarded = GUARDS.contains(&path.split('.').next().unwrap_or_default());
        let protects = |field: &Field| {
            path.starts_with("mcpServers.") && field.key.ends_with("abledTools")
                || self.loose && field.key.starts_with("disallowed")
                || field.who != Who::Trusted && (guarded || path.is_empty() && GUARDS.contains(&field.key))
        };
        let shown = clean(&key);
        if let Some(field) = near.filter(|field| protects(field)) {
            let message =
                format!("`{shown}` isn't a setting. It is read as `{}`. Please correct it.", field.key);
            let severity =
                if self.origin.level == Level::Company { Severity::Unsafe } else { Severity::Warning };
            self.report(severity, member.line, message);
            return Some(field);
        }
        if self.foreign {
            // What another program has beside its rules is none of our business. What stands among them, or is a rule in the
            // wrong place, was meant to refuse something.
            let place = if path == "permissions" { Some("isn't a setting in `permissions`") } else { None };
            let misplaced = path.is_empty().then(|| guard_with(&key)).flatten();
            let misplaced =
                misplaced.filter(|guard| *guard == "permissions").map(|_| "belongs inside `permissions`");
            if let Some(why) = place.or(misplaced) {
                let message = format!("`{shown}` {why}, so it has no effect.");
                self.report(Severity::Gap, member.line, message);
            }
            return None;
        }
        if self.loose {
            // Heads of files are shared with other programs, which have keys of their own.
            let hint = near
                .map_or("It means nothing here.".into(), |field| format!("Did you mean `{}`?", field.key));
            self.report(Severity::Hint, member.line, format!("`{shown}` isn't a key of ours. {hint}"));
            return None;
        }
        let elsewhere = path.is_empty().then(|| guard_with(&key)).flatten();
        let unsafe_here = guarded || elsewhere.is_some() || self.origin.level == Level::Company;
        let hint = match (near, elsewhere) {
            (Some(field), _) => format!("Did you mean `{}`?", field.key),
            (None, Some(guard)) => format!("It belongs inside `{guard}`."),
            (None, None) => "It is ignored.".into(),
        };
        let place = if path.is_empty() { String::new() } else { format!(" in `{path}`") };
        // A field of another tool in somebody's skill or plugin is nothing to hear at every start.
        let is_theirs = near.is_none() && (self.loose || self.origin.level == Level::Plugin);
        let severity = match (unsafe_here, is_theirs) {
            (true, _) => Severity::Unsafe,
            (false, true) => Severity::Hint,
            (false, false) => Severity::Warning,
        };
        self.report(severity, member.line, format!("`{shown}` isn't a setting{place}. {hint}"));
        None
    }

    fn may_set(&mut self, field: &Field, key: &str, member: &Member) -> bool {
        let level = self.origin.level;
        let (fine, only) = match field.who {
            Who::Company => (level == Level::Company, "Only your company's managed.json can set this."),
            Who::Person => (!level.is_project(), "A project can't set this. Put it in your own settings."),
            Who::Anyone | Who::Trusted => (true, ""),
        };
        if !fine && !self.foreign {
            self.report(Severity::Warning, member.line, format!("`{key}` is ignored here. {only}"));
        }
        fine
    }

    pub fn value(&mut self, node: Node, shape: &'static Shape, key: &str, who: Who) -> Option<Node> {
        let node = if self.loose { loosen(node, shape) } else { node };
        let wanted = match (&node.kind, shape) {
            (_, Shape::Any) | (Kind::Bool(_), Shape::Bool) | (Kind::Text(_), Shape::Text) => {
                return Some(node);
            }
            (Kind::Number(number), Shape::Whole(least)) => match number.as_u64() {
                Some(value) if value >= *least => return Some(node),
                _ => "a whole number",
            },
            (Kind::Number(number), Shape::Number) if number.as_f64().is_some_and(|value| value >= 0.0) => {
                return Some(node);
            }
            (Kind::Text(text), Shape::Whole(_) | Shape::Number) => match text.trim().parse() {
                Ok(number) => {
                    return self.value(Node { kind: Kind::Number(number), ..node }, shape, key, who);
                }
                Err(_) => "a number",
            },
            (Kind::Text(_) | Kind::Bool(_), Shape::Choice(choices)) => match choose(&node.kind, choices) {
                Some(name) => return Some(Node { kind: Kind::Text(name.into()), ..node }),
                None => {
                    let words: Vec<_> = choices.iter().map(|choice| choice.name).collect();
                    self.wrong(&node, key, who, &format!("one of {}", words.join(", ")));
                    return None;
                }
            },
            (Kind::Object(_), Shape::Object(fields)) => return Some(self.object(node, fields, key)),
            // `["a", "b"]`, or one name alone, where nothing else is said about them.
            (Kind::List(_) | Kind::Text(_), Shape::Names(_)) => return Some(self.names(node, key, who)),
            (Kind::Object(_), Shape::Map(item) | Shape::Names(item)) => {
                let Kind::Object(members) = node.kind else { return None };
                let kept = members.into_iter().filter_map(|member| {
                    let before = self.wrong;
                    let line = member.line;
                    let value = self.value(member.value, item, &join(key, &clean(&member.key)), who)?;
                    // A server without the arguments somebody wrote is another server.
                    if key == "mcpServers" && self.wrong > before {
                        let message = format!(
                            "The server `{}` is left out until this is corrected.",
                            clean(&member.key)
                        );
                        self.report(Severity::Warning, line, message);
                        return None;
                    }
                    Some(Member { value, ..member })
                });
                return Some(Node { kind: Kind::Object(kept.collect()), ..node });
            }
            (Kind::List(_), Shape::List(item)) => {
                let Kind::List(items) = node.kind else { return None };
                let kept = items.into_iter().filter_map(|value| {
                    // A list in a list is a mistake, and no text in brackets.
                    if matches!((&value.kind, item), (Kind::List(_), Shape::Text)) {
                        self.wrong(&value, key, who, "text in double quotes");
                        return None;
                    }
                    self.value(value, item, key, who)
                });
                let kept = kept.collect();
                return Some(Node { kind: Kind::List(kept), ..node });
            }
            // One thing where a list belongs is a list of one: `"deny": "Read(.env)"`.
            (Kind::Text(_), Shape::List(Shape::Text | Shape::Choice(_))) => {
                let Shape::List(item) = shape else { return None };
                let (start, end, line, source) = (node.start, node.end, node.line, node.source);
                let item = self.value(node, item, key, who)?;
                return Some(Node { kind: Kind::List(vec![item]), start, end, line, source });
            }
            (_, Shape::Whole(_)) => "a whole number",
            (_, Shape::Number) => "a number",
            (_, Shape::Bool) => "true or false",
            (_, Shape::Text) => "text in double quotes",
            (_, Shape::Choice(_)) => "one word",
            (_, Shape::List(_)) => "a list, `[ … ]`",
            (_, Shape::Names(_)) => "a list of names, or an object, `{ … }`",
            (_, Shape::Map(_) | Shape::Object(_)) => "an object, `{ … }`",
        };
        self.wrong(&node, key, who, wanted);
        None
    }

    /// A list of names as the object it stands for.
    fn names(&mut self, node: Node, key: &str, who: Who) -> Node {
        let around = Node { kind: Kind::Object(Vec::new()), ..node };
        let items = match node.kind {
            Kind::List(items) => items,
            kind => vec![Node { kind, ..around }],
        };
        let mut members: Vec<Member> = Vec::with_capacity(items.len());
        for item in items {
            let Kind::Text(name) = &item.kind else {
                self.wrong(&item, key, who, "a list of names");
                continue;
            };
            if !members.iter().any(|there| there.key == *name) {
                let (key, start, line) = (name.clone(), item.start, item.line);
                members.push(Member {
                    key,
                    start,
                    line,
                    value: Node { kind: Kind::Object(Vec::new()), ..item },
                });
            }
        }
        Node { kind: Kind::Object(members), ..around }
    }

    fn wrong(&mut self, node: &Node, key: &str, who: Who, wanted: &str) {
        self.wrong += 1;
        let is = match &node.kind {
            Kind::Text(text) if text.chars().count() <= 40 => format!("\"{}\"", clean(text)),
            Kind::Bool(value) => value.to_string(),
            Kind::Number(value) => value.to_string(),
            _ => node.kind_name().into(),
        };
        let guarded = GUARDS.contains(&key.split('.').next().unwrap_or_default());
        // Losing a permission is safe. Losing a refusal, or the mode a person chose, is not.
        let unsafe_here = guarded && (who != Who::Trusted || key == "permissions.defaultMode");
        let severity = if unsafe_here { Severity::Unsafe } else { Severity::Warning };
        self.report(
            severity,
            node.line,
            format!("`{key}` should be {wanted}, but it is {is}. It is ignored."),
        );
    }

    /// Holds back what a project may set only once the person said yes to it: each list item,
    /// variable, server or hook by itself.
    fn gate(&mut self, node: Node, field: &'static Field, key: &str) -> Option<Node> {
        let Some(trust) =
            self.trust.filter(|_| !self.whole && field.who == Who::Trusted && self.origin.level.is_project())
        else {
            return Some(node);
        };
        if field.merge.closed().is_some_and(|closed| node.kind == Kind::Bool(closed)) {
            return Some(node);
        }
        Some(match (node.kind, &field.shape) {
            // Its own fields were checked one by one.
            (kind, _) if is_group(field) => Node { kind, ..node },
            (Kind::Object(members), Shape::Map(item) | Shape::Names(item)) => {
                let kept = members.into_iter().filter_map(|member| {
                    let key = join(key, &clean(&member.key));
                    let value = match (member.value.kind, item) {
                        (Kind::List(items), Shape::List(_)) => {
                            let kept =
                                items.into_iter().filter(|item| self.passes(trust, &key, item)).collect();
                            Node { kind: Kind::List(kept), ..member.value }
                        }
                        (kind, _) => {
                            let value = Node { kind, ..member.value };
                            if !self.passes(trust, &key, &value) {
                                return None;
                            }
                            value
                        }
                    };
                    Some(Member { value, ..member })
                });
                Node { kind: Kind::Object(kept.collect()), ..node }
            }
            (Kind::List(items), _) => {
                let kept = items.into_iter().filter(|item| self.passes(trust, key, item)).collect();
                Node { kind: Kind::List(kept), ..node }
            }
            (kind, _) => {
                let node = Node { kind, ..node };
                if !self.passes(trust, key, &node) {
                    return None;
                }
                node
            }
        })
    }

    fn passes(&mut self, trust: &Trust, key: &str, node: &Node) -> bool {
        let fingerprint = fingerprint(key, node);
        if trust.has(&fingerprint) {
            return true;
        }
        let (kind, name) = key.split_once('.').unwrap_or((key, key));
        self.held.push(HeldBack {
            kind: kind.into(),
            name: name.into(),
            what: what(node),
            origin: Origin { line: node.line, ..self.origin.clone() },
            fingerprint,
            lines: lines_in(key, node),
            ..HeldBack::default()
        });
        false
    }

    pub fn report(&mut self, severity: Severity, line: u32, message: String) {
        self.problems.push(Problem { severity, origin: Origin { line, ..self.origin.clone() }, message });
    }
}

/// Settings that only stand together, so that each is judged by itself.
fn is_group(field: &Field) -> bool {
    matches!(field.shape, Shape::Object(_)) && field.merge == Merge::Join
}

/// The command lines of a hook, a server or the status line, to find the files behind them.
fn lines_in(key: &str, node: &Node) -> Vec<Line> {
    let value = node.to_value();
    match key.split('.').next().unwrap_or_default() {
        "hooks" => {
            let group: HookGroup = serde_json::from_value(value).unwrap_or_default();
            group.hooks.iter().flat_map(lines_of_hook).collect()
        }
        "mcpServers" => lines_of_server(&serde_json::from_value::<McpEntry>(value).unwrap_or_default()),
        "env" => value.as_str().map(line_of_variable).into_iter().collect(),
        "statusLine" => {
            let command = value["command"].as_str().map(str::to_owned);
            command.map(|text| line_of_status(&text)).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

pub(crate) fn fields_of(shape: &Shape) -> &'static [Field] {
    match shape {
        Shape::Object(fields) => fields,
        _ => &[],
    }
}

/// What something from a project would do, for the question whether to trust it.
fn what(node: &Node) -> String {
    let mut lines = Vec::new();
    commands(node, &mut lines);
    let text = if lines.is_empty() {
        match &node.kind {
            Kind::Text(text) => text.clone(),
            _ => node.to_value().to_string(),
        }
    } else {
        lines.join("; ")
    };
    // Cut after hiding, so that a cut can't make a key too short to be noticed.
    let text = clean(&text);
    match text.char_indices().nth(400) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

fn commands(node: &Node, out: &mut Vec<String>) {
    match &node.kind {
        Kind::Object(members) => {
            let text = |key: &str| match node.get(key).map(|node| &node.kind) {
                Some(Kind::Text(text)) => Some(text.clone()),
                _ => None,
            };
            if let Some(command) = text("command").or_else(|| text("url")).or_else(|| text("prompt")) {
                let args = node.get("args").and_then(|args| match &args.kind {
                    Kind::List(items) => Some(
                        items
                            .iter()
                            .filter_map(|item| match &item.kind {
                                Kind::Text(text) => Some(format!(" {text}")),
                                _ => None,
                            })
                            .collect::<String>(),
                    ),
                    _ => None,
                });
                out.push(format!("{command}{}", args.unwrap_or_default()));
            }
            members
                .iter()
                .filter(|member| member.key == "hooks")
                .for_each(|member| commands(&member.value, out));
        }
        Kind::List(items) => items.iter().for_each(|item| commands(item, out)),
        _ => {}
    }
}

/// Text from a file, made safe to show: no secrets, no control or hidden characters.
pub fn clean(text: &str) -> String {
    hide_secrets(text).chars().map(|letter| if is_hidden(letter) { '\u{fffd}' } else { letter }).collect()
}

/// Characters that nobody can see and that can say something else than what is shown.
pub(crate) fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}')
}

fn choose(kind: &Kind, choices: &[Choice]) -> Option<&'static str> {
    let word = match kind {
        Kind::Bool(true) => "on",
        Kind::Bool(false) => "off",
        Kind::Text(text) => text.trim(),
        _ => return None,
    };
    let is = |known: &str| known.eq_ignore_ascii_case(word);
    choices
        .iter()
        .find(|choice| is(choice.name) || choice.also.iter().any(|also| is(also)))
        .map(|choice| choice.name)
}

/// Gives a front matter value the kind the field wants.
fn loosen(node: Node, shape: &Shape) -> Node {
    let kind = match (&node.kind, shape) {
        (Kind::Text(text), Shape::Bool) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => Kind::Bool(true),
            "false" | "no" | "off" => Kind::Bool(false),
            _ => return node,
        },
        (Kind::Text(text), Shape::List(_)) => Kind::List(
            split_list(text)
                .into_iter()
                .map(|part| Node { kind: Kind::Text(part), ..node.clone() })
                .collect(),
        ),
        // `argument-hint: [file]` is meant as text.
        (Kind::List(items), Shape::Text) => {
            let words: Vec<String> = items
                .iter()
                .filter_map(|item| match &item.kind {
                    Kind::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            Kind::Text(format!("[{}]", words.join(", ")))
        }
        _ => return node,
    };
    Node { kind, ..node }
}

/// Splits at commas, but not inside brackets: `Bash(a, b), src/*.{ts,tsx}` has two parts.
pub(crate) fn split_list(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0i32;
    for letter in text.chars() {
        match letter {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        match parts.last_mut() {
            Some(_) if letter == ',' && depth <= 0 => parts.push(String::new()),
            Some(part) => part.push(letter),
            None => {}
        }
    }
    parts.into_iter().map(|part| part.trim().to_owned()).filter(|part| !part.is_empty()).collect()
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_owned() } else { format!("{path}.{key}") }
}

/// What takes a mode away in Claude Code, under our name for it.
fn with_our_locks(mut root: Node) -> Node {
    let from = root.clone();
    take_locks(&mut root, &from);
    for (path, _) in LOCKS {
        take(&mut root, &path.join("."));
    }
    root
}

/// The part with refusals that has this key, for a refusal written one level too high.
fn guard_with(key: &str) -> Option<&'static str> {
    fields_of(&Settings::SHAPE).iter().filter(|field| GUARDS.contains(&field.key)).find_map(|field| {
        let keys =
            fields_of(&field.shape).iter().filter(|field| field.who != Who::Trusted).map(|field| field.key);
        nearest(key, keys).map(|_| field.key)
    })
}

/// The known word that is probably meant.
pub(crate) fn nearest<'w>(word: &str, known: impl Iterator<Item = &'w str>) -> Option<&'w str> {
    let word = word.to_lowercase();
    if word.len() > 64 {
        return None;
    }
    known
        .map(|other| (distance(&word, &other.to_lowercase()), other))
        .filter(|(distance, other)| {
            *distance <= (other.chars().count().min(word.chars().count()) / 3).clamp(1, 3) && other.len() > 2
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, other)| other)
}

/// How many letters are wrong, missing, too many or swapped.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let change = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(rows[i - 1][j] + 1).min(rows[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_near_word_is_found_and_a_far_one_is_not() {
        let known = ["deny", "allow", "ask", "defaultMode", "permissions"];
        for (word, meant) in [
            ("dney", Some("deny")),
            ("Deny", Some("deny")),
            ("permisions", Some("permissions")),
            ("default_mode", Some("defaultMode")),
            ("aks", Some("ask")),
            ("forbid", None),
            ("x", None),
        ] {
            assert_eq!(nearest(word, known.into_iter()), meant, "{word}");
        }
    }

    #[test]
    fn lists_with_commas_respect_brackets() {
        assert_eq!(
            split_list("Read, Bash(a, b), src/*.{ts,tsx}, "),
            ["Read", "Bash(a, b)", "src/*.{ts,tsx}"]
        );
    }
}
