//! Who pays for a running session, and changing that without ending it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use blinkcode_account::{
    Account, AccountError, ActiveProfile, ChosenKey, Dollars, Environment, Hosts, KeyKind, KeyRequest,
    KeySource, NextStep, NoKey, Profiles, Standing, WaitFor, choose_key,
};
use blinkcode_config::Config;
use blinkcode_models::Client;
use blinkcode_net::Net;
use blinkcode_protocol::ErrorKind;
use blinkcode_tui::{Help, SignedIn};

use super::{Failure, usage};

/// The sign-in to Blink that a session runs on.
pub struct Payer {
    /// Everything of this session that sends a Blink key. Agents have clones of them.
    clients: Vec<Client>,
    account: Account,
    config: Config,
    /// `--profile`
    named: Option<String>,
    now: Mutex<ChosenKey>,
    /// A sign-in to another workspace that nobody has said yes to.
    waiting: Mutex<Option<ChosenKey>>,
    /// The balance when a call was refused for lack of money.
    balance: Mutex<Option<Dollars>>,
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
        let now = choose(config, named.clone()).map_err(usage)?;
        Ok(Some(Self {
            clients,
            account: Account::new(net.clone(), hosts),
            config: config.clone(),
            named,
            now: Mutex::new(now),
            waiting: Mutex::default(),
            balance: Mutex::default(),
        }))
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

    /// Takes the sign-in that was just saved. When the same workspace pays, the next request
    /// carries its key.
    pub async fn renew(&self) -> Result<SignedIn, String> {
        let new = choose(&self.config, self.named.clone()).map_err(|error| error.to_string())?;
        if new.source == KeySource::Variable {
            return Err("The key in BLINK_API_KEY still wins over this sign-in. Leave, unset it, and come \
                        back with --resume."
                .into());
        }
        let may_pay = self.config.policy().workspace(new.workspace_id.as_deref().unwrap_or("of this key"));
        may_pay.map_err(|refusal| refusal.to_string())?;
        let before = self.now().workspace_id.clone();
        if before.is_some() && before == new.workspace_id {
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

    /// What helps after this error. The refusal of one call doesn't say who can do something, so
    /// the account is asked. `page` is the address that came with the refusal.
    pub async fn help(&self, kind: ErrorKind, page: Option<String>) -> Help {
        let is_sign_in = kind == ErrorKind::SignIn;
        let (key, workspace, source) = {
            let now = self.now();
            (now.key.clone(), now.workspace_id.clone(), now.source.clone())
        };
        if is_sign_in && self.clients.iter().all(|client| client.signed_in_key().is_none()) {
            return Help::SignIn;
        }
        let hosts = self.account.hosts();
        let step = match self.account.standing(&key).await {
            Ok(standing) => {
                *lock(&self.balance) = standing.credits.map(|credits| credits.balance);
                // There is some money, and this call wants more than that.
                let more = || NextStep::AddMoney { page: hosts.add_money_page(workspace.as_deref()) };
                standing.next_step(hosts).or_else(|| standing.credits.map(|_| more()))
            }
            Err(error) => error.next_step(hosts, workspace.as_deref()),
        };
        match step {
            Some(NextStep::ApproveKey) => Help::Read { words: NextStep::ApproveKey.to_string(), page: None },
            _ if is_sign_in && source == KeySource::Variable => Help::Read {
                words: "The key in BLINK_API_KEY is not accepted. Set another one, and come back with \
                        `blinkcode --continue`."
                    .into(),
                page: None,
            },
            _ if is_sign_in => Help::SignIn,
            Some(NextStep::AddMoney { page: usual }) => {
                Help::AddMoney { page: page.unwrap_or_else(|| usual.into()) }
            }
            Some(step) => {
                let own = step.page().map(ToString::to_string);
                Help::Read { words: step.to_string(), page: page.or(own) }
            }
            None => Help::Read { words: NextStep::TryAgain.to_string(), page },
        }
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

    /// Ends when there is more money than when the call was refused, also when it came before
    /// anybody waited. Drop it to stop waiting.
    pub async fn money(&self) -> Result<Standing, AccountError> {
        let key = self.now().key.clone();
        let before = lock(&self.balance).unwrap_or_default();
        self.account.wait_for(&key, WaitFor::MoneyAbove(before), FIRST_PAUSE, PATIENCE).await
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

fn choose(config: &Config, profile: Option<String>) -> Result<ChosenKey, NoKey> {
    let active = ActiveProfile::at(config.paths().data.join("profile")).get()?;
    let request = KeyRequest { key: None, profile, active };
    choose_key(&request, &Environment::of_this_process(), &Profiles::of_this_person()?)
}
