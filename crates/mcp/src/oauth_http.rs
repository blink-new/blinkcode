//! The requests of a sign-in. Which addresses to ask comes from a server nobody has vetted, so
//! each one is checked: `https`, no address inside this network, and no jump to another host.

use std::time::Duration;

use blinkcode_net::Net;
use rmcp::transport::auth::{
    OAuthAddressPolicy, OAuthHttpClient, OAuthHttpClientError, OAuthHttpClientFuture,
    OAuthHttpRedirectPolicy, OAuthHttpRequest,
};
use url::{Host, Url};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 1024 * 1024;
const MAX_JUMPS: usize = 5;

pub(crate) struct OAuthHttp {
    pub(crate) net: Net,
    pub(crate) policy: OAuthAddressPolicy,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Refused {
    #[error("{0} is not https")]
    NotHttps(String),
    #[error(
        "{0} is an address inside a private network. If your company's sign-in is there, set \
         `oauth.allowPrivateAddresses` for this server"
    )]
    Private(String),
    #[error("it wants to send us on to {0}, which is another server")]
    OtherHost(String),
    #[error("it sends us in circles")]
    Circles,
    #[error("its answer is too large")]
    TooLarge,
    #[error("it did not answer within {} s", TIMEOUT.as_secs())]
    Late,
    #[error("{0}")]
    Net(String),
}

fn host(url: &Url) -> String {
    url.host_str().unwrap_or("an address without a host").to_owned()
}

pub(crate) fn is_safe(url: &Url) -> bool {
    let local = match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    url.scheme() == "https" || url.scheme() == "http" && local
}

impl OAuthHttp {
    /// For what the SDK doesn't do.
    pub(crate) async fn post_form(&self, url: &Url, body: String) -> Result<(), String> {
        self.check(url).await.map_err(|refused| refused.to_string())?;
        let client = self.net.client(url.as_str()).await.map_err(|error| error.message)?;
        let request = client.post(url.clone()).header("content-type", "application/x-www-form-urlencoded");
        request
            .body(body)
            .send()
            .await
            .map(drop)
            .map_err(|error| self.net.explain(url.as_str(), &error).message)
    }

    pub(crate) async fn check(&self, url: &Url) -> Result<(), Refused> {
        if !is_safe(url) {
            return Err(Refused::NotHttps(host(url)));
        }
        if !self.policy.allows_url(url) {
            return Err(Refused::Private(host(url)));
        }
        if let Some(Host::Domain(name)) = url.host() {
            // Asked each time: a name can lead to another place than a moment ago. One we can't
            // look up is the proxy's to find, or fails by itself.
            let found = tokio::net::lookup_host((name, url.port_or_known_default().unwrap_or(443))).await;
            if found.is_ok_and(|mut found| found.any(|address| !self.policy.allows_resolved_ip(address.ip())))
            {
                return Err(Refused::Private(host(url)));
            }
        }
        Ok(())
    }

    async fn send(&self, request: OAuthHttpRequest) -> Result<http::Response<Vec<u8>>, Refused> {
        let follow = matches!(request.redirect_policy, OAuthHttpRedirectPolicy::Follow);
        let (parts, body) = request.request.into_parts();
        let mut url = Url::parse(&parts.uri.to_string()).map_err(|error| Refused::Net(error.to_string()))?;
        for _ in 0..MAX_JUMPS {
            self.check(&url).await?;
            let client = self.net.client(url.as_str()).await.map_err(|error| Refused::Net(error.message))?;
            let request = client.request(parts.method.clone(), url.clone()).headers(parts.headers.clone());
            let response = request.body(body.clone()).send().await;
            let mut response =
                response.map_err(|error| Refused::Net(self.net.explain(url.as_str(), &error).message))?;
            if follow && response.status().is_redirection() {
                let target = response.headers().get("location").and_then(|to| to.to_str().ok());
                let target = target.and_then(|to| url.join(to).ok()).ok_or(Refused::Circles)?;
                // A registration or a code is sent to nobody but the one it was meant for.
                if target.origin() != url.origin() {
                    return Err(Refused::OtherHost(host(&target)));
                }
                url = target;
                continue;
            }
            let mut answer = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| Refused::Net(self.net.explain(url.as_str(), &error).message))?
            {
                if answer.len() + chunk.len() > MAX_ANSWER {
                    return Err(Refused::TooLarge);
                }
                answer.extend_from_slice(&chunk);
            }
            let mut result = http::Response::new(answer);
            *result.status_mut() = response.status();
            *result.headers_mut() = response.headers().clone();
            return Ok(result);
        }
        Err(Refused::Circles)
    }
}

impl OAuthHttpClient for OAuthHttp {
    fn execute(&self, request: OAuthHttpRequest) -> OAuthHttpClientFuture<'_> {
        Box::pin(async move {
            let answer =
                tokio::time::timeout(TIMEOUT, self.send(request)).await.unwrap_or(Err(Refused::Late));
            answer.map_err(|refused| Box::new(refused) as OAuthHttpClientError)
        })
    }
}
