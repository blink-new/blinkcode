//! A `curl` example from the documentation of a server: where it is, what it speaks, its key and a model. Nothing is
//! run and no file is opened, whatever stands in it.

use std::collections::BTreeMap;

use blinkcode_account::Environment;
use blinkcode_models::{Endpoint, Format, Key as KeyOf, look::Asked};
use blinkcode_protocol::Secret;
use serde_json::Value;
use url::Url;

use super::{
    address::{self, is_name_of_a_key},
    shell,
};

/// What it says. What it doesn't say is asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub address: Url,
    /// By the route behind the address.
    pub format: Option<Format>,
    pub key: Key,
    /// Where the key isn't in one of the two usual headers.
    pub key_header: Option<String>,
    /// Others that the server may want.
    pub headers: BTreeMap<String, String>,
    pub model: Option<String>,
    /// What was left out, each in a sentence.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Key {
    /// Nothing was said about one, or only `YOUR_API_KEY`.
    #[default]
    Unknown,
    /// In this variable.
    Variable(String),
    Given(Secret),
}

/// An example in words.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub address: String,
    /// `key from $LLM_KEY, model qwen3`
    pub about: String,
    pub warnings: Vec<String>,
}

/// Starts of variables with keys that no server of models should get.
const ELSEWHERE: [(&str, &str); 4] =
    [("AWS_", "AWS"), ("GITHUB_", "GitHub"), ("GH_", "GitHub"), ("BLINK_", "Blink")];

const ROUTES: [(&str, Option<Format>); 4] = [
    ("/chat/completions", Some(Format::Chat)),
    ("/responses", Some(Format::Responses)),
    ("/messages", Some(Format::Messages)),
    ("/models", None),
];
const NO_ADDRESS: &str = "There is no address in this curl example. Copy all of its lines.";
/// The program sets these itself.
const OURS: [&str; 7] =
    ["content-type", "content-length", "host", "connection", "user-agent", "anthropic-version", "accept"];
/// Short options with a value. Any other letter stands alone.
const SHORT: &str = "AbcCdDeEFhHKmoPQrtTuUwxXyYz";
/// Long ones whose value could be taken for the address.
const LONG: [&str; 20] = [
    "proxy",
    "preproxy",
    "referer",
    "output",
    "cacert",
    "capath",
    "cert",
    "key",
    "resolve",
    "connect-to",
    "config",
    "user-agent",
    "cookie",
    "cookie-jar",
    "dump-header",
    "write-out",
    "form",
    "max-time",
    "connect-timeout",
    "retry",
];

impl Example {
    /// An address alone says nothing else.
    pub fn at(address: Url) -> Self {
        Self {
            address,
            format: None,
            key: Key::Unknown,
            key_header: None,
            headers: BTreeMap::new(),
            model: None,
            notes: Vec::new(),
        }
    }

    /// For a look at what is there. A header whose variable isn't set is left out.
    pub fn asked(&self, key: Option<Secret>, environment: &Environment) -> Asked {
        let filled = |(name, value): (&String, &String)| {
            let names = variables_in(value);
            let value = names.iter().try_fold(value.clone(), |text, name| {
                Some(text.replace(&format!("${{{name}}}"), environment.get(name)?))
            })?;
            Some((name.clone(), value))
        };
        Asked {
            base_url: self.address.clone(),
            key,
            key_header: self.key_header.clone(),
            headers: self.headers.iter().filter_map(filled).collect(),
            query: self.address.query_pairs().into_owned().collect(),
            format: self.format,
        }
    }

    /// Where it goes and what goes along, before anything is sent. Nothing of a key is in it.
    pub fn shown(&self, environment: &Environment) -> Shown {
        let of = |name: &String| match environment.get(name) {
            Some(_) => format!("${name}"),
            None => format!("${name}, which isn't set"),
        };
        let mut about = vec![match &self.key {
            Key::Unknown => "no key in it".to_owned(),
            Key::Given(_) => "key pasted, not shown".to_owned(),
            Key::Variable(name) => format!("key from {}", of(name)),
        }];
        let address = self.address.as_str().replace("%7B", "{").replace("%7D", "}");
        let others = self.headers.iter().flat_map(|(header, value)| {
            variables_in(value).into_iter().map(move |name| (header.clone(), name))
        });
        let others: Vec<(String, String)> = others.collect();
        about.extend(others.iter().map(|(header, name)| format!("{header} from {}", of(name))));
        about.extend(self.model.iter().map(|model| format!("model {model}")));
        let key = match &self.key {
            Key::Variable(name) => Some(name.clone()),
            _ => None,
        };
        let host = self.address.host_str().unwrap_or_default();
        let names = key.into_iter().chain(others.into_iter().map(|(_, name)| name));
        let names = names.chain(variables_in(&address));
        let warnings = names.filter(|name| environment.get(name).is_some()).filter_map(|name| {
            let whose = belongs_to_another(&name, host)?;
            Some(format!("${name} is your key for {whose}. It would go to {host}."))
        });
        Shown { address, about: about.join(", "), warnings: warnings.collect() }
    }

    /// A text with a whole command in it, and perhaps lines around it.
    pub fn read(text: &str, environment: &Environment) -> Result<Self, String> {
        // What people copy from a page may still have the marks around the code.
        let lines = text.lines().filter(|line| !line.trim_start().starts_with("```"));
        let text = lines.collect::<Vec<_>>().join("\n");
        let mut set = BTreeMap::new();
        for command in shell::commands(&text) {
            let words = &command.words;
            assignments(words, &mut set);
            let is_curl =
                |word: &String| matches!(word.rsplit(['/', '\\']).next(), Some("curl" | "curl.exe"));
            if let Some(at) = words.iter().position(is_curl) {
                return of_command(&words[at + 1..], command.input.as_deref(), &set, environment);
            }
        }
        Err(NO_ADDRESS.into())
    }

    /// What stands behind `curl` on a command line. The shell has filled in its variables.
    pub fn of_words(words: &[String], environment: &Environment) -> Result<Self, String> {
        of_command(words, None, &BTreeMap::new(), environment)
    }

    fn take_header(&mut self, name: &str, value: &str) {
        let (small, value) = (name.trim().to_lowercase(), with_our_variables(value.trim()));
        if OURS.contains(&small.as_str()) || value.is_empty() {
            return;
        }
        if small == "authorization" {
            match value.split_once(char::is_whitespace) {
                Some((kind, key)) if kind.eq_ignore_ascii_case("bearer") => self.key = key_from(key),
                // The shell had nothing for the variable.
                None if value.eq_ignore_ascii_case("bearer") => {}
                _ => self.notes.push(
                    "Its Authorization header has no Bearer key and was left out. `headersHelper` in your settings \
                     names a command that prints headers."
                        .into(),
                ),
            }
        } else if small == "x-api-key" {
            self.key = key_from(&value);
        } else if is_name_of_a_key(&small) {
            let name = name.trim();
            let bearer = value.split_once(' ').filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer"));
            let (header, key) = bearer
                .map_or_else(|| (name.to_owned(), &*value), |(kind, key)| (format!("{name}: {kind}"), key));
            if self.key == Key::Unknown {
                (self.key, self.key_header) = (key_from(key), Some(header));
            } else if value.contains("${") {
                // A second one. Only the name of its variable gets into the settings.
                self.headers.insert(name.into(), value);
            } else {
                self.notes.push(format!("The header {name} can hold a secret and was left out."));
            }
        } else if address::is_a_key(&value) {
            self.notes.push(format!("The header {} holds a key and was left out.", name.trim()));
        } else if value.contains("${") || !is_stand_in(&value.replace(' ', "")) {
            self.headers.insert(name.trim().into(), value);
        }
    }
}

fn of_command(
    words: &[String],
    input: Option<&str>,
    set: &BTreeMap<String, String>,
    environment: &Environment,
) -> Result<Example, String> {
    let mut request = Request::default();
    request.take(words, input);
    let typed = request.addresses.first().or(request.bare.first()).ok_or(NO_ADDRESS)?;
    let typed = filled(typed, set, environment)?;
    if let Some(blank) = stand_in_of(&typed) {
        return Err(format!("This curl example has {blank} in its address. Put your own name there."));
    }
    let (address, key) = address::split(&typed)?;
    let route = ROUTES.iter().find(|(route, _)| address.path().trim_end_matches('/').ends_with(route));
    if route.is_none() && (request.has_body || request.is_post) {
        return Err(format!(
            "This curl example isn't a conversation with a model: it goes to {}. Copy the one for chat completions, \
             responses or messages.",
            address.path()
        ));
    }
    let mut example = Example { format: route.and_then(|(_, format)| *format), ..Example::at(address) };
    if let Some((place, value)) = key {
        example.key = key_from(&with_our_variables(&value));
        example.notes.push(format!("Its key stood in {place} of the address, and goes in a header now."));
    }
    // The key is in one of the two usual ones, whatever stands before them.
    let is_usual = |name: &str| ["authorization", "x-api-key"].contains(&name.trim().to_lowercase().as_str());
    let (usual, others): (Vec<_>, Vec<_>) = request.headers.iter().partition(|(name, _)| is_usual(name));
    for (name, value) in usual.into_iter().chain(others) {
        example.take_header(name, value);
    }
    let body: Option<Value> = serde_json::from_str(request.body.trim()).ok();
    let named = body.as_ref().and_then(|body| body.get("model")?.as_str().map(str::to_owned));
    if let Some(model) = named.or_else(|| model_in(&request.body)) {
        let model = with_set(&with_our_variables(&model), set);
        let is_one = !model.is_empty() && !model.contains(char::is_whitespace) && !model.contains("${");
        example.model = Some(model).filter(|model| is_one && !is_stand_in(model));
    }
    // A key that was set in the lines before is as good as one in the header.
    if let Key::Variable(name) = &example.key
        && let Some(value) = set.get(name)
        && let given @ Key::Given(_) = key_from(value)
    {
        example.key = given;
    }
    example.notes.extend(request.notes);
    Ok(example)
}

/// `export NAME=value`, `NAME=value`, `set NAME=value` and `$env:NAME = "value"`.
fn assignments(words: &[String], set: &mut BTreeMap<String, String>) {
    if let [name, sign, value, ..] = words
        && sign == "="
        && let Some(name) = name.strip_prefix("$env:")
    {
        set.insert(name.into(), value.clone());
    }
    for word in words {
        let Some((name, value)) = word.split_once('=') else { continue };
        if !name.is_empty() && name_at(name) == name {
            set.insert(name.into(), value.into());
        }
    }
}

/// One can be set with another one in it: `URL="https://llm.example.com/$ACCOUNT/v1"`.
fn with_set(text: &str, set: &BTreeMap<String, String>) -> String {
    const MOST_IN_EACH_OTHER: usize = 3;
    (0..MOST_IN_EACH_OTHER).fold(text.to_owned(), |text, _| {
        set.iter().fold(text, |text, (name, value)| {
            text.replace(&format!("${{{name}}}"), &with_our_variables(value))
        })
    })
}

/// An address whose variables were set just before, or in this shell.
fn filled(text: &str, set: &BTreeMap<String, String>, environment: &Environment) -> Result<String, String> {
    let (mut text, mut from) = (with_set(&with_our_variables(text), set), 0);
    while let Some(start) = text[from..].find("${").map(|at| from + at) {
        let Some(length) = text[start..].find('}') else { break };
        let name = text[start + 2..start + length].to_owned();
        // One that holds a key must not get into an address.
        let is_open = |value: &&str| !is_name_of_a_key(&name) && !address::is_a_key(value);
        let value = environment.get(&name).filter(is_open);
        match value {
            Some(value) => text.replace_range(start..=start + length, value),
            None if text[..start].contains('?') => from = start + length,
            None => {
                let words = "which isn't set or holds a key";
                return Err(format!("The address in this curl example has ${name} in it, {words}."));
            }
        }
    }
    Ok(text)
}

/// Whose key a variable holds by its name, when that isn't who is at this host.
fn belongs_to_another(name: &str, host: &str) -> Option<String> {
    let has_it =
        |one: &&Endpoint| matches!(&one.key, KeyOf::Env(names) if names.iter().any(|own| own == name));
    let mut whose = Endpoint::presets().iter().filter(has_it).peekable();
    if let Some(first) = whose.peek().map(|one| one.title().to_owned()) {
        let is_here = |one: &Endpoint| {
            Url::parse(&one.base_url).is_ok_and(|url| url.host_str().is_some_and(|own| own == host))
        };
        return (!whose.any(is_here)).then_some(first);
    }
    ELSEWHERE.iter().find(|(start, _)| name.starts_with(start)).map(|(_, whose)| (*whose).to_owned())
}

/// The names in `${NAME}`.
fn variables_in(text: &str) -> Vec<String> {
    let names = text.split("${").skip(1).filter_map(|rest| rest.split_once('}'));
    names.map(|(name, _)| name.to_owned()).collect()
}

/// From a body that isn't quite JSON, as in an example with `...` in it.
fn model_in(body: &str) -> Option<String> {
    let after = body.split("\"model\"").nth(1)?.trim_start().strip_prefix(':')?.trim_start();
    Some(after.strip_prefix('"')?.split('"').next()?.to_owned())
}

/// `$NAME`, `%NAME%` and `$env:NAME` become `${NAME}`.
fn with_our_variables(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['$', '%']) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        let (sign, after) = from.split_at(1);
        let after_env = after.strip_prefix("env:").unwrap_or(after);
        let name = name_at(after_env);
        if sign == "$" && !name.is_empty() {
            out.push_str(&format!("${{{name}}}"));
            rest = &after_env[name.len()..];
        } else if sign == "%" && !name.is_empty() && after[name.len()..].starts_with('%') {
            out.push_str(&format!("${{{name}}}"));
            rest = &after[name.len() + 1..];
        } else if sign == "$" && after.starts_with('{') {
            let end = from.find('}').map_or(from.len(), |end| end + 1);
            out.push_str(&from[..end].replace("${env:", "${"));
            rest = &from[end..];
        } else {
            out.push_str(sign);
            rest = after;
        }
    }
    out + rest
}

/// The name of a variable at the start of a text.
fn name_at(text: &str) -> &str {
    if text.starts_with(|letter: char| letter.is_ascii_digit()) {
        return "";
    }
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    &text[..text.find(|letter| !is_part(letter)).unwrap_or(text.len())]
}

fn key_from(text: &str) -> Key {
    let text = with_our_variables(text.trim());
    let variable = text.strip_prefix("${").and_then(|text| text.strip_suffix('}'));
    match variable {
        Some(name) if !name.is_empty() && name_at(name) == name => Key::Variable(name.into()),
        _ if text.contains("${") || text.contains("$(") || is_stand_in(&text) => Key::Unknown,
        _ => Key::Given(Secret::new(text)),
    }
}

/// Whether a documentation means "put yours here".
fn is_stand_in(text: &str) -> bool {
    let small = text.to_lowercase();
    let is_shouted = text.contains('_')
        && !text.contains(|letter: char| letter.is_ascii_lowercase() || letter.is_whitespace());
    let marks = ["<", ">", "{", "}", "...", "…", "xxx", "***", "your", "api_key", "api-key", "apikey", " "];
    // What people write for a server that asks for no key.
    let nothing =
        ["", "empty", "none", "no-key", "not-needed", "dummy", "ollama", "lm-studio", "key", "token"];
    is_shouted || marks.iter().any(|mark| small.contains(mark)) || nothing.contains(&small.as_str())
}

/// `YOUR-RESOURCE`, `<region>` or `{account}` in the host or the path.
fn stand_in_of(text: &str) -> Option<String> {
    let address = text.split('?').next().unwrap_or_default();
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    let is_blank = |part: &&str| {
        let small = part.to_lowercase();
        part.contains(['<', '{'])
            || small.starts_with("your-")
            || small.starts_with("your_")
            || (part.contains('_') && is_stand_in(part))
    };
    address.split(['/', '.', ':']).find(is_blank).map(str::to_owned)
}

#[derive(Default)]
struct Request {
    addresses: Vec<String>,
    /// Words that could be the address when none says `http`.
    bare: Vec<String>,
    headers: Vec<(String, String)>,
    body: String,
    has_body: bool,
    is_post: bool,
    notes: Vec<String>,
}

impl Request {
    fn take(&mut self, words: &[String], input: Option<&str>) {
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if let Some(long) = word.strip_prefix("--") {
                let (name, own) = long.split_once('=').map_or((long, None), |(name, own)| (name, Some(own)));
                let has_value = ["header", "url", "request", "user", "json"].contains(&name)
                    || name.starts_with("data")
                    || LONG.contains(&name);
                let value = own.or_else(|| has_value.then(|| words.next().map(String::as_str)).flatten());
                self.option(name, value.unwrap_or_default(), input);
            } else if let Some(letters) = word.strip_prefix('-').filter(|letters| !letters.is_empty()) {
                for (at, letter) in letters.char_indices() {
                    let own = &letters[at + letter.len_utf8()..];
                    if !SHORT.contains(letter) {
                        self.option(&letter.to_string(), "", input);
                        continue;
                    }
                    let value = if own.is_empty() { words.next().map_or("", String::as_str) } else { own };
                    self.option(&letter.to_string(), value, input);
                    break;
                }
            } else if word.contains("://") {
                self.addresses.push(word.clone());
            } else if word.contains(['.', ':', '$']) {
                self.bare.push(word.clone());
            }
        }
    }

    fn option(&mut self, name: &str, value: &str, input: Option<&str>) {
        match name {
            "H" | "header" => {
                if let Some((name, value)) = value.split_once(':') {
                    self.headers.push((name.into(), value.into()));
                }
            }
            "url" => self.addresses.insert(0, value.into()),
            "X" | "request" => self.is_post = value.eq_ignore_ascii_case("post"),
            "F" | "form" => self.has_body = true,
            "u" | "user" => {
                let words = "Its name and password (-u) were left out. `headersHelper` in your settings names a \
                             command that prints headers.";
                self.notes.push(words.into());
            }
            "k" | "insecure" => {
                let words = "It doesn't check the certificate (-k), and Blink Code always does. For one of your own \
                             company, set NODE_EXTRA_CA_CERTS to its file.";
                self.notes.push(words.into());
            }
            _ if matches!(name, "d" | "json") || name.starts_with("data") => {
                self.has_body = true;
                match value {
                    "@-" => self.body.push_str(input.unwrap_or_default()),
                    // The example may come from anywhere, so no file is opened.
                    _ if value.starts_with('@') => {}
                    _ => self.body.push_str(value),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Example, String> {
        Example::read(text, &Environment::default())
    }

    /// As they stand in the public documentation of 24 providers.
    #[test]
    fn examples_of_real_providers_are_read_as_they_stand() {
        let table = include_str!("examples.txt").replace('\r', "");
        let mut count = 0;
        for example in table.split("\n### ").skip(1) {
            let (head, text) = example.split_once('\n').unwrap();
            let columns: Vec<&str> = head.split('|').map(str::trim).collect();
            let [name, _, address, format, key, model, header] = columns[..] else { panic!("{head}") };
            let Ok(read) = read(text) else { panic!("{name}: {:?}", read(text)) };
            let route = match format {
                "chat" => "/chat/completions",
                "" => "/models",
                other => &format!("/{other}"),
            };
            assert_eq!(read.address.as_str(), format!("{address}{route}"), "{name}");
            let said = read.format.map(|format| serde_json::to_value(format).unwrap());
            assert_eq!(said, (!format.is_empty()).then(|| format.into()), "{name}");
            let expected = match key {
                "" | "needed" => Key::Unknown,
                variable => Key::Variable(variable.into()),
            };
            assert_eq!(read.key, expected, "{name}");
            assert_eq!(read.model.as_deref().unwrap_or_default(), model, "{name}");
            assert_eq!(read.key_header.as_deref().unwrap_or_default(), header, "{name}");
            count += 1;
        }
        assert!(count >= 24, "{count}");
    }

    #[test]
    fn a_key_is_found_wherever_it_stands_and_no_other_secret_is_kept() {
        let given = |key: &str| Key::Given(Secret::new(key));
        let at = "https://llm.example.com/v1/chat/completions";
        for (text, key, header) in [
            (format!("curl {at} -H 'Authorization: Bearer abc-1'"), given("abc-1"), None),
            (format!("curl {at} -H \"x-api-key: abc-1\""), given("abc-1"), None),
            (format!("curl {at} -H 'api-key: abc-1'"), given("abc-1"), Some("api-key")),
            (format!("curl '{at}?api_key=abc-1'"), given("abc-1"), None),
            (
                format!("export MINE=abc-1\ncurl {at} -H \"Authorization: Bearer $MINE\""),
                given("abc-1"),
                None,
            ),
            (format!("curl {at} -H \"Authorization: Bearer $MINE\""), Key::Variable("MINE".into()), None),
            (format!("curl {at} -H 'Authorization: Bearer '"), Key::Unknown, None),
            (format!("curl {at} -H 'Authorization: Bearer <token>'"), Key::Unknown, None),
            (format!("curl {at} -u me:abc-1"), Key::Unknown, None),
        ] {
            let read = read(&text).unwrap();
            assert_eq!((&read.key, read.key_header.as_deref()), (&key, header), "{text}");
            assert_eq!(read.address.as_str(), at, "{text}");
            assert!(read.headers.is_empty() && !read.notes.join("").contains("abc-1"), "{read:?}");
        }
        let two = format!("curl {at} -H 'x-api-key: abc-1' -H 'X-Session-Token: other' -H 'X-Team: blue'");
        let read = read(&two).unwrap();
        assert_eq!(read.headers, BTreeMap::from([("X-Team".to_owned(), "blue".to_owned())]));
        assert!(read.notes[0].contains("X-Session-Token") && !read.notes[0].contains("other"));
    }

    /// An example of a strange page can name any variable and any host.
    #[test]
    fn one_sees_which_key_would_go_where() {
        let set = |names: &[&str]| names.iter().map(|name| (*name, "value-1")).collect::<Environment>();
        let at = "https://llm.example.com/v1/chat/completions";
        let shown = |text: &str, environment: &Environment| {
            Example::read(text, environment).unwrap().shown(environment)
        };
        let example = |name: &str| {
            format!("curl {at} -H \"Authorization: Bearer ${name}\" -d '{{\"model\": \"qwen3\"}}'")
        };
        let own = shown(&example("LLM_KEY"), &set(&["LLM_KEY"]));
        assert_eq!((&*own.address, &*own.about), (at, "key from $LLM_KEY, model qwen3"));
        assert!(own.warnings.is_empty());
        let unset = shown(&example("LLM_KEY"), &set(&[]));
        assert_eq!(unset.about, "key from $LLM_KEY, which isn't set, model qwen3");
        for (name, whose) in
            [("OPENAI_API_KEY", "OpenAI"), ("AWS_SECRET_ACCESS_KEY", "AWS"), ("BLINK_API_KEY", "Blink")]
        {
            let words = format!("${name} is your key for {whose}. It would go to llm.example.com.");
            assert_eq!(shown(&example(name), &set(&[name])).warnings, [words]);
            let header = format!("curl {at} -H 'Authorization: Bearer abc-1' -H \"X-Team: ${name}\"");
            let hidden = shown(&header, &set(&[name]));
            assert!(hidden.about.contains(&format!("X-Team from ${name}")), "{hidden:?}");
            assert_eq!(hidden.warnings.len(), 1);
        }
        let home = "curl https://api.openai.com/v1/responses -H \"Authorization: Bearer $OPENAI_API_KEY\"";
        assert!(shown(home, &set(&["OPENAI_API_KEY"])).warnings.is_empty());
        // Nor is one filled into the address, or hidden behind its `?`.
        let set = set(&["AWS_SECRET_ACCESS_KEY"]);
        let path = "curl https://llm.example.com/$AWS_SECRET_ACCESS_KEY/v1/models";
        assert!(Example::read(path, &set).unwrap_err().contains("holds a key"));
        let query = shown("curl \"https://llm.example.com/v1/models?team=$AWS_SECRET_ACCESS_KEY\"", &set);
        assert!(
            query.about.contains("key from $AWS_SECRET_ACCESS_KEY") && query.warnings.len() == 1,
            "{query:?}"
        );
    }

    #[test]
    fn what_can_not_be_used_is_said() {
        for (text, words) in [
            ("curl -X POST -H 'a: b'", "no address"),
            ("curl https://YOUR-RESOURCE.example.com/v1/responses -d '{}'", "Put your own name there"),
            ("curl https://$MY_HOST/v1/responses -d '{}'", "$MY_HOST in it, which isn't set"),
            ("curl https://llm.example.com/v1/embeddings -d '{}'", "it goes to /v1/embeddings"),
        ] {
            let told = read(text).unwrap_err();
            assert!(told.contains(words), "{text}: {told}");
        }
    }
}
