//! Asks the permission engine about each call, and turns its answer into what the sandbox holds
//! the call to.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_api::Confinement;
use blinkcode_config::{Behavior, Level, PermissionRule, Sandbox};
use blinkcode_engine::{PermissionCheck, Permissions, Verdict};
use blinkcode_permissions::{Action, Effect, Evaluation, PermissionEngine, Request, RuleSet};
use blinkcode_protocol::{Access, PermissionMode, RuleScope};

/// Logins of other programs, below the home folder. A command that needs one has to ask to
/// run outside the sandbox.
const LOGINS: [&str; 18] = [
    ".ssh",
    ".aws",
    ".azure",
    ".gnupg",
    ".kube",
    ".docker/config.json",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".cargo/credentials.toml",
    ".config/gh",
    ".config/gcloud",
    ".config/blink",
    ".config/op",
    ".password-store",
    ".terraform.d/credentials.tfrc.json",
    ".vercel",
];

pub struct Rules {
    pub settings: Sandbox,
    pub home: Option<PathBuf>,
    /// The project first, then folders the person added.
    pub roots: Vec<PathBuf>,
    /// Our own settings and data, which hold keys and sessions.
    pub own_folders: Vec<PathBuf>,
    /// Whether this machine can hold a command to the sandbox.
    pub can_confine: bool,
    /// A file that protects the person could not be read, so every call is asked about.
    pub cautious: bool,
    rules: Mutex<RuleSet>,
    /// One engine for each mode, made when it is first needed.
    engines: Mutex<HashMap<PermissionMode, Arc<PermissionEngine>>>,
}

impl Rules {
    pub fn new(given: &[PermissionRule], settings: Sandbox, roots: Vec<PathBuf>) -> Self {
        let mut rules = RuleSet::new();
        for rule in given {
            let effect = match rule.behavior {
                Behavior::Allow => Effect::Allow,
                Behavior::Ask => Effect::Ask,
                Behavior::Deny => Effect::Deny,
            };
            let scope = match rule.origin.level {
                Level::Company => blinkcode_permissions::RuleScope::Company,
                Level::Project => blinkcode_permissions::RuleScope::Project,
                Level::ProjectLocal => blinkcode_permissions::RuleScope::ProjectLocal,
                Level::CommandLine => blinkcode_permissions::RuleScope::Session,
                _ => blinkcode_permissions::RuleScope::User,
            };
            rules.add_scoped(effect, scope, whole(&rule.rule));
        }
        Self {
            settings,
            home: None,
            roots,
            own_folders: Vec::new(),
            can_confine: false,
            cautious: false,
            rules: Mutex::new(rules),
            engines: Mutex::default(),
        }
    }

    /// Rules that could not be read. They allow nothing.
    pub fn unread(&self) -> Vec<String> {
        lock(&self.rules).invalid.iter().map(|rule| format!("{}: {}", rule.text, rule.reason)).collect()
    }

    fn engine(&self, mode: PermissionMode) -> Arc<PermissionEngine> {
        let mut engines = lock(&self.engines);
        let engine = engines.entry(mode).or_insert_with(|| {
            let root = self.roots.first().cloned().unwrap_or_default();
            Arc::new(PermissionEngine::new(lock(&self.rules).clone(), mode, root))
        });
        Arc::clone(engine)
    }

    fn evaluate(&self, request: &PermissionCheck<'_>, mode: PermissionMode) -> Evaluation {
        let name = |field: &str| request.input[field].as_str().unwrap_or("general").to_owned();
        let asked = match request.tool {
            "Task" => Request::Task { name: name("subagent_type") },
            "Skill" => Request::Skill { name: name("skill") },
            _ => Request::Access(request.access.clone()),
        };
        self.engine(mode).decide_request(&asked)
    }

    /// What a call may touch once it is allowed.
    fn confinement(&self, request: &PermissionCheck<'_>, evaluation: &Evaluation) -> Confinement {
        let unconfined = matches!(request.access, Access::Execute { unconfined_reason: Some(_), .. });
        let switched_off = self.settings.enabled == Some(false) && !self.settings.required;
        if request.mode == PermissionMode::Bypass || unconfined || switched_off {
            return Confinement::None;
        }
        let mut writable = self.roots.clone();
        writable.push(std::env::temp_dir());
        writable.extend(self.settings.writable.iter().map(|path| self.resolve(path)));
        let mut unreadable = self.hidden();
        match request.access {
            // The person said yes to exactly these.
            Access::Write { paths } => writable.extend(paths.iter().cloned()),
            Access::Read { paths } => {
                unreadable.retain(|hidden| !paths.iter().any(|path| path.starts_with(hidden)))
            }
            _ => {}
        }
        let network = !self.settings.network.allowed_domains.is_empty()
            && evaluation.shell.as_ref().is_none_or(|shell| shell.network || shell.unknown);
        // The sandbox names real places only.
        writable.retain(|path| path.exists());
        unreadable.retain(|path| path.exists());
        Confinement::Sandbox { writable, unreadable, network }
    }

    fn hidden(&self) -> Vec<PathBuf> {
        let logins = self.home.iter().flat_map(|home| LOGINS.iter().map(|name| home.join(name)));
        let mut hidden: Vec<PathBuf> = logins.chain(self.own_folders.iter().cloned()).collect();
        let readable: Vec<PathBuf> = self.settings.readable.iter().map(|path| self.resolve(path)).collect();
        hidden.retain(|path| !readable.iter().any(|open| path.starts_with(open)));
        hidden.extend(self.settings.unreadable.iter().map(|path| self.resolve(path)));
        hidden
    }

    fn resolve(&self, path: &str) -> PathBuf {
        match (path.strip_prefix("~/"), &self.home) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => self.roots.first().map_or_else(|| PathBuf::from(path), |root| root.join(path)),
        }
    }

    /// Without a sandbox every command is asked about, unless a rule of the person or the
    /// fact that it only reads lets it run in the strictest mode too.
    fn without_sandbox(&self, request: &PermissionCheck<'_>) -> Option<Verdict> {
        let is_command = matches!(request.access, Access::Execute { .. });
        let wanted = self.settings.enabled != Some(false) || self.settings.required;
        if !is_command || self.can_confine || !wanted {
            return None;
        }
        if self.settings.required {
            let reason = "Commands must run in the sandbox here, and this machine has none.".into();
            return Some(Verdict::Deny { reason });
        }
        if self.evaluate(request, PermissionMode::Default).action == Action::Allow {
            return Some(Verdict::Allow { by: "a rule".into(), confinement: Confinement::None });
        }
        let evaluation = self.evaluate(request, request.mode);
        if evaluation.action == Action::Deny {
            return None;
        }
        Some(Verdict::Ask {
            reason: "This machine can't hold commands to a sandbox, so each one is asked about.".into(),
            suggested_rule: evaluation.suggested_rule.clone(),
            destructive: evaluation.shell.is_some_and(|shell| shell.destructive),
            confinement: Confinement::None,
        })
    }
}

/// `Read` alone means every use of it.
fn whole(rule: &str) -> String {
    match rule.trim() {
        name @ ("Bash" | "Task" | "Skill") => format!("{name}(*)"),
        name @ ("Read" | "Edit" | "Write") => format!("{name}(/**)"),
        other => other.to_owned(),
    }
}

impl Permissions for Rules {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let evaluation = self.evaluate(request, request.mode);
        if self.cautious && evaluation.action != Action::Deny {
            return Verdict::Ask {
                reason: "A settings file with rules can't be read, so every call is asked about.".into(),
                suggested_rule: None,
                destructive: false,
                confinement: self.confinement(request, &evaluation),
            };
        }
        // In this mode nothing asks. Only a rule that says no still counts.
        if request.mode == PermissionMode::Bypass && evaluation.action != Action::Deny {
            return Verdict::Allow { by: "mode bypass".into(), confinement: Confinement::None };
        }
        if let Some(verdict) = self.without_sandbox(request) {
            return verdict;
        }
        match evaluation.action {
            Action::Allow => {
                let confinement = self.confinement(request, &evaluation);
                Verdict::Allow { by: evaluation.reason, confinement }
            }
            Action::Deny => Verdict::Deny { reason: sentence(&evaluation.reason) },
            Action::Ask => Verdict::Ask {
                confinement: self.confinement(request, &evaluation),
                reason: sentence(&evaluation.reason),
                suggested_rule: evaluation.suggested_rule,
                destructive: evaluation.shell.is_some_and(|shell| shell.destructive),
            },
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        let mut only = RuleSet::new();
        only.add(Effect::Deny, whole(rule));
        if !only.invalid.is_empty() {
            // `mcp__a__b` and names of other tools.
            return !rule.contains('(') && rule == request.tool || rule.contains('(');
        }
        let root = self.roots.first().cloned().unwrap_or_default();
        let engine = PermissionEngine::new(only, PermissionMode::Bypass, root);
        engine.decide(request.access).action == Action::Deny
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        let mut rules = lock(&self.rules);
        let before = rules.invalid.len();
        rules.add_scoped(Effect::Allow, blinkcode_permissions::RuleScope::Session, whole(rule));
        if rules.invalid.len() > before {
            return Err(rules.invalid.pop().map(|rule| rule.reason).unwrap_or_default());
        }
        lock(&self.engines).clear();
        match scope {
            RuleScope::Session => Ok(()),
            _ => Err("it holds for this session; writing it to the settings comes next".into()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sentence(reason: &str) -> String {
    let mut letters = reason.trim_end_matches('.').chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{first}{}.", letters.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use blinkcode_config::Origin;
    use serde_json::json;
    use std::path::Path;

    struct Case {
        folder: tempfile::TempDir,
        rules: Rules,
    }

    impl Case {
        fn new(rules: &[(Behavior, &str)], can_confine: bool) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path().canonicalize().unwrap().join("project");
            std::fs::create_dir_all(&root).unwrap();
            let given: Vec<PermissionRule> = rules
                .iter()
                .map(|(behavior, rule)| PermissionRule {
                    behavior: *behavior,
                    rule: (*rule).into(),
                    origin: Origin { level: Level::User, file: "settings.json".into(), line: 1 },
                })
                .collect();
            let mut rules = Rules::new(&given, Sandbox::default(), vec![root]);
            rules.can_confine = can_confine;
            rules.home = Some(folder.path().canonicalize().unwrap());
            Self { folder, rules }
        }

        fn root(&self) -> PathBuf {
            self.rules.roots[0].clone()
        }

        fn ask(&self, mode: PermissionMode, tool: &str, access: &Access) -> Verdict {
            let input = json!({"command": "x"});
            self.rules.check(&PermissionCheck { tool, input: &input, access, mode, cwd: &self.root() })
        }

        fn run(&self, mode: PermissionMode, command: &str) -> Verdict {
            let access =
                Access::Execute { command: command.into(), cwd: self.root(), unconfined_reason: None };
            self.ask(mode, "Bash", &access)
        }
    }

    use PermissionMode::{Auto, Bypass, Default};

    /// Nothing asks in this mode, also not about what the shell parser can't read. A deny rule
    /// still counts.
    #[test]
    fn bypass_asks_nothing_and_keeps_deny_rules() {
        let case = Case::new(&[(Behavior::Deny, "Bash(git push:*)")], false);
        for command in ["rm -rf /tmp/x", "for f in *; do echo $f; done", "cat /etc/hosts", "echo $((1+"] {
            let verdict = case.run(Bypass, command);
            assert!(
                matches!(verdict, Verdict::Allow { confinement: Confinement::None, .. }),
                "{command}: {verdict:?}"
            );
        }
        assert!(matches!(case.run(Bypass, "git push origin main"), Verdict::Deny { .. }));
        let outside = Access::Read { paths: vec!["/etc/hosts".into()] };
        assert!(matches!(case.ask(Bypass, "Read", &outside), Verdict::Allow { .. }));
    }

    /// SAFE-080, MODEL-301
    #[test]
    fn a_command_in_the_sandbox_sees_no_login() {
        let case = Case::new(&[], true);
        std::fs::create_dir_all(case.folder.path().join(".ssh")).unwrap();
        std::fs::write(case.folder.path().join(".netrc"), "x").unwrap();
        let verdict = case.run(Auto, "cargo test");
        let Verdict::Allow { confinement: Confinement::Sandbox { writable, unreadable, network }, .. } =
            verdict
        else {
            panic!("{verdict:?}");
        };
        let home = case.folder.path().canonicalize().unwrap();
        assert!(writable.contains(&case.root()) && !network);
        assert!(unreadable.contains(&home.join(".ssh")) && unreadable.contains(&home.join(".netrc")));
        assert!(!unreadable.contains(&home.join(".aws")), "places that don't exist can't be named");
    }

    #[test]
    fn without_a_sandbox_commands_are_asked_about() {
        let case = Case::new(&[(Behavior::Allow, "Bash(cargo test:*)")], false);
        assert!(matches!(
            case.run(Auto, "make install"),
            Verdict::Ask { confinement: Confinement::None, .. }
        ));
        assert!(matches!(case.run(Auto, "cargo test --all"), Verdict::Allow { .. }));
        let mut strict = Case::new(&[], false);
        strict.rules.settings.required = true;
        assert!(matches!(strict.run(Auto, "ls"), Verdict::Deny { .. }));
    }

    /// CC-038
    #[test]
    fn a_bare_name_means_every_use() {
        let case = Case::new(&[(Behavior::Allow, "Edit"), (Behavior::Deny, "Read")], true);
        assert!(case.rules.unread().is_empty(), "{:?}", case.rules.unread());
        let read = Access::Read { paths: vec![case.root().join("a")] };
        assert!(matches!(case.ask(Default, "Read", &read), Verdict::Deny { .. }));
    }

    #[test]
    fn broken_settings_make_every_call_a_question() {
        let mut case = Case::new(&[], true);
        case.rules.cautious = true;
        let read = Access::Read { paths: vec![case.root().join("a")] };
        for mode in [Default, Auto, Bypass] {
            assert!(matches!(case.ask(mode, "Read", &read), Verdict::Ask { .. }), "{mode:?}");
        }
    }

    /// CC-612
    #[test]
    fn the_condition_of_a_hook_looks_into_a_chain() {
        let case = Case::new(&[], true);
        let input = json!({});
        let fits = |rule: &str, command: &str| {
            let access =
                Access::Execute { command: command.into(), cwd: case.root(), unconfined_reason: None };
            let check = PermissionCheck {
                tool: "Bash",
                input: &input,
                access: &access,
                mode: Default,
                cwd: Path::new("/"),
            };
            case.rules.rule_fits(rule, &check)
        };
        assert!(fits("Bash(git *)", "npm test && git push"));
        assert!(!fits("Bash(git *)", "ls"));
        assert!(fits("Bash", "ls"));
    }

    #[test]
    fn always_holds_from_then_on() {
        let case = Case::new(&[], true);
        assert!(matches!(case.run(Default, "make build"), Verdict::Ask { .. }));
        case.rules.remember("Bash(make build)", RuleScope::Session).unwrap();
        assert!(matches!(case.run(Default, "make build"), Verdict::Allow { .. }));
        assert!(case.rules.remember("Bash(", RuleScope::Session).is_err());
    }
}
