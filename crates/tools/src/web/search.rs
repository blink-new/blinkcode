//! `WebSearch`: through whichever provider answers.

use std::{pin::Pin, sync::Arc, time::Duration};

use blinkcode_api::{Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_net::{
    Net,
    reqwest::{self, Client, RequestBuilder},
};
use blinkcode_protocol::{Access, Secret};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    SearchHit, SearchProvider, SearchQuery,
    args::{parse, refusal},
    tool::{Form, Shared, floor, from_spec, shown, spec},
};

const LONGEST: Duration = Duration::from_secs(30);
const SUMMARY: usize = 500;

pub struct WebSearch {
    spec: Form,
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

/// The key for a search, or why there is none. With `true` the last one was refused.
type AskKey = Arc<dyn Fn(bool) -> Pin<Box<dyn Future<Output = Result<Secret, String>> + Send>> + Send + Sync>;

/// The search that comes with a Blink account. It is paid from the same credits.
pub struct BlinkSearch {
    net: Net,
    url: String,
    key: AskKey,
}

impl BlinkSearch {
    /// `origin` is `https://core.blink.new`. `key` is asked before every search, because the
    /// person may sign in or out in between, and with `true` after one that was refused: some keys last only
    /// for minutes.
    pub fn new<F>(net: Net, origin: &str, key: impl Fn(bool) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Result<Secret, String>> + Send + 'static,
    {
        let url = format!("{}/api/v1/search", origin.trim_end_matches('/'));
        Self { net, url, key: Arc::new(move |was_refused| Box::pin(key(was_refused))) }
    }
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
        let key = (self.key)(false).await.map_err(ToolError::Failed)?;
        let body = json!({"query": with_sites(query), "count": 10}).to_string();
        let ask = async |key: &Secret| {
            let request = |client: &Client| {
                client
                    .post(&self.url)
                    .bearer_auth(key.expose())
                    .header("content-type", "application/json")
                    .body(body.clone())
            };
            ask_service(&self.net, &self.url, request).await
        };
        let answer = match ask(&key).await {
            Err(refused) if refused.status == Some(401) => {
                let new = (self.key)(true).await.map_err(ToolError::Failed)?;
                if new == key {
                    return Err(refused.into());
                }
                ask(&new).await?
            }
            answer => answer?,
        };
        Ok(hits(&answer["results"], "description", "published"))
    }
}

/// Why a service gave nothing. Without a status there was no answer.
struct Refused {
    status: Option<u16>,
    why: String,
}

impl From<Refused> for ToolError {
    fn from(refused: Refused) -> Self {
        Self::Failed(refused.why)
    }
}

/// Send one search and read its answer, or say what is wrong in a way that fits every service.
async fn ask_service(
    net: &Net,
    url: &str,
    request: impl Fn(&Client) -> RequestBuilder,
) -> Result<Value, Refused> {
    let failed = |why: String| Refused { status: None, why };
    let broken = |error: &reqwest::Error| failed(net.explain(url, error).to_string());
    let client = net.client(url).await.map_err(|error| failed(error.to_string()))?;
    let response = request(&client).send().await.map_err(|error| broken(&error))?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(|error| broken(&error))?;
    let answer = serde_json::from_slice::<Value>(&bytes);
    if status.is_success() {
        return answer.map_err(|_| failed("the answer can't be read".into()));
    }
    let answer = answer.unwrap_or_default();
    let said = ["/error", "/error/message", "/error/detail", "/detail/error"];
    let said = said.iter().find_map(|place| answer.pointer(place)?.as_str()).unwrap_or_default();
    let why = match status.as_u16() {
        401 | 403 => "the key is not accepted".into(),
        // 432 and 433 are what Tavily says when a plan or a budget is used up.
        402 | 432 | 433 => "there is no credit left".into(),
        429 => "it is at its limit".into(),
        _ => format!("{status} {}", &said[..floor(said, 200)]),
    };
    Err(Refused { status: Some(status.as_u16()), why })
}

/// Search services the person has a key for, in their usual variables. A second one answers
/// when the first is at its limit. `BLINKCODE_TAVILY_URL` and `BLINKCODE_BRAVE_URL` move them.
pub fn searches_of_this_person(
    net: &Net,
    variable: impl Fn(&str) -> Option<String>,
) -> Vec<Arc<dyn SearchProvider>> {
    let given =
        |name: &str| variable(name).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
    let mut found: Vec<Arc<dyn SearchProvider>> = Vec::new();
    if let Some(key) = given("TAVILY_API_KEY") {
        let url = given("BLINKCODE_TAVILY_URL").unwrap_or_else(|| "https://api.tavily.com/search".into());
        found.push(Arc::new(TavilySearch { net: net.clone(), url, key: Secret::new(key) }));
    }
    if let Some(key) = given("BRAVE_API_KEY") {
        let url = given("BLINKCODE_BRAVE_URL")
            .unwrap_or_else(|| "https://api.search.brave.com/res/v1/web/search".into());
        found.push(Arc::new(BraveSearch { net: net.clone(), url, key: Secret::new(key) }));
    }
    found
}

/// https://docs.tavily.com/api-reference/endpoint/search
struct TavilySearch {
    net: Net,
    url: String,
    key: Secret,
}

#[async_trait::async_trait]
impl SearchProvider for TavilySearch {
    fn name(&self) -> &str {
        "Tavily"
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ToolError> {
        let body = json!({
            "query": query.text,
            "max_results": 10,
            "include_domains": query.allowed_domains,
            "exclude_domains": query.blocked_domains,
        })
        .to_string();
        let request = |client: &Client| {
            client
                .post(&self.url)
                .bearer_auth(self.key.expose())
                .header("content-type", "application/json")
                .body(body.clone())
        };
        let answer = ask_service(&self.net, &self.url, request).await?;
        Ok(hits(&answer["results"], "content", "published_date"))
    }
}

/// https://api-dashboard.search.brave.com/documentation/services/web-search
struct BraveSearch {
    net: Net,
    url: String,
    key: Secret,
}

#[async_trait::async_trait]
impl SearchProvider for BraveSearch {
    fn name(&self) -> &str {
        "Brave"
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ToolError> {
        let mut address = reqwest::Url::parse(&self.url)
            .map_err(|_| ToolError::Failed(format!("`{}` is not a web address", self.url)))?;
        address
            .query_pairs_mut()
            .append_pair("q", &with_sites(query))
            .append_pair("count", "10")
            .append_pair("text_decorations", "false");
        let request = |client: &Client| {
            client
                .get(address.clone())
                .header("accept", "application/json")
                .header("x-subscription-token", self.key.expose())
        };
        let answer = ask_service(&self.net, &self.url, request).await?;
        Ok(hits(&answer["web"]["results"], "description", "age"))
    }
}

fn hits(results: &Value, summary: &str, published: &str) -> Vec<SearchHit> {
    let text = |hit: &Value, name: &str| hit[name].as_str().unwrap_or_default().to_owned();
    results
        .as_array()
        .into_iter()
        .flatten()
        .filter(|hit| hit["url"].is_string())
        .map(|hit| SearchHit {
            title: text(hit, "title"),
            url: text(hit, "url"),
            summary: text(hit, summary),
            published: hit[published].as_str().filter(|date| !date.is_empty()).map(str::to_owned),
        })
        .collect()
}

/// For search engines that understand `site:`.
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
