//! The model hears which empty folders are there only because of the sandbox. Without a word it looks into them, and
//! takes them for a part of the project.

use blinkcode_api::ToolContext;

use super::{Bash, running::Running};
use crate::tool::lock;

impl Bash {
    /// Once for each agent, and only when its command or what that printed names one of them.
    pub(super) fn kept_empty(&self, running: &Running, context: &ToolContext) -> Option<String> {
        let mut know = lock(&self.shared.know_kept_empty);
        if know.contains(&context.agent_id) {
            return None;
        }
        let names = context.commands.kept_empty(&context.cwd, &context.confinement);
        let (said, _) = running.text();
        if !names.iter().any(|name| is_named(&running.command, name) || is_named(&said, name)) {
            return None;
        }
        know.insert(context.agent_id.clone());
        let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
        Some(format!("[Only there, and empty, because of the sandbox: {}]", names.join(", ")))
    }
}

/// As a whole name: `.git` isn't named by `.gitignore`, nor by `shop.git`.
fn is_named(text: &str, name: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    text.match_indices(name)
        .any(|(at, _)| !text[..at].ends_with(is_part) && !text[at + name.len()..].starts_with(is_part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_name_counts() {
        for text in [".git", "ls -A .git", "./.git/config", "a\n.git\nb", "'.git'", "not a repository: .git"]
        {
            assert!(is_named(text, ".git"), "{text}");
        }
        for text in ["", "git", ".gitignore", "shop.git", ".git-credentials", "..git", "é.git", ".gité"] {
            assert!(!is_named(text, ".git"), "{text}");
        }
    }
}
