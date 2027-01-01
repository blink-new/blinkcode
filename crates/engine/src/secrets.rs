//! Keys and passwords the person gives to single commands. No model and no file sees them.
//!
//! The one way of a value: [`Session::give_secret`](crate::Session::give_secret), the store here,
//! the call the person said yes to, the variables of its command. It is in no command, event or
//! request, and from the moment it arrives every text of the session is searched for it.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use blinkcode_api::{CallSecrets, Confinement, OnlyHosts, SecretWant, SecretWish, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, EventBody, Keep, Masker, Message, Part, PermissionMode, Reach, RuleScope, ScriptSum, Secret,
    SecretUse, ToolContent,
};
use tokio::sync::oneshot;

use crate::{
    PermissionCheck, Verdict,
    host::{AgentHost, OpenRequest},
    lock,
    ports::opens_no_more,
};

/// The longest value anybody has a reason to paste, such as the key file of a service account.
const LONGEST: usize = 64 * 1024;

/// What the person typed into the hidden field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenSecret {
    value: Secret,
    keep: Keep,
}

impl GivenSecret {
    /// The error is a sentence for the person, and the field stays open.
    pub fn new(value: Secret, keep: Keep) -> Result<Self, &'static str> {
        let text = value.expose();
        let value = Secret::new(text.trim_end_matches(['\r', '\n']));
        if value.expose().trim().is_empty() {
            return Err("There is nothing in the field yet.");
        }
        if value.expose().contains('\0') {
            return Err("This has a character in it that no variable can hold.");
        }
        if value.expose().len() > LONGEST {
            return Err("This is longer than a variable can be.");
        }
        Ok(Self { value, keep })
    }

    /// The agent could see one of so few characters later, if something else prints it. Outside of
    /// its own command only longer ones are hidden.
    pub fn is_short(value: &str) -> bool {
        value.trim().len() < Secret::SHORTEST_HIDDEN
    }
}

/// How a session comes to secrets.
#[derive(Clone, Default)]
pub struct SecretOptions {
    /// The front end has a hidden field for them, and a person in front of it.
    pub can_ask: bool,
    /// Those the person named at the start. Without anybody there, naming them was the yes.
    pub given: Vec<(String, Secret)>,
    /// Where those of the project are kept. Without one, none can be.
    pub safe: Option<Arc<dyn Safe>>,
    /// A folder of this session alone. That a command may write there says nothing to a person, and
    /// the next session has another one.
    pub own_folder: Option<PathBuf>,
    /// What a person types to come back with the secret of this name, for a session that can't ask for one.
    /// `None` where nobody could type it.
    pub start_again: Option<StartAgain>,
}

pub type StartAgain = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Keeps secrets of one project from one session to the next.
#[async_trait::async_trait]
pub trait Safe: Send + Sync {
    /// Whether there is a keychain that would take one.
    async fn is_there(&self) -> bool;
    async fn read(&self, name: &str) -> Result<Option<KeptSecret>, String>;
    async fn keep(&self, name: &str, kept: &KeptSecret) -> Result<(), String>;
    async fn forget(&self, name: &str) -> Result<(), String>;
    async fn names(&self) -> Vec<String>;
}

/// One secret for a list. The value isn't in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretInfo {
    pub name: String,
    pub keep: Keep,
    /// The commands that get it without another question.
    pub allowed: Vec<Allowed>,
}

/// A secret, and what the person allowed with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSecret {
    pub value: Secret,
    pub allowed: Vec<Allowed>,
}

/// One command the person said yes to: these words, in this folder, behind these walls, and with the scripts it runs
/// as they were then.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Allowed {
    pub command: String,
    pub cwd: PathBuf,
    /// What it got, without our own folders, which are others in the next session.
    pub walls: Confinement,
    /// The scripts it runs. Nothing when nobody can tell which, and then the yes can't last.
    #[serde(default)]
    pub scripts: Option<Vec<ScriptSum>>,
}

impl Allowed {
    /// Where the secret can go from there, for the list a person looks at.
    pub fn reach(&self) -> Reach {
        reach_of(&self.walls)
    }

    /// For a yes that lasts.
    fn covers(&self, wanted: &Self) -> bool {
        self.scripts.is_some() && self.covers_once(wanted)
    }

    /// For the command that comes right after the yes. A script that has changed since is another command.
    fn covers_once(&self, wanted: &Self) -> bool {
        self.is_for(wanted) && self.scripts == wanted.scripts && opens_no_more(&self.walls, &wanted.walls)
    }

    fn is_for(&self, wanted: &Self) -> bool {
        self.command == wanted.command && self.cwd == wanted.cwd
    }
}

#[derive(Clone)]
struct Held {
    value: Secret,
    keep: Keep,
    /// As long as it is kept.
    allowed: Vec<Allowed>,
    /// The card named a command and what the rules said about it. Its yes counts for both, once.
    card: Option<(Allowed, Verdict)>,
}

/// What was taken out of the store for one call. It goes back when no command ran.
pub(crate) struct Handed(Vec<(String, Held)>);

impl Handed {
    pub fn for_call(&self) -> CallSecrets {
        CallSecrets::new(self.0.iter().map(|(name, held)| (name.clone(), held.value.clone())).collect())
    }
}

/// What the person has to be asked before a command gets secrets. It says nothing about whether the
/// command may run at all.
pub(crate) enum Question {
    /// Nobody is there, and they named the secrets when they started the run.
    Named,
    /// They said yes to exactly this already. A card that was just answered also showed this verdict.
    Settled(Option<Box<Verdict>>),
    Ask(SecretUse),
}

/// The secrets of a session, for all its agents.
pub(crate) struct Secrets {
    options: SecretOptions,
    masker: Masker,
    held: Mutex<BTreeMap<String, Held>>,
    /// The person said no to these, and has said nothing since.
    declined: Mutex<BTreeSet<String>>,
    /// The person read how to give these, and has said nothing since.
    explained: Mutex<BTreeSet<String>>,
    /// Without it the run can't go on, and nobody is there to give it.
    missing: Mutex<Option<String>>,
}

impl Secrets {
    pub fn new(options: SecretOptions, masker: Masker) -> Self {
        let held = options.given.iter().map(|(name, value)| {
            masker.learn(value);
            let held = Held { value: value.clone(), keep: Keep::Session, allowed: Vec::new(), card: None };
            (name.clone(), held)
        });
        let held = Mutex::new(held.collect());
        Self {
            masker,
            held,
            options,
            declined: Mutex::default(),
            explained: Mutex::default(),
            missing: Mutex::default(),
        }
    }

    /// The person said something, so what they declined may be asked again.
    pub fn person_spoke(&self) {
        lock(&self.declined).clear();
        lock(&self.explained).clear();
    }

    /// For the agent of a session that can't ask, and for the person, who reads it once.
    fn way_out(&self, host: &AgentHost, name: &str) -> String {
        let Some(line) = self.options.start_again.as_ref().map(|start_again| start_again(name)) else {
            return "This session can't take a secret. Go on without it, and say what is left to do.".into();
        };
        if host.shared.attended && lock(&self.explained).insert(name.to_owned()) {
            let text = format!(
                "The agent needs the secret {name}. Everybody could read what you type here, so leave and start \
                 again with it:\n{line}"
            );
            host.emit(EventBody::Notice { text });
        }
        format!(
            "This session can't take a secret. The person can leave it and come back with one. What they type is \
             not shown. Give them exactly this line, and never one with the value in it:\n{line}"
        )
    }

    /// Why the run has to end, for the person.
    pub fn why_it_ends(&self) -> Option<String> {
        lock(&self.missing).as_ref().map(|name| {
            let line = self.options.start_again.as_ref().map(|start_again| start_again(name));
            let in_a_terminal = line.map(|line| format!(" In a terminal:\n{line}")).unwrap_or_default();
            format!(
                "This run needs the secret {name}, and nobody is here to give it. Put it into a variable of \
                 that name and start again with --secret-env {name}.{in_a_terminal}"
            )
        })
    }

    /// Looks in the session, then in the keychain.
    async fn has(&self, name: &str) -> Result<bool, String> {
        if lock(&self.held).contains_key(name) {
            return Ok(true);
        }
        let Some(safe) = self.options.safe.as_ref().filter(|_| self.options.can_ask) else {
            return Ok(false);
        };
        let Some(KeptSecret { value, allowed }) = safe.read(name).await? else { return Ok(false) };
        self.masker.learn(&value);
        lock(&self.held).entry(name.to_owned()).or_insert(Held {
            value,
            keep: Keep::Project,
            card: None,
            allowed,
        });
        Ok(true)
    }

    /// All there are for this session, those of the project included.
    pub async fn list(&self) -> Result<Vec<SecretInfo>, String> {
        if let Some(safe) = self.options.safe.as_ref().filter(|_| self.options.can_ask) {
            for name in safe.names().await {
                self.has(&name).await?;
            }
        }
        let info = |(name, held): (&String, &Held)| SecretInfo {
            name: name.clone(),
            keep: held.keep,
            allowed: held
                .allowed
                .iter()
                .chain(held.card.iter().map(|(allowed, _)| allowed))
                .cloned()
                .collect(),
        };
        Ok(lock(&self.held).iter().map(info).collect())
    }

    /// No command gets it from now on. One that runs has it until it ends, and texts are searched for it
    /// as before.
    pub async fn forget(&self, name: &str) -> Result<(), String> {
        lock(&self.held).remove(name);
        match self.options.safe.as_ref().filter(|_| self.options.can_ask) {
            Some(safe) => safe.forget(name).await,
            None => Ok(()),
        }
    }

    /// What stands between a command and the secrets it wants. An error has the words for the model, and the names of
    /// those that aren't there.
    pub async fn question(
        &self,
        host: &AgentHost,
        want: &SecretWant,
        access: &Access,
        (confinement, scripts): (&Confinement, Option<&[ScriptSum]>),
    ) -> Result<Question, (String, Vec<String>)> {
        let attended = host.shared.attended;
        let mut absent = Vec::new();
        for name in want.names.iter().filter(|_| !want.has_them) {
            let found = self.has(name).await;
            if !found.map_err(|why| (format!("The secret {name} can't be read: {why}"), Vec::new()))? {
                absent.push(name.clone());
            }
        }
        if let Some(name) = absent.first() {
            if !attended {
                *lock(&self.missing) = Some(name.clone());
            }
            let all = absent.join(", ");
            let words = if attended && !self.options.can_ask {
                format!("There is no secret {all}, so nothing was run. {}", self.way_out(host, name))
            } else {
                format!(
                    "There is no secret {all}. Ask the person for it with RequestSecret. Nothing was run."
                )
            };
            return Err((words, absent));
        }
        if !attended {
            return Ok(Question::Named);
        }
        let held = lock(&self.held);
        let theirs = |name: &String| held.get(name);
        if let Some(wanted) = self.allowed_of(access, confinement, scripts).filter(|_| !want.has_them) {
            let is_settled = want.names.iter().all(|name| {
                theirs(name).is_some_and(|held| {
                    held.allowed.iter().any(|allowed| allowed.covers(&wanted))
                        || held.card.iter().any(|(allowed, _)| allowed.covers_once(&wanted))
                })
            });
            if is_settled {
                let cards = want.names.iter().filter_map(theirs).filter_map(|held| held.card.as_ref());
                let mut cards = cards.filter(|(allowed, _)| allowed.is_for(&wanted));
                return Ok(Question::Settled(cards.next().map(|(_, verdict)| Box::new(verdict.clone()))));
            }
        }
        // Typing is no command of its own, so there is nothing to say yes to for longer.
        let least =
            want.names.iter().filter_map(theirs).map(|held| held.keep).min_by_key(|keep| match keep {
                Keep::Command => 0,
                Keep::Session => 1,
                Keep::Project => 2,
            });
        let keep = match least.filter(|_| !want.has_them && scripts.is_some()) {
            None | Some(Keep::Command) => vec![Keep::Command],
            Some(Keep::Session) => vec![Keep::Command, Keep::Session],
            Some(Keep::Project) => vec![Keep::Command, Keep::Session, Keep::Project],
        };
        Ok(Question::Ask(SecretUse { names: want.names.clone(), reach: reach_of(confinement), keep }))
    }

    /// The person said yes for longer than this once. Gives what went wrong with keeping it.
    pub async fn allow(
        &self,
        names: &[String],
        access: &Access,
        (confinement, scripts): (&Confinement, Option<&[ScriptSum]>),
        scope: RuleScope,
    ) -> Option<String> {
        // Those that were there when the person was asked, and not what has become of them since.
        let allowed = self.allowed_of(access, confinement, scripts).filter(|new| new.scripts.is_some())?;
        let mut to_keep = Vec::new();
        {
            let mut held = lock(&self.held);
            for name in names {
                let Some(held) = held.get_mut(name).filter(|held| held.keep != Keep::Command) else {
                    continue;
                };
                held.allowed.push(allowed.clone());
                if held.keep == Keep::Project && scope != RuleScope::Session {
                    to_keep.push((name.clone(), held.value.clone()));
                }
            }
        }
        for (name, value) in to_keep {
            if let Err(why) = self.keep(&name, value, Some(allowed.clone())).await {
                return Some(format!("The yes for {name} counts for this session only: {why}"));
            }
        }
        None
    }

    /// Adds to what is in the keychain: a yes for the session stays out of it.
    async fn keep(&self, name: &str, value: Secret, allowed: Option<Allowed>) -> Result<(), String> {
        let safe = self.options.safe.as_ref().ok_or("there is no keychain")?;
        let before = safe.read(name).await?.filter(|kept| kept.value == value);
        let mut all = before.map(|kept| kept.allowed).unwrap_or_default();
        all.extend(allowed.filter(|new| !all.contains(new)));
        safe.keep(name, &KeptSecret { value, allowed: all }).await
    }

    /// Takes out what one call gets, after the yes. What counted once is used up with it.
    pub fn hand_over(&self, want: &SecretWant) -> Handed {
        let mut all = lock(&self.held);
        let mut handed = Vec::new();
        for name in &want.names {
            let Some(held) = all.get_mut(name) else { continue };
            handed.push((name.clone(), held.clone()));
            held.card = None;
            if held.keep == Keep::Command {
                all.remove(name);
            }
        }
        Handed(handed)
    }

    /// No command ran, so nothing is used up, and the person doesn't have to type it again.
    pub fn put_back(&self, Handed(handed): Handed) {
        let mut all = lock(&self.held);
        for (name, before) in handed {
            match all.get_mut(&name) {
                Some(now) if now.value == before.value && now.card.is_none() => now.card = before.card,
                Some(_) => {}
                None => drop(all.insert(name, before)),
            }
        }
    }

    /// Asks the person, unless the secret is there.
    pub async fn request(&self, host: &AgentHost, wish: SecretWish) -> Result<ToolOutput, ToolError> {
        let failed = |text: String| Err(ToolError::Failed(text));
        let name = &wish.name;
        // Nothing went wrong: the screen says that it wasn't given, and the words are for the model.
        let not_given = |text: &str| {
            let display = Some(serde_json::json!({ "needs": [name] }));
            Ok(ToolOutput { is_error: true, display, ..ToolOutput::text(text) })
        };
        match self.has(name).await {
            Ok(true) if !wish.replace => {
                return Ok(ToolOutput::text(format!(
                    "It is there already. {} The person may be asked about the command.",
                    how_to_use(name)
                )));
            }
            Ok(_) => {}
            Err(why) => return failed(format!("The keychain can't be read, so nobody was asked: {why}")),
        }
        if !self.options.can_ask {
            if !host.shared.attended {
                *lock(&self.missing) = Some(name.clone());
            }
            return failed(self.way_out(host, name));
        }
        if !host.shared.is_attended() || host.mode() == PermissionMode::DontAsk {
            return not_given(
                "Nobody can be asked for it now. Go on without it, and say what is left to do.",
            );
        }
        if lock(&self.declined).contains(name) {
            return not_given(&format!(
                "The person said no to {name} already, and nothing has changed since. Go on without it, or say \
                 what is left for them to do."
            ));
        }
        let mut card = None;
        if let Some(access) = &wish.command {
            // What really holds this command, and not what the model says about it.
            let command = if let Access::Execute { command, .. } = access { command.as_str() } else { "" };
            let input = serde_json::json!({ "command": command });
            let names = std::slice::from_ref(name);
            let check = PermissionCheck { secrets: names, ..host.check("Bash", &input, access) };
            let verdict = host.verdict(&check);
            let confinement = match &verdict {
                Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement,
                Verdict::Deny { reason } => {
                    return failed(format!("This command may not run, so nobody was asked. {reason}"));
                }
            };
            let reach = reach_of(confinement);
            let scripts = host.scripts(&check);
            card = self
                .allowed_of(access, confinement, scripts.as_deref())
                .map(|allowed| (allowed, verdict, reach));
        }
        let (reason, destructive) = match &card {
            Some((_, Verdict::Ask { reason, destructive, .. }, _)) => (Some(reason.clone()), *destructive),
            _ => (None, false),
        };
        let mut keep = vec![Keep::Command, Keep::Session];
        if let Some(safe) = &self.options.safe
            && safe.is_there().await
        {
            keep.push(Keep::Project);
        }
        let cancel = lock(&host.turn).clone();
        let (answer, answered) = oneshot::channel();
        let id = host.shared.open_request(OpenRequest::Secret { answer });
        let request_id = id.to_string();
        host.emit(EventBody::SecretRequested {
            request_id: request_id.clone(),
            name: name.clone(),
            label: wish.label,
            why: wish.why,
            page: wish.page,
            command: card.as_ref().map(|(allowed, ..)| allowed.command.clone()),
            cwd: card.as_ref().map(|(allowed, ..)| allowed.cwd.clone()),
            reach: card.as_ref().map(|(.., reach)| reach.clone()),
            reason,
            destructive,
            keep,
        });
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            answer = answered => answer.ok(),
        };
        lock(&host.shared.open).remove(&id);
        if let Some(Some(given)) = &answer {
            // Before anything else happens, so that no text of the session can hold it.
            self.masker.learn(&given.value);
        }
        let given = matches!(answer, Some(Some(_)));
        host.emit(EventBody::SecretAnswered { request_id, name: name.clone(), given });
        match answer {
            None => Err(ToolError::Interrupted("the person did not answer".into())),
            Some(None) => {
                lock(&self.declined).insert(name.clone());
                failed(format!(
                    "The person said no to {name}. Don't ask for it in another way. Go on without it, or say what \
                     is left for them to do."
                ))
            }
            Some(Some(given)) => {
                let for_command =
                    if card.is_some() { " It is allowed for exactly the command you named." } else { "" };
                if let Some(problem) =
                    self.store(name, given, card.map(|(allowed, verdict, _)| (allowed, verdict))).await
                {
                    host.emit(EventBody::Notice { text: problem });
                }
                Ok(ToolOutput::text(format!("The person gave it. {}{for_command}", how_to_use(name))))
            }
        }
    }

    pub async fn add(&self, name: &str, given: GivenSecret) -> Option<String> {
        self.masker.learn(&given.value);
        self.store(name, given, None).await
    }

    async fn store(
        &self,
        name: &str,
        given: GivenSecret,
        card: Option<(Allowed, Verdict)>,
    ) -> Option<String> {
        let GivenSecret { value, mut keep } = given;
        let mut problem = None;
        let allowed = card.as_ref().map(|(allowed, _)| allowed.clone());
        if keep == Keep::Project
            && let Err(why) = self.keep(name, value.clone(), allowed.clone()).await
        {
            problem = Some(format!("{name} is kept for this session only: {why}"));
            keep = Keep::Session;
        }
        let allowed = allowed.filter(|_| keep != Keep::Command).into_iter().collect();
        lock(&self.held).insert(name.to_owned(), Held { value, keep, allowed, card });
        problem
    }

    fn allowed_of(
        &self,
        access: &Access,
        confinement: &Confinement,
        scripts: Option<&[ScriptSum]>,
    ) -> Option<Allowed> {
        let Access::Execute { command, cwd, .. } = access else { return None };
        let mut walls = confinement.clone();
        if let (Confinement::Sandbox { writable, unreadable, .. }, Some(own)) =
            (&mut walls, &self.options.own_folder)
        {
            writable.retain(|place| !place.starts_with(own));
            // Every session hides the one around it by itself.
            unreadable.retain(|place| !own.starts_with(place));
        }
        let scripts = scripts.map(<[ScriptSum]>::to_vec);
        Some(Allowed { command: command.clone(), cwd: cwd.clone(), walls, scripts })
    }
}

/// Takes them out of what the conversation is about to keep.
pub(crate) fn hide_in(message: &mut Message, masker: &Masker) {
    for part in &mut message.parts {
        let texts = match part {
            Part::Text { text } => vec![text],
            Part::ToolResult(result) => result
                .content
                .iter_mut()
                .filter_map(|content| match content {
                    ToolContent::Text { text } => Some(text),
                    ToolContent::Image { .. } => None,
                })
                .collect(),
            // What a model thought goes back to it as it was, and it has never seen a value.
            // What a tool is for comes from its server, which has no value either.
            Part::Reasoning { .. } | Part::Image { .. } | Part::ToolCall(_) | Part::LateTools { .. } => {
                Vec::new()
            }
        };
        for text in texts {
            if let Cow::Owned(hidden) = masker.mask(text) {
                *text = hidden;
            }
        }
    }
}

fn how_to_use(name: &str) -> String {
    format!("You don't see it. A command with `secrets: [\"{name}\"]` finds it in its variable {name}.")
}

/// Where a command can send what it knows.
fn reach_of(confinement: &Confinement) -> Reach {
    match confinement {
        Confinement::Sandbox { network: false, .. } => Reach::Nowhere,
        Confinement::Sandbox { only_hosts: Some(list), .. } if list.is_empty() => Reach::Nowhere,
        Confinement::Sandbox { only_hosts: Some(list), .. }
            if OnlyHosts::new(list).lets_everything_through() =>
        {
            Reach::Anywhere
        }
        Confinement::Sandbox { only_hosts: Some(list), .. } => Reach::Hosts { list: list.clone() },
        Confinement::Sandbox { only_hosts: None, .. } | Confinement::None => Reach::Anywhere,
    }
}

/// For the question about a command: which secrets it gets, and where they can go from there.
pub(crate) fn in_words(secret: &SecretUse) -> String {
    let names = secret.names.join(", ");
    match &secret.reach {
        Reach::Anywhere => format!("The command gets {names} and can send it anywhere."),
        Reach::Nowhere => {
            format!("The command gets {names}. It has no network, so it may fail if it needs one.")
        }
        Reach::Hosts { list } => {
            format!("The command gets {names} and can send it only to {}.", list.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody should give a secret to a command that can't do anything with it, or think that it stays here when it
    /// can go anywhere.
    #[test]
    fn a_question_says_where_a_secret_can_go() {
        let walls = |network, only_hosts: Option<&[&str]>| Confinement::Sandbox {
            writable: Vec::new(),
            unreadable: Vec::new(),
            read_only: Vec::new(),
            readable: Vec::new(),
            unix_sockets: Vec::new(),
            network,
            only_hosts: only_hosts.map(|hosts| hosts.iter().map(|&host| host.to_owned()).collect()),
            alone: true,
            local_ports: Vec::new(),
        };
        let nowhere = "The command gets KEY. It has no network, so it may fail if it needs one.";
        let anywhere = "The command gets KEY and can send it anywhere.";
        for (walls, words) in [
            (walls(false, None), nowhere),
            (walls(true, Some(&[])), nowhere),
            (
                walls(true, Some(&["a.test", "b.test"])),
                "The command gets KEY and can send it only to a.test, b.test.",
            ),
            (walls(true, Some(&["a.test", "*"])), anywhere),
            (walls(true, None), anywhere),
            (Confinement::None, anywhere),
        ] {
            let secret = SecretUse { names: vec!["KEY".into()], reach: reach_of(&walls), keep: Vec::new() };
            assert_eq!(in_words(&secret), words);
        }
    }

    /// A yes for the project counts in the next session, whose own folder is another one, and only
    /// where the command gets nothing more.
    #[test]
    fn a_yes_is_for_the_walls_and_not_for_the_folder_of_one_session() {
        let hiding = |hidden: &[&str], writable: &[&str], network| Confinement::Sandbox {
            writable: writable.iter().map(PathBuf::from).collect(),
            unreadable: hidden.iter().map(PathBuf::from).collect(),
            read_only: Vec::new(),
            readable: Vec::new(),
            unix_sockets: Vec::new(),
            network,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        };
        let sandbox = |writable: &[&str], network| hiding(&["/home/dev/.ssh"], writable, network);
        let command = Access::Execute {
            command: "one".into(),
            cwd: "/p".into(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let in_session = |own: &str, walls: &Confinement| {
            let options = SecretOptions { own_folder: Some(own.into()), ..SecretOptions::default() };
            Secrets::new(options, Masker::default()).allowed_of(&command, walls, Some(&[])).unwrap()
        };
        let first = in_session("/data/1", &sandbox(&["/data/1/out", "/p", "/tmp"], false));
        let next = |writable: &[&str], network| in_session("/data/2", &sandbox(writable, network));
        assert!(first.covers(&next(&["/data/2/out", "/p", "/tmp"], false)));
        assert!(first.covers(&next(&["/p"], false)), "less is no question");
        assert!(!first.covers(&next(&["/p", "/tmp", "/added"], false)));
        assert!(!first.covers(&next(&["/p"], true)));
        let in_temporary = in_session("/tmp/x/1", &hiding(&["/home/dev/.ssh", "/tmp/x"], &["/p"], false));
        assert!(first.covers(&in_temporary) && in_temporary.covers(&next(&["/p"], false)));
        assert!(!first.covers(&in_session("/data/2", &hiding(&[], &["/p"], false))), "it can read the keys");
        let outside = in_session("/data/2", &Confinement::None);
        assert!(!first.covers(&outside) && outside.covers(&first));
        assert!(!first.covers(&Allowed { cwd: "/other".into(), ..first.clone() }));
        assert!(!first.covers(&Allowed { command: "two".into(), ..first.clone() }));
        let with = |scripts| Allowed { scripts, ..first.clone() };
        let script = |sum: &str| Some(vec![ScriptSum { path: "/p/a.sh".into(), sha256: sum.into() }]);
        assert!(with(script("1")).covers(&with(script("1"))));
        assert!(!with(script("1")).covers(&with(script("2"))) && !with(script("1")).covers_once(&with(None)));
        assert!(!with(None).covers(&with(None)) && with(None).covers_once(&with(None)), "nobody can tell");
    }
}
