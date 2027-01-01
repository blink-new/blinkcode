use std::time::Duration;

use blinkcode_net::{Net, reqwest::RequestBuilder};
use blinkcode_protocol::Secret;
use serde_json::Value;
use tokio::time::{Instant, sleep};
use url::Url;

use crate::{AccountError, Credits, Hosts, KeyInfo, KeyKind, Plan, Refusal, Standing, WaitFor, Workspace};

const ANSWER_TIME: Duration = Duration::from_secs(20);
/// Somebody looks at an empty page meanwhile.
const REACH_TIME: Duration = Duration::from_secs(6);
/// The longest pause between two looks at the balance.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
const LARGEST_ANSWER: usize = 1024 * 1024;

fn longer(pause: Duration) -> Duration {
    (pause * 5 / 4).min(LONGEST_PAUSE.max(pause))
}

/// The account service. Clone it freely; clones share their connections.
#[derive(Clone)]
pub struct Account {
    net: Net,
    hosts: Hosts,
}

impl Account {
    /// Does no work yet. Pass the [`Net`] the whole program shares.
    pub fn new(net: Net, hosts: Hosts) -> Self {
        Self { net, hosts }
    }

    pub fn hosts(&self) -> &Hosts {
        &self.hosts
    }

    /// Is the key good, which plan has it, and what is its limit? Works on the Free plan too.
    pub async fn key_info(&self, key: &Secret) -> Result<KeyInfo, AccountError> {
        self.read(self.hosts.ai("/key"), key, KeyInfo::read).await
    }

    /// The AI balance and the plan credits. Only a workspace key can ask.
    pub async fn credits(&self, key: &Secret) -> Result<Credits, AccountError> {
        self.read(self.hosts.ai("/credits"), key, Credits::read).await
    }

    /// The workspace a key pays from, by name. Only a workspace key can ask.
    pub async fn workspace(&self, key: &Secret) -> Result<Workspace, AccountError> {
        let mut address = self.hosts.app("/api/usage/summary");
        address.set_query(Some("period=month&include=balance"));
        self.read(address, key, Workspace::read).await
    }

    /// The credits that come with the plan. `None` on the Free plan, for a key that only runs AI, which
    /// may not ask and doesn't, and from a service that doesn't know the question.
    pub async fn plan(&self, key: &Secret) -> Result<Option<Plan>, AccountError> {
        if !KeyKind::of(key).is_some_and(KeyKind::is_workspace) {
            return Ok(None);
        }
        match self.read(self.hosts.app("/api/v1/plan"), key, Plan::read).await {
            Err(AccountError::Refused(refusal)) if refusal.status == 404 => Ok(None),
            answer => answer,
        }
    }

    /// What the key is good for and what is left, asked at once. The name of the workspace takes the service several
    /// times as long as all the rest, so it is asked for only where a page to add money has to open for the right one.
    /// `workspace_id` is what the sign-in says about it.
    pub async fn standing(&self, key: &Secret, workspace_id: Option<&str>) -> Result<Standing, AccountError> {
        let standing =
            Standing { workspace_id: workspace_id.map(str::to_owned), ..self.what_is_left(key).await? };
        if standing.workspace_id.is_some() || !standing.names_the_page() {
            return Ok(standing);
        }
        Ok(standing.of(self.workspace(key).await.ok()))
    }

    /// The same with the name, for a sign-in, which has to say whose it is.
    pub async fn named_standing(&self, key: &Secret) -> Result<Standing, AccountError> {
        if !KeyKind::of(key).is_some_and(KeyKind::is_workspace) {
            return self.what_is_left(key).await;
        }
        let (standing, workspace) = tokio::join!(self.what_is_left(key), self.workspace(key));
        // The name is a nicety; a sign-in must not fail for it.
        Ok(standing?.of(workspace.ok()))
    }

    async fn what_is_left(&self, key: &Secret) -> Result<Standing, AccountError> {
        let credits = async {
            let may_ask = KeyKind::of(key).is_some_and(KeyKind::is_workspace);
            if may_ask { self.credits(key).await.map(Some) } else { Ok(None) }
        };
        let (info, credits) = tokio::join!(self.key_info(key), credits);
        Ok(Standing { key: info?, credits: credits?, workspace: None, workspace_id: None })
    }

    /// Asks again and again until the person has paid or chosen a plan in the browser. Drop the
    /// future to stop. A failed question is asked again; a refused key ends the wait.
    ///
    /// `every` is the first pause. They grow, because who hasn't paid after a minute may take ten.
    pub async fn wait_for(
        &self,
        key: &Secret,
        what: WaitFor,
        mut every: Duration,
        at_most: Duration,
    ) -> Result<Standing, AccountError> {
        let end = Instant::now() + at_most;
        loop {
            match self.what_is_left(key).await {
                Ok(now) if what.is_over(&now) => return Ok(now),
                Err(error) if !error.is_passing() => return Err(error),
                _ if Instant::now() + every > end => return Err(AccountError::StillWaiting),
                _ => sleep(every).await,
            }
            every = longer(every);
        }
    }

    /// Whether the site can be reached, before somebody is sent there. Any answer will do.
    pub async fn reach(&self) -> Result<(), AccountError> {
        let address = self.hosts.app("/");
        let request = self.net.client(address.as_str()).await?.head(address.clone()).timeout(REACH_TIME);
        let answer = request.send().await;
        answer.map(drop).map_err(|error| AccountError::Network(self.net.explain(address.as_str(), &error)))
    }

    async fn read<T>(
        &self,
        address: Url,
        key: &Secret,
        read: impl Fn(&Value) -> Option<T>,
    ) -> Result<T, AccountError> {
        let ask = || async {
            let request =
                self.net.client(address.as_str()).await?.get(address.clone()).bearer_auth(key.expose());
            let (status, answer) = self.send(&address, request).await?;
            read(&answer).ok_or_else(|| not_the_service(&address, status, None))
        };
        match ask().await {
            Err(error) if error.is_passing() => ask().await,
            settled => settled,
        }
    }

    /// Sends something that must not be sent twice, such as a code that works once.
    pub(crate) async fn post(&self, address: &Url, body: &Value) -> Result<Value, AccountError> {
        let request = self.net.client(address.as_str()).await?.post(address.clone());
        let request = request.header("content-type", "application/json").body(body.to_string());
        Ok(self.send(address, request).await?.1)
    }

    /// One request, one JSON answer. It never repeats by itself.
    async fn send(&self, address: &Url, request: RequestBuilder) -> Result<(u16, Value), AccountError> {
        let network = |error| AccountError::Network(self.net.explain(address.as_str(), &error));
        let client = concat!("blink-code/", env!("CARGO_PKG_VERSION"));
        let request = request.header("x-blink-client", client).timeout(ANSWER_TIME);
        let mut answer = request.send().await.map_err(network)?;
        let status = answer.status().as_u16();
        let header = |name: &str| {
            Some(answer.headers().get(name)?.to_str().ok()?.chars().take(100).collect::<String>())
        };
        let request_id = header("x-request-id");
        let retry_after =
            header("retry-after").and_then(|text| text.trim().parse().ok()).map(Duration::from_secs);

        let mut body = Vec::new();
        while let Some(piece) = answer.chunk().await.map_err(network)? {
            body.extend_from_slice(&piece);
            if body.len() > LARGEST_ANSWER {
                return Err(not_the_service(address, status, request_id));
            }
        }
        if (200..300).contains(&status)
            && let Ok(value) = serde_json::from_slice(&body)
        {
            return Ok((status, value));
        }
        match Refusal::read(status, &body) {
            Some(refusal) if status >= 400 => {
                Err(AccountError::Refused(Refusal { request_id, retry_after, ..refusal }))
            }
            _ => Err(not_the_service(address, status, request_id)),
        }
    }
}

fn host(address: &Url) -> String {
    address.host_str().unwrap_or_default().to_owned()
}

fn not_the_service(address: &Url, status: u16, request_id: Option<String>) -> AccountError {
    AccountError::NotTheService { host: host(address), status, request_id }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_minutes_of_waiting_ask_seldom_and_the_first_minute_often() {
        let (mut pause, mut passed, mut early, mut all) = (Duration::from_secs(3), Duration::ZERO, 0, 0);
        while passed < Duration::from_secs(600) {
            all += 1;
            early += usize::from(passed < Duration::from_secs(60));
            passed += pause;
            pause = longer(pause);
        }
        assert!(early >= 7 && all <= 30, "{early} in the first minute, {all} in all");
    }
}
