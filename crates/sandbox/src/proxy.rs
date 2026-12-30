//! The only way out of the sandbox: a proxy in our own process that asks the policy about each
//! host.

use std::{
    collections::BTreeSet,
    io::{self, Error},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream, lookup_host},
    sync::{Semaphore, watch},
    task::JoinHandle,
    time::timeout,
};

use crate::{NetworkPolicy, neighbours};

/// A request line and its headers. Browsers and servers stop earlier.
const LONGEST_HEAD: usize = 64 * 1024;
const MOST_CONNECTIONS: usize = 512;
const LONGEST_GREETING: Duration = Duration::from_secs(30);
const LONGEST_CONNECT: Duration = Duration::from_secs(30);

/// More different hosts than anyone would be asked about.
const MOST_REFUSED: usize = 100;

/// The longest name that can be looked up.
const LONGEST_NAME: usize = 253;

/// Shared, so that a yes of the person counts at once for commands that already run, and a no
/// for connections that are open.
#[derive(Debug, Clone, Default)]
pub struct Policy(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    rules: watch::Sender<NetworkPolicy>,
    refused: Mutex<BTreeSet<String>>,
    /// Hosts of a test, which are on this computer and pass for others.
    #[cfg(test)]
    stand_ins: Mutex<std::collections::BTreeMap<String, SocketAddr>>,
    /// What a name leads to in a test, one answer after the other.
    #[cfg(test)]
    answers: Mutex<Vec<(String, Vec<SocketAddr>)>>,
    #[cfg(test)]
    looked_up: Mutex<Vec<String>>,
    /// Networks that this computer is part of in a test, beside its own.
    #[cfg(test)]
    near: Mutex<Vec<neighbours::Network>>,
}

impl Policy {
    pub fn set(&self, rules: NetworkPolicy) {
        self.0.rules.send_replace(rules);
    }

    /// Comes back when a host isn't allowed any more.
    async fn ends(&self, host: &str) {
        let mut rules = self.0.rules.subscribe();
        // It fails when nobody can change them any more, which is no reason to end anything.
        if rules.wait_for(|rules| !rules.allows_domain(host)).await.is_err() {
            std::future::pending().await
        }
    }

    /// Hosts that commands asked for and didn't get since the last call.
    pub fn take_refused(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.refused.lock().unwrap_or_else(PoisonError::into_inner))
            .into_iter()
            .collect()
    }

    fn allows(&self, host: &str) -> bool {
        let allowed = self.0.rules.borrow().allows_domain(host);
        if !allowed {
            let mut refused = self.0.refused.lock().unwrap_or_else(PoisonError::into_inner);
            if refused.len() < MOST_REFUSED {
                refused.insert(host.to_ascii_lowercase());
            }
        }
        allowed
    }

    #[cfg(test)]
    pub fn stand_in(&self, host: &str, address: SocketAddr) {
        self.0.stand_ins.lock().unwrap().insert(host.into(), address);
    }

    #[cfg(test)]
    pub fn answer(&self, host: &str, addresses: &[SocketAddr]) {
        self.0.answers.lock().unwrap().push((host.into(), addresses.into()));
    }

    #[cfg(test)]
    pub fn live_in(&self, own: &str, shared: u32) {
        self.0.near.lock().unwrap().push((own.parse().unwrap(), shared));
    }

    #[cfg(test)]
    pub fn looked_up(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.looked_up.lock().unwrap())
    }

    /// Every address of a host that belongs to the internet, and to nobody nearby.
    pub async fn find(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        #[cfg(test)]
        if let Some(address) = self.0.stand_ins.lock().unwrap().get(host) {
            return Ok(vec![*address]);
        }
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut near = neighbours::networks()?;
        #[cfg(test)]
        near.extend(self.0.near.lock().unwrap().iter());
        let mut all = self.look_up(host, port).await?;
        all.retain(|address| is_public(address.ip()) && !neighbours::is_near(address.ip(), &near));
        Ok(all)
    }

    async fn look_up(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        #[cfg(test)]
        {
            self.0.looked_up.lock().unwrap().push(host.into());
            let mut answers = self.0.answers.lock().unwrap();
            if let Some(at) = answers.iter().position(|(name, _)| name == host) {
                return Ok(answers.remove(at).1);
            }
        }
        Ok(timeout(LONGEST_CONNECT, lookup_host((host, port))).await??.collect())
    }
}

/// Ends when it is dropped, and with it every connection through it.
#[derive(Debug)]
pub struct Proxy(JoinHandle<()>);

impl Drop for Proxy {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Proxy {
    pub fn start(listener: TcpListener, policy: Policy) -> Self {
        Self(tokio::spawn(async move {
            // Dropped with this task, which ends them all.
            let mut open = tokio::task::JoinSet::new();
            let room = Arc::new(Semaphore::new(MOST_CONNECTIONS));
            loop {
                while open.try_join_next().is_some() {}
                let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
                match listener.accept().await {
                    Ok((client, _)) => {
                        let policy = policy.clone();
                        open.spawn(async move {
                            let _place = place;
                            // What went wrong was told to the program that asked.
                            let _ = http(client, &policy).await;
                        });
                    }
                    // Out of files, most likely. Some will be closed soon.
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        }))
    }
}

/// Finds the address itself and connects to exactly that one, so a name can't lead somewhere
/// else the second time it is looked up.
pub async fn connect(host: &str, port: u16, policy: &Policy) -> Result<TcpStream, String> {
    if !policy.allows(host) {
        return Err(format!("the sandbox doesn't allow {host}. Ask the person to allow this domain"));
    }
    let failed = |error: Error| format!("{host} can't be reached: {error}");
    let addresses = policy.find(host, port).await.map_err(failed)?;
    if addresses.is_empty() {
        return Err(format!(
            "{host} leads to this computer or a private network, which the sandbox never allows"
        ));
    }
    let connected = timeout(LONGEST_CONNECT, TcpStream::connect(&*addresses)).await;
    let stream = connected.unwrap_or_else(|late| Err(late.into())).map_err(failed)?;
    stream.set_nodelay(true).map_err(failed)?;
    Ok(stream)
}

async fn http(mut client: TcpStream, policy: &Policy) -> io::Result<()> {
    client.set_nodelay(true)?;
    let mut head = Vec::new();
    let end = loop {
        if let Some(at) = head.windows(4).position(|four| four == b"\r\n\r\n") {
            break at;
        }
        if head.len() > LONGEST_HEAD || timeout(LONGEST_GREETING, client.read_buf(&mut head)).await?? == 0 {
            return refuse(&mut client, "400 Bad Request", "this is not a request to a proxy").await;
        }
    };
    let body = head.split_off(end + 4);
    let Some(request) = Request::parse(&head) else {
        return refuse(&mut client, "400 Bad Request", "this is not a request to a proxy").await;
    };
    let mut server = match connect(&request.host, request.port, policy).await {
        Ok(server) => server,
        Err(why) => return refuse(&mut client, "403 Forbidden", &why).await,
    };
    match request.forward {
        None => client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?,
        Some(head) => server.write_all(&head).await?,
    }
    server.write_all(&body).await?;
    tokio::select! {
        done = copy_bidirectional(&mut client, &mut server) => done.map(|_| ()),
        () = policy.ends(&request.host) => Ok(()),
    }
}

async fn refuse(client: &mut TcpStream, status: &str, why: &str) -> io::Result<()> {
    let length = why.len() + 1;
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {length}\r\n\
         X-Blinkcode-Sandbox: {why}\r\nConnection: close\r\n\r\n{why}\n"
    );
    client.write_all(answer.as_bytes()).await?;
    client.shutdown().await
}

struct Request {
    host: String,
    port: u16,
    /// What the server gets instead of the head we got. `None` when it only wants a connection.
    forward: Option<Vec<u8>>,
}

impl Request {
    fn parse(head: &[u8]) -> Option<Self> {
        let head = std::str::from_utf8(head).ok()?;
        let (first, headers) = head.split_once("\r\n")?;
        // Some servers take one of these alone for the end of a line, and would find a header there
        // that we have not seen.
        if head.split("\r\n").any(|line| line.contains(['\r', '\n', '\0'])) {
            return None;
        }
        let mut words = first.split(' ');
        let (method, target, version) = (words.next()?, words.next()?, words.next()?);
        if words.next().is_some() || !version.starts_with("HTTP/1.") {
            return None;
        }
        if method == "CONNECT" {
            let (host, port) = authority(target, None)?;
            return Some(Self { host, port, forward: None });
        }
        let rest =
            target.get(..7).filter(|start| start.eq_ignore_ascii_case("http://")).map(|_| &target[7..])?;
        let path_at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (name, path) = rest.split_at(path_at);
        let (host, port) = authority(name, Some(80))?;
        let slash = if path.starts_with('/') { "" } else { "/" };
        // One request for each connection, and the header names the host we asked about.
        let mut forward =
            format!("{method} {slash}{path} {version}\r\nHost: {name}\r\nConnection: close\r\n");
        for line in headers.split("\r\n").filter(|line| !line.is_empty()) {
            let name = line.split(':').next()?.trim().to_ascii_lowercase();
            if !matches!(&*name, "host" | "connection" | "keep-alive") && !name.starts_with("proxy-") {
                forward.push_str(line);
                forward.push_str("\r\n");
            }
        }
        forward.push_str("\r\n");
        Some(Self { host, port, forward: Some(forward.into_bytes()) })
    }
}

/// `host:port` or `[address]:port`. A name with a login in front of it is not one.
fn authority(text: &str, usual: Option<u16>) -> Option<(String, u16)> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, port) = rest.split_once(']')?;
        (host, port.strip_prefix(':'))
    } else {
        text.split_once(':').map_or((text, None), |(host, port)| (host, Some(port)))
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => usual?,
    };
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':');
    let is_good = !host.is_empty() && host.len() <= LONGEST_NAME && host.chars().all(is_name);
    is_good.then(|| (host.to_owned(), port))
}

/// Whether an address belongs to the internet: not to this computer, a private network, a cloud's
/// own services, or a purpose of its own.
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [a, b, c, _] = address.octets();
            !(address.is_private()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || address.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(address) => {
            let parts = address.segments();
            // Addresses that carry an older one inside: mapped, NAT64 and 6to4.
            let old = |high: u16, low: u16| {
                let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
                is_public(IpAddr::from([a, b, c, d]))
            };
            match parts {
                [0, 0, 0, 0, 0, 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => old(high, low),
                [0x2002, high, low, ..] => old(high, low),
                // Everything that is given out starts with 001. Inside it, Teredo and examples.
                [first, second, ..] => {
                    first & 0xe000 == 0x2000 && !(first == 0x2001 && (second < 0x200 || second == 0xdb8))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAFE-156, SAFE-157, SAFE-160
    #[test]
    fn only_addresses_of_the_internet_are_public() {
        for address in ["1.1.1.1", "93.184.216.34", "2606:4700::1111", "::ffff:1.1.1.1", "64:ff9b::101:101"] {
            assert!(is_public(address.parse().unwrap()), "{address}");
        }
        for address in [
            "127.0.0.1",
            "127.9.9.9",
            "0.0.0.0",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "198.18.0.1",
            "192.0.0.192",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::7f00:1",
            "fe80::1",
            "fd00:ec2::254",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001:db8::1",
            "2001::1",
        ] {
            assert!(!is_public(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn a_request_goes_to_the_host_it_names() {
        let parse = |head: &str| Request::parse(head.as_bytes());
        let asked = parse(
            "GET http://a.test:81/x?y HTTP/1.1\r\nHost: evil.test\r\nProxy-Connection: x\r\nA: b\r\n\r\n",
        );
        let asked = asked.unwrap();
        assert_eq!((&*asked.host, asked.port), ("a.test", 81));
        let forward = String::from_utf8(asked.forward.unwrap()).unwrap();
        assert_eq!(forward, "GET /x?y HTTP/1.1\r\nHost: a.test:81\r\nConnection: close\r\nA: b\r\n\r\n");
        let asked = parse("CONNECT [2606:4700::1111]:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((&*asked.host, asked.port, asked.forward.is_none()), ("2606:4700::1111", 443, true));
        for bad in [
            "GET / HTTP/1.1\r\nHost: a.test\r\n\r\n",
            "CONNECT a.test HTTP/1.1\r\n\r\n",
            "GET http://a.test@evil.test/ HTTP/1.1\r\n\r\n",
            "GET http://a.test%2eevil.test/ HTTP/1.1\r\n\r\n",
            "GET https://a.test/ HTTP/1.1\r\n\r\n",
            "GET http:// HTTP/1.1\r\n\r\n",
            "GET http://a.test/ x HTTP/1.1\r\n\r\n",
            "GET http://a.test/ HTTP/1.1\r\nA: b\nHost: evil.test\r\n\r\n",
            "GET http://a.test/ HTTP/1.1\r\nA: b\rHost: evil.test\r\n\r\n",
            "GET http://a.test/\n HTTP/1.1\r\n\r\n",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        let long = format!("CONNECT {}:443 HTTP/1.1\r\n\r\n", "a.".repeat(127));
        assert!(parse(&long).is_none());
        let folded = "GET http://a.test/ HTTP/1.1\r\nHost : evil.test\r\n Host: evil.test\r\n\r\n";
        let forward = String::from_utf8(parse(folded).unwrap().forward.unwrap()).unwrap();
        assert!(!forward.contains("evil"), "{forward}");
    }
}
