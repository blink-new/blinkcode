//! The names that Claude Code has for its sandbox, all of them, and what each means here. Whoever has set one relies
//! on it. So each counts as it does there. What protects and can't is said at the start, and what only opens something
//! in `doctor`.

use std::path::Path;

use crate::{
    check::nearest,
    jsonc::{Kind, Member, Node},
    merge::{add, put},
    origin::Severity,
};

/// Something to say about a file, with its line.
pub(crate) struct Told {
    pub severity: Severity,
    pub line: u32,
    pub message: String,
}

impl Told {
    /// A slip in the name of something that protects.
    pub fn correct(typed: &str, name: &str, line: u32) -> Self {
        let typed = crate::check::clean(typed);
        let message = format!("`{typed}` isn't a setting. It is read as `{name}`. Please correct it.");
        Self { severity: Severity::Warning, line, message }
    }
}

#[derive(Clone, Copy)]
enum Means {
    /// A setting of ours means the same.
    Is(&'static str),
    /// The same for a list of places, which begin at another folder there.
    Places(&'static str),
    /// It closes something, and has another form here.
    Closes(Form),
    /// It opens something, or belongs to what does. The sandbox stays as strict as it is.
    Opens,
    /// What it asks for holds here anyway.
    Holds,
}

#[derive(Clone, Copy)]
enum Form {
    Retry,
    Asked,
    Files,
    Variables,
}

const GROUPS: [&str; 3] = ["filesystem", "network", "credentials"];

/// `sandbox.` stands before each.
const NAMES: &[(&str, Means)] = &[
    ("enabled", Means::Is("enabled")),
    ("failIfUnavailable", Means::Is("failIfUnavailable")),
    ("autoAllowBashIfSandboxed", Means::Is("autoAllow")),
    ("allowUnsandboxedCommands", Means::Closes(Form::Retry)),
    ("excludedCommands", Means::Is("excludedCommands")),
    ("filesystem.allowWrite", Means::Places("writable")),
    ("filesystem.denyWrite", Means::Places("readOnly")),
    ("filesystem.denyRead", Means::Places("unreadable")),
    ("filesystem.allowRead", Means::Places("readable")),
    ("filesystem.ask", Means::Closes(Form::Asked)),
    ("filesystem.disabled", Means::Opens),
    ("filesystem.allowManagedReadPathsOnly", Means::Holds),
    ("credentials.files", Means::Closes(Form::Files)),
    ("credentials.envVars", Means::Closes(Form::Variables)),
    ("credentials.preset", Means::Opens),
    ("credentials.allowPlaintextInject", Means::Opens),
    ("credentials.awsPairs", Means::Opens),
    ("credentials.sigv4", Means::Opens),
    ("network.allowedDomains", Means::Is("network.allowedDomains")),
    ("network.deniedDomains", Means::Is("network.deniedDomains")),
    ("network.allowLocalBinding", Means::Is("network.local")),
    ("network.allowUnixSockets", Means::Places("network.unixSockets")),
    ("network.strictAllowlist", Means::Is("network.onlyAllowed")),
    ("network.allowManagedDomainsOnly", Means::Is("network.onlyCompany")),
    ("network.allowAllUnixSockets", Means::Opens),
    ("network.allowMachLookup", Means::Opens),
    ("network.httpProxyPort", Means::Opens),
    ("network.socksProxyPort", Means::Opens),
    ("network.tlsTerminate", Means::Opens),
    ("allowAppleEvents", Means::Opens),
    ("allowNestedUserNamespaces", Means::Opens),
    ("allowNewRepositories", Means::Opens),
    ("enableWeakerNestedSandbox", Means::Opens),
    ("enableWeakerNetworkIsolation", Means::Opens),
    ("ignoreViolations", Means::Opens),
    ("ripgrep", Means::Opens),
    ("bwrapPath", Means::Opens),
    ("socatPath", Means::Opens),
];

/// Puts what `sandbox` says there into `out`, by our names. `base` is the folder at which a place begins that has no
/// beginning of its own.
pub(crate) fn read(sandbox: &Node, base: &Path, out: &mut Node) -> Vec<Told> {
    let mut reader = Reader { base, out, told: Vec::new(), opens: Vec::new() };
    for member in sandbox.members() {
        let key = member.key.as_str();
        let group = GROUPS.into_iter().find(|group| *group == key).or_else(|| {
            let is_name = NAMES.iter().any(|(name, _)| *name == key);
            let near = nearest(key, GROUPS.into_iter()).filter(|_| !is_name)?;
            reader.correct(key, near, member.line);
            Some(near)
        });
        match group {
            Some(group) => member.value.members().iter().for_each(|inner| reader.name(group, inner)),
            None => reader.name("", member),
        }
    }
    reader.say_what_stays();
    reader.told
}

struct Reader<'a> {
    base: &'a Path,
    out: &'a mut Node,
    told: Vec<Told>,
    /// Names that open something, with the line of the first.
    opens: Vec<(String, u32)>,
}

impl Reader<'_> {
    fn name(&mut self, group: &str, member: &Member) {
        let full = |key: &str| if group.is_empty() { key.to_owned() } else { format!("{group}.{key}") };
        let typed = full(&member.key);
        if let Some((name, means)) = NAMES.iter().find(|(name, _)| *name == typed) {
            return self.take(name, *means, &member.value);
        }
        let of_group =
            NAMES.iter().filter(|(name, _)| name.rsplit_once('.').map_or("", |(group, _)| group) == group);
        let last = |name: &'static str| name.rsplit_once('.').map_or(name, |(_, last)| last);
        let near = nearest(&member.key, of_group.map(|(name, _)| last(name))).map(full);
        let near = near.and_then(|near| NAMES.iter().find(|(name, _)| *name == near));
        match near {
            Some((name, means)) if closes(name, *means) => {
                self.correct(&typed, name, member.line);
                self.take(name, *means, &member.value);
            }
            _ => {
                let typed = crate::check::clean(&typed);
                // A new name there can be one that protects.
                let (severity, hint) = near
                    .map_or((Severity::Once, "It has no effect.".into()), |(name, _)| {
                        (Severity::Hint, format!("Did you mean `sandbox.{name}`?"))
                    });
                self.say(severity, member.line, format!("`sandbox.{typed}` isn't known here. {hint}"));
            }
        }
    }

    fn take(&mut self, name: &str, means: Means, value: &Node) {
        match means {
            // There it is off unless somebody switches it on, and here the other way round.
            Means::Is("enabled") if value.kind == Kind::Bool(false) => self.say(
                Severity::Hint,
                value.line,
                "`sandbox.enabled` switches the sandbox off only in Blink Code's own settings, so it stays on.".into(),
            ),
            Means::Is(ours) => self.put(ours, value.clone()),
            Means::Places(ours) => {
                let Kind::List(items) = &value.kind else { return self.put(ours, value.clone()) };
                let items = items.iter().map(|item| self.placed(item)).collect();
                self.put(ours, Node { kind: Kind::List(items), ..value.clone() });
            }
            Means::Closes(Form::Retry) => {
                // Anything but a clear yes closes it.
                if value.kind != Kind::Bool(true) {
                    self.put("onlyExcludedLeave", Node { kind: Kind::Bool(true), ..value.clone() });
                }
            }
            Means::Closes(form) => self.each(name, form, value),
            Means::Opens if opens(value) => self.opens.push((name.to_owned(), value.line)),
            Means::Opens | Means::Holds => {}
        }
    }

    /// A list of entries, each a text or an object.
    fn each(&mut self, name: &str, form: Form, value: &Node) {
        let Kind::List(items) = &value.kind else {
            let message = format!("`sandbox.{name}` must be a list, so it closes nothing.");
            return self.say(Severity::Once, value.line, message);
        };
        for item in items {
            let text = |key: &str| match &item.get(key)?.kind {
                Kind::Text(text) => Some(text.as_str()),
                _ => None,
            };
            let key = if matches!(form, Form::Variables) { "name" } else { "path" };
            let named = match &item.kind {
                Kind::Text(_) => Some(item),
                _ => item.get(key).filter(|named| matches!(named.kind, Kind::Text(_))),
            };
            let Some(named) = named else {
                let message = format!("An entry of `sandbox.{name}` has no `{key}`, so it closes nothing.");
                self.say(Severity::Once, item.line, message);
                continue;
            };
            let ours = match form {
                Form::Variables => "withoutVariables",
                Form::Asked if text("access") == Some("write") => "readOnly",
                _ => "unreadable",
            };
            let place = if matches!(form, Form::Variables) { named.clone() } else { self.placed(named) };
            add(self.out, &format!("sandbox.{ours}"), place);
            if matches!(form, Form::Files | Form::Variables) && text("mode") == Some("mask") {
                let what = if matches!(form, Form::Files) { "can't read it" } else { "don't get it" };
                let shown = match &named.kind {
                    Kind::Text(text) => crate::check::clean(text),
                    _ => String::new(),
                };
                self.say(
                    Severity::Once,
                    item.line,
                    format!("`{shown}` can't be masked here, so commands in the sandbox {what}."),
                );
            }
        }
        if matches!(form, Form::Asked) && !items.is_empty() {
            let why = "Blink Code can't ask about a place when a command needs it, so the places in `sandbox.filesystem.ask` \
                       stay closed to commands. Take one out to open it.";
            self.say(Severity::Once, value.line, why.into());
        }
    }

    /// Ours begin where a command line does. There one without a beginning is beside the settings of the person, or in
    /// the project.
    fn placed(&self, item: &Node) -> Node {
        let Kind::Text(text) = &item.kind else { return item.clone() };
        let path = match text.strip_prefix("//") {
            Some(rest) => format!("/{rest}"),
            None if text.starts_with('~') || Path::new(text).has_root() => text.clone(),
            None => {
                let inside =
                    Path::new(text).components().filter(|part| *part != std::path::Component::CurDir);
                let path: std::path::PathBuf =
                    self.base.iter().chain(inside.map(|part| part.as_os_str())).collect();
                // A slash at the end says that it is a folder.
                let end = if text.ends_with('/') { "/" } else { "" };
                format!("{}{end}", path.display())
            }
        };
        Node { kind: Kind::Text(path), ..item.clone() }
    }

    fn put(&mut self, ours: &str, value: Node) {
        let path = format!("sandbox.{ours}");
        match &value.kind {
            // Two names can lead to the same list.
            Kind::List(items) => items.iter().for_each(|item| add(self.out, &path, item.clone())),
            _ => put(self.out, &path, value),
        }
    }

    fn say_what_stays(&mut self) {
        let Some((_, line)) = self.opens.first().cloned() else { return };
        let names: Vec<String> = self.opens.iter().map(|(name, _)| format!("`sandbox.{name}`")).collect();
        let (names, have) = (names.join(", "), if self.opens.len() == 1 { "has" } else { "have" });
        self.say(
            Severity::Hint,
            line,
            format!("{names} {have} no effect here. The sandbox stays as strict as it is."),
        );
    }

    fn correct(&mut self, typed: &str, name: &str, line: u32) {
        self.told.push(Told::correct(&format!("sandbox.{typed}"), &format!("sandbox.{name}"), line));
    }

    fn say(&mut self, severity: Severity, line: u32, message: String) {
        self.told.push(Told { severity, line, message });
    }
}

/// Whether a slip in its name would leave something open.
fn closes(name: &str, means: Means) -> bool {
    matches!(means, Means::Closes(_))
        || matches!(
            means,
            Means::Places("readOnly" | "unreadable") | Means::Is("failIfUnavailable" | "autoAllow")
        )
        || ["network.deniedDomains", "network.strictAllowlist", "network.allowManagedDomainsOnly"]
            .contains(&name)
}

/// `standard` is the strict one.
fn opens(value: &Node) -> bool {
    match &value.kind {
        Kind::Null | Kind::Bool(false) => false,
        Kind::Text(text) => text != "standard",
        Kind::List(items) => !items.is_empty(),
        Kind::Object(members) => !members.is_empty(),
        Kind::Bool(true) | Kind::Number(_) => true,
    }
}
