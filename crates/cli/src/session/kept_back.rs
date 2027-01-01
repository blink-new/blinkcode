//! macOS shows the variables of a running program to every other one, also to a command in the sandbox. So a
//! hook and the status line get none there that look like a key, unless the person has named them. Whoever
//! fails without one is told which, because a hook can be a guard that a call has to pass.

use std::ffi::OsString;

use blinkcode_config::{Config, asks_for, is_git_setting, keys_on_view};

use super::{
    Notes,
    extensions::{Variables, handed_on, is_own, value_of, variables},
};

/// More names than these tell nobody anything.
const MOST_NAMED: usize = 6;

/// Those variables, on macOS. Elsewhere there are none.
pub struct KeptBack(Variables);

impl KeptBack {
    /// `handed_on`: the person's variables without the keys for models, which nobody gets who asks.
    /// `settings`: what `env` in the settings of the person or the company sets.
    pub fn new(handed_on: &Variables, settings: &Variables) -> Self {
        let keys = keys_on_view();
        let is_kept = |(name, _): &&(String, String)| {
            keys.iter().any(|key| key == name.as_str()) && value_of(settings, name).is_none()
        };
        Self(handed_on.iter().filter(is_kept).cloned().collect())
    }

    pub fn has(&self, name: &str) -> bool {
        self.names().any(|kept| kept == name)
    }

    /// Those that the line of a program asks for by name, and the rest. That counts when the person or the
    /// company wrote the line. Nobody else can ask that way.
    pub fn split(&self, is_own: bool, asks_for: impl Fn(&str) -> bool) -> (Variables, Self) {
        let (asked_for, rest) = self.0.iter().cloned().partition(|(name, _)| is_own && asks_for(name));
        (asked_for, Self(rest))
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(name, _)| &**name)
    }

    /// For the message when the program fails. Never a value.
    pub fn hint(&self) -> Option<String> {
        let why = "because on macOS every command could read";
        let names: Vec<&str> = self.names().filter(|name| !is_git_setting(name)).collect();
        match &names[..] {
            [] if self.0.is_empty() => None,
            [] => Some(format!(
                "It didn't get your settings for Git in GIT_CONFIG_COUNT, {why} the key in them."
            )),
            [name] => Some(format!(
                "It didn't get {name}, {why} it there. If it needs it, add this to your settings: {}",
                line_for(name)
            )),
            names => {
                let more = names.len().saturating_sub(MOST_NAMED);
                let more = if more == 0 { String::new() } else { format!(" and {more} more") };
                Some(format!(
                    "It didn't get {}{more}, {why} them there. Name the one it needs in your settings, such as {}",
                    names[..names.len().min(MOST_NAMED)].join(", "),
                    line_for(names[0])
                ))
            }
        }
    }
}

/// What the status line's own program gets beside the person's variables, and what it doesn't.
pub struct ForStatusLine {
    pub without: Vec<OsString>,
    pub with: Variables,
    pub hint: Option<String>,
}

pub fn for_status_line(config: &Config, line: &str) -> ForStatusLine {
    let handed_on = handed_on(config);
    let with = variables(config, &Notes::new(true)).own;
    let is_own = config.origin_at(&["statusLine", "command"]).is_some_and(|origin| is_own(origin.level));
    let (_, kept_back) = KeptBack::new(&handed_on, &with).split(is_own, |name| asks_for(line, name));
    let mut without = keys_on_view();
    without.retain(|name| {
        name.to_str().is_none_or(|name| kept_back.has(name) || value_of(&handed_on, name).is_none())
    });
    ForStatusLine { without, with, hint: kept_back.hint() }
}

fn line_for(name: &str) -> String {
    format!("\"env\": {{\"{name}\": \"${{{name}}}\"}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(names: &[&str]) -> KeptBack {
        KeptBack(names.iter().map(|name| ((*name).to_owned(), "maple".to_owned())).collect())
    }

    #[test]
    fn what_the_persons_own_line_names_is_asked_for() {
        let all = kept(&["SLACK_TOKEN", "GH_TOKEN"]);
        let left = |line, is_own| {
            let (asked_for, rest) = all.split(is_own, |name| asks_for(line, name));
            assert_eq!(asked_for.len() + rest.0.len(), 2);
            rest.names().collect::<Vec<_>>().join(" ")
        };
        for line in
            ["curl -H \"$SLACK_TOKEN\"", "x ${SLACK_TOKEN}", "x ${SLACK_TOKEN:-none}", "x $SLACK_TOKEN"]
        {
            assert_eq!(left(line, true), "GH_TOKEN", "{line}");
            assert_eq!(left(line, false), "SLACK_TOKEN GH_TOKEN", "a project can't ask for a key");
        }
        for line in ["$SLACK_TOKENS", "SLACK_TOKEN", "$MY_SLACK_TOKEN", "sh guard.sh", ""] {
            assert_eq!(left(line, true), "SLACK_TOKEN GH_TOKEN", "{line}");
        }
    }

    #[test]
    fn the_hint_has_the_names_and_the_line_for_the_settings() {
        assert_eq!(kept(&[]).hint(), None);
        let one = kept(&["SLACK_TOKEN", "GIT_CONFIG_COUNT"]).hint().unwrap();
        assert!(one.starts_with("It didn't get SLACK_TOKEN, "), "{one}");
        assert!(one.ends_with("settings: \"env\": {\"SLACK_TOKEN\": \"${SLACK_TOKEN}\"}"), "{one}");
        let many = kept(&["A_KEY", "B_KEY", "C_KEY", "D_KEY", "E_KEY", "F_KEY", "G_KEY"]).hint().unwrap();
        assert!(many.contains("E_KEY, F_KEY and 1 more, ") && !many.contains("G_KEY"), "{many}");
        assert!(kept(&["GIT_CONFIG_COUNT"]).hint().unwrap().contains("settings for Git"));
    }
}
