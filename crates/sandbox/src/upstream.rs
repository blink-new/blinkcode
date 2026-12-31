//! The proxy of a company, when there is one between this computer and the internet. Nothing
//! outside can be reached around it, so ours goes through it. Its password stays here.

use std::{io, time::Duration};

use base64::Engine;
use blinkcode_net::{Settings, reqwest::Url};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

const LONGEST_CONNECT: Duration = Duration::from_secs(30);
const LONGEST_HEAD: usize = 16 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct Upstream {
    is_socks: bool,
    host: String,
    port: u16,
    login: Option<(String, String)>,
}

impl Upstream {
    /// The one for this host, as the rest of the program would choose it. `is_plain` is a
    /// request without encryption.
    pub fn find(settings: &Settings, host: &str, is_plain: bool) -> Result<Option<Self>, String> {
        let address = if is_plain { &settings.http_proxy } else { &settings.https_proxy };
        match address {
            Some(address) if !is_excepted(settings.no_proxy.as_deref().unwrap_or_default(), host) => {
                Self::parse(address).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn parse(address: &str) -> Result<Self, String> {
        let whole = if address.contains("://") { address.to_owned() } else { format!("http://{address}") };
        // Never the address itself, which can hold a password.
        let bad = || "the proxy that this computer's variables name is not an address".to_owned();
        let url = Url::parse(&whole).map_err(|_| bad())?;
        let (is_socks, usual) = match url.scheme() {
            "http" => (false, 80),
            "socks5" | "socks5h" | "socks" => (true, 1080),
            other => {
                return Err(format!(
                    "the proxy of this computer's network speaks {other}, and the sandbox can only go \
                     through one of http or socks5"
                ));
            }
        };
        let host = url.host_str().ok_or_else(bad)?.trim_matches(['[', ']']).to_owned();
        let login = (!url.username().is_empty())
            .then(|| (plain(url.username()), plain(url.password().unwrap_or_default())));
        Ok(Self { is_socks, host, port: url.port().unwrap_or(usual), login })
    }

    /// Whether it takes a request for a page as it is, without a connection of its own to the host.
    pub fn takes_requests(&self) -> bool {
        !self.is_socks
    }

    /// The header with the login, for a request that goes to the proxy itself.
    pub fn login(&self) -> String {
        self.login.as_ref().map_or_else(String::new, |(name, password)| {
            let both = base64::engine::general_purpose::STANDARD.encode(format!("{name}:{password}"));
            format!("Proxy-Authorization: Basic {both}\r\n")
        })
    }

    /// A connection to the proxy.
    pub async fn reach(&self) -> Result<TcpStream, String> {
        let connected = timeout(LONGEST_CONNECT, TcpStream::connect((&*self.host, self.port))).await;
        let connected = connected.unwrap_or_else(|late| Err(late.into()));
        connected.map_err(|error| format!("the proxy of this computer's network can't be reached: {error}"))
    }

    /// A connection to the host, which the proxy looks up.
    pub async fn connect(&self, host: &str, port: u16) -> Result<TcpStream, String> {
        let mut stream = self.reach().await?;
        let asked = async {
            if self.is_socks {
                self.socks(&mut stream, host, port).await
            } else {
                self.tunnel(&mut stream, host, port).await
            }
        };
        let refused = match timeout(LONGEST_CONNECT, asked).await {
            Ok(Ok(None)) => return Ok(stream),
            Ok(Ok(Some(why))) => why,
            Ok(Err(error)) => format!("it broke off: {error}"),
            Err(_) => "it didn't answer in time".into(),
        };
        Err(format!("{host} can't be reached through the proxy of this computer's network: {refused}"))
    }

    /// Why it said no, or nothing.
    async fn tunnel(&self, stream: &mut TcpStream, host: &str, port: u16) -> io::Result<Option<String>> {
        let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
        let login = self.login();
        let head = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{login}\r\n");
        stream.write_all(head.as_bytes()).await?;
        // Byte by byte, because what follows the answer comes from the host already.
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\n") {
            if answer.len() > LONGEST_HEAD {
                return Ok(Some("its answer is not one of a proxy".into()));
            }
            answer.push(stream.read_u8().await?);
        }
        let answer = String::from_utf8_lossy(&answer);
        Ok(match answer.split(' ').nth(1).and_then(|code| code.parse::<u16>().ok()) {
            Some(200..=299) => None,
            Some(407) => Some(wants_login()),
            Some(code) => Some(format!("it said no with {code}")),
            None => Some("its answer is not one of a proxy".into()),
        })
    }

    /// RFC 1928, and RFC 1929 for the login.
    async fn socks(&self, stream: &mut TcpStream, host: &str, port: u16) -> io::Result<Option<String>> {
        const WITHOUT: u8 = 0;
        const LOGIN: u8 = 2;
        let ways: &[u8] = if self.login.is_some() { &[5, 2, WITHOUT, LOGIN] } else { &[5, 1, WITHOUT] };
        stream.write_all(ways).await?;
        let mut answer = [0; 2];
        stream.read_exact(&mut answer).await?;
        match (answer, &self.login) {
            ([5, WITHOUT], _) => {}
            ([5, LOGIN], Some((name, password))) => {
                let mut login = vec![1];
                for part in [name, password] {
                    let Ok(length) = u8::try_from(part.len()) else {
                        return Ok(Some("its login is longer than it can be".into()));
                    };
                    login.push(length);
                    login.extend(part.as_bytes());
                }
                stream.write_all(&login).await?;
                stream.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    return Ok(Some(wants_login()));
                }
            }
            ([5, _], _) => return Ok(Some(wants_login())),
            _ => return Ok(Some("its answer is not one of a proxy".into())),
        }
        // By its name, also when that is an address: the proxy understands both.
        let Ok(length) = u8::try_from(host.len()) else { return Ok(Some("the name is too long".into())) };
        let mut ask = vec![5, 1, 0, 3, length];
        ask.extend(host.as_bytes());
        ask.extend(port.to_be_bytes());
        stream.write_all(&ask).await?;
        let mut head = [0; 4];
        stream.read_exact(&mut head).await?;
        if head[1] != 0 {
            return Ok(Some(format!("it said no with {}", head[1])));
        }
        // The address it uses, which nobody needs.
        let length = match head[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(stream.read_u8().await?),
            _ => return Ok(Some("its answer is not one of a proxy".into())),
        };
        stream.read_exact(&mut vec![0; length + 2]).await?;
        Ok(None)
    }
}

fn wants_login() -> String {
    "it wants another name and password than those in the variables of this computer".into()
}

/// `localhost,.corp.example,example.com:443`. Networks don't matter here, since an address of a
/// private one is refused anyway.
fn is_excepted(no_proxy: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    no_proxy.split([',', ' ']).filter(|rule| !rule.is_empty()).any(|rule| {
        let rule = rule.split(':').next().unwrap_or(rule).to_ascii_lowercase();
        let rule = rule.trim_start_matches('*').trim_start_matches('.');
        rule.is_empty() || host == rule || host.strip_suffix(rule).is_some_and(|before| before.ends_with('.'))
    })
}

/// Letters that would end the login are written as `%40` in an address.
fn plain(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let code = (*first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn behind(address: &str, no_proxy: &str) -> Settings {
        let address = Some(address.to_owned());
        Settings {
            https_proxy: address.clone(),
            http_proxy: address,
            no_proxy: Some(no_proxy.into()),
            ..Settings::default()
        }
    }

    #[test]
    fn the_proxy_is_read_as_people_write_it() {
        let find = |address: &str| Upstream::find(&behind(address, ""), "a.test", false);
        let of = |address: &str| find(address).ok().flatten().expect("a proxy");
        for (address, host, port, is_socks) in [
            ("http://proxy.example:3128", "proxy.example", 3128, false),
            ("proxy.example:3128", "proxy.example", 3128, false),
            ("http://proxy.example/", "proxy.example", 80, false),
            ("http://[::1]:8080", "::1", 8080, false),
            ("socks5h://127.0.0.1", "127.0.0.1", 1080, true),
        ] {
            let found = of(address);
            assert_eq!((&*found.host, found.port, found.is_socks), (host, port, is_socks), "{address}");
        }
        let login = of("http://me:p%40ss%3Aword@proxy.example").login;
        assert_eq!(login, Some(("me".into(), "p@ss:word".into())));
        for bad in ["https://me:hunter2@proxy.example", "socks4://me:hunter2@x", "http://me:hunter2@:x"] {
            let why = find(bad).err().expect("no proxy");
            assert!(!why.contains("hunter2"), "{why}");
        }
        assert!(Upstream::find(&Settings::default(), "a.test", true).is_ok_and(|none| none.is_none()));
    }

    #[test]
    fn some_hosts_need_no_proxy() {
        let goes_around = |rules: &str, host: &str| {
            Upstream::find(&behind("http://p", rules), host, false).unwrap_or_default().is_none()
        };
        for rules in ["*", "example.com", ".example.com", "*.example.com", "x, a.example.com:443"] {
            assert!(goes_around(rules, "a.Example.com."), "{rules}");
        }
        for rules in ["", "ple.com", "b.example.com", "a.example.com.evil.test"] {
            assert!(!goes_around(rules, "a.example.com"), "{rules}");
        }
    }
}
