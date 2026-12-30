use std::error::Error;

/// Why a request got no answer, in words that help the person who reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The other side could not prove who it is. Trying again doesn't help.
    Certificate(String),
    /// The proxy refused, or could not be reached.
    Proxy(String),
    NotFound,
    TimedOut,
    Unreachable(String),
}

impl Problem {
    /// False when the same request would fail in the same way.
    pub fn is_worth_a_retry(&self) -> bool {
        !matches!(self, Self::Certificate(_) | Self::Proxy(_))
    }

    /// One sentence about what happened, and one about what to do.
    pub fn message(&self, host: &str) -> String {
        match self {
            Self::Certificate(reason) => format!(
                "The certificate of {host} was refused: {reason}. If your company checks network traffic, \
                 point NODE_EXTRA_CA_CERTS at its certificate file."
            ),
            Self::Proxy(reason) => {
                format!("The proxy would not connect to {host}: {reason}. Check HTTPS_PROXY.")
            }
            Self::NotFound => format!("{host} could not be found. Check the network connection."),
            Self::TimedOut => format!("{host} did not answer in time. Check the network and try again."),
            Self::Unreachable(reason) => {
                format!("Could not reach {host}: {reason}. Check the network and try again.")
            }
        }
    }
}

/// What went wrong with a request that has no HTTP answer.
pub fn problem(error: &reqwest::Error) -> Problem {
    if let Some(reason) = certificate_reason(error) {
        return Problem::Certificate(reason);
    }
    let cause = root_cause(error);
    let lower = chain(error).map(|e| e.to_string().to_lowercase()).collect::<Vec<_>>().join(": ");
    if ["proxy", "tunnel", "socks"].iter().any(|word| lower.contains(word)) {
        return Problem::Proxy(cause);
    }
    if error.is_timeout() {
        return Problem::TimedOut;
    }
    if error.is_dns() {
        return Problem::NotFound;
    }
    Problem::Unreachable(cause)
}

fn certificate_reason(error: &reqwest::Error) -> Option<String> {
    chain(error).find_map(|cause| {
        let tls = inside_io(cause).downcast_ref::<rustls::Error>()?;
        use rustls::CertificateError as Bad;
        match tls {
            rustls::Error::InvalidCertificate(bad) => Some(match bad {
                Bad::Expired | Bad::ExpiredContext { .. } => {
                    "it has expired, or this computer's clock is wrong".into()
                }
                Bad::NotValidYet | Bad::NotValidYetContext { .. } => {
                    "it is not valid yet, or this computer's clock is wrong".into()
                }
                Bad::NotValidForName | Bad::NotValidForNameContext { .. } => {
                    "it belongs to another host".into()
                }
                Bad::UnknownIssuer => "this computer does not know who issued it".into(),
                other => other.to_string(),
            }),
            rustls::Error::NoCertificatesPresented => Some("it did not send one".into()),
            _ => None,
        }
    })
}

/// An `io::Error` skips the error it wraps when asked for its source, so look inside.
fn inside_io<'a>(mut error: &'a (dyn Error + 'static)) -> &'a (dyn Error + 'static) {
    while let Some(inner) = error.downcast_ref::<std::io::Error>().and_then(std::io::Error::get_ref) {
        error = inner;
    }
    error
}

fn chain(error: &reqwest::Error) -> impl Iterator<Item = &(dyn Error + 'static)> {
    let first: &(dyn Error + 'static) = error;
    std::iter::successors(Some(first), |cause| (*cause).source())
}

/// The innermost message. The outer ones repeat the address, which can hold a password.
pub(crate) fn root_cause(error: &reqwest::Error) -> String {
    chain(error).last().map(ToString::to_string).unwrap_or_default()
}
