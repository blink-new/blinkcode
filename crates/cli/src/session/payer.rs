//! Who pays for a running session, and changing that without ending it.

use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use blinkcode_account::{
    Account as Service, AccountError, ActiveProfile, ChosenKey, Dollars, Environment, Hosts, KeyKind,
    KeyRequest, KeySource, NextStep, NoKey, Profiles, Standing, WaitFor, choose_key,
};
use blinkcode_config::Config;
use blinkcode_models::Client;
use blinkcode_net::{FailureKind, Net};
use blinkcode_protocol::ErrorKind;
use blinkcode_tui::{
    Answer, Help, SignedIn,
    usage::{Account, Allowance, KeyLimit},
};
use jiff::{Timestamp, tz::TimeZone};

use super::{Failure, usage};
use crate::{auth, whose_key};

/// `Max`: `GET /key` writes the name of a plan small.
fn with_capital(plan: &str) -> String {
    let mut letters = plan.chars();
    letters.next().map_or_else(String::new, |first| format!("{}{}", first.to_uppercase(), letters.as_str()))
}

/// `Jan 14`, on this computer's clock.
fn day(time: &str) -> Option<String> {
    let time: Timestamp = time.parse().ok()?;
    Some(time.to_zoned_datetime(TimeZone::system()).strftime("%b %-d").to_string())
}

const NO_MONEY: &str = "Your AI balance and your plan credits are used up.";
const TOO_LITTLE: &str = "What is left doesn't cover this call.";

/// The sign-in to Blink that a session runs on.
pub struct Payer {
    /// Everything of this session that sends a Blink key. Agents have clones of them.
    clients: Vec<Client>,
    account: Service,
    config: Config,
    /// `--profile`
    named: Option<String>,
    now: Mutex<ChosenKey>,
    /// A sign-in to another workspace that nobody has said yes to.
    waiting: Mutex<Option<ChosenKey>>,
    /// What has to change before a call can be paid.
    wanted: Mutex<Option<WaitFor>>,
    /// The plan of the account, once it has said so.
    plan: Mutex<Option<String>>,
    /// The person said that the key in the variable doesn't count in this session.
    passes_over: AtomicBool,
}

impl Payer {
    /// `None` when nothing in this session runs on a Blink account.
    pub fn of(
        client: &Client,
        stand_ins: &[(Client, String)],
        net: &Net,
        config: &Config,
        named: Option<&str>,
    ) -> Result<Option<Self>, Failure> {
        let all = std::iter::once(client).chain(stand_ins.iter().map(|(client, _)| client));
        let clients: Vec<Client> = all.filter(|client| client.endpoint().id == "blink").cloned().collect();
        if clients.is_empty() {
            return Ok(None);
        }
        let named = named.map(str::to_owned);
        let hosts = Hosts::from_environment(&Environment::of_this_process()).map_err(usage)?;
        let now = choose(config, named.clone(), false).map_err(usage)?;
        Ok(Some(Self {
            clients,
            account: Service::new(net.clone(), hosts),
            config: config.clone(),
            named,
            now: Mutex::new(now),
            waiting: Mutex::default(),
            wanted: Mutex::default(),
            plan: Mutex::default(),
            passes_over: AtomicBool::default(),
        }))
    }

    /// Whoever sent a Blink key before in this session belongs to it too.
    pub fn joins(&mut self, before: &Self) {
        self.clients.extend(before.clients.iter().cloned());
    }

    fn now(&self) -> MutexGuard<'_, ChosenKey> {
        lock(&self.now)
    }

    /// The saved sign-in to renew or to forget. `None` means the usual one.
    pub fn profile(&self) -> Option<String> {
        match &self.now().source {
            KeySource::Profile(name) => Some(name.clone()),
            _ => self.named.clone(),
        }
    }

    fn choose(&self) -> Result<ChosenKey, NoKey> {
        choose(&self.config, self.named.clone(), self.passes_over.load(Ordering::SeqCst))
    }

    /// Takes the sign-in that was just saved. When the same workspace pays, the next request
    /// carries its key.
    pub async fn renew(&self) -> Result<SignedIn, String> {
        let new = self.choose().map_err(|error| error.to_string())?;
        if new.source == KeySource::Variable {
            return Err("The key in BLINK_API_KEY still wins over this sign-in. Leave, unset it, and come \
                        back with --resume."
                .into());
        }
        let may_pay = self.config.policy().workspace(new.workspace_id.as_deref().unwrap_or("of this key"));
        may_pay.map_err(|refusal| refusal.to_string())?;
        let before = self.now().workspace_id.clone();
        // Of a key in a variable nobody knows who paid, and whoever signs in now has chosen it.
        if before.is_none() || before == new.workspace_id {
            self.take(new);
            return Ok(SignedIn::Same);
        }
        let name = self.account.workspace(&new.key).await.map(|workspace| workspace.name);
        *lock(&self.waiting) = Some(new);
        Ok(SignedIn::Other(name.unwrap_or_else(|_| "a workspace that can't be named".into())))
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
        *self.now() = new;
    }

    /// No request goes out any more until somebody signs in, also none of an agent.
    pub fn sign_out(&self) {
        self.clients.iter().for_each(Client::sign_out);
    }

    /// The key runs AI and nothing else, so a new one should do the same.
    pub fn is_ai_only(&self) -> bool {
        !KeyKind::of(&self.now().key).is_some_and(KeyKind::is_workspace)
    }

    pub fn is_from_variable(&self) -> bool {
        self.now().source == KeySource::Variable
    }

    /// What `/usage` shows of the account. What one question can't answer is left out, and the others stand.
    pub async fn account(&self) -> Result<Account, AccountError> {
        let key = self.now().key.clone();
        let (standing, plan) = tokio::join!(self.account.standing(&key), self.account.plan(&key));
        let standing = standing?;
        let page =
            standing.credits.map(|_| self.account.hosts().add_money_page(self.now().workspace_id.as_deref()));
        let (info, plan) = (&standing.key, plan.ok().flatten().unwrap_or_default());
        let allowance = plan.allowance().map(|(limit, used)| Allowance {
            limit: limit.0,
            used: used.0,
            new_on: plan.credits_reset_at.as_deref().and_then(day),
        });
        Ok(Account {
            plan: plan.name.or_else(|| info.plan.as_deref().map(with_capital)),
            allowance,
            credits_left: standing.credits.map(|credits| credits.plan_credits.0),
            extra: plan.credits_extra.map(|extra| extra.0),
            balance: standing.credits.map(|credits| credits.balance.0),
            key: info.limit.zip(info.limit_remaining).map(|(limit, left)| KeyLimit {
                limit: limit.0,
                left: left.0,
                new_on: info.limit_resets_at.as_deref().and_then(day),
            }),
            spent: Some([info.spent_today.0, info.spent_this_week.0, info.spent_this_month.0]),
            page: page.map(|page| page.to_string()),
            workspace: standing.workspace.map(|workspace| workspace.name),
        })
    }

    /// `Blink Max`: the plan as [`Self::trouble`] heard of it.
    pub fn plan(&self) -> Option<String> {
        let plan = lock(&self.plan).clone()?;
        Some(format!("Blink {}", with_capital(&plan)))
    }

    /// What is wrong with this sign-in, asked before anybody has typed in vain. `None` when it works.
    pub async fn trouble(&self) -> Option<Help> {
        let key = self.now().key.clone();
        match self.account.standing(&key).await {
            Ok(standing) => {
                *lock(&self.wanted) = wanted(&standing);
                *lock(&self.plan) = standing.key.plan.clone();
                self.help_of(standing.next_step(self.account.hosts())?, None)
            }
            Err(error) => Some(self.help_for(&error)),
        }
    }

    /// What helps after this error. The refusal of one call doesn't say who can do something, so
    /// the account is asked. `page` is the address that came with the refusal.
    pub async fn help(&self, kind: ErrorKind, page: Option<String>) -> Help {
        if kind == ErrorKind::SignIn && self.clients.iter().all(|client| client.signed_in_key().is_none()) {
            return with_ways("You are signed out.", Answer::SignIn);
        }
        let (key, workspace) = {
            let now = self.now();
            (now.key.clone(), now.workspace_id.clone())
        };
        let standing = match self.account.standing(&key).await {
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
        let now = self.now().clone();
        match self.account.standing(&now.key).await {
            Ok(standing) => {
                let hosts = self.account.hosts();
                let step = standing.next_step(hosts).map(|step| step.to_string());
                let has_some = kind == ErrorKind::Payment && standing.credits.is_some();
                let page = hosts.add_money_page(now.workspace_id.as_deref());
                step.or_else(|| has_some.then(|| format!("{TOO_LITTLE} Add money: {page}")))
            }
            Err(error) => Some(auth::what_helps(&error, self.account.hosts(), &now)),
        }
    }

    fn help_for(&self, error: &AccountError) -> Help {
        let workspace = self.now().workspace_id.clone();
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
                with_ways(&words, Answer::SignIn)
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
        let sharing = whose_key::sharing(&self.now().source);
        with_ways(&format!("{} no longer works.{sharing}", self.place()), Answer::SignIn)
    }

    fn place(&self) -> String {
        let place = whose_key::place(&self.now().source);
        let mut letters = place.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }

    /// The key in the variable counts no more in this session. When the saved sign-in works, it
    /// pays from now on, and nobody has to sign in again.
    pub async fn pass_over_variable(&self) -> Option<SignedIn> {
        self.passes_over.store(true, Ordering::SeqCst);
        let saved = self.choose().ok()?;
        self.account.standing(&saved.key).await.ok()?;
        self.renew().await.ok()
    }

    /// Something is nearly used up: the words for it, or `None`. A key that only runs AI can't see
    /// the balance, but it knows its limit.
    pub async fn warning(&self) -> Option<String> {
        let key = self.now().key.clone();
        let standing = self.account.standing(&key).await.ok()?;
        if let (Some(limit), Some(left)) = (standing.key.limit, standing.key.limit_remaining)
            && left.0 > 0.0
            && left.0 <= limit.0 * NEARLY
        {
            let again = standing.key.limit_resets_at.map(|when| format!(". It starts again at {when}"));
            let again = again.unwrap_or_default();
            return Some(format!("{left} are left of the {limit} limit of your key{again}"));
        }
        let balance = standing.credits?.balance;
        let page = self.account.hosts().add_money_page(self.now().workspace_id.as_deref());
        (balance.0 > 0.0 && balance <= LITTLE)
            .then(|| format!("Your AI balance is down to {balance}. Add money: {page}"))
    }

    /// Ends when there is a plan, or more money than when the call was refused, also when it came
    /// before anybody waited. Drop it to stop waiting.
    pub async fn money(&self) -> Result<Standing, AccountError> {
        let key = self.now().key.clone();
        let wanted = lock(&self.wanted).unwrap_or(WaitFor::MoneyAbove(Dollars::default()));
        self.account.wait_for(&key, wanted, FIRST_PAUSE, PATIENCE).await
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

pub fn is_offline(error: &AccountError) -> bool {
    matches!(error, AccountError::Network(error) if error.kind == FailureKind::Offline)
}

/// Without a network another provider is just as far away.
fn out_of_reach(error: &AccountError) -> Help {
    if is_offline(error) {
        let words = "This computer is offline. Only a model that runs on it can answer now.";
        return Help { words: words.into(), page: None, ways: vec![Answer::TryAgain, Answer::Local] };
    }
    with_ways(&format!("Blink can't be reached. {error}"), Answer::TryAgain)
}

fn choose(config: &Config, profile: Option<String>, passes_over: bool) -> Result<ChosenKey, NoKey> {
    let active = ActiveProfile::at(config.paths().data.join("profile")).get()?;
    let request = KeyRequest { key: None, profile, active };
    let environment = if passes_over { Environment::default() } else { Environment::of_this_process() };
    choose_key(&request, &environment, &Profiles::of_this_person()?)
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
        assert_eq!(offline.ways, [Answer::TryAgain, Answer::Local]);
        assert!(offline.words.contains("offline"), "{}", offline.words);
        let silent = out_of_reach(&error(FailureKind::Network));
        assert_eq!(silent.ways, [Answer::TryAgain, Answer::OwnKey, Answer::Local]);
    }
}
