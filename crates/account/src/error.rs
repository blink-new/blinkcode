use std::{path::PathBuf, time::Duration};

use blinkcode_net::NetError;
use blinkcode_protocol::Masker;
use serde_json::Value;

use crate::{Hosts, NextStep};

/// What can go wrong with the account. The message is for the person and never holds a key.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AccountError {
    #[error("{variable} must be an https address, or one on this computer. It is: {value}")]
    Address { variable: String, value: String },
    #[error("Your home folder can't be found. Set HOME, or set BLINK_API_KEY.")]
    NoHome,
    #[error("Could not use {}: {reason}", path.display())]
    File { path: PathBuf, reason: String },
    #[error("\"{0}\" can't be the name of a sign-in. Use letters, digits, - and _.")]
    ProfileName(String),
    #[error(
        "A key that only runs AI can't be the sign-in the blink CLI shares. Save it under another name, such as \"ai\"."
    )]
    NotForTheSharedProfile,
    #[error(transparent)]
    Network(#[from] NetError),
    /// A page came where the service should have answered.
    #[error(
        "{host} did not answer; a proxy, a firewall or this network's sign-in page did (status {status}). \
         Open a web page to check the network, then try again.{}", request(.request_id)
    )]
    NotTheService { host: String, status: u16, request_id: Option<String> },
    #[error("{0}")]
    Refused(Refusal),
    #[error("Nothing has changed yet. If you have finished in the browser, try again.")]
    StillWaiting,
}

impl AccountError {
    /// The exact thing to do, when there is one.
    pub fn next_step(&self, hosts: &Hosts, workspace_id: Option<&str>) -> Option<NextStep> {
        match self {
            Self::Refused(refusal) => refusal.next_step(hosts, workspace_id),
            Self::Network(error) => error.may_retry().then_some(NextStep::TryAgain),
            Self::NotTheService { .. } | Self::StillWaiting => Some(NextStep::TryAgain),
            _ => None,
        }
    }

    /// True when the same request may work a moment later.
    pub(crate) fn is_passing(&self) -> bool {
        match self {
            Self::Network(error) => error.may_retry(),
            Self::NotTheService { .. } => true,
            // A 401 without a known reason can come from anything on the way.
            Self::Refused(refusal) => {
                refusal.status >= 500 || (refusal.status == 401 && refusal.code.is_none())
            }
            _ => false,
        }
    }
}

fn request(id: &Option<String>) -> String {
    id.as_ref().map(|id| format!(" Request {id}.")).unwrap_or_default()
}

/// The service said no. The model clients can use it for their refusals too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    /// Such as `insufficient_quota`. Some answers have none.
    pub code: Option<String>,
    /// The service's own words, with any key taken out.
    pub message: String,
    pub request_id: Option<String>,
    pub retry_after: Option<Duration>,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.message, request(&self.request_id))
    }
}

impl Refusal {
    /// Reads any of the service's error forms. `None` when the body isn't one, such as a web page.
    pub fn read(status: u16, body: &[u8]) -> Option<Self> {
        let body: Value = serde_json::from_slice(body).ok()?;
        let error = body.get("error")?;
        let code = match error.get("code") {
            // Some routes repeat the status here, which says nothing new.
            Some(Value::String(code)) if code.parse::<u16>().is_err() => Some(code.clone()),
            _ => None,
        };
        let words =
            error.as_str().or_else(|| error.get("message")?.as_str()).unwrap_or("The service refused.");
        let words: String = words.chars().filter(|c| !c.is_control()).take(1_000).collect();
        let message = Masker::default().mask(&words).into_owned();
        Some(Self { status, code, message, request_id: None, retry_after: None })
    }

    /// What the person does now. Add money, choose a plan, ask the owner, or sign in again.
    pub fn next_step(&self, hosts: &Hosts, workspace_id: Option<&str>) -> Option<NextStep> {
        let ask_owner = || Some(NextStep::AskOwner { again_at: None });
        match (self.status, self.code.as_deref()) {
            (401, Some("credential_pending_approval")) => Some(NextStep::ApproveKey),
            (401, Some(_)) => Some(NextStep::SignIn),
            (401, None) => Some(NextStep::TryAgain),
            (402, Some("key_limit_reached" | "workspace_budget_reached")) => ask_owner(),
            (402, _) => Some(NextStep::AddMoney { page: hosts.add_money_page(workspace_id) }),
            (403, Some("free_tier_blocked")) => Some(NextStep::ChoosePlan { page: hosts.plans_page() }),
            (403, Some("model_tier_restricted")) => Some(NextStep::OtherModel { page: hosts.plans_page() }),
            (
                403,
                Some(
                    "key_paused"
                    | "key_model_not_allowed"
                    | "key_network_not_allowed"
                    | "KEY_CREATOR_NOT_PERMITTED",
                ),
            ) => ask_owner(),
            (429 | 500.., _) => Some(NextStep::TryAgain),
            _ => None,
        }
    }
}
