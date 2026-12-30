use std::{path::PathBuf, time::Duration};

use reqwest::{Certificate, Identity, NoProxy};
use url::Url;

/// Where the way to the network can be set up wrongly, by name, without any password.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("{variable} is not a proxy address: {value}. Write it like http://proxy.example:3128")]
    Proxy { variable: String, value: String },
    #[error("{variable} names {}, which can't be used as a certificate file: {reason}", path.display())]
    Certificate { variable: String, path: PathBuf, reason: String },
    #[error("could not set up the network client: {0}")]
    Build(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scheme {
    Http,
    Https,
}

/// A value and the variable it came from, so that a message can name it.
#[derive(Clone, PartialEq, Eq)]
struct Named {
    variable: String,
    value: String,
}

/// How to reach the network. Every field comes from the person's environment, never from a project.
#[derive(Clone)]
pub struct HttpOptions {
    pub user_agent: String,
    pub connect_timeout: Duration,
    http_proxy: Option<Named>,
    https_proxy: Option<Named>,
    no_proxy: String,
    certificates: Vec<Named>,
    client_certificate: Option<Named>,
    client_key: Option<Named>,
}

/// Programs on this computer are never behind the proxy.
const ALWAYS_DIRECT: &str = "localhost,127.0.0.0/8,::1";

impl HttpOptions {
    pub fn from_environment() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` (either case),
    /// `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS` and `BLINKCODE_EXTRA_CA_CERTS` for more certificates
    /// to trust, and `BLINKCODE_CLIENT_CERT` with `BLINKCODE_CLIENT_KEY` to identify this computer.
    /// An empty value counts as not set.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let get = |variable: &str| {
            let value = lookup(variable)?.trim().to_owned();
            (!value.is_empty()).then(|| Named { variable: variable.into(), value })
        };
        let either = |lower: &str| get(lower).or_else(|| get(&lower.to_uppercase()));
        let all = either("all_proxy");
        Self {
            user_agent: concat!("blink-code/", env!("CARGO_PKG_VERSION")).into(),
            connect_timeout: Duration::from_secs(20),
            http_proxy: either("http_proxy").or_else(|| all.clone()),
            https_proxy: either("https_proxy").or(all),
            no_proxy: either("no_proxy").map(|named| named.value).unwrap_or_default(),
            certificates: ["SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "BLINKCODE_EXTRA_CA_CERTS"]
                .into_iter()
                .filter_map(get)
                .collect(),
            client_certificate: get("BLINKCODE_CLIENT_CERT"),
            client_key: get("BLINKCODE_CLIENT_KEY"),
        }
    }

    /// What a status screen shows: each setting in use, by name, without any password.
    pub fn describe(&self) -> Vec<(String, String)> {
        let mut proxies: Vec<&Named> = self.https_proxy.iter().chain(&self.http_proxy).collect();
        proxies.dedup();
        let mut rows: Vec<(String, String)> =
            proxies.iter().map(|named| (named.variable.clone(), without_password(&named.value))).collect();
        if !self.no_proxy.is_empty() {
            rows.push(("NO_PROXY".into(), self.no_proxy.clone()));
        }
        let files = self.certificates.iter().chain(&self.client_certificate).chain(&self.client_key);
        rows.extend(files.map(|named| (named.variable.clone(), named.value.clone())));
        rows
    }

    pub(crate) fn proxies(&self) -> Result<Vec<(Scheme, Url)>, SetupError> {
        [(Scheme::Http, &self.http_proxy), (Scheme::Https, &self.https_proxy)]
            .into_iter()
            .filter_map(|(scheme, named)| Some((scheme, named.as_ref()?)))
            .map(|(scheme, named)| Ok((scheme, proxy_address(named)?)))
            .collect()
    }

    pub(crate) fn direct_hosts(&self) -> Option<NoProxy> {
        NoProxy::from_string(&format!("{ALWAYS_DIRECT},{}", self.no_proxy))
    }

    pub(crate) fn extra_certificates(&self) -> Result<Vec<Certificate>, SetupError> {
        let mut found = Vec::new();
        for named in &self.certificates {
            let bundle = Certificate::from_pem_bundle(&read(named)?).map_err(|error| wrong(named, &error))?;
            if bundle.is_empty() {
                return Err(wrong(named, &"there is no certificate in it"));
            }
            found.extend(bundle);
        }
        #[cfg(target_os = "linux")]
        if found.is_empty() && no_system_certificates() {
            found.extend(
                webpki_root_certs::TLS_SERVER_ROOT_CERTS
                    .iter()
                    .filter_map(|der| Certificate::from_der(der).ok()),
            );
        }
        Ok(found)
    }

    pub(crate) fn client_certificate(&self) -> Result<Option<Identity>, SetupError> {
        let Some(certificate) = &self.client_certificate else { return Ok(None) };
        let mut pem = read(certificate)?;
        if let Some(key) = &self.client_key {
            pem.push(b'\n');
            pem.extend(read(key)?);
        }
        Identity::from_pem(&pem).map(Some).map_err(|error| wrong(certificate, &error))
    }
}

fn read(named: &Named) -> Result<Vec<u8>, SetupError> {
    std::fs::read(&named.value).map_err(|error| wrong(named, &error))
}

fn wrong(named: &Named, reason: &dyn std::fmt::Display) -> SetupError {
    SetupError::Certificate {
        variable: named.variable.clone(),
        path: PathBuf::from(&named.value),
        reason: reason.to_string(),
    }
}

/// A slim container often has none at all, and then nothing could be reached.
#[cfg(target_os = "linux")]
fn no_system_certificates() -> bool {
    let found = openssl_probe::probe();
    found.cert_file.is_none() && found.cert_dir.is_empty()
}

fn proxy_address(named: &Named) -> Result<Url, SetupError> {
    let bad =
        || SetupError::Proxy { variable: named.variable.clone(), value: without_password(&named.value) };
    let text =
        if named.value.contains("://") { named.value.clone() } else { format!("http://{}", named.value) };
    let mut address = Url::parse(&text).map_err(|_| bad())?;
    if !address.has_host() {
        return Err(bad());
    }
    match address.scheme() {
        "http" | "https" => {}
        "socks4" | "socks4a" | "socks5" | "socks5h" => {
            if address.port().is_none() {
                address.set_port(Some(1080)).map_err(|()| bad())?;
            }
        }
        _ => return Err(bad()),
    }
    Ok(address)
}

/// `http://user:secret@proxy:1` becomes `http://user:[hidden]@proxy:1`, also when it can't be parsed.
fn without_password(address: &str) -> String {
    let Some(at) = address.rfind('@') else { return address.into() };
    let start = address.find("://").map_or(0, |found| found + 3);
    match address.get(start..at).and_then(|login| login.find(':')) {
        Some(colon) => format!("{}:[hidden]{}", &address[..start + colon], &address[at..]),
        None => address.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(pairs: &[(&str, &str)]) -> HttpOptions {
        HttpOptions::from_lookup(|name| {
            pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned())
        })
    }

    fn proxies(pairs: &[(&str, &str)]) -> Vec<(Scheme, String)> {
        options(pairs).proxies().unwrap().into_iter().map(|(scheme, url)| (scheme, url.to_string())).collect()
    }

    /// MODEL-068
    #[test]
    fn each_proxy_variable_works_alone() {
        let https = (Scheme::Https, "http://127.0.0.1:3128/".to_owned());
        let http = (Scheme::Http, "http://127.0.0.1:3128/".to_owned());
        assert_eq!(proxies(&[("HTTPS_PROXY", "http://127.0.0.1:3128")]), std::slice::from_ref(&https));
        assert_eq!(proxies(&[("https_proxy", "http://127.0.0.1:3128")]), std::slice::from_ref(&https));
        assert_eq!(proxies(&[("http_proxy", "http://127.0.0.1:3128")]), std::slice::from_ref(&http));
        assert_eq!(proxies(&[("ALL_PROXY", "http://127.0.0.1:3128")]), [http, https]);
        assert_eq!(
            proxies(&[("ALL_PROXY", "socks5h://127.0.0.1")])[1],
            (Scheme::Https, "socks5h://127.0.0.1:1080".to_owned())
        );
    }

    /// MODEL-071
    #[test]
    fn empty_means_none_and_a_broken_one_is_named() {
        assert!(proxies(&[("HTTPS_PROXY", " "), ("ALL_PROXY", "")]).is_empty());
        assert_eq!(proxies(&[("HTTPS_PROXY", "proxy:3128")])[0].1, "http://proxy:3128/");
        for broken in ["http://[bad", "ftp://proxy:1", "http://"] {
            let error = options(&[("HTTPS_PROXY", broken)]).proxies().unwrap_err().to_string();
            assert!(error.starts_with(&format!("HTTPS_PROXY is not a proxy address: {broken}.")), "{error}");
        }
    }

    /// MODEL-070
    #[test]
    fn the_password_of_a_proxy_is_never_shown() {
        let error = options(&[("HTTPS_PROXY", "http://user:p%40ss@[bad")]).proxies().unwrap_err().to_string();
        assert!(error.contains("http://user:[hidden]@[bad") && !error.contains("p%40ss"), "{error}");
        let shown = options(&[("ALL_PROXY", "http://user:p@ss@proxy:1")]).describe();
        assert_eq!(shown, [("ALL_PROXY".to_owned(), "http://user:[hidden]@proxy:1".to_owned())]);
    }

    #[test]
    fn a_wrong_certificate_file_is_named() {
        let folder = std::env::temp_dir().join(format!("blinkcode-http-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let empty = folder.join("empty.pem");
        std::fs::write(&empty, "nothing here").unwrap();
        let error = |path: &std::path::Path| {
            let path = path.to_str().unwrap();
            options(&[("NODE_EXTRA_CA_CERTS", path)]).extra_certificates().unwrap_err().to_string()
        };
        assert!(error(&empty).contains("NODE_EXTRA_CA_CERTS names"), "{}", error(&empty));
        assert!(error(&empty).contains("there is no certificate in it"), "{}", error(&empty));
        assert!(error(&folder.join("missing.pem")).contains("missing.pem"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
