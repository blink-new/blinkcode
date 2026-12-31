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

use blinkcode_api::{Confinement, SecretWant, SecretWish, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, EventBody, Keep, Masker, Message, Part, PermissionMode, Reach, RuleScope, Secret, SecretUse,
    ToolContent,
};
use tokio::sync::oneshot;

use crate::{
    Verdict,
    host::{AgentHost, OpenRequest},
    lock,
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
    /// Those the person named at the start. Naming them was the yes for this run.
    pub given: Vec<(String, Secret)>,
    /// Where those of the project are kept. Without one, none can be.
    pub safe: Option<Arc<dyn Safe>>,
}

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

/// One command the person said yes to: these words, in this folder, with no more reach.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Allowed {
    pub command: String,
    pub cwd: PathBuf,
    pub reach: Reach,
}

impl Allowed {
    fn covers(&self, wanted: &Self) -> bool {
        let reaches = match (&self.reach, &wanted.reach) {
            (Reach::Anywhere, _) | (_, Reach::Nowhere) => true,
            (Reach::Hosts { list }, Reach::Hosts { list: wanted }) => {
                wanted.iter().all(|host| list.contains(host))
            }
            _ => false,
        };
        reaches && self.command == wanted.command && self.cwd == wanted.cwd
    }
}

#[derive(Clone)]
struct Held {
    value: Secret,
    keep: Keep,
    /// For the next command that fits, once.
    once: Option<Allowed>,
    /// As long as it is kept.
    allowed: Vec<Allowed>,
}

/// What the person has to be asked before a command gets secrets.
pub(crate) enum Question {
    /// They said yes to exactly this already.
    Settled,
    /// They named the secrets when they started the run. The command is one like any other.
    None,
    Ask(SecretUse),
}

/// The secrets of a session, for all its agents.
pub(crate) struct Secrets {
    options: SecretOptions,
    masker: Masker,
    held: Mutex<BTreeMap<String, Held>>,
    /// Allowed, and not yet taken by the tool. By the number of the call.
    handed: Mutex<BTreeMap<String, Vec<(String, Held)>>>,
    /// The person said no to these, and has said nothing since.
    declined: Mutex<BTreeSet<String>>,
    /// Without it the run can't go on, and nobody is there to give it.
    missing: Mutex<Option<String>>,
}

impl Secrets {
    pub fn new(options: SecretOptions, masker: Masker) -> Self {
        let held = options.given.iter().map(|(name, value)| {
            masker.learn(value);
            let held = Held { value: value.clone(), keep: Keep::Session, once: None, allowed: Vec::new() };
            (name.clone(), held)
        });
        let held = Mutex::new(held.collect());
        Self {
            masker,
            held,
            options,
            handed: Mutex::default(),
            declined: Mutex::default(),
            missing: Mutex::default(),
        }
    }

    /// The person said something, so what they declined may be asked again.
    pub fn person_spoke(&self) {
        lock(&self.declined).clear();
    }

    /// Why the run has to end, for the person.
    pub fn why_it_ends(&self) -> Option<String> {
        lock(&self.missing).as_ref().map(|name| {
            format!(
                "This run needs the secret {name}, and nobody is here to give it. Put it into a variable of \
                 that name and start again with --secret-env {name}."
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
            once: None,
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
            allowed: held.once.iter().chain(&held.allowed).cloned().collect(),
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

    /// What stands between a command and the secrets it wants.
    pub async fn question(
        &self,
        want: &SecretWant,
        access: &Access,
        confinement: &Confinement,
        attended: bool,
    ) -> Result<Question, String> {
        let mut absent = Vec::new();
        for name in want.names.iter().filter(|_| !want.has_them) {
            if !self.has(name).await.map_err(|why| format!("The secret {name} can't be read: {why}"))? {
                absent.push(name.clone());
            }
        }
        if let Some(name) = absent.first() {
            if !attended {
                *lock(&self.missing) = Some(name.clone());
            }
            return Err(format!(
                "There is no secret {}. Ask the person for it with RequestSecret. Nothing was run.",
                absent.join(", ")
            ));
        }
        if !self.options.can_ask {
            return Ok(Question::None);
        }
        let reach = reach_of(confinement);
        let held = lock(&self.held);
        let theirs = |name: &String| held.get(name);
        let is_settled = allowed_of(access, reach.clone()).is_some_and(|wanted| {
            want.names.iter().all(|name| {
                theirs(name).is_some_and(|held| {
                    held.once.iter().chain(&held.allowed).any(|allowed| allowed.covers(&wanted))
                })
            })
        });
        if is_settled && !want.has_them {
            return Ok(Question::Settled);
        }
        // Typing is no command of its own, so there is nothing to say yes to for longer.
        let least =
            want.names.iter().filter_map(theirs).map(|held| held.keep).min_by_key(|keep| match keep {
                Keep::Command => 0,
                Keep::Session => 1,
                Keep::Project => 2,
            });
        let keep = match least.filter(|_| !want.has_them) {
            None | Some(Keep::Command) => vec![Keep::Command],
            Some(Keep::Session) => vec![Keep::Command, Keep::Session],
            Some(Keep::Project) => vec![Keep::Command, Keep::Session, Keep::Project],
        };
        Ok(Question::Ask(SecretUse { names: want.names.clone(), reach, keep }))
    }

    /// The person said yes for longer than this once. Gives what went wrong with keeping it.
    pub async fn allow(
        &self,
        names: &[String],
        access: &Access,
        confinement: &Confinement,
        scope: RuleScope,
    ) -> Option<String> {
        let allowed = allowed_of(access, reach_of(confinement))?;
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

    /// Puts the values where the tool of this call finds them, after the yes.
    pub fn hand_over(&self, call_id: &str, want: &SecretWant) {
        if want.has_them {
            return;
        }
        let mut held = lock(&self.held);
        let mut handed = Vec::new();
        for name in &want.names {
            let one = match held.get(name) {
                Some(one) if one.keep == Keep::Command => held.remove(name),
                other => other.cloned(),
            };
            handed.extend(one.map(|one| (name.clone(), one)));
        }
        lock(&self.handed).insert(call_id.to_owned(), handed);
    }

    pub fn take(&self, call_id: &str) -> Vec<(String, Secret)> {
        let handed = lock(&self.handed).remove(call_id).unwrap_or_default();
        handed.into_iter().map(|(name, one)| (name, one.value)).collect()
    }

    /// The call is over. When its tool took nothing, no command ran, and the person doesn't have to
    /// type it again.
    pub fn give_back(&self, call_id: &str) {
        for (name, one) in lock(&self.handed).remove(call_id).unwrap_or_default() {
            lock(&self.held).entry(name).or_insert(one);
        }
    }

    /// Asks the person, unless the secret is there.
    pub async fn request(&self, host: &AgentHost, wish: SecretWish) -> Result<ToolOutput, ToolError> {
        let failed = |text: String| Err(ToolError::Failed(text));
        let name = &wish.name;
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
            return failed(format!(
                "This session can't take a secret. The person can put it into a variable {name} and start with \
                 --secret-env {name}."
            ));
        }
        if !host.shared.is_attended() || host.mode() == PermissionMode::DontAsk {
            return failed(
                "Nobody can be asked for it now. Go on without it, and say what is left to do.".into(),
            );
        }
        if lock(&self.declined).contains(name) {
            return failed(format!(
                "The person said no to {name} already, and nothing has changed since. Go on without it, or say \
                 what is left for them to do."
            ));
        }
        let mut wanted = None;
        if let Some(access) = &wish.command {
            // What really holds this command, and not what the model says about it.
            let command = if let Access::Execute { command, .. } = access { command.as_str() } else { "" };
            let input = serde_json::json!({ "command": command });
            let confinement = match host.verdict(&host.check("Bash", &input, access)) {
                Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement,
                Verdict::Deny { reason } => {
                    return failed(format!("This command may not run, so nobody was asked. {reason}"));
                }
            };
            wanted = allowed_of(access, reach_of(&confinement));
        }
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
            command: wanted.as_ref().map(|wanted| wanted.command.clone()),
            reach: wanted.as_ref().map(|wanted| wanted.reach.clone()),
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
                    if wanted.is_some() { " It is allowed for exactly the command you named." } else { "" };
                if let Some(problem) = self.store(name, given, wanted).await {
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

    async fn store(&self, name: &str, given: GivenSecret, wanted: Option<Allowed>) -> Option<String> {
        let GivenSecret { value, mut keep } = given;
        let mut problem = None;
        if keep == Keep::Project
            && let Err(why) = self.keep(name, value.clone(), wanted.clone()).await
        {
            problem = Some(format!("{name} is kept for this session only: {why}"));
            keep = Keep::Session;
        }
        let (once, allowed) = match keep {
            Keep::Command => (wanted, Vec::new()),
            Keep::Session | Keep::Project => (None, wanted.into_iter().collect()),
        };
        lock(&self.held).insert(name.to_owned(), Held { value, keep, once, allowed });
        problem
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
            Part::Reasoning { .. } | Part::Image { .. } | Part::ToolCall(_) => Vec::new(),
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
        Confinement::Sandbox { network: true, .. } | Confinement::None => Reach::Anywhere,
    }
}

fn allowed_of(access: &Access, reach: Reach) -> Option<Allowed> {
    match access {
        Access::Execute { command, cwd, .. } => {
            Some(Allowed { command: command.clone(), cwd: cwd.clone(), reach })
        }
        _ => None,
    }
}
