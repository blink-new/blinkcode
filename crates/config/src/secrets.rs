//! Finds keys and passwords in text, so that they are never saved or shown.

use std::{ffi::OsString, ops::Range};

/// Variables that hold a Blink key. Take them out of the environment of every command that runs
/// for the model, and of every other program we start.
pub const SECRET_VARIABLES: [&str; 3] = ["BLINK_API_KEY", "BLINK_PROJECT_KEY", "BLINKCODE_API_KEY"];

/// Words in the name of a variable that say its value is a secret.
const KEY_WORDS: &[&str] = &[
    "AUTH",
    "AUTHORIZATION",
    "BEARER",
    "CREDENTIAL",
    "CREDENTIALS",
    "KEY",
    "KEYS",
    "MNEMONIC",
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

/// The same at the end of a name.
const LAST_WORDS: &[&str] = &["COOKIE", "COOKIES", "JWT", "PAT", "PWD"];

/// A word can also be written together with what stands before it, as in `PGPASSWORD`. Not `KEY`, or a `MONKEY` would
/// be one.
const ENDS: &[&str] = &[
    "ACCESSKEY",
    "APIKEY",
    "APIKEYS",
    "AUTHKEY",
    "CREDENTIALS",
    "ENCRYPTIONKEY",
    "MASTERKEY",
    "PASSPHRASE",
    "PASSWD",
    "PASSWORD",
    "PASSWORDS",
    "PRIVATEKEY",
    "SECRET",
    "SECRETKEY",
    "SECRETS",
    "SIGNINGKEY",
    "SSHPASS",
    "TOKEN",
    "TOKENS",
];

/// Names that say nothing like that and hold a login all the same, as they begin.
const SESSIONS: &[&str] = &["BW_SESSION", "FASTLANE_SESSION", "OP_SESSION"];

/// The last word of a name that says something about a key and isn't one.
const ABOUT_A_KEY: &[&str] = &[
    "ALGORITHM",
    "BINDINGS",
    "FORMAT",
    "MANAGER",
    "METHOD",
    "MODE",
    "NAME",
    "PREFIX",
    "PROVIDER",
    "PROVIDERS",
    "TYPE",
    "VERSION",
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
    names_a_key(name, value) || has_secret(value)
}

/// Whether the name of a variable says that its value is a key, a login or a password. What can't be one is none,
/// whatever the name: `DISABLE_AUTH=1`, `MAX_TOKENS=4096`, `SSL_KEY_FILE=/etc/key.pem`.
pub fn names_a_key(name: &str, value: &str) -> bool {
    let words = words_of(name);
    let (Some(last), all) = (words.last().map(String::as_str), words.join("_")) else { return false };
    // It only leads to a program that asks before it uses a key. The second is the folder we are in.
    if all == "SSH_AUTH_SOCK" || matches!(all.as_str(), "PWD" | "OLDPWD" | "INIT_PWD") {
        return false;
    }
    let ends = |word: &String| ENDS.iter().any(|end| word.ends_with(end));
    let is_named = SESSIONS.iter().any(|begins| all.starts_with(begins))
        || words.iter().any(|word| KEY_WORDS.contains(&word.as_str()) || ends(word))
        || words.len() > 1 && LAST_WORDS.contains(&last);
    is_named && !is_harmless(&words, last, value)
        || words.iter().any(|word| word == "WEBHOOK") && has_long_part(value)
}

/// What a name with such a word can also hold.
fn is_harmless(words: &[String], last: &str, value: &str) -> bool {
    let has = |some: &[&str]| words.iter().any(|word| some.contains(&word.as_str()));
    let is_password = words.iter().any(|word| word.contains("PASS"));
    let is_number = value.len() <= 12
        && !value.is_empty()
        && value.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'.'));
    let is_path = ["/", "~", "./", "../"].iter().any(|start| value.starts_with(start));
    let is_switch =
        ["0", "1", "true", "false", "yes", "no", "on", "off"].contains(&value.to_lowercase().as_str());
    is_switch
        // No key is that short. A password can be.
        || is_number && (!is_password && !has(&["SECRET", "SECRETS"]) || has(&["LENGTH", "TIMEOUT", "TTL"]))
        || is_path && ["FILE", "PATH", "DIR", "FOLDER", "ASKPASS"].contains(&last)
        // The sandbox closes that file. Without its name a program says that nobody is signed in.
        || is_path && words.join("_") == "GOOGLE_APPLICATION_CREDENTIALS"
        || ABOUT_A_KEY.contains(&last)
        // One that everybody may see. A real one under that name is known by its shape.
        || has(&["PUBLIC", "PUBLISHABLE"]) && has(&["KEY", "KEYS", "TOKEN"])
        // Where somebody signs in. One with a login in it is known by that.
        || ["URL", "URI", "HOST", "ENDPOINT", "ISSUER", "DOMAIN"].contains(&last)
            && !is_password
            && !has(&["SECRET", "SECRETS"])
            && !value.contains('?')
}

/// Whoever knows such an address can post there.
fn has_long_part(address: &str) -> bool {
    let is_long = |part: &str| {
        part.len() >= 20
            && part.bytes().any(|byte| byte.is_ascii_digit())
            && part.bytes().any(|byte| byte.is_ascii_alphabetic())
    };
    address.split_once("://").is_some_and(|(_, rest)| rest.split(['/', '?', '&', '=']).skip(1).any(is_long))
}

/// `npm_config_//registry.npmjs.org/:_authToken` and `signingPassword` have their words in other ways.
fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = '_';
    for letter in name.chars() {
        let begins = letter.is_ascii_uppercase() && before.is_ascii_lowercase();
        if !letter.is_ascii_alphanumeric() || begins {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| letter.is_ascii_alphanumeric()) {
            word.push(letter.to_ascii_uppercase());
        }
        before = letter;
    }
    words.retain(|word| !word.is_empty());
    words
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
    found.extend(whole_addresses(text));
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

/// Whoever has one of these addresses can post there, so the whole path is a key.
fn whole_addresses(text: &str) -> impl Iterator<Item = Range<usize>> {
    const STARTS: [&str; 4] = [
        "https://hooks.slack.com/services/",
        "https://hooks.slack.com/workflows/",
        "https://discord.com/api/webhooks/",
        "https://discordapp.com/api/webhooks/",
    ];
    let at =
        STARTS.into_iter().flat_map(|start| text.match_indices(start).map(|(at, start)| at + start.len()));
    at.filter_map(|start| {
        let length = text[start..].find(|letter: char| !is_part(letter)).unwrap_or(text.len() - start);
        (length >= 20).then_some(start..start + length)
    })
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

    /// F-0482. Names from the documentation of the tools that people use most.
    #[test]
    fn names_that_hold_a_key() {
        for name in [
            "PGPASSWORD",
            "MYSQL_PWD",
            "REDISCLI_AUTH",
            "SSHPASS",
            "RSYNC_PASSWORD",
            "RESTIC_PASSWORD",
            "BORG_PASSPHRASE",
            "APITOKEN",
            "SECRETKEY",
            "PRIVATEKEY",
            "accesstoken",
            "WATSONX_APIKEY",
            "BW_CLIENTSECRET",
            "HELM_KUBETOKEN",
            "GH_PAT",
            "AZURE_DEVOPS_EXT_PAT",
            "SESSION_COOKIE",
            "SUPABASE_JWT",
            "BW_SESSION",
            "OP_SESSION_myteam",
            "FASTLANE_SESSION",
            "MATCH_GIT_BASIC_AUTHORIZATION",
            "AWS_BEARER_TOKEN_BEDROCK",
            "AWS_ACCESS_KEY_ID",
            "ORG_GRADLE_PROJECT_signingPassword",
            "ORG_GRADLE_PROJECT_signingInMemoryKey",
            "TF_VAR_db_password",
            "npm_config_//registry.npmjs.org/:_authToken",
            "npm_config__auth",
            "PNPM_CONFIG__AUTH",
            "COMPOSER_AUTH",
            "UV_INDEX_FOO_PASSWORD",
            "POETRY_HTTP_BASIC_FOO_PASSWORD",
            "AIRFLOW__CORE__FERNET_KEY",
            "RAILS_MASTER_KEY",
            "APP_KEY",
            "SECRET_KEY_BASE",
            "AUTH_SECRET",
            "NX_CLOUD_ACCESS_TOKEN",
            "VAULT_TOKEN",
            "CONSUL_HTTP_AUTH",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "RCLONE_CONFIG_PASS",
            "WALLET_MNEMONIC",
            "OPENAI_API_KEY",
            "GITHUB_TOKEN",
        ] {
            assert!(names_a_key(name, "maple"), "{name}");
        }
        // A password can be a number.
        assert!(
            names_a_key("WEBHOOK_SECRET", "123456")
                && names_a_key("DB_PASSWORD", "123456")
                && names_a_key("SECRET_URL", "https://a.example/b")
        );
        // Made up, and in two parts: whole, it is taken for a real one when somebody pushes this file.
        const SLACK: &str =
            concat!("https://hooks.slack.com/services/", "T0AB12CD3/B0AB12CD3/a1b2c3d4e5f6g7h8i9j0k1l2");
        for address in [
            SLACK,
            "https://team.webhook.office.com/webhookb2/0a1b2c3d-1111-2222-3333-444455556666/IncomingWebhook/x",
        ] {
            assert!(names_a_key("ALERTING_WEBHOOK_URL", address), "{address}");
        }
        assert!(has_secret(&format!("X {SLACK}")));
    }

    #[test]
    fn names_that_only_sound_like_it() {
        for (name, value) in [
            ("KEYBOARD", "us"),
            ("KEYTIMEOUT", "1"),
            ("TOKENIZERS_PARALLELISM", "false"),
            ("MONKEY_HOME", "/m"),
            ("TIKTOKEN_CACHE_DIR", "/c"),
            ("COMPASS_MODE", "x"),
            ("BYPASS_CACHE", "x"),
            ("GIT_AUTHOR_NAME", "Ada"),
            ("PATH", "/bin"),
            ("PWD", "/w"),
            ("OLDPWD", "/w"),
            ("INIT_CWD", "/w"),
            ("SSH_AUTH_SOCK", "/tmp/agent"),
            ("SUDO_ASKPASS", "/usr/bin/ask"),
            ("CARGO_PKG_LICENSE", "MIT"),
            ("SESSION_COOKIE_DOMAIN", "a.example"),
            ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "64000"),
            ("DEFAULT_IMAGE_TOKEN_COUNT", "250"),
            ("MAX_TOKENS", "4096"),
            ("PASSWORD_RESET_TIMEOUT", "259200"),
            ("ANSIBLE_HOST_KEY_CHECKING", "False"),
            ("IAM_TOKEN_DB_AUTH", "true"),
            ("DEFAULT_KEY_BINDINGS", "emacs"),
            ("REDIS_KEY_PREFIX", "app:"),
            ("ANSIBLE_VAULT_PASSWORD_FILE", "~/.vault"),
            ("NODE_EXTRA_CA_CERTS", "/ca.pem"),
            ("CLAUDE_CODE_SESSION_ID", "0a1b"),
            ("XDG_SESSION_TYPE", "wayland"),
            ("WRANGLER_HTTPS_KEY_PATH", "./key.pem"),
            ("SSL_KEY_FILE", "/etc/key.pem"),
            ("GOOGLE_APPLICATION_CREDENTIALS", "/home/me/key.json"),
            ("VAULT_ADDR", "https://v.example"),
            ("NEXTAUTH_URL", "http://localhost:3000"),
            ("AUTH_URL", "http://localhost:3000"),
            ("FIREBASE_AUTH_DOMAIN", "a.example"),
            ("MICROSOFT_TOKEN_ENDPOINT", "https://login.example/token"),
            ("RECAPTCHA_PUBLIC_KEY", "6Lc"),
            ("NEXT_PUBLIC_STRIPE_PUBLISHABLE_KEY", "pk_test"),
            ("SENTRY_DSN", "https://abc123@o1.ingest.example/1"),
            ("WEBHOOK_URL", "https://n8n.example.com/"),
            ("DB_CONNECTION", "sqlite"),
        ] {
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
