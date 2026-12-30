//! An example request from a provider's documentation: `curl`, whole or as words.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Address, Key, Wish, key_from, only_variable, shell, with_our_variables};

/// Short options that take a value. A letter that is not here stands alone.
const SHORT: &str = "AbcCdDeEFhHKmoPQrtTuUwxXyYz";
/// Long ones whose value could be taken for the address.
const LONG: [&str; 20] = [
    "--proxy",
    "--preproxy",
    "--referer",
    "--output",
    "--cacert",
    "--capath",
    "--cert",
    "--key",
    "--resolve",
    "--connect-to",
    "--config",
    "--user-agent",
    "--cookie",
    "--cookie-jar",
    "--dump-header",
    "--write-out",
    "--form",
    "--max-time",
    "--connect-timeout",
    "--retry",
];

/// `None` when there is no `curl` in the text.
pub fn read(text: &str) -> Option<Result<Wish, String>> {
    if !text.contains("curl") {
        return None;
    }
    let mut set = BTreeMap::new();
    for command in shell::commands(text) {
        let words = &command.words;
        assignments(words, &mut set);
        let is_curl = |word: &String| matches!(word.rsplit(['/', '\\']).next(), Some("curl" | "curl.exe"));
        if let Some(at) = words.iter().position(is_curl) {
            return Some(from_command(&words[at + 1..], command.input.as_deref(), &set));
        }
    }
    None
}

/// What stood after `curl` on a command line. The shell has filled in the variables by then.
pub fn from_words(words: &[String]) -> Result<Wish, String> {
    from_command(words, None, &BTreeMap::new())
}

/// `export NAME=value`, `NAME=value`, `set NAME=value` and `$env:NAME = "value"`.
pub fn assignments(words: &[String], set: &mut BTreeMap<String, String>) {
    if let [name, sign, value, ..] = words
        && sign == "="
        && let Some(name) = name.strip_prefix("$env:")
    {
        set.insert(name.into(), value.clone());
    }
    for word in words {
        let Some((name, value)) = word.split_once('=') else { continue };
        if !name.is_empty() && super::name_at(name) == name {
            set.insert(name.into(), value.into());
        }
    }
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

fn from_command(
    words: &[String],
    input: Option<&str>,
    set: &BTreeMap<String, String>,
) -> Result<Wish, String> {
    let mut request = Request::default();
    request.take(words, input);
    let address = request.addresses.first().or(request.bare.first());
    let address = address.ok_or("This curl example has no address in it. Copy all of its lines.")?;
    let address = Address::read(&filled(address, set))?;
    if !address.has_route && (request.has_body || request.is_post) {
        return Err(format!(
            "This example isn't a conversation with a model: it goes to {}. Copy the one for chat completions, \
             responses or messages.",
            path_of(&address.base)
        ));
    }
    let mut wish = Wish::default();
    for (name, value) in &request.headers {
        wish.header(name, value);
    }
    address.put_into(&mut wish);
    let body: Option<Value> = serde_json::from_str(request.body.trim()).ok();
    let named = body.as_ref().and_then(|body| body.get("model")?.as_str().map(str::to_owned));
    if let Some(model) = named.or_else(|| model_in(&request.body)) {
        wish.model(&filled(&model, set));
    }
    // A key that was set in the lines before is as good as one in the header.
    if let Key::Variable(name) = &wish.key
        && let Some(value) = set.get(name)
        && let given @ Key::Given(_) = key_from(value)
    {
        wish.key = given;
    }
    wish.notes.extend(request.notes);
    Ok(wish)
}

/// An address or a model from a variable that was set just before.
fn filled(text: &str, set: &BTreeMap<String, String>) -> String {
    let text = with_our_variables(text);
    set.iter().fold(text, |text, (name, value)| text.replace(&format!("${{{name}}}"), value))
}

fn path_of(base: &str) -> &str {
    let rest = base.split_once("://").map_or(base, |(_, rest)| rest);
    rest.find('/').map_or("/", |at| &rest[at..])
}

/// From a body that is not quite JSON, as in an example with `...` in it.
fn model_in(body: &str) -> Option<String> {
    let after = body.split("\"model\"").nth(1)?.trim_start().strip_prefix(':')?.trim_start();
    let name = after.strip_prefix('"')?.split('"').next()?;
    Some(name.to_owned())
}

impl Request {
    fn take(&mut self, words: &[String], input: Option<&str>) {
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if let Some(long) = word.strip_prefix("--") {
                let (name, own) = long.split_once('=').map_or((long, None), |(name, own)| (name, Some(own)));
                let name = format!("--{name}");
                let known = ["--header", "--url", "--request", "--user", "--json"].contains(&name.as_str())
                    || name.starts_with("--data")
                    || LONG.contains(&name.as_str());
                let value = if known { own.or_else(|| words.next().map(String::as_str)) } else { own };
                self.option(&name, value.unwrap_or_default(), input);
            } else if let Some(letters) = word.strip_prefix('-').filter(|letters| !letters.is_empty()) {
                for (at, letter) in letters.char_indices() {
                    if SHORT.contains(letter) {
                        let own = &letters[at + letter.len_utf8()..];
                        let value =
                            if own.is_empty() { words.next().map_or("", String::as_str) } else { own };
                        self.option(&format!("-{letter}"), value, input);
                        break;
                    }
                    self.option(&format!("-{letter}"), "", input);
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
            "-H" | "--header" => {
                if let Some((name, value)) = value.split_once(':') {
                    self.headers.push((name.into(), value.into()));
                }
            }
            "--url" => self.addresses.insert(0, value.into()),
            "-X" | "--request" => self.is_post = value.eq_ignore_ascii_case("post"),
            "-d" | "--json" => self.data(value, input),
            _ if name.starts_with("--data") => self.data(value, input),
            "-F" | "--form" => self.has_body = true,
            "-u" | "--user" => self.notes.push(
                "Its name and password (-u) were left out. Set headersHelper to a command that prints the headers."
                    .into(),
            ),
            "-k" | "--insecure" => self.notes.push(
                "The example doesn't check the certificate (-k). Blink Code always does. For a certificate of your \
                 own, set NODE_EXTRA_CA_CERTS to its file."
                    .into(),
            ),
            _ => {}
        }
    }

    fn data(&mut self, value: &str, input: Option<&str>) {
        self.has_body = true;
        match value {
            "@-" => self.body.push_str(input.unwrap_or_default()),
            // A file is not opened: the example may come from anywhere.
            _ if value.starts_with('@') => {}
            _ => self.body.push_str(value),
        }
    }
}

/// `ANTHROPIC_BASE_URL` and the like, set in a shell or in the settings of Claude Code.
pub fn from_claude_variables(set: &BTreeMap<String, String>) -> Option<Result<Wish, String>> {
    let address = set.get("ANTHROPIC_BASE_URL")?;
    let mut wish = Wish::default();
    match Address::read(address) {
        Ok(address) => address.put_into(&mut wish),
        Err(problem) => return Some(Err(problem)),
    }
    wish.protocol = Some(blinkcode_config::Protocol::Messages);
    if let Some(key) = set.get("ANTHROPIC_API_KEY").filter(|key| !key.is_empty()) {
        (wish.key, wish.key_header) = (key_from(key), Some("x-api-key".into()));
    }
    // The two may both be there. Claude Code sends this one.
    if let Some(token) = set.get("ANTHROPIC_AUTH_TOKEN").filter(|token| !token.is_empty()) {
        (wish.key, wish.key_header) = (key_from(token), None);
    }
    for line in set.get("ANTHROPIC_CUSTOM_HEADERS").into_iter().flat_map(|lines| lines.lines()) {
        if let Some((name, value)) = line.split_once(':') {
            wish.header(name, value);
        }
    }
    for name in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_SMALL_FAST_MODEL",
    ] {
        // `[1m]` is Claude Code's own mark for a long window.
        let model = set.get(name).map(|name| name.trim_end_matches("[1m]"));
        // `opus` alone is a short name that only Claude Code knows.
        if let Some(model) =
            model.filter(|model| !["opus", "sonnet", "haiku", "fable", "default"].contains(model))
        {
            wish.model(model);
        }
    }
    Some(Ok(wish))
}

/// Lines such as `export ANTHROPIC_BASE_URL=…`, without any `curl`.
pub fn from_exports(text: &str) -> Option<Result<Wish, String>> {
    let mut set = BTreeMap::new();
    for command in shell::commands(text) {
        assignments(&command.words, &mut set);
    }
    let set: BTreeMap<String, String> = set
        .into_iter()
        .map(|(name, value)| {
            let same = only_variable(&with_our_variables(&value)) == Some(name.as_str());
            (name, if same { String::new() } else { value })
        })
        .collect();
    from_variables(&set)
}

/// The variables for an address of one's own: those of Claude Code, then those of OpenAI's programs.
pub fn from_variables(set: &BTreeMap<String, String>) -> Option<Result<Wish, String>> {
    if let Some(found) = from_claude_variables(set) {
        return Some(found);
    }
    let address = set.get("OPENAI_BASE_URL").or_else(|| set.get("OPENAI_API_BASE"))?;
    let mut wish = Wish::default();
    Some(Address::read(address).map(|address| {
        address.put_into(&mut wish);
        if let Some(key) = set.get("OPENAI_API_KEY") {
            wish.key = key_from(key);
        }
        if let Some(model) = set.get("OPENAI_MODEL") {
            wish.model(model);
        }
        wish
    }))
}
