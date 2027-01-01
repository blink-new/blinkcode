//! What a yes opens besides files: hosts, a port of this computer, or the way out of the sandbox.
//!
//! A host is opened for the command that needs it, and the walls around the files stay. Out of the
//! sandbox leads only what can't work inside.

use std::{fmt, sync::Arc};

use blinkcode_protocol::{AnsweredBy, PermissionMode};

use super::{Answer, Finding, STAYS, View, asked, refused, whose, with_more};
use crate::{
    judge::{Effect, Judged},
    rules::Covers,
    starts::starts,
    table::{Way, table},
    ways::{self, Outside, covers, is_host, listed},
};

/// What of other computers and of this one is open for a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opens {
    /// A name means that host alone, `*.example.com` the domain with all below it, `*` every host.
    pub hosts: Vec<String>,
    /// Ports of programs that run on this computer outside the sandbox.
    pub ports: Vec<u16>,
}

impl Opens {
    pub(super) fn is_empty(&self) -> bool {
        self.hosts.is_empty() && self.ports.is_empty()
    }

    /// As a rule names them, and as a person reads them.
    pub(crate) fn names(&self) -> Vec<String> {
        self.hosts.iter().cloned().chain(self.ports.iter().map(|port| here(*port))).collect()
    }

    fn add(&mut self, name: &str) {
        match name.strip_prefix("localhost:").and_then(|port| port.parse().ok()) {
            Some(port) if !self.ports.contains(&port) => self.ports.push(port),
            None if !self.hosts.iter().any(|host| host == name) => self.hosts.push(name.to_owned()),
            _ => {}
        }
    }

    pub(super) fn join(&mut self, others: &Self) {
        others.names().iter().for_each(|name| self.add(name));
    }

    /// The rule that opens them for good.
    pub(super) fn rule(&self) -> Option<String> {
        (!self.is_empty()).then(|| format!("Bash(network:{})", self.names().join(" ")))
    }

    pub(super) fn shown(&self) -> String {
        let ports = self.ports.iter().map(|port| format!("port {port} on this computer"));
        listed(&self.hosts.iter().cloned().chain(ports).collect::<Vec<_>>())
    }
}

fn here(port: u16) -> String {
    format!("localhost:{port}")
}

/// Who listens on a port of this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// A command of this session: every command reaches it.
    Inside,
    /// A program outside the sandbox.
    Outside,
    Nobody,
}

/// Asked right before a decision, for a command in this mode. It must answer at once.
#[derive(Clone)]
pub struct Listeners(pub Arc<dyn Fn(PermissionMode, u16) -> Listener + Send + Sync>);

impl Default for Listeners {
    fn default() -> Self {
        Self(Arc::new(|_, _| Listener::Nobody))
    }
}

impl fmt::Debug for Listeners {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Listeners")
    }
}

/// Whether something of this session runs in the sandbox at this moment.
#[derive(Clone)]
pub struct Busy(pub Arc<dyn Fn() -> bool + Send + Sync>);

impl Default for Busy {
    fn default() -> Self {
        Self(Arc::new(|| false))
    }
}

impl fmt::Debug for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Busy")
    }
}

/// What a variable of this name is for a command outside the sandbox: from the settings of the person, from a
/// hook of theirs, or from where they started us.
#[derive(Clone)]
pub struct Variables(pub Arc<ValueOf>);

/// The value of a variable with this name, if it is set.
type ValueOf = dyn Fn(&str) -> Option<String> + Send + Sync;

impl Default for Variables {
    fn default() -> Self {
        Self(Arc::new(|name| Some(std::env::var_os(name)?.to_string_lossy().into_owned())))
    }
}

impl fmt::Debug for Variables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Variables")
    }
}

impl<'e> View<'e> {
    /// What the settings and the rules open for every command.
    fn for_all(self) -> Opens {
        let mut opens = Opens::default();
        for ready in self.rules(blinkcode_config::Behavior::Allow) {
            if let Covers::Hosts(names) = &ready.rule.covers {
                names.iter().for_each(|name| opens.add(name));
            }
        }
        self.engine.sandbox.allowed_hosts.iter().for_each(|name| opens.add(name));
        opens
    }

    /// A refusal of one of these, by a rule or by the settings.
    pub(super) fn refused_hosts(self, names: &Opens) -> Option<Finding> {
        for name in names.names() {
            if let Some(rule) = self.host_rule(blinkcode_config::Behavior::Deny, &name) {
                let why = format!("{} rule `{}` refuses {name}", whose(rule), rule.text);
                return Some(Finding { why, ..refused(rule) });
            }
            if self.engine.sandbox.denied_hosts.iter().any(|denied| covers(denied, &name)) {
                let why =
                    format!("your settings let no command reach {name} (`sandbox.network.deniedDomains`)");
                return Some(Finding::new(Answer::Deny, why));
            }
        }
        None
    }

    pub(super) fn asked_hosts(self, names: &Opens) -> Option<Finding> {
        names.names().iter().find_map(|name| self.host_rule(blinkcode_config::Behavior::Ask, name)).map(asked)
    }

    fn host_rule(self, behavior: blinkcode_config::Behavior, name: &str) -> Option<&'e crate::Rule> {
        self.rules(behavior).map(|ready| &ready.rule).find(
            |rule| matches!(&rule.covers, Covers::Hosts(names) if names.iter().any(|rule| covers(rule, name))),
        )
    }

    /// All that a command goes to and that is known: hosts, and ports that a program outside listens on.
    /// What a command of this session listens on, every command reaches.
    pub(super) fn goes_to(self, part: &Judged) -> Opens {
        let is_outside = |port: &u16| (self.engine.listeners.0)(self.mode, *port) == Listener::Outside;
        Opens {
            hosts: part.needs.hosts.clone(),
            ports: part.needs.ports.iter().copied().filter(is_outside).collect(),
        }
    }

    /// What of it still needs a yes. A rule for the command opens the hosts that its words and the table
    /// name, but not one that a file of the project chose, and no port.
    pub(super) fn still_shut(self, part: &Judged, has_rule: bool) -> Opens {
        let open = self.for_all();
        let is_shut = |name: &str| !open.names().iter().any(|open| covers(open, name));
        let is_named = |host: &String| has_rule && !part.needs.by_project.contains(host);
        let mut goes_to = self.goes_to(part);
        goes_to.hosts.retain(|host| !is_named(host) && is_shut(host));
        goes_to.ports.retain(|port| is_shut(&here(*port)));
        goes_to
    }

    /// The same, where it stays in the sandbox. Outside everything is open.
    pub(super) fn shut_for(self, part: &Judged, has_rule: bool) -> Opens {
        let is_held = self.engine.sandbox.works && !self.leaves && !self.leaves(part);
        if is_held { self.still_shut(part, has_rule) } else { Opens::default() }
    }

    /// The question about what is still shut. It names all that a yes opens, for a whole line too.
    pub(super) fn opening(self, judged: &[Judged], shut: Opens) -> Option<Finding> {
        if shut.is_empty() {
            return None;
        }
        let chosen =
            judged.iter().flat_map(|part| &part.needs.by_project).any(|host| shut.hosts.contains(host));
        let chosen = if chosen { ", as a file of the project says" } else { "" };
        let outside = if shut.ports.is_empty() { "" } else { ", outside the sandbox" };
        let why = format!(
            "it wants to reach {}{outside}{chosen}. {}, and your files stay behind the sandbox{}",
            shut.shown(),
            only(&shut),
            uploads(&shut)
        );
        // Measured words. The hosts, and who named them, are facts of their own.
        let for_judge = Some("it goes online, which needs your yes in this mode".into());
        Some(Finding { opens: shut, for_judge, ..Finding::new(Answer::Ask, why) })
    }

    /// A command that failed because these were refused to it. It chose them itself, whatever its words say, so
    /// only a person can say yes.
    pub(super) fn again(self, judged: &[Judged], asked_for: &[String]) -> Option<Finding> {
        let mut names = Opens::default();
        for name in asked_for {
            if !is_host(name) {
                return Some(Finding::new(Answer::Deny, "it asked for something that is no host"));
            }
            names.add(name);
        }
        if let Some(finding) = self.refused_hosts(&names) {
            return Some(finding);
        }
        let open = self.for_all();
        names.hosts.retain(|host| !open.hosts.iter().any(|open| covers(open, host)));
        names.ports.retain(|port| !open.ports.contains(port));
        // Those its words name were in the question before the first run.
        let named: Vec<String> = judged.iter().flat_map(|part| self.goes_to(part).names()).collect();
        names.hosts.retain(|host| !named.contains(host));
        names.ports.retain(|port| !named.contains(&here(*port)));
        if names.is_empty() {
            return None;
        }
        if judged.iter().any(|part| part.path.first().is_some_and(|program| program == "cargo")) {
            let why = "crates are missing here, and a build never fetches them itself. Run `cargo fetch` as a \
                       command of its own, which asks the person, and then this one again";
            return Some(Finding::new(Answer::Deny, why));
        }
        let why = format!(
            "it asked for {}, which it may not reach, and failed. After a yes it starts again from the beginning, \
             and {}{}",
            names.shown(),
            only(&names).to_lowercase(),
            uploads(&names)
        );
        Some(Finding { opens: names, ..Finding::new(Answer::Ask, why) }.at_least(AnsweredBy::Person))
    }

    /// What is open for a line that runs in the sandbox, now or after a yes.
    pub(super) fn opens(self, mode: PermissionMode, judged: &[Judged], asked_for: &[String]) -> Opens {
        let mut opens = self.for_all();
        // Nothing is asked in this mode, and the settings can still refuse a host.
        if mode == PermissionMode::Bypass && !self.engine.careful {
            opens.hosts = vec!["*".into()];
        }
        let known = judged.iter().flat_map(|part| self.goes_to(part).names());
        known.chain(asked_for.iter().filter(|name| is_host(name)).cloned()).for_each(|name| {
            if !opens.names().iter().any(|open| covers(open, &name)) {
                opens.add(&name);
            }
        });
        opens
    }

    /// Why this one runs outside.
    pub(super) fn needs_outside(self, part: &Judged) -> String {
        if let Some(outside) = &part.needs.outside {
            return outside.why();
        }
        if self.excluded(part) {
            return "it may run outside the sandbox, as your settings say (`sandbox.excludedCommands`)"
                .into();
        }
        "it only works outside the sandbox".into()
    }

    /// The same with what it means for the person, when it is the whole line.
    pub(super) fn why_outside(self, part: &Judged) -> String {
        let means = match &part.needs.outside {
            Some(Outside::Crates) => Some("so fetching runs outside the sandbox. The build stays inside"),
            Some(_) => {
                Some("so it would run outside, where it can read and change whatever you can, your keys too")
            }
            None => None,
        };
        with_more(self.needs_outside(part), means)
    }

    /// A line where one command has to leave the sandbox and another one must not: it fetches what somebody
    /// else wrote, and would do that with all rights. Told to the model, which can run them one by one.
    pub(super) fn torn(self, judged: &[Judged]) -> Option<Finding> {
        let out = judged.iter().find(|part| self.leaves(part))?;
        let inside = judged.iter().find(|part| part.network && !self.leaves(part))?;
        if !self.engine.sandbox.may_leave {
            return Some(Finding::new(Answer::Deny, STAYS));
        }
        let why = format!(
            "`{}` only works outside the sandbox, and `{}` must not go there with it. Run them as two commands",
            out.shown, inside.shown
        );
        Some(Finding::new(Answer::Deny, why))
    }

    /// Who may let a line out of the sandbox. A judge may when it only reaches another computer, as `git push`
    /// does with the person's login, and never when it can run what somebody else wrote. What starts code of
    /// the project out there is up to the person alone.
    pub(super) fn let_out_by(self, judged: &[Judged]) -> AnsweredBy {
        if judged.iter().any(|part| starts(part, &self.engine.places).is_some()) {
            return AnsweredBy::Person;
        }
        let is_known = |part: &Judged| part.effect != Effect::Unsure || only_goes_there(part);
        if judged.iter().all(is_known) { AnsweredBy::Judge } else { AnsweredBy::Hook }
    }
}

/// Whether a command does nothing but reach another computer, as far as its words say.
fn only_goes_there(part: &Judged) -> bool {
    /// They start what they are told to, or load it.
    const START_ANYTHING: [&str; 7] = ["nc", "ncat", "netcat", "socat", "telnet", "ftp", "nmap"];
    let path: Vec<&str> = part.path.iter().map(String::as_str).collect();
    let is_plain = part.uncovered.is_none() && part.variables.is_empty();
    let goes_there = match table().way(&path) {
        Some(Way::Address | Way::Login(_)) => is_plain,
        // The table knows the options of these, and which ones start a program.
        Some(Way::Direct) => is_plain && part.hidden.is_none() && !START_ANYTHING.contains(&path[0]),
        _ => false,
    };
    // `169.254.169.254` hands out the keys of a cloud machine.
    part.network && goes_there && !matches!(part.needs.outside, Some(Outside::Near(_)))
}

/// No wall stops what a command sends to a host that takes files from anybody.
fn uploads(opens: &Opens) -> &'static str {
    let takes = |host: &String| table().takes_uploads(host) || host.starts_with('*');
    if opens.hosts.iter().any(takes) { ". It could also send files of this project there" } else { "" }
}

fn only(opens: &Opens) -> &'static str {
    if opens.names().len() == 1 { "Only that opens" } else { "Only these open" }
}

/// The settings name a domain and mean everything below it too.
pub(super) fn domains(names: &[String]) -> Vec<String> {
    let name = |text: &String| text.trim().trim_end_matches('.').to_lowercase();
    names
        .iter()
        .map(name)
        .filter(|name| !name.is_empty())
        .map(|name| {
            let is_exact =
                name.starts_with('*') || name.contains(':') || name.parse::<std::net::IpAddr>().is_ok();
            if is_exact || ways::is_here(&name) { name } else { format!("*.{name}") }
        })
        .collect()
}
