//! Whose key somebody has pasted, as far as its beginning says so.

use blinkcode_models::{Endpoint, Key};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Blink,
    One(&'static str),
    /// Several begin like this, the likeliest first.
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
        None if key.starts_with(SEVERAL) => Whose::Several(&["openai", "deepseek", "moonshot"]),
        None => Whose::Nobody,
    }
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
        let Whose::Several(several) = whose("sk-0123") else { panic!("several begin with sk-") };
        for name in CLEAR.iter().map(|(_, name)| name).chain(several) {
            assert!(Endpoint::preset(name).is_some(), "{name}");
        }
        assert!(all().any(|one| one.id == "zai") && all().all(|one| one.id != "ollama"));
    }
}
