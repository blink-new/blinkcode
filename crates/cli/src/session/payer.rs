//! Who pays for a running session, and changing that without ending it.

use std::{
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use blinkcode_account::{
    Account as Service, AccountError, ChosenKey, Dollars, Environment, Hosts, KeyKind, KeySource, NextStep,
    NoKey, Standing, WaitFor,
};
use blinkcode_config::Config;
use blinkcode_models::Client;
use blinkcode_net::{FailureKind, Net};
use blinkcode_protocol::{ErrorKind, Secret};
use blinkcode_tui::{Answer, Help, SignedIn, usage::Account};

use super::{
    Failure,
    last_account::{Said, with_capital},
    printed::Later,
    usage,
    who_pays::{Left, WhoPays},
};
use crate::{
    auth,
    blink_key::{self, Chosen},
    whose_key,
};

const NO_MONEY: &str = "Your AI balance and your plan credits are used up.";
const TOO_LITTLE: &str = "What is left doesn't cover this call.";

/// Why the account says nothing.
pub enum Trouble {
    /// The command that prints the key gave none, in a sentence.
    NoKey(String),
    Service(AccountError),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoKey(why) => f.write_str(why),
            Self::Service(error) => error.fmt(f),
        }
    }
}

impl From<AccountError> for Trouble {
    fn from(error: AccountError) -> Self {
        Self::Service(error)
    }
}

/// The sign-in to Blink that a session runs on.
pub struct Payer {
    /// Everything of this session that sends a Blink key. Agents have clones of them.
    clients: Vec<Client>,
    account: Service,
    config: Config,
    /// `--profile`
    named: Option<String>,
    now: Mutex<Chosen>,
    /// The settings of the session, by which the command for a key starts.
    live: Later,
    /// A sign-in to another workspace that nobody has said yes to.
    waiting: Mutex<Option<ChosenKey>>,
    /// What has to change before a call can be paid.
    wanted: Mutex<Option<WaitFor>>,
    /// The plan of the account, once it has said so.
    plan: Mutex<Option<String>>,
    /// What it had left when it was asked at the start.
    left: Mutex<Option<Left>>,
    /// What the session has learned about the account.
    learned: Arc<WhoPays>,
    /// What the account said last.
    said: Mutex<Option<Said>>,
    /// How often another sign-in came. What was asked before that says nothing about this one.
    turn: AtomicU64,
}

impl Payer {
    /// `None` when nothing in this session runs on a Blink account.
    pub fn of(
        client: &Client,
        stand_ins: &[(Client, String)],
        net: &Net,
        config: &Config,
        named: Option<&str>,
        live: &Later,
        learned: &Arc<WhoPays>,
    ) -> Result<Option<Self>, Failure> {
        let all = std::iter::once(client).chain(stand_ins.iter().map(|(client, _)| client));
        let clients: Vec<Client> = all.filter(|client| client.endpoint().id == "blink").cloned().collect();
        if clients.is_empty() {
            return Ok(None);
        }
        let hosts = Hosts::from_environment(&Environment::of_this_process()).map_err(usage)?;
        let now = blink_key::chosen(config, named).map_err(usage)?;
        let said = Said::read(now.workspace_id());
        Ok(Some(Self {
            clients,
            account: Service::new(net.clone(), hosts),
            config: config.clone(),
            named: named.map(str::to_owned),
            live: live.clone(),
            now: Mutex::new(now),
            waiting: Mutex::default(),
            wanted: Mutex::default(),
            plan: Mutex::default(),
            left: Mutex::default(),
            learned: Arc::clone(learned),
            said: Mutex::new(said),
            turn: AtomicU64::new(0),
        }))
    }

    /// Whoever sent a Blink key before in this session belongs to it too.
    pub fn joins(&mut self, before: &Self) {
        self.clients.extend(before.clients.iter().cloned());
    }

    fn now(&self) -> MutexGuard<'_, Chosen> {
        lock(&self.now)
    }

    fn workspace_id(&self) -> Option<String> {
        self.now().workspace_id().map(str::to_owned)
    }

    /// The key that pays now. Whoever prints it is asked by the client, and not after a sign-out.
    async fn key(&self, was_refused: bool) -> Result<Secret, Trouble> {
        if let Chosen::Key(chosen) = &*self.now() {
            return Ok(chosen.key.clone());
        }
        let Some(client) = self.clients.first() else { return Err(signed_out()) };
        let key = client.key_to_send(was_refused).await;
        key.map_err(|error| Trouble::NoKey(error.to_string()))?.ok_or_else(signed_out)
    }

    /// What the account says, with another printed key when the first has run out.
    async fn standing(&self) -> Result<Standing, Trouble> {
        let turn = self.turn.load(Ordering::SeqCst);
        let (key, workspace) = (self.key(false).await?, self.workspace_id());
        let standing = match self.account.standing(&key, workspace.as_deref()).await {
            Err(AccountError::Refused(refusal)) if refusal.status == 401 && self.is_printed() => {
                self.account.standing(&self.key(true).await?, workspace.as_deref()).await?
            }
            said => said?,
        };
        self.learn(turn, |said| {
            said.learn_key(&standing.key);
            said.learn_credits(standing.credits);
        });
        Ok(standing)
    }

    /// The saved sign-in to renew or to forget. `None` means the usual one.
    pub fn profile(&self) -> Option<String> {
        match self.now().source() {
            KeySource::Profile(name) => Some(name),
            _ => self.named.clone(),
        }
    }

    fn choose(&self) -> Result<Chosen, NoKey> {
        blink_key::chosen(&self.config, self.named.as_deref())
    }

    /// Takes the sign-in that was just saved. When the same workspace pays, the next request
    /// carries its key.
    pub async fn renew(&self) -> Result<SignedIn, String> {
        let wins = |name: &str, way: &str| {
            Err(format!("{name} still wins over this sign-in. Leave, {way}, and come back with --resume."))
        };
        let new = match self.choose().map_err(|error| error.to_string())? {
            Chosen::Key(new) if new.source == KeySource::Variable => {
                return wins("The key in BLINK_API_KEY", "unset it");
            }
            Chosen::Helper => return wins("`apiKeyHelper`", "take it out of your settings"),
            Chosen::Key(new) => new,
        };
        let may_pay = self.config.policy().workspace(new.workspace_id.as_deref().unwrap_or("of this key"));
        may_pay.map_err(|refusal| refusal.to_string())?;
        let before = self.workspace_id();
        // Of a key in a variable nobody knows who paid, and whoever signs in now has chosen it.
        if before.is_none() || before == new.workspace_id {
            self.take(new);
            return Ok(SignedIn::Done(self.who_pays().await));
        }
        let name = self.account.workspace(&new.key).await.map(|workspace| workspace.name);
        *lock(&self.waiting) = Some(new);
        Ok(SignedIn::Other(name.unwrap_or_else(|_| "a workspace that can't be named".into())))
    }

    /// For the line after a sign-in.
    async fn who_pays(&self) -> String {
        let named = match self.key(false).await {
            Ok(key) => self.account.workspace(&key).await.ok().map(|workspace| workspace.name),
            Err(_) => None,
        };
        named.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| match self.now().source() {
            KeySource::Helper => "the key from `apiKeyHelper`".into(),
            source => source.to_string(),
        })
    }

    /// The person said yes to the other workspace.
    pub fn accept(&self) {
        if let Some(new) = lock(&self.waiting).take() {
            self.take(new);
        }
    }

    fn take(&self, new: ChosenKey) {
        for client in &self.clients {
            client.sign_in(new.key.clone(), new.workspace_id.clone());
        }
        *self.now() = Chosen::Key(new);
        self.forget_the_account();
    }

    fn forget_the_account(&self) {
        *lock(&self.left) = None;
        let said = Said::read(self.workspace_id().as_deref());
        let mut known = lock(&self.said);
        self.turn.fetch_add(1, Ordering::SeqCst);
        *known = said;
        drop(known);
        self.learned.another_account();
    }

    fn take_printed(&self) {
        for client in &self.clients {
            client.sign_in_by(blink_key::renews(&self.config, &self.live));
        }
        *self.now() = Chosen::Helper;
        self.forget_the_account();
    }

    /// No request goes out any more until somebody signs in, also none of an agent.
    pub fn sign_out(&self) {
        self.clients.iter().for_each(Client::sign_out);
        let mut known = lock(&self.said);
        self.turn.fetch_add(1, Ordering::SeqCst);
        *known = None;
    }

    fn is_signed_out(&self) -> bool {
        self.clients.iter().all(Client::is_signed_out)
    }

    /// The key runs AI and nothing else, so a new one should do the same.
    pub fn is_ai_only(&self) -> bool {
        let key = match &*self.now() {
            Chosen::Key(chosen) => Some(chosen.key.clone()),
            Chosen::Helper => self.clients.iter().find_map(Client::signed_in_key),
        };
        // Before the first answer of a command nobody knows, and a usual sign-in fits everybody.
        key.is_some_and(|key| !KeyKind::of(&key).is_some_and(KeyKind::is_workspace))
    }

    pub fn is_from_variable(&self) -> bool {
        self.now().source() == KeySource::Variable
    }

    pub fn is_printed(&self) -> bool {
        matches!(*self.now(), Chosen::Helper)
    }

    /// Takes what the account has just said, unless somebody else has signed in since the question. `turn` was read
    /// before it. Gives what the page shows now.
    fn learn(&self, turn: u64, take: impl FnOnce(&mut Said)) -> Option<Account> {
        let mut said = lock(&self.said);
        if self.turn.load(Ordering::SeqCst) != turn {
            return None;
        }
        let said = said.get_or_insert_default();
        take(said);
        said.keep(self.workspace_id().as_deref());
        Some(said.shown(self.add_money_page(), false))
    }

    fn add_money_page(&self) -> Option<String> {
        Some(self.account.hosts().add_money_page(self.workspace_id().as_deref()).to_string())
    }

    /// What the account said last, and when. It waits for nobody.
    pub fn known(&self) -> Option<(Account, u64)> {
        let said = lock(&self.said).clone()?;
        Some((said.shown(self.add_money_page(), said.is_whole()), said.at()))
    }

    /// For the page, before anybody opens it.
    pub async fn look_at_plan(&self) {
        let turn = self.turn.load(Ordering::SeqCst);
        let Ok(key) = self.key(false).await else { return };
        if let Ok(plan) = self.account.plan(&key).await {
            self.learn(turn, |said| said.learn_plan(plan));
        }
    }

    /// The name of the workspace. The service takes some seconds for it.
    pub async fn look_at_name(&self) -> Option<Account> {
        let turn = self.turn.load(Ordering::SeqCst);
        let workspace = self.account.workspace(&self.key(false).await.ok()?).await.ok()?;
        self.learn(turn, |said| said.name = Some(workspace.name))?;
        self.known().map(|(account, _)| account)
    }

    /// What `/usage` shows of the account. `tell` hears of each answer when it is there.
    pub async fn account(&self, tell: &dyn Fn(Account)) -> Result<Account, Trouble> {
        match self.account_with(&self.key(false).await?, tell).await {
            Err(AccountError::Refused(refusal)) if refusal.status == 401 && self.is_printed() => {
                self.account_with(&self.key(true).await?, tell).await?;
            }
            said => said?,
        }
        // All that will be said has been said, also where one question got no answer.
        self.known().map(|(account, _)| Account { is_whole: true, ..account }).ok_or_else(signed_out)
    }

    async fn account_with(&self, key: &Secret, tell: &dyn Fn(Account)) -> Result<(), AccountError> {
        let turn = self.turn.load(Ordering::SeqCst);
        let learn = |take: &dyn Fn(&mut Said)| self.learn(turn, take).into_iter().for_each(tell);
        let info = async {
            let info = self.account.key_info(key).await?;
            learn(&|said| said.learn_key(&info));
            Ok(())
        };
        let credits = async {
            let may_ask = KeyKind::of(key).is_some_and(KeyKind::is_workspace);
            let credits = if may_ask { Some(self.account.credits(key).await?) } else { None };
            learn(&|said| said.learn_credits(credits));
            Ok(())
        };
        // Without it the others still stand.
        let plan = async {
            // No answer isn't the answer that there is none.
            if let Ok(plan) = self.account.plan(key).await {
                learn(&|said| said.learn_plan(plan.clone()));
            }
        };
        let (info, credits, ()) = tokio::join!(info, credits, plan);
        info.and(credits)
    }

    /// `Blink Max`: the plan as [`Self::trouble`] heard of it.
    pub fn plan(&self) -> Option<String> {
        let plan = lock(&self.plan).clone()?;
        Some(format!("Blink {}", with_capital(&plan)))
    }

    /// What was left when [`Self::trouble`] asked.
    pub fn left(&self) -> Option<Left> {
        *lock(&self.left)
    }

    /// What is wrong with this sign-in, asked before anybody has typed in vain. `None` when it works.
    pub async fn trouble(&self) -> Option<Help> {
        match self.standing().await {
            Ok(standing) => {
                *lock(&self.wanted) = wanted(&standing);
                *lock(&self.plan) = standing.key.plan.clone();
                *lock(&self.left) = standing
                    .credits
                    .map(|left| Left { balance: left.balance.0, credits: left.plan_credits.0 });
                self.help_of(standing.next_step(self.account.hosts())?, None)
            }
            Err(error) => Some(self.help_for(&error)),
        }
    }

    /// What helps after this error. The refusal of one call doesn't say who can do something, so
    /// the account is asked. `page` is the address that came with the refusal.
    pub async fn help(&self, kind: ErrorKind, page: Option<String>) -> Help {
        if kind == ErrorKind::SignIn && self.is_signed_out() {
            return with_ways("You are signed out.", Answer::SignIn);
        }
        let workspace = self.workspace_id();
        let standing = match self.standing().await {
            Ok(standing) => standing,
            Err(error) => return self.help_for(&error),
        };
        *lock(&self.wanted) = wanted(&standing);
        let hosts = self.account.hosts();
        if let Some(help) = standing.next_step(hosts).and_then(|step| self.help_of(step, page.clone())) {
            return help;
        }
        match kind {
            // There is some money, and this call wants more than that.
            ErrorKind::Payment if standing.credits.is_some() => {
                let usual = hosts.add_money_page(workspace.as_deref()).to_string();
                Help { page: page.or(Some(usual)), ..with_ways(TOO_LITTLE, Answer::OpenAndWait) }
            }
            ErrorKind::Payment => {
                Help { page, ..with_ways("This key may not pay for the call.", Answer::SignIn) }
            }
            ErrorKind::SignIn => self.dead(),
            _ => with_ways("The model didn't respond. You're still signed in.", Answer::TryAgain),
        }
    }

    /// The same for who has no screen: the next step in words, with its command or its page.
    pub async fn in_words(&self, kind: ErrorKind) -> Option<String> {
        if !matches!(kind, ErrorKind::SignIn | ErrorKind::Payment) {
            return None;
        }
        let workspace = self.workspace_id();
        match self.standing().await {
            Ok(standing) => {
                let hosts = self.account.hosts();
                let step = standing.next_step(hosts).map(|step| step.to_string());
                let has_some = kind == ErrorKind::Payment && standing.credits.is_some();
                let page = hosts.add_money_page(workspace.as_deref());
                step.or_else(|| has_some.then(|| format!("{TOO_LITTLE} Add money: {page}")))
            }
            // The call failed for the same reason, and has said so.
            Err(Trouble::NoKey(_)) => None,
            Err(Trouble::Service(error)) => {
                let who = self.now().source();
                Some(auth::what_helps(&error, self.account.hosts(), (&who, workspace.as_deref())))
            }
        }
    }

    fn help_for(&self, trouble: &Trouble) -> Help {
        let error = match trouble {
            Trouble::Service(error) => error,
            Trouble::NoKey(why) => return Help { words: why.clone(), page: None, ways: self.ways() },
        };
        let workspace = self.workspace_id();
        match error.next_step(self.account.hosts(), workspace.as_deref()) {
            Some(NextStep::SignIn) => self.dead(),
            Some(step @ (NextStep::ChoosePlan { .. } | NextStep::AddMoney { .. })) => {
                self.help_of(step, None).unwrap_or_else(|| self.dead())
            }
            Some(step @ (NextStep::ApproveKey | NextStep::AskOwner { .. })) => {
                with_ways(&step.to_string(), Answer::TryAgain)
            }
            // A 401 or 403 with a reason we don't know: this key gets nowhere, whatever it says.
            None if matches!(error, AccountError::Refused(refusal) if matches!(refusal.status, 401 | 403)) => {
                let words = format!("{} can't be used for AI: {error}", self.place());
                Help { words, page: None, ways: self.ways() }
            }
            _ => out_of_reach(error),
        }
    }

    fn help_of(&self, step: NextStep, page: Option<String>) -> Option<Help> {
        let own = step.page().map(ToString::to_string);
        Some(match step {
            NextStep::ChoosePlan { .. } => Help {
                page: page.or(own),
                ..with_ways("You are signed in, and the Free plan has no models yet.", Answer::OpenAndWait)
            },
            NextStep::AddMoney { .. } => {
                Help { page: page.or(own), ..with_ways(NO_MONEY, Answer::OpenAndWait) }
            }
            NextStep::SignIn => self.dead(),
            step => Help { page: page.or(own), ..with_ways(&step.to_string(), Answer::TryAgain) },
        })
    }

    /// The service refuses the key: whose it is, and where it stands.
    fn dead(&self) -> Help {
        let sharing = whose_key::sharing(&self.now().source());
        let words = format!("{} no longer works.{sharing}", self.place());
        Help { words, page: None, ways: self.ways() }
    }

    /// What can be done when the key gets nowhere. A command may print a better one the next time, and where the
    /// company has set it, signing in changes nothing.
    fn ways(&self) -> Vec<Answer> {
        let first: &[Answer] = match self.is_printed() {
            false => &[Answer::SignIn],
            true if blink_key::is_of_the_company(&self.config) => &[Answer::TryAgain],
            true => &[Answer::TryAgain, Answer::SignIn],
        };
        [first, &[Answer::OwnKey, Answer::Local]].concat()
    }

    fn place(&self) -> String {
        let place = whose_key::place(&self.now().source());
        let mut letters = place.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }

    /// The key in the variable, or the command that prints one, counts no more until the program ends. When what
    /// comes after it works, that pays from now on, and nobody has to sign in again. `tell` hears what is
    /// passed over.
    pub async fn pass_over(&self, tell: impl Fn(&str)) -> Result<Option<SignedIn>, String> {
        if self.is_from_variable() {
            tell("The key in BLINK_API_KEY is passed over in this session.");
            blink_key::pass_over(&KeySource::Variable);
            if matches!(self.choose(), Ok(Chosen::Helper)) {
                self.take_printed();
                if self.standing().await.is_ok() {
                    return Ok(Some(SignedIn::Done(self.who_pays().await)));
                }
            }
        }
        if self.is_printed() {
            if let Some(why) = blink_key::refusal(&self.config) {
                return Err(why);
            }
            tell("`apiKeyHelper` is passed over in this session.");
            blink_key::pass_over(&KeySource::Helper);
        }
        let Ok(Chosen::Key(saved)) = self.choose() else { return Ok(None) };
        if self.account.standing(&saved.key, saved.workspace_id.as_deref()).await.is_err() {
            return Ok(None);
        }
        Ok(self.renew().await.ok())
    }

    /// Something is nearly used up: the words for it, or `None`. A key that only runs AI can't see
    /// the balance, but it knows its limit.
    pub async fn warning(&self) -> Option<String> {
        let standing = self.standing().await.ok()?;
        if let (Some(limit), Some(left)) = (standing.key.limit, standing.key.limit_remaining)
            && left.0 > 0.0
            && left.0 <= limit.0 * NEARLY
        {
            let again = standing.key.limit_resets_at.map(|when| format!(". It starts again at {when}"));
            let again = again.unwrap_or_default();
            return Some(format!("{left} are left of the {limit} limit of your key{again}"));
        }
        let balance = standing.credits?.balance;
        let page = self.account.hosts().add_money_page(self.workspace_id().as_deref());
        (balance.0 > 0.0 && balance <= LITTLE)
            .then(|| format!("Your AI balance is down to {balance}. Add money: {page}"))
    }

    /// Ends when there is a plan, or more money than when the call was refused, also when it came
    /// before anybody waited. Drop it to stop waiting.
    pub async fn money(&self) -> Result<Standing, Trouble> {
        let key = self.key(false).await?;
        let wanted = lock(&self.wanted).unwrap_or(WaitFor::MoneyAbove(Dollars::default()));
        Ok(self.account.wait_for(&key, wanted, FIRST_PAUSE, PATIENCE).await?)
    }
}

/// The part of a limit, and the balance, from which a person is warned.
const NEARLY: f64 = 0.1;
const LITTLE: Dollars = Dollars(1.0);
/// Between two looks at the balance. The pauses grow.
const FIRST_PAUSE: std::time::Duration = std::time::Duration::from_secs(3);
/// Whoever hasn't paid by then says when to go on.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(600);

fn lock<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wanted(now: &Standing) -> Option<WaitFor> {
    if now.key.is_free {
        return Some(WaitFor::Plan);
    }
    now.credits.map(|credits| WaitFor::MoneyAbove(credits.balance))
}

/// `first` is what Enter does. The two other ways to a model are always there.
pub fn with_ways(words: &str, first: Answer) -> Help {
    Help { words: words.into(), page: None, ways: vec![first, Answer::OwnKey, Answer::Local] }
}

fn signed_out() -> Trouble {
    Trouble::NoKey("You are signed out.".into())
}

pub fn is_offline(error: &AccountError) -> bool {
    matches!(error, AccountError::Network(error) if error.kind == FailureKind::Offline)
}

/// Without a network another provider is just as far away.
fn out_of_reach(error: &AccountError) -> Help {
    if is_offline(error) {
        let words = "This computer is offline. Only a model that runs on it can answer now.";
        let ways = vec![Answer::TryAgain, Answer::Local, Answer::Offline];
        return Help { words: words.into(), page: None, ways };
    }
    with_ways(&format!("Blink can't be reached. {error}"), Answer::TryAgain)
}

#[cfg(test)]
mod tests {
    use blinkcode_net::NetError;

    use super::*;

    /// 2N10: a key of another provider is no way on without a network, and a model here is one.
    #[test]
    fn without_a_network_no_provider_is_offered() {
        let error = |kind| AccountError::Network(NetError { kind, message: "It can't be reached".into() });
        let offline = out_of_reach(&error(FailureKind::Offline));
        assert_eq!(offline.ways, [Answer::TryAgain, Answer::Local, Answer::Offline]);
        assert!(offline.words.contains("offline"), "{}", offline.words);
        let silent = out_of_reach(&error(FailureKind::Network));
        assert_eq!(silent.ways, [Answer::TryAgain, Answer::OwnKey, Answer::Local]);
    }
}
