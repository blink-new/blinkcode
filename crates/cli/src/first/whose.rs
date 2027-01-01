//! Whose key somebody has pasted, as far as its beginning says so.

use blinkcode_models::{Endpoint, Key};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Blink,
    One(&'static str),
    /// It has the shape of the first one's keys, but others use that shape too.
    Likely(&'static [&'static str]),
    /// Several begin like this, and nothing says whose it is.
    Several(&'static [&'static str]),
    Nobody,
}

/// Beginnings that only one of them gives out. The longer ones stand first.
const CLEAR: [(&str, &str); 8] = [
    ("sk-ant-", "anthropic"),
    ("sk-or-", "openrouter"),
    ("sk-proj-", "openai"),
    ("sk-svcacct-", "openai"),
    ("sk-admin-", "openai"),
    ("vck_", "vercel"),
    ("AIza", "google"),
    ("bedrock-api-key-", "bedrock"),
];

/// In the middle of every key that OpenAI gives out, also of the old ones, which begin like those of others.
/// Scanners for lost keys know them by it: https://github.com/gitleaks/gitleaks/blob/master/config/gitleaks.toml
const IN_OPENAI: &str = "T3BlbkFJ";
/// Of the keys of Blink.
pub const BLINK: &str = "blnk_";
/// Several give out keys like this.
const SEVERAL: &str = "sk-";

/// All beginnings that we know.
pub fn begins() -> Vec<String> {
    let clear = CLEAR.iter().map(|(start, _)| *start);
    [BLINK, SEVERAL].into_iter().chain(clear).map(str::to_owned).collect()
}

pub fn whose(key: &str) -> Whose {
    if key.starts_with(BLINK) {
        return Whose::Blink;
    }
    match CLEAR.iter().find(|(start, _)| key.starts_with(start)) {
        Some((_, provider)) => Whose::One(provider),
        None if key.starts_with(SEVERAL) && key.contains(IN_OPENAI) => Whose::One("openai"),
        None if is_like_deepseeks(key) => Whose::Likely(&["deepseek", "openai", "moonshot"]),
        None if key.starts_with(SEVERAL) => Whose::Several(&["openai", "deepseek", "moonshot"]),
        None => Whose::Nobody,
    }
}

/// It begins like a key that we know.
pub fn is_a_key(text: &str) -> bool {
    whose(text) != Whose::Nobody
}

/// `sk-` and 32 digits from 0 to f. Alibaba gives out the same.
fn is_like_deepseeks(key: &str) -> bool {
    let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    key.strip_prefix(SEVERAL).is_some_and(|rest| rest.len() == 32 && rest.bytes().all(is_digit))
}

/// Everybody whose key can be pasted here: the others are set up by more than a key.
pub fn all() -> impl Iterator<Item = &'static Endpoint> {
    Endpoint::presets().iter().filter(|preset| {
        preset.id != "blink"
            && !preset.is_local()
            && matches!(preset.key, Key::Env(_))
            && !preset.base_url.contains("${")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_known_by_its_beginning_only_where_that_is_clear() {
        for (key, is) in [
            ("blnk_ak_x", Whose::Blink),
            ("sk-ant-api03-x", Whose::One("anthropic")),
            ("sk-or-v1-x", Whose::One("openrouter")),
            ("sk-proj-x", Whose::One("openai")),
            ("AIzaSyx", Whose::One("google")),
            ("0123abcd.ef", Whose::Nobody),
        ] {
            assert_eq!(whose(key), is, "{key}");
        }
        // Put together here: written out, GitHub takes it for a real one and accepts no push with it.
        let old_one = format!("sk-{0}{IN_OPENAI}{0}", "0123456789abcdefghij");
        assert_eq!(whose(&old_one), Whose::One("openai"));
        let Whose::Several(several) = whose("sk-0123") else { panic!("several begin with sk-") };
        let shape = "sk-0123456789abcdef0123456789abcdef";
        let Whose::Likely(likely) = whose(shape) else { panic!("the shape of a key of DeepSeek") };
        assert_eq!(likely[0], "deepseek");
        for other in [shape.to_uppercase().replace("SK-", "sk-"), format!("{shape}0")] {
            assert_eq!(whose(&other), Whose::Several(several), "{other}");
        }
        for name in CLEAR.iter().map(|(_, name)| name).chain(several).chain(likely) {
            assert!(Endpoint::preset(name).is_some(), "{name}");
        }
        assert!(all().any(|one| one.id == "zai") && all().all(|one| one.id != "ollama"));
    }
}
