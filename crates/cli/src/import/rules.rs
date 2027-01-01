//! Rules of OpenCode as rules of ours.
//!
//! There the last rule that fits counts. Here a refusal always wins, then a question, then a
//! permission. So the order is worked out first, and what can't be said here is told: never does
//! a refusal get lost without a word.

use blinkcode_config::Edit;
use serde_json::{Map, Value};

use super::{Around, Step, owned};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    Allow,
    Ask,
    Deny,
}

impl Effect {
    fn read(value: &Value) -> Option<Self> {
        Some(match value.as_str()? {
            "allow" => Self::Allow,
            "ask" => Self::Ask,
            "deny" => Self::Deny,
            _ => return None,
        })
    }

    fn list(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Rule {
    action: String,
    resource: String,
    effect: Effect,
}

impl Rule {
    fn is_for_all(&self) -> bool {
        self.resource == "*"
    }

    fn shown(&self) -> String {
        format!("{} {} {}", self.effect.list(), self.action, self.resource)
    }
}

/// Whether a pattern fits a text. A star stands for anything, folders too.
fn fits(pattern: &str, text: &str) -> bool {
    // A pattern such as `git status *` is also for the command alone.
    if let Some(start) = pattern.strip_suffix(" *")
        && !start.contains(['*', '?'])
        && text == start
    {
        return true;
    }
    let (pattern, text): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut at, mut from) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while from < text.len() {
        if at < pattern.len() && pattern[at] == '*' {
            star = Some((at, from));
            at += 1;
        } else if at < pattern.len() && (pattern[at] == '?' && text[from] != '*' || pattern[at] == text[from])
        {
            (at, from) = (at + 1, from + 1);
        } else if let Some((star_at, taken)) = star {
            (at, from) = (star_at + 1, taken + 1);
            star = Some((star_at, taken + 1));
        } else {
            return false;
        }
    }
    pattern[at..].iter().all(|letter| *letter == '*')
}

/// Whether everything the second rule is for is also something the first is for.
fn covers(all: &Rule, part: &Rule) -> bool {
    fits(&all.action, &part.action) && fits(&all.resource, &part.resource)
}

/// The list of today, `[{"action": …, "resource": …, "effect": …}]`.
pub fn from_list(value: &Value, around: &Around<'_>) -> Vec<Step> {
    let mut rules = Vec::new();
    let mut steps = Vec::new();
    for entry in value.as_array().into_iter().flatten() {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
        match (text("action"), text("resource"), entry.get("effect").and_then(Effect::read)) {
            (Some(action), Some(resource), Some(effect)) => rules.push(Rule { action, resource, effect }),
            _ => steps.push(Step::lost("permissions", format!("the rule {entry} can't be read"))),
        }
    }
    steps.extend(translate(rules, "permissions", around));
    steps
}

/// The older form, `{"bash": {"git push": "ask"}}`, also with one word for a tool or for all.
pub fn from_object(value: &Value, around: &Around<'_>) -> Vec<Step> {
    let rule = |action: &str, resource: &str, effect| {
        let action = match action {
            "bash" => "shell",
            "task" => "subagent",
            action => action,
        };
        Rule { action: action.to_owned(), resource: resource.to_owned(), effect }
    };
    if let Some(effect) = Effect::read(value) {
        return translate(vec![rule("*", "*", effect)], "permission", around);
    }
    let mut rules = Vec::new();
    let mut steps = Vec::new();
    for (action, entry) in value.as_object().unwrap_or(&Map::new()) {
        if let Some(effect) = Effect::read(entry) {
            rules.push(rule(action, "*", effect));
            continue;
        }
        for (resource, effect) in entry.as_object().unwrap_or(&Map::new()) {
            match Effect::read(effect) {
                Some(effect) => rules.push(rule(action, resource, effect)),
                None => steps.push(Step::lost(
                    format!("permission.{action}"),
                    format!("{resource}: {effect} can't be read"),
                )),
            }
        }
    }
    steps.extend(translate(rules, "permission", around));
    steps
}

fn translate(rules: Vec<Rule>, key: &str, around: &Around<'_>) -> Vec<Step> {
    // A rule counts for nothing when a later one is for all it is for.
    let live: Vec<&Rule> = rules
        .iter()
        .enumerate()
        .filter(|(at, rule)| !rules[at + 1..].iter().any(|later| covers(later, rule)))
        .map(|(_, rule)| rule)
        .collect();
    let mut steps = Vec::new();
    for (at, rule) in live.iter().enumerate() {
        let exceptions: Vec<&Rule> = live[at + 1..]
            .iter()
            .copied()
            .filter(|later| later.effect < rule.effect && covers(rule, later))
            .collect();
        steps.push(one(rule, &exceptions, key, around));
    }
    if !steps.is_empty() {
        steps.push(Step::no_equal(
            key,
            "what no rule names is allowed there. Here commands run in the sandbox, and the rest is asked about",
        ));
    }
    steps
}

fn one(rule: &Rule, exceptions: &[&Rule], key: &str, around: &Around<'_>) -> Step {
    let from = format!("{key}, {}", rule.shown());
    let ask_before_commands = |says: &str| {
        Step::becomes(from.clone(), says, vec![Edit::Set(owned(&["sandbox", "autoAllow"]), false.into())])
    };
    if rule.action == "*" {
        return match rule.effect {
            Effect::Allow => Step::no_equal(
                from,
                "not brought over: here the program asks. `--permission-mode bypass` allows as much for one run",
            ),
            Effect::Ask if exceptions.is_empty() => {
                let ask = |tool: &str| Edit::Add(owned(&["permissions", "ask"]), tool.into());
                let all = ["Bash", "Read", "Edit", "WebFetch", "WebSearch", "Skill", "Task"];
                let says = format!("permissions.ask {}", all.join(", "));
                Step::becomes(from, says, all.map(ask).to_vec())
            }
            Effect::Ask => Step {
                is_wider: true,
                ..ask_before_commands(
                    "sandbox.autoAllow false, so that commands are asked about unless a rule allows them. Reading in the project, also by a command, and skills aren't",
                )
            },
            Effect::Deny => Step::lost(from, "a rule for all tools at once has no equal here"),
        };
    }
    if rule.effect != Effect::Allow && rule.is_for_all() && !exceptions.is_empty() {
        let names: Vec<&str> = exceptions.iter().map(|rule| rule.resource.as_str()).collect();
        let but = names.join(", ");
        if rule.action == "shell" {
            let mut step = ask_before_commands(&if rule.effect == Effect::Deny {
                format!(
                    "all commands but {but} are refused there. A refusal always wins here, so the others are asked about: sandbox.autoAllow false"
                )
            } else {
                "sandbox.autoAllow false, so that commands are asked about unless a rule allows them. Those that only read, such as `ls`, aren't"
                    .to_owned()
            });
            step.is_wider = true;
            return step;
        }
        if rule.effect == Effect::Deny {
            let Some((ours, _)) = named(rule, around) else { return no_name(rule, from) };
            let says = format!(
                "all but {but} is refused there. A refusal always wins here, so all of it is asked about: ask {ours}"
            );
            let mut step =
                Step::becomes(from, says, vec![Edit::Add(owned(&["permissions", "ask"]), ours.into())]);
            step.is_wider = true;
            return step;
        }
    }
    if rule.effect == Effect::Ask && rule.is_for_all() {
        match rule.action.as_str() {
            // With exceptions the usual mode has to do it: a question would win over them.
            "edit" if !exceptions.is_empty() => {
                return Step::becomes(
                    from,
                    "permissions.defaultMode default, in which changes are asked about",
                    vec![Edit::Set(owned(&["permissions", "defaultMode"]), "default".into())],
                );
            }
            _ => {}
        }
    }
    if rule.action == "external_directory" {
        return outside(rule, from);
    }
    let Some((ours, is_whole)) = named(rule, around) else { return no_name(rule, from) };
    let list = rule.effect.list();
    let mut says = format!("permissions.{list} {ours}");
    if !exceptions.is_empty() {
        let names: Vec<&str> = exceptions.iter().map(|rule| rule.resource.as_str()).collect();
        says.push_str(&format!(". Stricter than there, where {} was an exception", names.join(", ")));
    }
    let is_wider = !is_whole && rule.effect != Effect::Allow;
    if is_wider {
        says.push_str(". A star there also stands for folders in between, and here only for one name");
    }
    let mut step = Step::becomes(from, says, vec![Edit::Add(owned(&["permissions", list]), ours.into())]);
    step.is_wider = is_wider;
    step
}

fn no_name(rule: &Rule, from: String) -> Step {
    let why = format!("there is no rule here for {} {}", rule.action, rule.resource);
    if rule.effect == Effect::Allow { Step::no_equal(from, why) } else { Step::lost(from, why) }
}

/// Folders outside the project are asked about here unless they are named.
fn outside(rule: &Rule, from: String) -> Step {
    match rule.effect {
        Effect::Allow if !rule.is_for_all() => {
            let folder = rule.resource.replace("$HOME", "~");
            let folder = folder.trim_end_matches('*').trim_end_matches('/').to_owned();
            let says = format!("permissions.additionalDirectories {folder}");
            Step::becomes(
                from,
                says,
                vec![Edit::Add(owned(&["permissions", "additionalDirectories"]), folder.into())],
            )
        }
        Effect::Allow => {
            Step::no_equal(from, "not brought over: here everything outside the project is asked about")
        }
        Effect::Ask => {
            Step::no_equal(from, "nothing to do: files outside the project are asked about here anyway")
        }
        Effect::Deny => match path(&rule.resource, false) {
            Some((path, _)) if !rule.is_for_all() => Step::becomes(
                from,
                format!("permissions.deny Read({path}) and Edit({path})"),
                ["Read", "Edit"]
                    .map(|tool| Edit::Add(owned(&["permissions", "deny"]), format!("{tool}({path})").into()))
                    .to_vec(),
            ),
            _ => Step::lost(from, "files outside the project are asked about here, and not refused"),
        },
    }
}

/// Our name for what a rule is for, and whether it is for all of it.
fn named(rule: &Rule, around: &Around<'_>) -> Option<(String, bool)> {
    let whole = |tool: &str| Some((tool.to_owned(), true));
    let inside = |tool: &str, text: &str| Some((format!("{tool}({text})"), true));
    let resource = rule.resource.as_str();
    match (rule.action.as_str(), resource) {
        ("shell", "*") => whole("Bash"),
        // Brackets of a class mean themselves there.
        ("shell", line) => inside("Bash", &line.replace('[', "\\[")),
        ("read", "*") => whole("Read"),
        // A permission for the project is enough of one.
        ("edit", "*") if rule.effect == Effect::Allow => whole("Edit(./**)"),
        ("edit", "*") => whole("Edit"),
        ("read" | "edit", resource) => {
            let tool = if rule.action == "read" { "Read" } else { "Edit" };
            let (path, is_whole) = path(resource, !around.is_own())?;
            Some((format!("{tool}({path})"), is_whole))
        }
        ("glob", "*") => whole("Glob"),
        ("grep", "*") => whole("Grep"),
        ("webfetch", "*") => whole("WebFetch"),
        ("webfetch", address) => {
            let rest = address.split_once("://")?.1;
            let (host, path) = rest.split_once('/').unwrap_or((rest, "*"));
            (path == "*" && !host.is_empty() && !host.contains(['?', '@', ':']))
                .then(|| (format!("WebFetch(domain:{host})"), true))
        }
        ("websearch", "*") => whole("WebSearch"),
        ("subagent", "*") => whole("Task"),
        ("subagent", name) => inside("Task", name),
        ("skill", "*") => whole("Skill"),
        ("skill", name) => inside("Skill", name),
        ("question", "*") => whole("AskUserQuestion"),
        (action, "*") => {
            // `server_tool`: both may hold an underscore, so the servers of the file decide.
            let fitting = |name: &str| {
                name.chars()
                    .map(|c| if c.is_ascii_alphanumeric() || "_-".contains(c) { c } else { '_' })
                    .collect::<String>()
            };
            let server =
                around.servers.iter().filter(|name| action.starts_with(&format!("{}_", fitting(name))));
            let server = server.max_by_key(|name| name.len())?;
            let tool = &action[fitting(server).len() + 1..];
            Some((format!("mcp__{server}__{tool}"), true))
        }
        _ => None,
    }
}

/// A path pattern. There a star also stands for folders. False when ours is for less.
fn path(pattern: &str, is_of_project: bool) -> Option<(String, bool)> {
    let pattern = pattern.replace("$HOME", "~").replace('[', "\\[");
    if pattern == "~" || pattern == "~/*" {
        return Some(("~/**".into(), true));
    }
    let mut is_whole = true;
    let count = pattern.split('/').count();
    let mut parts: Vec<String> = Vec::new();
    for (at, part) in pattern.split('/').enumerate() {
        match part {
            "*" | "**" => parts.push("**".into()),
            // Alone it is a name in any folder.
            part if part.starts_with('*') && count > 1 && at > 0 => {
                is_whole &= !part[1..].contains('*') || at + 1 == count;
                parts.extend(["**".to_owned(), part.to_owned()]);
            }
            part => {
                is_whole &= !part.contains('*') || count == 1;
                parts.push(part.to_owned());
            }
        }
    }
    parts.dedup_by(|a, b| a == "**" && b == "**");
    let path = parts.join("/");
    let path = if path.starts_with('/') {
        // One slash is the folder of the settings here, and two are the disk.
        format!("/{path}")
    } else if path.starts_with('~') || !path.contains('/') {
        path
    } else {
        let path = path.trim_start_matches("./");
        if is_of_project { format!("/{path}") } else { format!("./{path}") }
    };
    Some((path, is_whole))
}

#[cfg(test)]
mod tests {
    use blinkcode_config::{Behavior, Level};
    use blinkcode_permissions::{Action, Call, PermissionEngine, Places, RuleSet, Sandbox};
    use blinkcode_protocol::{Access, PermissionMode};
    use serde_json::json;

    use super::*;
    use crate::import::Does;

    fn translated(rules: &Value) -> Vec<Step> {
        let folder = tempfile::tempdir().unwrap();
        let paths = blinkcode_config::Paths {
            config: folder.path().into(),
            data: folder.path().into(),
            home: None,
            company: Vec::new(),
            managed: Vec::new(),
        };
        let config =
            blinkcode_config::Config::load(blinkcode_config::Options::new(paths, folder.path())).unwrap();
        let around = Around {
            config: &config,
            level: Level::User,
            servers: vec!["my_db".into(), "my".into()],
            at_blink: &[],
        };
        if rules.is_array() { from_list(rules, &around) } else { from_object(rules, &around) }
    }

    /// Each rule as `list rule`, with `!` where less is protected than there.
    fn short(rules: Value) -> Vec<String> {
        let all = translated(&rules);
        let edits = all.iter().flat_map(|step| {
            let mark = if step.is_wider { "!" } else { "" };
            let edits = if let Does::Edits(edits) = &step.does { edits.clone() } else { Vec::new() };
            let shown = edits.into_iter().map(move |edit| match edit {
                Edit::Add(path, value) => format!("{mark}{} {}", path[1], value.as_str().unwrap()),
                Edit::Set(path, value) => format!("{mark}{} {value}", path[1]),
                edit => panic!("{edit:?}"),
            });
            let lost = (step.is_wider && step.does == Does::Nothing).then(|| format!("!lost {}", step.from));
            shown.chain(lost)
        });
        edits.collect()
    }

    fn rule(action: &str, resource: &str, effect: &str) -> Value {
        json!({"action": action, "resource": resource, "effect": effect})
    }

    /// The example of its documentation.
    #[test]
    fn commands_are_asked_about_except_those_that_are_allowed() {
        let rules = json!([
            rule("shell", "*", "ask"),
            rule("shell", "git status *", "allow"),
            rule("shell", "git push *", "deny"),
        ]);
        assert_eq!(short(rules), ["!autoAllow false", "allow Bash(git status *)", "deny Bash(git push *)"]);
        assert_eq!(short(json!([rule("shell", "*", "ask")])), ["ask Bash"]);
        let older = json!({"bash": {"*": "ask", "git status *": "allow", "git push *": "deny"}});
        assert_eq!(short(older), ["!autoAllow false", "allow Bash(git status *)", "deny Bash(git push *)"]);
    }

    #[test]
    fn the_last_rule_counts_there_and_a_refusal_here() {
        // The refusal is dead there, because a later rule is for all it is for.
        let dead = json!([rule("shell", "git push *", "deny"), rule("shell", "git *", "allow")]);
        assert_eq!(short(dead), ["allow Bash(git *)"]);
        // An exception can't be said here, and the stricter side is taken.
        let exception = json!([rule("read", "*.env", "deny"), rule("read", "a.env", "allow")]);
        assert_eq!(short(exception), ["deny Read(*.env)", "allow Read(a.env)"]);
        // Everything but one thing refused would refuse that one too. It is asked about, aloud.
        let but = json!([rule("shell", "*", "deny"), rule("shell", "make *", "allow")]);
        assert_eq!(short(but), ["!autoAllow false", "allow Bash(make *)"]);
        let but = json!([rule("skill", "*", "deny"), rule("skill", "deploy", "allow")]);
        assert_eq!(short(but), ["!ask Skill", "allow Skill(deploy)"]);
        assert_eq!(short(json!([rule("shell", "*", "deny")])), ["deny Bash"]);
    }

    #[test]
    fn paths_mean_the_same_files() {
        let paths = json!([
            rule("read", "secrets/*", "deny"),
            rule("read", "*.env", "deny"),
            rule("edit", "packages/docs/*.mdx", "deny"),
            rule("edit", "~/reference/*", "deny"),
            rule("read", "$HOME/.ssh/*", "deny"),
            rule("read", "/srv/data/*", "deny"),
            rule("edit", "a/b*c/d", "deny"),
        ]);
        assert_eq!(
            short(paths),
            [
                "deny Read(./secrets/**)",
                "deny Read(*.env)",
                "deny Edit(./packages/docs/**/*.mdx)",
                "deny Edit(~/reference/**)",
                "deny Read(~/.ssh/**)",
                "deny Read(//srv/data/**)",
                "!deny Edit(./a/b*c/d)",
            ]
        );
    }

    /// Chance that is the same on every run.
    struct Chance(u64);

    impl Chance {
        fn below(&mut self, most: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % most
        }

        fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
            all[self.below(all.len())]
        }

        fn rule(&mut self) -> Rule {
            let action = self
                .one(&["shell", "shell", "shell", "read", "read", "edit", "edit", "webfetch", "skill", "*"]);
            let resource = match action {
                "shell" => self.one(&PATTERNS),
                "read" | "edit" => self.one(&PATHS),
                "webfetch" => self.one(&SITES),
                "skill" => self.one(&["*", "deploy", "de*", "review"]),
                _ => "*",
            };
            let effect = [Effect::Allow, Effect::Ask, Effect::Deny][self.below(3)];
            Rule { action: action.into(), resource: resource.into(), effect }
        }
    }

    const PATTERNS: [&str; 16] = [
        "*",
        "*",
        "git *",
        "git status *",
        "git push *",
        "git push --force *",
        "rm *",
        "rm -rf *",
        "make *",
        "make test",
        "npm run *",
        "npm run build",
        "ls *",
        "* --force",
        "cargo t* *",
        "git pu*",
    ];
    const PATHS: [&str; 14] = [
        "*",
        "*",
        "*.env",
        "*.env.*",
        "src/*",
        "src/*.rs",
        "docs/*",
        "docs/a.md",
        "a.env",
        "secrets/*",
        "src/deep/*",
        "*.md",
        "s*c/main.rs",
        "src/ma?n.rs",
    ];
    const SITES: [&str; 5] =
        ["*", "https://a.example/*", "https://*.b.example/*", "https://a.example/x/*", "http*"];
    const LINES: [&[&str]; 18] = [
        &["git status"],
        &["git status --short"],
        &["git push"],
        &["git push --force origin main"],
        &["git log -1"],
        &["rm a"],
        &["rm -rf build"],
        &["make"],
        &["make test"],
        &["make install"],
        &["npm run build"],
        &["npm run lint"],
        &["ls"],
        &["ls -la src"],
        &["cargo test --locked"],
        &["cargo build"],
        &["make test", "git push"],
        &["git status", "rm -rf build"],
    ];
    const FILES: [&str; 11] = [
        "a.env",
        "deep/b.env",
        "x.env.local",
        "src/main.rs",
        "src/deep/lib.rs",
        "src/a.md",
        "docs/a.md",
        "docs/deep/b.md",
        "secrets/key.txt",
        "README.md",
        "Makefile",
    ];

    /// What OpenCode answers, as its documentation says: the last rule that fits counts, and without
    /// one everything is allowed. Of a line with several commands the strictest answer counts.
    fn theirs(rules: &[Rule], action: &str, resources: &[&str]) -> (Effect, Option<Rule>) {
        let of_one = |resource: &&str| {
            let fitting =
                rules.iter().rfind(|rule| fits(&rule.action, action) && fits(&rule.resource, resource));
            (fitting.map_or(Effect::Allow, |rule| rule.effect), fitting.cloned())
        };
        resources.iter().map(of_one).max_by_key(|(effect, _)| *effect).unwrap()
    }

    /// What our own engine answers after the import, in the usual mode and with a sandbox.
    fn engine(steps: &[Step], root: &std::path::Path) -> PermissionEngine {
        let mut set = RuleSet::new();
        let mut sandbox = Sandbox { works: true, ..Sandbox::default() };
        let edits = steps.iter().filter_map(|step| match &step.does {
            Does::Edits(edits) => Some(edits),
            _ => None,
        });
        for edit in edits.flatten() {
            match edit {
                Edit::Set(path, _) if path[1] == "autoAllow" => sandbox.auto_allow = false,
                Edit::Add(path, value) => {
                    let behavior = match path[1].as_str() {
                        "allow" => Behavior::Allow,
                        "ask" => Behavior::Ask,
                        "deny" => Behavior::Deny,
                        _ => continue,
                    };
                    set = set.with(behavior, value.as_str().unwrap());
                }
                _ => {}
            }
        }
        assert!(set.problems().is_empty(), "{:?}", set.problems());
        PermissionEngine::new(set, Places::new(root, None)).with_sandbox(sandbox)
    }

    /// Both answer the same calls. Whatever is more open here is named by a line of its own, about
    /// the very rule that was stricter there.
    #[test]
    fn nothing_opens_without_a_line_that_says_so() {
        // Not in the folder for temporary files, where reading never asks.
        let folder = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = folder.path().canonicalize().unwrap();
        for file in FILES {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }
        // `CHANCE=7 ROUNDS=2000` asks for others and for more.
        let asked = |name: &str| std::env::var(name).ok().and_then(|text| text.parse::<u64>().ok());
        let mut chance = Chance(asked("CHANCE").unwrap_or(20_261_230));
        let rounds = asked("ROUNDS").unwrap_or(200);
        let (mut calls, mut stricter, mut named) = (0, 0, 0);
        for _ in 0..rounds {
            let rules: Vec<Rule> = (0..1 + chance.below(6)).map(|_| chance.rule()).collect();
            let list = rules.iter().map(|one| rule(&one.action, &one.resource, one.effect.list())).collect();
            let steps = translated(&Value::Array(list));
            let engine = engine(&steps, &root);
            let mut check = |action: &str, resources: &[&str], tool: &str, input: Value, access: Access| {
                let call = Call { tool, input: &input, access: &access, mode: PermissionMode::Default };
                let here = match engine.decide(&call).action {
                    Action::Allow => Effect::Allow,
                    Action::Ask => Effect::Ask,
                    Action::Deny => Effect::Deny,
                };
                let (there, by) = theirs(&rules, action, resources);
                calls += 1;
                stricter += usize::from(here > there);
                if here < there {
                    let by = by.unwrap();
                    let is_named = steps.iter().any(|step| step.is_wider && step.from.ends_with(&by.shown()));
                    assert!(
                        is_named,
                        "{resources:?} is {there:?} there by {} and {here:?} here\n{:#?}\n{steps:#?}",
                        by.shown(),
                        rules.iter().map(Rule::shown).collect::<Vec<_>>()
                    );
                    named += 1;
                }
            };
            for line in LINES {
                let command = line.join(" && ");
                let input = json!({"command": command});
                let access = Access::Execute {
                    command,
                    cwd: root.clone(),
                    unconfined_reason: None,
                    hosts: Vec::new(),
                };
                check("shell", line, "Bash", input, access);
            }
            for file in FILES {
                let path = root.join(file);
                let input = json!({"file_path": path});
                check("read", &[file], "Read", input.clone(), Access::Read { paths: vec![path.clone()] });
                check("edit", &[file], "Edit", input, Access::Write { paths: vec![path] });
            }
            for url in ["https://a.example/x/y", "https://c.b.example/", "https://other.example/a"] {
                check(
                    "webfetch",
                    &[url],
                    "WebFetch",
                    json!({"url": url}),
                    Access::Network { url: url.into() },
                );
            }
            for name in ["deploy", "review", "other"] {
                check("skill", &[name], "Skill", json!({"skill": name}), Access::None);
            }
        }
        println!("{calls} calls: {stricter} stricter here, {named} more open and named");
        assert!(calls > 9_000 && stricter > 1_000 && named > 500, "{calls}, {stricter}, {named}");
    }

    #[test]
    fn what_has_no_equal_is_never_lost_without_a_word() {
        let rules = json!([
            rule("webfetch", "https://a.example/*", "allow"),
            rule("webfetch", "https://b.example/private/*", "deny"),
            rule("my_db_drop", "*", "deny"),
            rule("generate_image", "*", "deny"),
            rule("external_directory", "~/projects/x/*", "allow"),
            rule("external_directory", "*", "deny"),
            {"action": "read"},
        ]);
        assert_eq!(
            short(rules),
            [
                "!lost permissions",
                "allow WebFetch(domain:a.example)",
                "!lost permissions, deny webfetch https://b.example/private/*",
                "deny mcp__my_db__drop",
                "!lost permissions, deny generate_image *",
                "!lost permissions, deny external_directory *",
            ]
        );
        assert_eq!(short(json!("deny")), ["!lost permission, deny * *"]);
        assert!(short(json!("allow")).is_empty(), "nothing is opened");
    }

    /// Every rule we make is one that our own reader understands.
    #[test]
    fn our_rules_can_be_read() {
        for (action, resource) in [
            ("shell", "npm run *"),
            ("shell", "test [a] *"),
            ("shell", "git log --oneline"),
            ("shell", "*"),
            ("read", "*.env.*"),
            ("edit", "src/*"),
            ("read", "*"),
            ("webfetch", "https://*.a.example/*"),
            ("subagent", "general"),
            ("skill", "x-*"),
            ("my_db_drop", "*"),
        ] {
            for effect in ["allow", "deny"] {
                for step in translated(&json!([rule(action, resource, effect)])) {
                    let Does::Edits(edits) = step.does else { continue };
                    for edit in edits {
                        let Edit::Add(_, value) = edit else { continue };
                        let set = RuleSet::new().with(Behavior::Deny, value.as_str().unwrap());
                        assert!(set.problems().is_empty(), "{value}: {:?}", set.problems());
                    }
                }
            }
        }
    }
}
