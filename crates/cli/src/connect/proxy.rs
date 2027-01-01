//! A proxy for models that runs on this computer already, found without anybody writing its address.

use std::time::Duration;

use blinkcode_net::Net;
use url::Url;

/// Where it usually is, and what it says of itself to everybody. No key goes there to find that out.
const KNOWN: [(&str, u16, &str); 2] = [("CLIProxyAPI", 8317, "CLI Proxy API"), ("LiteLLM", 4000, "LiteLLM")];
/// A server on this computer answers at once, and a closed port does so, too.
const PATIENCE: Duration = Duration::from_millis(600);
/// What it says of itself stands at the beginning.
const ENOUGH: usize = 4 * 1024;
/// For tests: where it is in place of the usual ports, or `none`. They may not find one of whoever runs them.
const ELSEWHERE: &str = "BLINKCODE_TEST_PROXY";

#[derive(Debug, Clone, PartialEq)]
pub struct Proxy {
    pub title: String,
    pub address: String,
}

/// The first of those we know that answers and isn't among `connected`.
pub async fn running(net: &Net, connected: impl Fn(&Url) -> bool) -> Option<Proxy> {
    let elsewhere = std::env::var(ELSEWHERE).ok();
    let [first, second] = KNOWN.map(|(title, port, says)| {
        let address = elsewhere.clone().unwrap_or_else(|| format!("http://localhost:{port}"));
        async move { says_so(net, &address, says).await.then(|| Proxy { title: title.to_owned(), address }) }
    });
    let (first, second) = tokio::join!(first, second);
    let is_new = |proxy: &Proxy| proxy.address.parse().is_ok_and(|address| !connected(&address));
    first.into_iter().chain(second).find(is_new)
}

async fn says_so(net: &Net, address: &str, says: &str) -> bool {
    let ask = async {
        let address: Url = address.parse().ok()?;
        let mut answer = net.client(address.as_str()).await.ok()?.get(address).send().await.ok()?;
        let mut text = Vec::new();
        while text.len() < ENOUGH
            && let Some(piece) = answer.chunk().await.ok()?
        {
            text.extend_from_slice(&piece);
        }
        Some(String::from_utf8_lossy(&text).contains(says))
    };
    tokio::time::timeout(PATIENCE, ask).await.ok().flatten().unwrap_or(false)
}
