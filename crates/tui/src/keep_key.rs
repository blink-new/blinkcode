//! A key that stands in a prompt. Before a model and its provider see it, the person is asked whether its name is
//! enough: then the value stays here, and a command that needs it asks for it.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use crate::{
    choices::{self, Choice},
    style::TEXT,
    text::{Line, wrap},
};

/// Where keys and passwords seem to stand in a text, in order and apart from each other.
pub type FindsKeys = fn(&str) -> Vec<Range<usize>>;

/// The row that Esc takes.
pub const LEAVES: usize = 2;
pub const COUNT: usize = 3;

/// How keys of well-known services begin, and the variable their programs look in.
const NAMES: &[(&str, &str)] = &[
    ("sk_live_", "STRIPE_KEY"),
    ("sk_test_", "STRIPE_KEY"),
    ("rk_live_", "STRIPE_KEY"),
    ("whsec_", "STRIPE_WEBHOOK_SECRET"),
    ("sk-ant-", "ANTHROPIC_API_KEY"),
    ("sk-or-", "OPENROUTER_API_KEY"),
    ("sk-", "OPENAI_API_KEY"),
    ("ghp_", "GITHUB_TOKEN"),
    ("gho_", "GITHUB_TOKEN"),
    ("ghs_", "GITHUB_TOKEN"),
    ("github_pat_", "GITHUB_TOKEN"),
    ("glpat-", "GITLAB_TOKEN"),
    ("xapp-", "SLACK_APP_TOKEN"),
    ("xox", "SLACK_TOKEN"),
    ("AKIA", "AWS_ACCESS_KEY_ID"),
    ("AIza", "GOOGLE_API_KEY"),
    ("npm_", "NPM_TOKEN"),
    ("pypi-", "PYPI_TOKEN"),
    ("dop_v1_", "DIGITALOCEAN_TOKEN"),
    ("hf_", "HF_TOKEN"),
    ("SG.", "SENDGRID_API_KEY"),
    ("shpat_", "SHOPIFY_TOKEN"),
    ("lin_api_", "LINEAR_API_KEY"),
    ("re_", "RESEND_API_KEY"),
    ("-----BEGIN", "PRIVATE_KEY"),
];

/// What is asked. It has the names only: the keys stay in the prompt until there is an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub names: Vec<String>,
    /// The prompt was for when this turn is done.
    pub is_for_later: bool,
}

impl Question {
    /// The rows, and which of them carries the mark.
    pub fn rows(&self, selected: usize, armed: bool, width: usize) -> (Vec<Line>, usize) {
        let none = Line::default();
        let (there, sees) = match self.names.len() {
            1 => ("There is a key in your prompt".to_owned(), "it"),
            count => (format!("There are {count} keys in your prompt"), "them"),
        };
        let mut out = Vec::new();
        let words = format!("{there}. The model and its provider would see {sees}.");
        wrap(&Line::new(&words, TEXT), width, &none, &none, &mut out);
        out.push(none);
        let mark = out.len() + selected;
        let names: Vec<String> = self.names.iter().map(|name| format!("${name}")).collect();
        let choices = [
            Choice::new(format!("Send only the name, {}", names.join(" and ")), ""),
            Choice::new(if sees == "it" { "Send it as it is" } else { "Send them as they are" }, ""),
            Choice::new("Back to the prompt", "esc"),
        ];
        out.extend(choices::rows(&choices, selected, armed, width));
        (out, mark)
    }
}

/// The keys in a text and a name for each. The same key has one name, and no two have the same.
pub fn find(text: &str, finds: FindsKeys, let_through: &[u64]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for range in finds(text) {
        let Some(value) = text.get(range.clone()) else { continue };
        if let_through.contains(&mark_of(value)) || out.iter().any(|(_, known)| known == value) {
            continue;
        }
        let name = name_of(value, &text[..range.start]);
        let taken = |name: &str| out.iter().any(|(known, _)| known == name);
        let numbered = (2..).map(|n| format!("{name}_{n}"));
        let free = std::iter::once(name.clone()).chain(numbered).find(|name| !taken(name));
        out.push((free.unwrap_or(name), value.to_owned()));
    }
    out
}

/// What the model reads in its place.
pub fn in_words(name: &str) -> String {
    format!("${name} (a secret)")
}

/// To know a key again without keeping it.
pub fn mark_of(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn name_of(value: &str, before: &str) -> String {
    // `STRIPE_KEY=sk_live_…`, as it stands in a file of variables. Whoever wrote that has named it.
    let before = before.trim_end_matches(['"', '\'', ' ']);
    let named = before.strip_suffix(['=', ':']).map(|before| before.trim_end_matches(['"', '\'', ' ']));
    let named = named.and_then(|before| {
        before.rsplit(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_')).next()
    });
    let is_name = |name: &&str| {
        name.len() >= 3
            && name.starts_with(|letter: char| letter.is_ascii_uppercase())
            && !name.contains(|letter: char| letter.is_ascii_lowercase())
    };
    if let Some(name) = named.filter(is_name) {
        return name.to_owned();
    }
    let known = NAMES.iter().find(|(start, _)| value.starts_with(start));
    known.map_or("SECRET", |(_, name)| name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enough of a finder for these tests: words that begin like a key.
    fn finds(text: &str) -> Vec<Range<usize>> {
        let mut from = 0;
        let words = text.split([' ', '=', '"', '\n']).map(|word| {
            let start = from;
            from += word.len() + 1;
            start..start + word.len()
        });
        words
            .filter(|range| ["sk", "gh", "zz"].iter().any(|start| text[range.clone()].starts_with(start)))
            .collect()
    }

    fn names(text: &str) -> Vec<String> {
        find(text, finds, &[]).into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn each_key_gets_the_name_its_programs_look_for() {
        assert_eq!(names("use sk_live_4eC39Hq here"), ["STRIPE_KEY"]);
        assert_eq!(names("sk-ant-1 and ghp_2"), ["ANTHROPIC_API_KEY", "GITHUB_TOKEN"]);
        // What the person called it counts more, and lower case letters are only words.
        assert_eq!(names("SHOP_KEY=\"sk_live_4eC39Hq\""), ["SHOP_KEY"]);
        assert_eq!(names("the key: sk_live_4eC39Hq"), ["STRIPE_KEY"]);
        assert_eq!(names("zz_nobody_knows"), ["SECRET"]);
        // The same one twice is one, and two of a kind are two.
        assert_eq!(names("sk_live_a sk_test_b sk_live_a"), ["STRIPE_KEY", "STRIPE_KEY_2"]);
        assert_eq!(names("no key at all"), [""; 0]);
    }

    #[test]
    fn one_that_was_let_through_is_not_asked_about_again() {
        let found = find("sk_live_a and sk_live_b", finds, &[mark_of("sk_live_a")]);
        assert_eq!(found, [("STRIPE_KEY".to_owned(), "sk_live_b".to_owned())]);
    }
}
