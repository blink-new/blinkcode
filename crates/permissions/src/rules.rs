use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// Which rule list a rule belongs to. Company rules are loaded from managed policy and
/// therefore have a stronger position than user or project rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Company,
    User,
    Project,
    ProjectLocal,
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

/// Public rule subjects. The syntax is intentionally the syntax used by Claude Code so an
/// existing settings file can be copied without translation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleKind {
    Bash,
    Read,
    Edit,
    Write,
    WebFetch,
    WebSearch,
    Mcp,
    Task,
    Skill,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub effect: Effect,
    pub kind: RuleKind,
    pub pattern: String,
    pub scope: RuleScope,
    /// The source spelling is retained for diagnostics and round-tripping.
    pub raw: String,
    /// The directory against which a relative path rule was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<PathBuf>,
}

impl Rule {
    pub fn describe(&self) -> String {
        if !self.raw.is_empty() {
            return self.raw.clone();
        }
        match self.kind {
            RuleKind::Mcp => self.pattern.clone(),
            RuleKind::WebFetch => format!("WebFetch(domain:{})", self.pattern),
            RuleKind::WebSearch => format!("WebSearch(domain:{})", self.pattern),
            RuleKind::Bash => format!("Bash({})", self.pattern),
            RuleKind::Read => format!("Read({})", self.pattern),
            RuleKind::Edit => format!("Edit({})", self.pattern),
            RuleKind::Write => format!("Write({})", self.pattern),
            RuleKind::Task => format!("Task({})", self.pattern),
            RuleKind::Skill => format!("Skill({})", self.pattern),
        }
    }

    pub fn parse(effect: Effect, text: &str) -> Result<Self, RuleError> {
        Self::parse_scoped(effect, RuleScope::User, text)
    }

    pub fn parse_scoped(effect: Effect, scope: RuleScope, input: &str) -> Result<Self, RuleError> {
        Self::parse_scoped_at(effect, scope, input, None)
    }

    pub fn parse_scoped_at(
        effect: Effect,
        scope: RuleScope,
        input: &str,
        base: Option<PathBuf>,
    ) -> Result<Self, RuleError> {
        let raw = input.trim();
        if raw.is_empty() {
            return Err(RuleError::new(input, "the rule is empty"));
        }
        if raw.starts_with("mcp__") {
            if raw.split("__").any(|part| part.is_empty()) || raw.chars().any(char::is_whitespace) {
                return Err(RuleError::new(input, "an MCP rule needs server and tool names"));
            }
            return Ok(Self {
                effect,
                kind: RuleKind::Mcp,
                pattern: raw.to_owned(),
                scope,
                raw: raw.to_owned(),
                base,
            });
        }
        let Some(open) = raw.find('(') else {
            let kind = bare_kind(raw).ok_or_else(|| {
                RuleError::with_suggestion(
                    input,
                    "expected a known tool name or Tool(pattern), such as Bash(git status:*)",
                    nearest_tool_name(raw).map(|name| name.to_owned()),
                )
            })?;
            let pattern = bare_pattern(&kind).to_owned();
            return Ok(Self { effect, kind, pattern, scope, raw: raw.to_owned(), base });
        };
        if !raw.ends_with(')') {
            let name = &raw[..open];
            let value = &raw[open + 1..];
            let suggestion = bare_kind(name)
                .or_else(|| nearest_tool_name(name).and_then(bare_kind))
                .map(|_| format!("{}({value})", nearest_tool_name(name).unwrap_or(name)));
            return Err(RuleError::with_suggestion(
                input,
                "the rule has an unmatched parenthesis",
                suggestion,
            ));
        }
        if raw[open + 1..raw.len() - 1].contains(')') {
            return Err(RuleError::new(input, "the rule has an unmatched parenthesis"));
        }
        let (name, value) = raw.split_at(open);
        let value = &value[1..value.len() - 1];
        if value.trim().is_empty() {
            return Err(RuleError::new(input, "the rule pattern is empty"));
        }
        let (kind, pattern) = match name {
            "Bash" => (RuleKind::Bash, value.to_owned()),
            "Read" => (RuleKind::Read, value.to_owned()),
            "Edit" => (RuleKind::Edit, value.to_owned()),
            "Write" => (RuleKind::Write, value.to_owned()),
            "Task" => (RuleKind::Task, value.to_owned()),
            "Skill" => (RuleKind::Skill, value.to_owned()),
            "WebFetch" => {
                let Some(domain) = value.strip_prefix("domain:") else {
                    return Err(RuleError::new(
                        input,
                        "WebFetch rules must use WebFetch(domain:example.com)",
                    ));
                };
                if domain.is_empty() || domain.contains('/') || domain.contains('@') {
                    return Err(RuleError::new(input, "WebFetch needs a host name, not a URL or user name"));
                }
                (RuleKind::WebFetch, domain.to_ascii_lowercase())
            }
            "WebSearch" => {
                let Some(domain) = value.strip_prefix("domain:") else {
                    return Err(RuleError::new(
                        input,
                        "WebSearch rules must use WebSearch(domain:example.com)",
                    ));
                };
                if domain.is_empty() || domain.contains('/') || domain.contains('@') {
                    return Err(RuleError::new(input, "WebSearch needs a host name, not a URL or user name"));
                }
                (RuleKind::WebSearch, domain.to_ascii_lowercase())
            }
            _ => {
                let suggestion = nearest_tool_name(name).map(|tool| format!("{tool}({value})"));
                return Err(RuleError::with_suggestion(input, "unknown rule tool", suggestion));
            }
        };
        if matches!(kind, RuleKind::Bash) && pattern.chars().any(|c| c == '\n' || c == '\0') {
            return Err(RuleError::new(input, "a Bash rule cannot contain a newline or NUL"));
        }
        Ok(Self { effect, kind, pattern, scope, raw: raw.to_owned(), base })
    }

    pub(crate) fn matches_value(&self, value: &str, root: &Path) -> bool {
        match self.kind {
            RuleKind::Read | RuleKind::Edit | RuleKind::Write => {
                let base = self.base.as_deref().unwrap_or(root);
                let path = normalize_for_rule(value, base);
                let pattern = normalize_for_rule(&self.pattern, base);
                glob_matches(&pattern, &path)
            }
            RuleKind::WebFetch | RuleKind::WebSearch => {
                let Some(host) = host(value) else {
                    return false;
                };
                domain_matches(&self.pattern, &host)
            }
            RuleKind::Bash => bash_matches(&self.pattern, value),
            RuleKind::Mcp => {
                if self.pattern.split("__").count() == 2 {
                    value == self.pattern || value.starts_with(&(self.pattern.clone() + "__"))
                } else {
                    glob_matches(&self.pattern, value)
                }
            }
            RuleKind::Task | RuleKind::Skill => glob_matches(&self.pattern, value),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvalidRule {
    pub text: String,
    pub reason: String,
    pub scope: RuleScope,
    /// The effect that was attached to this entry, when its list was known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    /// A repaired spelling a person can use to fix the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    /// A best-effort subject used only to force a question until the entry is fixed.
    #[serde(skip)]
    pub(crate) candidate: Option<Rule>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid permission rule {text:?}: {reason}")]
pub struct RuleError {
    pub text: String,
    pub reason: String,
    pub suggestion: Option<String>,
}

impl RuleError {
    fn new(text: &str, reason: &str) -> Self {
        Self { text: text.to_owned(), reason: reason.to_owned(), suggestion: None }
    }

    fn with_suggestion(text: &str, reason: &str, suggestion: Option<String>) -> Self {
        Self { text: text.to_owned(), reason: reason.to_owned(), suggestion }
    }
}

/// All permission lists in spec order. A deny in any list wins. Company ask beats ordinary
/// asks, and all asks beat allows. Invalid entries stay in `invalid` for `doctor`-style UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSet {
    pub company_deny: Vec<Rule>,
    pub deny: Vec<Rule>,
    pub company_ask: Vec<Rule>,
    pub ask: Vec<Rule>,
    pub allow: Vec<Rule>,
    pub invalid: Vec<InvalidRule>,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_lists(
        allow: impl IntoIterator<Item = impl AsRef<str>>,
        ask: impl IntoIterator<Item = impl AsRef<str>>,
        deny: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Self {
        let mut out = Self::default();
        for raw in allow {
            out.push(Effect::Allow, RuleScope::User, raw.as_ref());
        }
        for raw in ask {
            out.push(Effect::Ask, RuleScope::User, raw.as_ref());
        }
        for raw in deny {
            out.push(Effect::Deny, RuleScope::User, raw.as_ref());
        }
        out
    }

    pub fn add(&mut self, effect: Effect, raw: impl AsRef<str>) {
        self.push(effect, RuleScope::User, raw.as_ref());
    }
    pub fn add_scoped(&mut self, effect: Effect, scope: RuleScope, raw: impl AsRef<str>) {
        self.push(effect, scope, raw.as_ref());
    }

    pub fn add_scoped_at(
        &mut self,
        effect: Effect,
        scope: RuleScope,
        raw: impl AsRef<str>,
        base: impl Into<PathBuf>,
    ) {
        self.push_at(effect, scope, raw.as_ref(), Some(base.into()));
    }

    pub fn parse<I, S>(rules: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut out = Self::default();
        for raw in rules {
            out.add_line(raw.as_ref());
        }
        out
    }

    /// Converts the already-read permission entries from `Config` without re-reading files.
    /// The source level and directory remain attached so relative path rules keep their meaning.
    pub fn from_config(config: &blinkcode_config::Config) -> Self {
        let mut out = Self::default();
        for item in config.permission_rules() {
            let effect = match item.behavior {
                blinkcode_config::Behavior::Allow => Effect::Allow,
                blinkcode_config::Behavior::Ask => Effect::Ask,
                blinkcode_config::Behavior::Deny => Effect::Deny,
            };
            let scope = match item.origin.level {
                blinkcode_config::Level::Company => RuleScope::Company,
                blinkcode_config::Level::Project => RuleScope::Project,
                blinkcode_config::Level::ProjectLocal => RuleScope::ProjectLocal,
                blinkcode_config::Level::CommandLine | blinkcode_config::Level::Environment => {
                    RuleScope::Session
                }
                _ => RuleScope::User,
            };
            out.push_at(effect, scope, &item.rule, Some(item.origin.base().to_path_buf()));
        }
        out
    }

    /// Parses lines such as `allow Bash(git status:*)`, `company deny Read(.env)` or
    /// `ask mcp__github__create_issue`. Blank lines and `#` comments are ignored.
    pub fn parse_lines(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            out.add_line(line);
        }
        out
    }

    pub(crate) fn add_line(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return;
        }
        let mut fields = line.splitn(2, char::is_whitespace);
        let Some(first) = fields.next() else {
            return;
        };
        let rest = fields.next().unwrap_or_default().trim();
        let (scope, effect_word, rule_text) = match first {
            "allow" | "ask" | "deny" => (RuleScope::User, first, rest),
            "company" => {
                let mut company_fields = rest.splitn(2, char::is_whitespace);
                let Some(effect) = company_fields.next() else {
                    self.invalid.push(InvalidRule {
                        text: line.into(),
                        reason: "company needs allow, ask or deny".into(),
                        scope: RuleScope::Company,
                        effect: None,
                        suggestion: None,
                        candidate: None,
                    });
                    return;
                };
                (RuleScope::Company, effect, company_fields.next().unwrap_or_default().trim())
            }
            _ => {
                self.invalid.push(InvalidRule {
                    text: line.into(),
                    reason: "expected allow, ask, deny or company <effect>".into(),
                    scope: RuleScope::User,
                    effect: None,
                    suggestion: None,
                    candidate: None,
                });
                return;
            }
        };
        let Some(effect) = parse_effect(effect_word) else {
            self.invalid.push(InvalidRule {
                text: line.into(),
                reason: "unknown rule effect".into(),
                scope,
                effect: None,
                suggestion: None,
                candidate: None,
            });
            return;
        };
        self.push(effect, scope, rule_text);
    }

    fn push(&mut self, effect: Effect, scope: RuleScope, raw: &str) {
        self.push_at(effect, scope, raw, None);
    }

    fn push_at(&mut self, effect: Effect, scope: RuleScope, raw: &str, base: Option<PathBuf>) {
        match Rule::parse_scoped_at(effect, scope, raw, base.clone()) {
            Ok(rule) => match (scope, effect) {
                (RuleScope::Company, Effect::Deny) => self.company_deny.push(rule),
                (_, Effect::Deny) => self.deny.push(rule),
                (RuleScope::Company, Effect::Ask) => self.company_ask.push(rule),
                (_, Effect::Ask) => self.ask.push(rule),
                (_, Effect::Allow) => self.allow.push(rule),
            },
            Err(error) => {
                let candidate = error
                    .suggestion
                    .as_deref()
                    .and_then(|suggestion| Rule::parse_scoped_at(effect, scope, suggestion, base).ok());
                self.invalid.push(InvalidRule {
                    text: error.text,
                    reason: error.reason,
                    scope,
                    effect: Some(effect),
                    suggestion: error.suggestion,
                    candidate,
                });
            }
        }
    }

    pub fn invalid_rules(&self) -> &[InvalidRule] {
        &self.invalid
    }

    pub(crate) fn first_invalid_match(
        &self,
        kind: &RuleKind,
        value: &str,
        root: &Path,
    ) -> Option<&InvalidRule> {
        self.invalid.iter().find(|invalid| {
            invalid
                .candidate
                .as_ref()
                .is_some_and(|candidate| &candidate.kind == kind && candidate.matches_value(value, root))
        })
    }

    pub(crate) fn first_match(
        &self,
        effect: Effect,
        kind: &RuleKind,
        value: &str,
        root: &Path,
    ) -> Option<&Rule> {
        self.iter_effect(effect).find(|rule| &rule.kind == kind && rule.matches_value(value, root))
    }

    pub(crate) fn match_path(
        &self,
        effect: Effect,
        kind: RuleKind,
        path: &Path,
        root: &Path,
    ) -> Option<&Rule> {
        let value = path.to_string_lossy();
        self.first_match(effect, &kind, &value, root)
    }

    fn iter_effect(&self, effect: Effect) -> impl Iterator<Item = &Rule> {
        let first: &[Rule] = match effect {
            Effect::Deny => &self.company_deny,
            Effect::Ask => &self.company_ask,
            Effect::Allow => &[],
        };
        let second: &[Rule] = match effect {
            Effect::Deny => &self.deny,
            Effect::Ask => &self.ask,
            Effect::Allow => &self.allow,
        };
        first.iter().chain(second.iter())
    }
}

fn parse_effect(text: &str) -> Option<Effect> {
    match text {
        "allow" => Some(Effect::Allow),
        "ask" => Some(Effect::Ask),
        "deny" => Some(Effect::Deny),
        _ => None,
    }
}

fn bash_matches(pattern: &str, value: &str) -> bool {
    let pattern = pattern.trim();
    if let Some(prefix) = pattern.strip_suffix(":*") {
        return value == prefix
            || value.strip_prefix(prefix).is_some_and(|tail| tail.starts_with(char::is_whitespace));
    }
    if let Some(prefix) = pattern.strip_suffix(" *") {
        return value == prefix || value.strip_prefix(prefix).is_some_and(|tail| tail.starts_with(' '));
    }
    if pattern.contains('*') || pattern.contains('?') {
        return glob_matches(pattern, value);
    }
    value == pattern || value.strip_prefix(pattern).is_some_and(|tail| tail.starts_with(char::is_whitespace))
}

fn glob_matches(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let v: Vec<char> = value.chars().collect();
    let mut dp = vec![vec![false; v.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 0..p.len() {
        for j in 0..=v.len() {
            if !dp[i][j] {
                continue;
            }
            match p[i] {
                '*' => {
                    dp[i + 1][j] = true;
                    if j < v.len() {
                        dp[i][j + 1] = true;
                    }
                }
                '?' => {
                    if j < v.len() {
                        dp[i + 1][j + 1] = true;
                    }
                }
                c => {
                    if j < v.len() && c == v[j] {
                        dp[i + 1][j + 1] = true;
                    }
                }
            }
        }
    }
    dp[p.len()][v.len()]
}

fn normalize_for_rule(value: &str, root: &Path) -> String {
    use unicode_normalization::UnicodeNormalization;
    let raw = value.replace('\\', "/");
    let path = if raw.starts_with('/') || raw.get(1..2) == Some(":") || raw.starts_with("//") {
        PathBuf::from(raw)
    } else {
        root.join(raw.trim_start_matches("./"))
    };
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                clean.push(component.as_os_str())
            }
        }
    }
    let resolved = fs::canonicalize(&clean).unwrap_or(clean);
    let result = resolved.to_string_lossy().nfc().collect::<String>();
    #[cfg(target_os = "windows")]
    let result = result.to_ascii_lowercase();
    result
}

fn host(url: &str) -> Option<String> {
    let authority = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    Some(if authority.starts_with('[') {
        authority.split(']').next()?.trim_start_matches('[').to_ascii_lowercase()
    } else {
        authority.split(':').next()?.to_ascii_lowercase()
    })
}

fn domain_matches(pattern: &str, host: &str) -> bool {
    pattern == "*"
        || pattern == host
        || pattern.strip_prefix("*.").is_some_and(|suffix| host.ends_with(&format!(".{suffix}")))
}

fn bare_kind(name: &str) -> Option<RuleKind> {
    Some(match name {
        "Bash" => RuleKind::Bash,
        "Read" => RuleKind::Read,
        "Edit" => RuleKind::Edit,
        "Write" => RuleKind::Write,
        "WebFetch" => RuleKind::WebFetch,
        "WebSearch" => RuleKind::WebSearch,
        "Task" => RuleKind::Task,
        "Skill" => RuleKind::Skill,
        _ => return None,
    })
}

fn bare_pattern(kind: &RuleKind) -> &'static str {
    match kind {
        RuleKind::Read | RuleKind::Edit | RuleKind::Write => "/**",
        RuleKind::WebFetch | RuleKind::WebSearch => "*",
        RuleKind::Mcp => "*",
        _ => "*",
    }
}

fn nearest_tool_name(name: &str) -> Option<&'static str> {
    const TOOLS: &[&str] = &["Bash", "Read", "Edit", "Write", "WebFetch", "WebSearch", "Task", "Skill"];
    TOOLS.iter().copied().min_by_key(|tool| levenshtein(name, tool))
}

fn levenshtein(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, left) in a.chars().enumerate() {
        let mut next = vec![i + 1];
        for (j, right) in b.chars().enumerate() {
            next.push(if left == right { row[j] } else { 1 + row[j].min(row[j + 1]).min(next[j]) });
        }
        row = next;
    }
    row[b.chars().count()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    /// SAFE-086 SAFE-087: deny precedence beats project and user allows.
    fn deny_precedes_ask_and_allow() {
        let mut rules = RuleSet::new();
        rules.add_scoped(Effect::Allow, RuleScope::Project, "Bash(rm -f:*)");
        rules.add_scoped(Effect::Ask, RuleScope::Company, "Bash(rm:*)");
        rules.add_scoped(Effect::Deny, RuleScope::User, "Bash(rm:*)");
        assert_eq!(
            rules.first_match(Effect::Deny, &RuleKind::Bash, "rm -f x", Path::new("/tmp")).map(|r| r.effect),
            Some(Effect::Deny)
        );
    }

    #[test]
    /// SAFE-088 SAFE-089 SAFE-090 SAFE-091 SAFE-092: matching is boundary and path aware.
    fn prefix_rules_are_boundary_safe() {
        let git = Rule::parse(Effect::Allow, "Bash(git*)").unwrap();
        assert!(git.matches_value("git status", Path::new("/tmp/project")));
        assert!(git.matches_value("git-helper-malicious", Path::new("/tmp/project")));
        let path = Rule::parse(Effect::Allow, "Read(./src/**)").unwrap();
        assert!(path.matches_value("/tmp/project/src/main.rs", Path::new("/tmp/project")));
        assert!(!path.matches_value("/tmp/project/secrets/main.rs", Path::new("/tmp/project")));
        let confusable = Rule::parse(Effect::Allow, "Bash(safe-tool)").unwrap();
        assert!(!confusable.matches_value("ѕafe-tool", Path::new("/tmp/project")));
    }

    #[test]
    /// SAFE-094 SAFE-095: option and loader rules do not become a simple allow.
    fn malformed_rules_are_reported_and_ignored() {
        let rules = RuleSet::parse([
            "allow Reed(.env)",
            "allow WebFetch(domain:example.com)",
            "allow Bash(git status:*)",
        ]);
        assert_eq!(rules.invalid.len(), 1);
        assert_eq!(rules.invalid[0].suggestion.as_deref(), Some("Read(.env)"));
        assert_eq!(rules.allow.len(), 2);
    }

    #[test]
    /// CC-581 CC-594: bare public tool names and server-wide MCP rules are valid.
    fn bare_tool_rules_match_every_use() {
        let read = Rule::parse(Effect::Allow, "Read").unwrap();
        assert!(read.matches_value("/tmp/project/.env", Path::new("/tmp/project")));
        assert!(read.matches_value("/etc/hosts", Path::new("/tmp/project")));
        let bash = Rule::parse(Effect::Allow, "Bash").unwrap();
        assert!(bash.matches_value("cargo test", Path::new("/tmp/project")));
        let web = Rule::parse(Effect::Allow, "WebSearch").unwrap();
        assert!(web.matches_value("https://any.example/path", Path::new("/tmp/project")));
        let mcp = Rule::parse(Effect::Allow, "mcp__github").unwrap();
        assert!(mcp.matches_value("mcp__github__create_issue", Path::new("/tmp/project")));
        assert!(!mcp.matches_value("mcp__gitlab__create_issue", Path::new("/tmp/project")));
    }

    #[test]
    /// CC-582: `git *` includes bare git and subcommands, while `git*` also includes gitk.
    fn spaced_bash_wildcard_has_command_boundary() {
        let spaced = Rule::parse(Effect::Allow, "Bash(git *)").unwrap();
        assert!(spaced.matches_value("git", Path::new("/tmp/project")));
        assert!(spaced.matches_value("git log -5", Path::new("/tmp/project")));
        assert!(!spaced.matches_value("gitk", Path::new("/tmp/project")));
        let unspaced = Rule::parse(Effect::Allow, "Bash(git*)").unwrap();
        assert!(unspaced.matches_value("gitk", Path::new("/tmp/project")));
    }
}
