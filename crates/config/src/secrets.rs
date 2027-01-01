//! Finds keys and passwords in text, so that they are never saved or shown.

use std::{ffi::OsString, ops::Range};

/// Variables that hold a Blink key. Take them out of the environment of every command that runs
/// for the model, and of every other program we start.
pub const SECRET_VARIABLES: [&str; 3] = ["BLINK_API_KEY", "BLINK_PROJECT_KEY", "BLINKCODE_API_KEY"];

/// Parts of a name, between underscores, that say the value is a secret.
pub const KEY_WORDS: &[&str] = &[
    "APIKEY",
    "AUTH",
    "CREDENTIAL",
    "CREDENTIALS",
    "KEY",
    "KEYS",
    "PASS",
    "PASSPHRASE",
    "PASSWD",
    "PASSWORD",
    "PASSWORDS",
    "SECRET",
    "SECRETS",
    "TOKEN",
    "TOKENS",
];

/// Variables that look like a key, where a program that we start would show them to every command in the
/// sandbox: macOS gives the variables of a running program to all others. Take them out where nobody has
/// asked for them by name. Elsewhere there are none.
pub fn keys_on_view() -> Vec<OsString> {
    if cfg!(target_os = "macos") { keys_among(&std::env::vars_os().collect::<Vec<_>>()) } else { Vec::new() }
}

/// The names of those that look like a key.
pub fn keys_among(variables: &[(OsString, OsString)]) -> Vec<OsString> {
    let of_git = git_settings_hold_a_key(variables);
    let is_key = |(name, value): &&(OsString, OsString)| {
        let name = name.to_string_lossy();
        if is_git_setting(&name) { of_git } else { is_key(&name, &value.to_string_lossy()) }
    };
    variables.iter().filter(is_key).map(|(name, _)| name.clone()).collect()
}

/// Whether a line for the shell has `$NAME` or `${NAME…}`.
pub fn asks_for(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        let is_in = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        let (before, after) = (&line[..at], &line[at + name.len()..]);
        (before.ends_with('$') || before.ends_with("${")) && !after.starts_with(is_in)
    })
}

fn is_key(name: &str, value: &str) -> bool {
    let name = name.to_uppercase();
    // It only leads to a program that asks before it uses a key.
    name != "SSH_AUTH_SOCK" && (name.split('_').any(|part| KEY_WORDS.contains(&part)) || has_secret(value))
}

/// `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_0`, `GIT_CONFIG_VALUE_0` and so on hold settings for Git. It ends at
/// once when one of them is missing, so all of them go on, or none. No name in there says that it is a key.
pub fn is_git_setting(name: &str) -> bool {
    let is_numbered = |start| {
        let number: Option<&str> = name.strip_prefix(start);
        number.is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
    };
    name == "GIT_CONFIG_COUNT" || is_numbered("GIT_CONFIG_KEY_") || is_numbered("GIT_CONFIG_VALUE_")
}

/// An address with a password, a token, or `http.extraHeader`, which is there to send a login.
pub fn git_settings_hold_a_key(variables: &[(OsString, OsString)]) -> bool {
    variables.iter().filter(|(name, _)| is_git_setting(&name.to_string_lossy())).any(|(_, value)| {
        let value = value.to_string_lossy();
        has_secret(&value) || value.to_lowercase().ends_with(".extraheader")
    })
}

/// Starts of well-known keys, and how long the whole thing is at least.
const STARTS: &[(&str, usize)] = &[
    ("sk-", 16),
    ("sk_live_", 16),
    ("sk_test_", 16),
    ("rk_live_", 16),
    ("pk_live_", 16),
    ("whsec_", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 16),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("xoxa-", 16),
    ("xoxs-", 16),
    ("xapp-", 16),
    ("AKIA", 20),
    ("ASIA", 20),
    ("AIza", 30),
    ("ya29.", 20),
    ("npm_", 20),
    ("pypi-", 20),
    ("dop_v1_", 20),
    ("hf_", 20),
    ("eyJ", 30),
    ("blnk_", 12),
    ("AGE-SECRET-KEY-", 20),
    ("SG.", 30),
    ("shpat_", 20),
    ("lin_api_", 20),
    ("re_", 24),
];

/// Names whose value is a secret.
const NAMES: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "private_key",
    "client_secret",
    "authorization",
    "credentials",
];

/// Whether the text holds something that looks like a key or password.
pub fn has_secret(text: &str) -> bool {
    !find(text).is_empty()
}

/// The text with `[hidden]` in place of each key or password.
pub fn hide_secrets(text: &str) -> String {
    replace_secrets(text, |_| "[hidden]".into())
}

/// The text with something else in place of each key or password.
pub fn replace_secrets(text: &str, mut other: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for range in find(text) {
        out.push_str(&text[from..range.start]);
        out.push_str(&other(&text[range.clone()]));
        from = range.end;
    }
    out.push_str(&text[from..]);
    out
}

/// Where keys and passwords seem to stand, in order and apart from each other.
pub fn find_secrets(text: &str) -> Vec<Range<usize>> {
    find(text)
}

fn is_part(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-' | '.' | '/' | '+' | '=' | '~')
}

fn find(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("-----BEGIN ").map(|at| from + at) {
        let end = text[start..].find("-----END ").map_or(text.len(), |at| start + at);
        let end = text[end..].find('\n').map_or(text.len(), |at| end + at);
        let title = text[start..].lines().next().unwrap_or_default();
        if title.contains("PRIVATE KEY") {
            found.push(start..end);
        }
        from = end;
    }
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let word = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
        if word == 0 {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let end = at + word;
        if let Some(start) = key_in(&text[at..end]) {
            found.push(at + start..end);
        } else if let Some(range) = after_name(text, at, end) {
            at = range.end.max(end);
            found.push(range);
            continue;
        }
        at = end;
    }
    found.extend(in_address(text));
    found.sort_by_key(|range| range.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in found {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

/// Where a well-known key starts in a word such as `KEY=sk-live-1234…`.
fn key_in(word: &str) -> Option<usize> {
    STARTS.iter().find_map(|(start, least)| {
        word.match_indices(start).map(|(at, _)| at).find(|at| {
            let fresh = word[..*at].chars().next_back().is_none_or(|before| !before.is_ascii_alphanumeric());
            let key = &word[*at..];
            // Real keys mix letters and digits; `sk-learn-contrib-tools` does not.
            fresh && key.len() >= *least && key.bytes().any(|byte| byte.is_ascii_digit())
        })
    })
}

/// The value in `password: hunter2hunter2` and `Authorization: Bearer abc…`.
fn after_name(text: &str, start: usize, end: usize) -> Option<Range<usize>> {
    let word = text[start..end].to_ascii_lowercase();
    let (name, mut from) = match word.find('=') {
        Some(at) => (word[..at].to_owned(), start + at + 1),
        None => {
            let rest = text[end..].trim_start_matches(['"', '\'', ' ']);
            let rest = rest.strip_prefix([':', '='])?;
            (word, text.len() - rest.len())
        }
    };
    if !NAMES.iter().any(|known| name.ends_with(known)) {
        return None;
    }
    let skip = |from: usize| text.len() - text[from..].trim_start_matches(['"', '\'', ' ']).len();
    from = skip(from);
    for scheme in ["Bearer ", "bearer ", "Basic ", "basic ", "token "] {
        if text[from..].starts_with(scheme) {
            from = skip(from + scheme.len());
        }
    }
    let rest = &text[from..];
    let length = rest
        .find(|letter: char| letter.is_whitespace() || matches!(letter, '"' | '\'' | ',' | ';' | ')'))
        .unwrap_or(rest.len());
    let value = &rest[..length];
    let stands_for_one = value.starts_with(['$', '<', '{', '*', '%', '[']);
    let mixed = value.bytes().any(|byte| byte.is_ascii_digit()) || value.len() >= 20;
    (length >= 8 && mixed && !stands_for_one).then_some(from..from + length)
}

/// The password in `https://name:password@host`.
fn in_address(text: &str) -> Vec<Range<usize>> {
    let hosts = text.match_indices("://").filter_map(|(at, mark)| {
        let start = at + mark.len();
        let end = text[start..]
            .find(|letter: char| letter.is_whitespace() || matches!(letter, '/' | '"' | '\''))
            .map_or(text.len(), |end| start + end);
        let who = text[start..end].rfind('@').map(|at| start + at)?;
        let colon = text[start..who].find(':').map(|at| start + at + 1)?;
        (colon < who && !text[colon..who].starts_with('$')).then_some(colon..who)
    });
    hosts.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_looks_like_a_key_by_its_name_or_by_what_it_holds() {
        for (name, value) in [
            ("GH_TOKEN", "x"),
            ("aws_secret_access_key", "x"),
            ("NPM_AUTH", "x"),
            ("PLAIN", "ghp_0123456789abcdefghijklmnopqrstuvwxyz"),
        ] {
            assert!(is_key(name, value), "{name}");
        }
        for (name, value) in
            [("SSH_AUTH_SOCK", "/tmp/agent"), ("PATH", "/bin"), ("KEYBOARD", "us"), ("LANG", "C")]
        {
            assert!(!is_key(name, value), "{name}");
        }
    }

    #[test]
    fn settings_for_git_stay_together() {
        let keys = |setting: &str, value: &str| {
            let variables = [
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", setting),
                ("GIT_CONFIG_VALUE_0", value),
                ("GH_TOKEN", "x"),
                ("GIT_CONFIG_KEY_FILE", "x"),
            ];
            keys_among(&variables.map(|(name, value)| (name.into(), value.into()))).len()
        };
        assert_eq!(keys("user.name", "Ada"), 2);
        for (setting, value) in [
            ("http.extraHeader", "Authorization: Basic YTpi"),
            ("http.https://git.example.com/.extraheader", "X: y"),
            ("url.https://ada:hunter2hunter2@git.example.com/.insteadOf", "https://git.example.com/"),
            ("x.y", "ghp_0123456789abcdefghijklmnopqrstuvwxyz"),
        ] {
            assert_eq!(keys(setting, value), 5, "{setting}");
        }
    }

    #[test]
    fn keys_are_found_and_hidden() {
        for (text, hidden) in [
            ("the key is sk-live-51Habcdefgh1234 ok", "the key is [hidden] ok"),
            (
                "Bash(curl -H \"Authorization: Bearer abcdef1234567890\" x)",
                "Bash(curl -H \"Authorization: Bearer [hidden]\" x)",
            ),
            ("DB_PASSWORD=hunter2hunter2", "DB_PASSWORD=[hidden]"),
            ("\"api_key\": \"q8w7e6r5t4\"", "\"api_key\": \"[hidden]\""),
            ("git clone https://me:s3cretpw@host/x", "git clone https://me:[hidden]@host/x"),
            ("GH=ghp_abcdefghijklmnop1234", "GH=[hidden]"),
            ("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\nx", "[hidden]\nx"),
        ] {
            assert_eq!(hide_secrets(text), hidden);
            assert!(has_secret(text));
        }
    }

    /// SAFE-141: a certificate may stand before the key, and there may be more than one.
    #[test]
    fn every_private_key_is_hidden_and_a_certificate_is_not() {
        let block = |kind: &str| format!("-----BEGIN {kind}-----\nMIIE\n-----END {kind}-----\n");
        let text = block("CERTIFICATE") + &block("PRIVATE KEY") + "x\n" + &block("RSA PRIVATE KEY");
        assert_eq!(hide_secrets(&text), block("CERTIFICATE") + "[hidden]\nx\n[hidden]\n");
    }

    #[test]
    fn normal_text_is_left_alone() {
        for text in [
            "use sk-learn-contrib-tools here",
            "token: see the vault",
            "password = $DB_PASSWORD",
            "the secret is out",
            "Bash(git push:*)",
            "commit 35a7393c0ffee35a7393c0ffee35a7393c0ffee3",
            "https://example.com:8080/x@y",
            "API_KEY=<your key 123>",
            "never use port 3000",
            "",
        ] {
            assert_eq!(hide_secrets(text), text);
        }
    }

    #[test]
    fn any_text_is_survived() {
        let text = "é password:'é1é2é3é4é5' ://é:é1@é sk-é1234567890123456 = é";
        for cut in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            hide_secrets(&text[..cut]);
            hide_secrets(&text[cut..]);
        }
    }
}
