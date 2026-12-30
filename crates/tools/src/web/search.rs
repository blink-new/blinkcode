//! `WebSearch`: through whichever provider answers.

use std::{sync::Arc, time::Duration};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_net::Net;
use blinkcode_protocol::{Access, Secret, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    SearchHit, SearchProvider, SearchQuery,
    args::{parse, refusal},
    tool::{Shared, floor, from_spec, shown, spec},
};

const LONGEST: Duration = Duration::from_secs(30);
const SUMMARY: usize = 500;

pub struct WebSearch {
    spec: ToolSpec,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    query: String,
    #[serde(default)]
    allowed_domains: Vec<String>,
    #[serde(default)]
    blocked_domains: Vec<String>,
}

impl WebSearch {
    pub fn new(shared: Arc<Shared>) -> Self {
        let domains = json!({"type": "array", "items": {"type": "string"}});
        Self {
            spec: spec(
                "WebSearch",
                "Search the web for what is newer than you or that you don't know for sure. Gives titles, \
                 addresses and summaries; read a page with WebFetch. Name the pages you used in your answer.",
                json!({"query": {"type": "string"}, "allowed_domains": domains, "blocked_domains": domains}),
                &["query"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for WebSearch {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        let first = self.shared.options.search.first().map(|provider| provider.url().to_owned());
        Ok(Access::Network { url: first.unwrap_or_default() })
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "query")
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let wrong = |problem: &str| Err(refusal(&self.spec, &[problem.to_owned()]));
        if args.query.trim().is_empty() {
            return wrong("`query` is empty");
        }
        if !args.allowed_domains.is_empty() && !args.blocked_domains.is_empty() {
            return wrong("use `allowed_domains` or `blocked_domains`, not both");
        }
        let query = SearchQuery {
            text: args.query.trim().to_owned(),
            allowed_domains: args.allowed_domains.iter().map(|given| domain(given)).collect(),
            blocked_domains: args.blocked_domains.iter().map(|given| domain(given)).collect(),
        };
        tokio::select! {
            found = ask(&self.shared.options.search, &query) => found.map(|hits| list(&query, hits)),
            () = context.cancel.cancelled() => Err(ToolError::Interrupted("the search was stopped".into())),
        }
    }
}

/// One that is down or has no more searches left is passed over.
async fn ask(
    providers: &[Arc<dyn SearchProvider>],
    query: &SearchQuery,
) -> Result<Vec<SearchHit>, ToolError> {
    let mut problems = Vec::new();
    for provider in providers {
        match tokio::time::timeout(LONGEST, provider.search(query)).await {
            Ok(Ok(hits)) => return Ok(hits),
            Ok(Err(error)) => problems.push(format!("{}: {error}", provider.name())),
            Err(_) => problems.push(format!("{}: no answer within {} s", provider.name(), LONGEST.as_secs())),
        }
    }
    Err(ToolError::Failed(format!("The search did not work. {}", problems.join("; "))))
}

fn list(query: &SearchQuery, hits: Vec<SearchHit>) -> ToolOutput {
    let fits = |hit: &SearchHit| {
        let host = domain(&hit.url);
        let is_in = |domains: &[String]| {
            domains.iter().any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
        };
        (query.allowed_domains.is_empty() || is_in(&query.allowed_domains)) && !is_in(&query.blocked_domains)
    };
    let shown: Vec<String> = hits
        .iter()
        .filter(|hit| fits(hit))
        .enumerate()
        .map(|(index, hit)| {
            let date = hit.published.as_ref().map(|date| format!(" ({date})")).unwrap_or_default();
            let summary = hit.summary.split_whitespace().collect::<Vec<_>>().join(" ");
            let summary = &summary[..floor(&summary, SUMMARY)];
            format!("{}. {}{date}\n{}\n{summary}", index + 1, hit.title.trim(), hit.url)
        })
        .collect();
    if shown.is_empty() {
        return ToolOutput::text("Nothing was found. Try other words.");
    }
    ToolOutput::text(shown.join("\n\n"))
}

/// `https://www.example.com/x` and `example.com` name one domain.
fn domain(given: &str) -> String {
    let rest = given.trim().split("://").last().unwrap_or_default();
    let host = rest.split(['/', ':', '?', '#']).next().unwrap_or_default().to_lowercase();
    host.strip_prefix("www.").map_or(host.clone(), str::to_owned)
}

/// The search that comes with a Blink account. It is paid from the same credits.
pub struct BlinkSearch {
    net: Net,
    url: String,
    key: Arc<dyn Fn() -> Option<Secret> + Send + Sync>,
}

impl BlinkSearch {
    /// `origin` is `https://core.blink.new`. `key` is asked before every search, because the
    /// person may sign in or out in between.
    pub fn new(net: Net, origin: &str, key: impl Fn() -> Option<Secret> + Send + Sync + 'static) -> Self {
        Self { net, url: format!("{}/api/v1/search", origin.trim_end_matches('/')), key: Arc::new(key) }
    }
}

#[derive(Deserialize)]
struct BlinkAnswer {
    #[serde(default)]
    results: Vec<BlinkHit>,
}

#[derive(Deserialize)]
struct BlinkHit {
    #[serde(default)]
    title: String,
    url: String,
    #[serde(default)]
    description: String,
    published: Option<String>,
}

#[async_trait::async_trait]
impl SearchProvider for BlinkSearch {
    fn name(&self) -> &str {
        "Blink"
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ToolError> {
        let failed = |text: String| ToolError::Failed(text);
        let Some(key) = (self.key)() else {
            return Err(failed("not signed in. The person can do that with /login".into()));
        };
        let body = json!({"query": with_sites(query), "count": 10}).to_string();
        let client = self.net.client(&self.url).await.map_err(|error| failed(error.to_string()))?;
        let response = client
            .post(&self.url)
            .bearer_auth(key.expose())
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|error| failed(self.net.explain(&self.url, &error).to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| failed(self.net.explain(&self.url, &error).to_string()))?;
        if !status.is_success() {
            let said = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            let said =
                said["error"].as_str().or_else(|| said["error"]["message"].as_str()).unwrap_or_default();
            return Err(failed(match status.as_u16() {
                401 => "the sign-in is no longer valid. The person can renew it with /login".into(),
                402 => "the account has no credits left".into(),
                429 => "too many searches at once; wait a little".into(),
                _ => format!("{status} {}", &said[..floor(said, 200)]),
            }));
        }
        let answer: BlinkAnswer =
            serde_json::from_slice(&bytes).map_err(|_| failed("the answer can't be read".into()))?;
        Ok(answer
            .results
            .into_iter()
            .filter(|hit| !hit.url.is_empty())
            .map(|hit| SearchHit {
                title: hit.title,
                url: hit.url,
                summary: hit.description,
                published: hit.published.filter(|date| !date.is_empty()),
            })
            .collect())
    }
}

/// The search engine behind it understands `site:`.
fn with_sites(query: &SearchQuery) -> String {
    let mut text = query.text.clone();
    let allowed: Vec<String> = query.allowed_domains.iter().map(|domain| format!("site:{domain}")).collect();
    if !allowed.is_empty() {
        text.push_str(&format!(" ({})", allowed.join(" OR ")));
    }
    for domain in &query.blocked_domains {
        text.push_str(&format!(" -site:{domain}"));
    }
    text
}
