use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use blinkcode_protocol::Secret;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{sync::mpsc, task::JoinSet, time::Instant};
use url::Url;

use crate::{
    Account, AccountError, Environment, KeyKind, PastedKeyProblem, Profile, Profiles, Standing, callback,
    clean_pasted_key,
};

/// What the new key may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignInKind {
    /// The sign-in shared with the `blink` CLI: AI, projects, databases and deploys.
    #[default]
    Workspace,
    /// A key that runs AI and nothing else, with a monthly limit the person sets on the page.
    AiOnly {
        /// Dollars a month to suggest. The page fills in at most 10; the person can change it.
        monthly_limit: Option<u32>,
        life: Option<KeyLife>,
    },
}

/// How long an AI-only key lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyLife {
    Hour,
    Day,
    Week,
    Month,
    Quarter,
    HalfYear,
    Year,
    Forever,
}

impl KeyLife {
    fn name(self) -> &'static str {
        match self {
            Self::Hour => "1-hour",
            Self::Day => "1-day",
            Self::Week => "7-days",
            Self::Month => "30-days",
            Self::Quarter => "90-days",
            Self::HalfYear => "180-days",
            Self::Year => "1-year",
            Self::Forever => "never",
        }
    }
}

/// Where the person sits, which decides what the sign-in screen says first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A browser here can finish the sign-in by itself.
    Here,
    /// Over SSH, in a container, or on a machine without a screen.
    Elsewhere,
}

impl Place {
    pub fn detect(environment: &Environment) -> Self {
        let has = |names: &[&str]| names.iter().any(|name| environment.get(name).is_some());
        let remote = has(&["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "CODESPACES", "REMOTE_CONTAINERS"]);
        let container =
            ["/.dockerenv", "/run/.containerenv"].iter().any(|path| std::path::Path::new(path).exists());
        let no_screen =
            cfg!(target_os = "linux") && !has(&["DISPLAY", "WAYLAND_DISPLAY", "WSL_DISTRO_NAME", "BROWSER"]);
        if remote || container || no_screen { Self::Elsewhere } else { Self::Here }
    }

    /// How long to wait. Copying an address between two machines takes a person longer.
    pub fn patience(self) -> Duration {
        match self {
            Self::Here => Duration::from_secs(120),
            Self::Elsewhere => Duration::from_secs(600),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum SignInError {
    #[error("This computer let us open no port for the browser to come back to: {0}. Paste a key instead.")]
    NoPort(String),
    #[error("You pressed Cancel in the browser. Nothing was changed.")]
    Cancelled,
    #[error("Nobody finished the sign-in in the browser. Nothing was changed; you can start again.")]
    TimedOut,
    /// The code works once, so it is never tried again.
    #[error("The sign-in could not be finished. Start it again. {0}")]
    Exchange(AccountError),
    #[error("The service answered without a key we can use. Start the sign-in again.")]
    NoKey,
}

/// Why a pasted text was not taken. The sign-in goes on, so the person can paste again.
#[derive(Debug, Clone, thiserror::Error)]
pub enum PasteError {
    #[error(transparent)]
    Key(#[from] PastedKeyProblem),
    #[error("That is the address to open. Paste the one the browser shows after you pressed Authorize.")]
    AddressToOpen,
    #[error("That address is from another sign-in. Paste the one you got from the address shown here.")]
    OtherSignIn,
    #[error("That address has no sign-in code in it. Copy the whole address from the browser.")]
    NoCode,
    #[error("This sign-in is already being finished.")]
    AlreadyUsed,
    /// The key was asked about and is not good. An older saved key is untouched.
    #[error("{0}")]
    Refused(AccountError),
}

/// A finished sign-in. Nothing is saved yet: see [`SignedIn::profile`].
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub key: Secret,
    pub workspace_id: Option<String>,
    pub workspace_name: Option<String>,
    pub email: Option<String>,
    /// Plan and money, asked right away: say at once when a plan is missing. An error here means
    /// only that we could not ask; the key itself is new and good.
    pub standing: Result<Standing, AccountError>,
}

impl SignedIn {
    /// What to give to [`Profiles::save`]. Without a name, a key that only runs AI is saved as
    /// `ai`, so that it never replaces the one the `blink` CLI uses.
    pub fn profile(&self, name: Option<&str>) -> Profile {
        let usual = match KeyKind::of(&self.key) {
            Some(KeyKind::Workspace) => Profiles::DEFAULT,
            _ => Profiles::AI_ONLY,
        };
        Profile {
            name: name.unwrap_or(usual).into(),
            key: self.key.clone(),
            workspace_id: self.workspace_id.clone(),
        }
    }
}

/// A sign-in that waits for the browser. Dropping it cancels it and closes its port.
///
/// ```no_run
/// # use blinkcode_account::*;
/// # async fn example(account: Account, profiles: Profiles, here: Environment) -> anyhow::Result<()> {
/// let place = Place::detect(&here);
/// let sign_in = account.sign_in(SignInKind::Workspace, place.patience()).await?;
/// println!("Open {}", sign_in.address());
/// if place == Place::Here {
///     open_browser(sign_in.address(), &here);
/// }
/// let paste = sign_in.paste(); // hand it to the input field
/// let done = sign_in.finish().await?;
/// profiles.save(&done.profile(None))?;
/// # drop(paste); Ok(()) }
/// ```
pub struct SignIn {
    flow: Arc<Flow>,
    address: Url,
    results: mpsc::Receiver<Result<SignedIn, SignInError>>,
    deadline: Instant,
    /// Aborted when dropped, which closes the port.
    listeners: JoinSet<()>,
}

/// Takes what the person pastes: the address of the last page, or a key.
#[derive(Clone)]
pub struct PasteField(Arc<Flow>);

impl Account {
    /// Checks a key with the service. Only a good one comes back, ready to be saved.
    pub async fn sign_in_with_key(&self, key: &Secret) -> Result<SignedIn, AccountError> {
        let standing = self.standing(key).await?;
        let (workspace_id, workspace_name) = standing.workspace.clone().map(|w| (w.id, w.name)).unzip();
        Ok(SignedIn { key: key.clone(), workspace_id, workspace_name, email: None, standing: Ok(standing) })
    }

    /// Starts a sign-in: opens a port on this computer and makes the address to open.
    pub async fn sign_in(&self, kind: SignInKind, patience: Duration) -> Result<SignIn, SignInError> {
        let (listeners, port) =
            callback::listen().await.map_err(|error| SignInError::NoPort(error.to_string()))?;
        let (send, results) = mpsc::channel(1);
        let random = |bytes| random_text(bytes).map_err(SignInError::NoPort);
        let flow = Arc::new(Flow {
            account: self.clone(),
            kind,
            state: random(24)?,
            verifier: Secret::new(random(32)?),
            used: AtomicBool::new(false),
            results: send,
        });
        let mut tasks = JoinSet::new();
        for listener in listeners {
            tasks.spawn(callback::serve(listener, port, Arc::clone(&flow)));
        }
        let address = flow.address(port);
        Ok(SignIn { flow, address, results, deadline: Instant::now() + patience, listeners: tasks })
    }
}

impl SignIn {
    /// The address to open. Show it at once, in one piece, whether or not a browser opens.
    pub fn address(&self) -> &Url {
        &self.address
    }

    pub fn port(&self) -> u16 {
        // Always there: `address` put it in.
        let port = self.address.query_pairs().find_map(|(name, value)| match &*name {
            "port" => value.parse().ok(),
            "callback_url" => Url::parse(&value).ok()?.port(),
            _ => None,
        });
        port.unwrap_or_default()
    }

    /// For somebody at another machine who would rather not paste: run this there, then open the
    /// address. `host` is how they reach this machine.
    pub fn tunnel_command(&self, host: &str) -> String {
        format!("ssh -L {port}:localhost:{port} {host}", port = self.port())
    }

    pub fn paste(&self) -> PasteField {
        PasteField(Arc::clone(&self.flow))
    }

    /// Waits for the browser or a paste, whichever comes first.
    pub async fn finish(mut self) -> Result<SignedIn, SignInError> {
        let result = match tokio::time::timeout_at(self.deadline, self.results.recv()).await {
            Ok(Some(result)) => result,
            _ => Err(SignInError::TimedOut),
        };
        // The port is closed before anybody hears that the sign-in is over.
        self.listeners.shutdown().await;
        result
    }
}

impl PasteField {
    /// An error leaves the sign-in open. After `Ok`, [`SignIn::finish`] has the result.
    pub async fn submit(&self, pasted: &str) -> Result<(), PasteError> {
        // A long address breaks over lines when it is copied from a narrow window.
        let joined: String =
            pasted.replace("\u{1b}[200~", "").replace("\u{1b}[201~", "").split_whitespace().collect();
        let joined = joined.trim_matches(['"', '\'', '<', '>']);
        if joined.starts_with("http://") || joined.starts_with("https://") || joined.contains("state=") {
            let query = joined.split_once('?').map_or(joined, |(_, query)| query);
            let query = query.split('#').next().unwrap_or_default();
            let result = match self.0.take_callback(query).await {
                Callback::Finished(result) => *result,
                Callback::WrongState => return Err(PasteError::OtherSignIn),
                Callback::NoCode if joined.contains("code_challenge=") => {
                    return Err(PasteError::AddressToOpen);
                }
                Callback::NoCode => return Err(PasteError::NoCode),
                Callback::AlreadyUsed => return Err(PasteError::AlreadyUsed),
            };
            self.0.report(result).await;
            return Ok(());
        }
        let key = clean_pasted_key(pasted)?;
        let done = self.0.account.sign_in_with_key(&key).await.map_err(PasteError::Refused)?;
        self.0.report(Ok(done)).await;
        Ok(())
    }
}

/// What came of one call to the callback address.
pub(crate) enum Callback {
    Finished(Box<Result<SignedIn, SignInError>>),
    WrongState,
    NoCode,
    AlreadyUsed,
}

pub(crate) struct Flow {
    account: Account,
    kind: SignInKind,
    state: String,
    verifier: Secret,
    used: AtomicBool,
    results: mpsc::Sender<Result<SignedIn, SignInError>>,
}

impl Flow {
    fn address(&self, port: u16) -> Url {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.expose()));
        let hosts = self.account.hosts();
        match self.kind {
            SignInKind::Workspace => {
                let mut address = hosts.app("/auth/cli");
                address
                    .query_pairs_mut()
                    .append_pair("port", &port.to_string())
                    .append_pair("state", &self.state)
                    .append_pair("code_challenge", &challenge);
                address
            }
            SignInKind::AiOnly { monthly_limit, life } => {
                let mut address = hosts.console("/auth");
                let mut query = address.query_pairs_mut();
                query
                    .append_pair("callback_url", &format!("http://localhost:{port}/callback"))
                    .append_pair("code_challenge", &challenge)
                    .append_pair("code_challenge_method", "S256")
                    .append_pair("state", &self.state)
                    .append_pair("key_label", "Blink Code");
                if let Some(dollars) = monthly_limit {
                    query.append_pair("limit", &dollars.to_string());
                }
                if let Some(life) = life {
                    query.append_pair("expiration", life.name());
                }
                drop(query);
                address
            }
        }
    }

    /// The state is compared before anything else is looked at, and the code is used once.
    pub(crate) async fn take_callback(&self, query: &str) -> Callback {
        let value = |wanted: &str| {
            let mut pairs = url::form_urlencoded::parse(query.as_bytes());
            pairs
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.into_owned())
                .filter(|v| !v.is_empty())
        };
        if !value("state").is_some_and(|state| same(&state, &self.state)) {
            return Callback::WrongState;
        }
        let refused = value("error").is_some();
        let code = value("code");
        if !refused && code.is_none() {
            return Callback::NoCode;
        }
        if self.used.swap(true, Ordering::SeqCst) {
            return Callback::AlreadyUsed;
        }
        Callback::Finished(Box::new(match code {
            Some(code) if !refused => self.exchange(&code).await,
            _ => Err(SignInError::Cancelled),
        }))
    }

    pub(crate) async fn report(&self, result: Result<SignedIn, SignInError>) {
        // Nobody listens any more when the person has cancelled.
        let _ = self.results.send(result).await;
    }

    async fn exchange(&self, code: &str) -> Result<SignedIn, SignInError> {
        let hosts = self.account.hosts();
        let mut body = json!({"code": code, "code_verifier": self.verifier.expose()});
        let address = match self.kind {
            SignInKind::Workspace => hosts.app("/api/auth/cli-token"),
            SignInKind::AiOnly { .. } => {
                body["code_challenge_method"] = "S256".into();
                hosts.ai("/auth/keys")
            }
        };
        let answer = self.account.post(&address, &body).await.map_err(SignInError::Exchange)?;
        let text = |name: &str| {
            answer.get(name).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_owned)
        };
        let key = clean_pasted_key(&text("key").unwrap_or_default()).map_err(|_| SignInError::NoKey)?;
        let standing = self.account.standing(&key).await;
        Ok(SignedIn {
            key,
            workspace_id: text("workspace_id"),
            workspace_name: text("workspace_name"),
            email: text("email"),
            standing,
        })
    }
}

fn random_text(bytes: usize) -> Result<String, String> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer).map_err(|error| error.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// Takes the same time wherever the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |seen, (x, y)| seen | (x ^ y)) == 0
}
