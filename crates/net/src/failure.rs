use std::{error::Error, io, path::Path};

use reqwest::Url;

/// Why a request got no answer, sorted by what helps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Trying again can help: the network, the server, or something between.
    Network,
    /// Nobody answers at this address.
    Unreachable,
    /// The same at an address of this computer: the server there isn't running.
    NotRunning,
    /// There is no host of this name.
    UnknownName,
    /// This computer has no network at all right now.
    Offline,
    /// The certificate is not trusted. Trying again gives the same.
    Certificate,
    /// The proxy refused us, or can't be used.
    Proxy,
    /// The server wants to send us to another address.
    Redirect,
    /// Something in the settings is wrong. No request was sent.
    Settings,
}

/// `message` is written for a person and holds no key or password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct NetError {
    pub kind: FailureKind,
    pub message: String,
}

impl NetError {
    pub fn may_retry(&self) -> bool {
        matches!(
            self.kind,
            FailureKind::Network
                | FailureKind::Unreachable
                | FailureKind::NotRunning
                | FailureKind::UnknownName
                | FailureKind::Offline
        )
    }

    pub(crate) fn settings(message: impl Into<String>) -> Self {
        Self { kind: FailureKind::Settings, message: message.into() }
    }

    pub(crate) fn file(what: &str, path: &Path, error: &io::Error) -> Self {
        Self::settings(format!("The {what} {} can't be read: {error}", path.display()))
    }
}

/// An address without what may be secret in it: password, query and fragment.
pub(crate) fn shown(address: &str) -> String {
    let clean = address.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = clean.split_once("://").map_or(("", clean), |(scheme, rest)| (scheme, rest));
    let host_end = rest.find('/').unwrap_or(rest.len());
    let rest = rest[..host_end].rfind('@').map_or(rest, |at| &rest[at + 1..]);
    let kept: String = rest.chars().filter(|c| !c.is_control()).take(200).collect();
    if scheme.is_empty() { kept } else { format!("{scheme}://{kept}") }
}

/// The error with every cause under it. `io::Error` hides what it wraps from `source`.
fn causes(error: &reqwest::Error) -> Vec<&(dyn Error + 'static)> {
    let mut causes: Vec<&(dyn Error + 'static)> = Vec::new();
    let mut next: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(cause) = next {
        causes.push(cause);
        next = match cause.downcast_ref::<io::Error>().and_then(io::Error::get_ref) {
            Some(inner) => Some(inner),
            None => cause.source(),
        };
    }
    causes
}

/// The server says that it did nothing with this request: it was about to go away, or refused it unread.
pub(crate) fn was_never_looked_at(error: &reqwest::Error) -> bool {
    causes(error).iter().filter_map(|cause| cause.downcast_ref::<h2::Error>()).any(|error| {
        let (goodbye, refused) = (Some(h2::Reason::NO_ERROR), Some(h2::Reason::REFUSED_STREAM));
        error.is_remote()
            && ((error.is_go_away() && error.reason() == goodbye)
                || (error.is_reset() && error.reason() == refused))
    })
}

pub(crate) fn innermost(error: &reqwest::Error) -> String {
    causes(error).last().map(ToString::to_string).unwrap_or_default()
}

/// `has_route` is asked only when nobody could be reached.
pub(crate) fn explain(url: &str, error: &reqwest::Error, has_route: fn() -> bool) -> NetError {
    let parsed = Url::parse(url).ok();
    let host = parsed.as_ref().and_then(Url::host_str).unwrap_or("the server").to_owned();
    let place = shown(url);
    let causes = causes(error);
    let said = |needle: &str| causes.iter().any(|cause| cause.to_string().to_lowercase().contains(needle));
    let io_kind =
        causes.iter().rev().find_map(|cause| cause.downcast_ref::<io::Error>()).map(io::Error::kind);
    let tls = causes.iter().find_map(|cause| cause.downcast_ref::<rustls::Error>());

    let (kind, message) = if let Some(rustls::Error::InvalidCertificate(reason)) = tls {
        (FailureKind::Certificate, certificate(&host, reason))
    } else if said("proxy auth") {
        let text = "The proxy requires a username and password. Use http://name:password@host:port for Basic authentication, the only method supported.";
        (FailureKind::Proxy, text.to_owned())
    } else if said("tunnel error") || said("socks") {
        (FailureKind::Proxy, format!("The proxy couldn't connect to {host}: {}", innermost(error)))
    } else if error.is_timeout() {
        (FailureKind::Network, format!("{host} didn't respond in time"))
    } else if (said("dns error") || error.is_connect())
        && io_kind != Some(io::ErrorKind::ConnectionRefused)
        && !has_route()
    {
        (FailureKind::Offline, format!("This computer is offline, so it can't reach {host}"))
    } else if said("dns error") {
        let text = format!("Couldn't find {host}. Check your connection or verify {place}.");
        (FailureKind::UnknownName, text)
    } else if io_kind == Some(io::ErrorKind::ConnectionRefused) {
        let is_here = parsed.as_ref().is_some_and(crate::is_this_machine);
        let kind = if is_here { FailureKind::NotRunning } else { FailureKind::Unreachable };
        (kind, format!("Nothing is responding at {place}. Is the server running?"))
    } else if error.is_connect() {
        (FailureKind::Unreachable, format!("Couldn't connect to {host}: {}", innermost(error)))
    } else {
        (FailureKind::Network, format!("Lost the connection to {host}: {}", innermost(error)))
    };
    NetError { kind, message }
}

/// macOS tells about these two only as text that ends in its own number for them.
fn known(reason: &rustls::CertificateError) -> &rustls::CertificateError {
    use rustls::CertificateError as C;
    let text = if matches!(reason, C::Other(_)) { reason.to_string() } else { String::new() };
    if text.contains("-67818") {
        &C::Expired
    } else if text.contains("-67819") {
        &C::NotValidYet
    } else {
        reason
    }
}

fn certificate(host: &str, reason: &rustls::CertificateError) -> String {
    use rustls::CertificateError as C;
    match known(reason) {
        C::Expired | C::ExpiredContext { .. } => {
            format!(
                "The certificate for {host} has expired. Check your computer's clock if the date looks wrong."
            )
        }
        C::NotValidYet | C::NotValidYetContext { .. } => {
            format!("The certificate for {host} isn't valid yet. Check your computer's clock.")
        }
        C::NotValidForName | C::NotValidForNameContext { .. } => format!(
            "The certificate doesn't match {host}. Check whether your network requires you to sign in."
        ),
        C::UnknownIssuer => format!(
            "This computer doesn't trust the issuer of the certificate for {host}. If your company \
             inspects traffic, set BLINKCODE_CA_CERTS to the path of its root certificate file."
        ),
        C::Other(other) => format!("The certificate for {host} was rejected: {}", other.0),
        other => format!("The certificate for {host} was rejected: {other}"),
    }
}

pub(crate) fn redirected(response: &reqwest::Response) -> Option<NetError> {
    if !response.status().is_redirection() {
        return None;
    }
    let from = response.url();
    let to = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| from.join(value).ok())
        .map_or_else(|| "an unspecified address".to_owned(), |to| shown(to.as_str()));
    Some(NetError {
        kind: FailureKind::Redirect,
        message: format!(
            "{} requested a redirect to {to}, but nothing was sent there. Use that address if you expected it, or check whether your network requires sign-in.",
            shown(from.as_str())
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-074
    #[test]
    fn the_numbers_of_macos_get_their_words() {
        let words = |text: &str| {
            let error = rustls::OtherError(std::sync::Arc::new(io::Error::other(text.to_owned())));
            certificate("host.example", &rustls::CertificateError::Other(error))
        };
        assert!(
            words("“x” certificate is expired: -67818").contains("has expired. Check your computer's clock")
        );
        assert!(
            words("“x” certificate is not valid yet: -67819")
                .contains("isn't valid yet. Check your computer's clock")
        );
        assert!(words("something else: -1").contains("was rejected"));
    }

    #[test]
    fn a_shown_address_has_no_password_and_no_query() {
        assert_eq!(shown("https://me:pa@ss@host:1/a?key=1#x"), "https://host:1/a");
        assert_eq!(shown("me:pass@proxy:3128"), "proxy:3128");
        assert_eq!(shown("http://host/a@b"), "http://host/a@b");
        assert_eq!(shown("bad\u{1b}[2J"), "bad[2J");
    }
}
