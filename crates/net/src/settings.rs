use std::{path::PathBuf, time::SystemTime};

/// How to reach the network. The default asks the operating system.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// Such as `http://user:password@proxy.example:3128` or `socks5h://127.0.0.1:1080`.
    /// Absent for both, the system's own proxy settings are used.
    pub https_proxy: Option<String>,
    pub http_proxy: Option<String>,
    /// Hosts to reach directly: `localhost,.corp.example,10.0.0.0/8`. This machine always is.
    pub no_proxy: Option<String>,
    /// PEM files with certificates to trust as well as the system's own.
    pub extra_certificates: Vec<PathBuf>,
    /// A PEM file with a certificate and its key, for servers that ask who is calling.
    pub client_certificate: Option<PathBuf>,
    pub user_agent: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            https_proxy: None,
            http_proxy: None,
            no_proxy: None,
            extra_certificates: Vec::new(),
            client_certificate: None,
            user_agent: concat!("blink-code/", env!("CARGO_PKG_VERSION")).to_owned(),
        }
    }
}

impl Settings {
    /// `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`, `NO_PROXY` (small letters win, as in curl),
    /// `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS`, `BLINKCODE_CA_CERTS`, `BLINKCODE_CLIENT_CERT`.
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Like [`Settings::from_env`], with the variables from somewhere else. An empty variable
    /// counts as not set.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let get = |name: &str| lookup(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let either = |name: &str| get(&name.to_lowercase()).or_else(|| get(name));
        let all = either("ALL_PROXY");
        // Web servers put a request header named `Proxy` into HTTP_PROXY, so there it can't be
        // believed.
        let in_web_server = get("REQUEST_METHOD").is_some();
        let http = if in_web_server { get("http_proxy") } else { either("HTTP_PROXY") };
        Self {
            https_proxy: either("HTTPS_PROXY").or_else(|| all.clone()),
            http_proxy: http.or(all),
            no_proxy: either("NO_PROXY"),
            extra_certificates: ["SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "BLINKCODE_CA_CERTS"]
                .into_iter()
                .filter_map(get)
                .map(PathBuf::from)
                .collect(),
            client_certificate: get("BLINKCODE_CLIENT_CERT").map(PathBuf::from),
            ..Self::default()
        }
    }

    /// When each file these settings name was last written.
    pub(crate) fn dates(&self) -> Vec<Option<SystemTime>> {
        let files = self.extra_certificates.iter().chain(&self.client_certificate);
        files.map(|file| file.metadata().and_then(|data| data.modified()).ok()).collect()
    }
}

/// Written by hand because a proxy address can hold a password.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = |address: &Option<String>| address.as_deref().map(crate::failure::shown);
        f.debug_struct("Settings")
            .field("https_proxy", &shown(&self.https_proxy))
            .field("http_proxy", &shown(&self.http_proxy))
            .field("no_proxy", &self.no_proxy)
            .field("extra_certificates", &self.extra_certificates)
            .field("client_certificate", &self.client_certificate)
            .field("user_agent", &self.user_agent)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(vars: &[(&str, &str)]) -> Settings {
        Settings::from_lookup(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
    }

    /// MODEL-068, MODEL-071
    #[test]
    fn each_proxy_variable_works_alone_and_empty_means_none() {
        for name in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
            assert_eq!(from(&[(name, "http://p:1")]).https_proxy.as_deref(), Some("http://p:1"), "{name}");
        }
        assert_eq!(from(&[("HTTPS_PROXY", ""), ("https_proxy", " ")]).https_proxy, None);
        assert_eq!(from(&[("HTTP_PROXY", "http://evil"), ("REQUEST_METHOD", "GET")]).http_proxy, None);
    }

    /// MODEL-070
    #[test]
    fn a_proxy_password_is_never_printed() {
        let printed = format!("{:?}", from(&[("ALL_PROXY", "http://me:hunter2@proxy:3128")]));
        assert!(printed.contains("proxy:3128") && !printed.contains("hunter2"), "{printed}");
    }
}
