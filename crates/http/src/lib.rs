//! The one way Blink Code reaches the network.
//!
//! Model calls, sign-in, the model list, MCP servers, web pages and updates all build their client
//! here, so that a proxy or a company certificate works for all of them or for none. Start with
//! [`HttpOptions::from_environment`], build with [`client`] or [`client_builder`], and turn what
//! goes wrong into words with [`problem`].

mod problem;
mod settings;

use reqwest::{Client, ClientBuilder, Proxy};

pub use problem::{Problem, problem};
pub use settings::{HttpOptions, SetupError};

/// A client with the settings every request shares. Clone it; clones share their connections.
///
/// There is no limit on the whole call, because an answer may stream for an hour. Callers that
/// expect a short answer set their own.
pub fn client(options: &HttpOptions) -> Result<Client, SetupError> {
    client_builder(options)?.build().map_err(|error| SetupError::Build(problem::root_cause(&error)))
}

/// The same, for a caller that needs its own redirect rule or time limits.
pub fn client_builder(options: &HttpOptions) -> Result<ClientBuilder, SetupError> {
    let mut builder = Client::builder()
        .user_agent(options.user_agent.clone())
        .connect_timeout(options.connect_timeout)
        .tls_certs_merge(options.extra_certificates()?);
    if let Some(identity) = options.client_certificate()? {
        builder = builder.identity(identity);
    }
    for (scheme, proxy) in options.proxies()? {
        let proxy = match scheme {
            settings::Scheme::Http => Proxy::http(proxy),
            settings::Scheme::Https => Proxy::https(proxy),
        }
        .map_err(|error| SetupError::Build(problem::root_cause(&error)))?;
        builder = builder.proxy(proxy.no_proxy(options.direct_hosts()));
    }
    Ok(builder)
}
