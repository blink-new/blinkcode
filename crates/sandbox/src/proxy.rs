//! The only way out of the sandbox: a proxy in our own process that asks the policy about each
//! host.

use std::{
    collections::HashMap,
    io::{self, Error},
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream, lookup_host},
    sync::{Semaphore, watch},
    task::JoinHandle,
    time::timeout,
};

use base64::Engine;
use blinkcode_api::Unreached;
use blinkcode_net::{Settings, is_public};
use blinkcode_protocol::Secret;

use crate::{
    NetworkPolicy,
    hello::{self, Hello},
    neighbours,
    network::OnlyHosts,
    upstream::Upstream,
};

/// A request line and its headers. Browsers and servers stop earlier.
const LONGEST_HEAD: usize = 64 * 1024;
const MOST_CONNECTIONS: usize = 512;
const LONGEST_GREETING: Duration = Duration::from_secs(30);
const LONGEST_CONNECT: Duration = Duration::from_secs(30);

/// Behind a company's proxy names of the internet are often unknown, and some systems take long
/// to say so.
const LONGEST_LOOK: Duration = Duration::from_secs(5);

/// More different hosts than anyone would be asked about.
const MOST_NOTED: usize = 20;
/// Of a host, by the rules of the internet.
const LONGEST_NAME: usize = 253;

/// What one command may reach, and what it asked for in vain. The rules are those of the session, so a
/// yes of the person counts at once for commands that already run, and a no for connections that are
/// open.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    session: Arc<Inner>,
    only: Option<Arc<OnlyHosts>>,
    noted: Arc<Mutex<Noted>>,
}

/// What the person or the model has to know afterwards. Behind a proxy most programs show a number and
/// no reason.
#[derive(Debug, Default)]
struct Noted {
    /// By the rules.
    refused: Vec<String>,
    /// Though the rules allow it.
    unreached: Vec<(String, Unreached)>,
}

#[derive(Debug, Default)]
struct Inner {
    rules: watch::Sender<NetworkPolicy>,
    /// How the rest of the program reaches the internet. Read when it is first needed.
    outside: OnceLock<Settings>,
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
        self.session.rules.send_replace(rules);
    }

    /// For one command. `only`: it may reach no others than these. What is closed to the session stays
    /// closed to it, also later.
    pub fn for_one(&self, only: Option<&[String]>) -> Self {
        let only = only.map(|hosts| Arc::new(OnlyHosts::new(hosts)));
        Self { session: Arc::clone(&self.session), only, noted: Arc::default() }
    }

    /// Whether it has hosts of its own.
    #[cfg(target_os = "macos")]
    pub fn has_own(&self) -> bool {
        self.only.is_some()
    }

    #[cfg(test)]
    pub fn reach_through(&self, outside: Settings) {
        let _ = self.session.outside.set(outside);
    }

    fn upstream(&self, request: &Request) -> Result<Option<Upstream>, String> {
        let settings = self.session.outside.get_or_init(Settings::from_env);
        Upstream::find(settings, &request.host, request.page.is_some())
    }

    /// Comes back when one of these hosts isn't allowed any more.
    async fn ends(&self, hosts: &[String]) {
        let mut rules = self.session.rules.subscribe();
        // It fails when nobody can change them any more, which is no reason to end anything.
        if rules.wait_for(|rules| !hosts.iter().all(|host| rules.allows_domain(host))).await.is_err() {
            std::future::pending().await
        }
    }

    /// The hosts it asked for and didn't get by the rules, also those that the settings close.
    pub fn refused(&self) -> Vec<String> {
        self.noted().refused.clone()
    }

    pub fn unreached(&self) -> Vec<(String, Unreached)> {
        self.noted().unreached.clone()
    }

    fn noted(&self) -> MutexGuard<'_, Noted> {
        self.noted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why the rules don't let it through.
    fn refusal(&self, host: &str) -> Option<String> {
        if self.goes_by(host) {
            return None;
        }
        self.refuse(host);
        Some(if self.session.rules.borrow().denies(host) {
            format!("the settings of the sandbox close {host}")
        } else {
            format!("the sandbox doesn't allow {host}. Ask the person to allow this domain")
        })
    }

    /// Without asking anybody.
    fn goes_by(&self, name: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only.allows(name))
            && self.session.rules.borrow().allows_domain(name)
    }

    /// The person may be asked about it.
    fn refuse(&self, host: &str) {
        let Some(host) = shown(host) else { return };
        let refused = &mut self.noted().refused;
        if refused.len() < MOST_NOTED && !refused.contains(&host) {
            refused.push(host);
        }
    }

    /// The last reason counts, and none when it is reached in the end.
    fn note(&self, host: &str, why: Option<Unreached>) {
        let Some(host) = shown(host) else { return };
        let unreached = &mut self.noted().unreached;
        unreached.retain(|(known, _)| *known != host);
        if let Some(why) = why.filter(|_| unreached.len() < MOST_NOTED) {
            unreached.push((host, why));
        }
    }

    #[cfg(test)]
    pub fn stand_in(&self, host: &str, address: SocketAddr) {
        self.session.stand_ins.lock().unwrap().insert(host.into(), address);
    }

    #[cfg(test)]
    fn stand_in_of(&self, host: &str) -> Option<SocketAddr> {
        self.session.stand_ins.lock().unwrap().get(host).copied()
    }

    #[cfg(test)]
    pub fn answer(&self, host: &str, addresses: &[SocketAddr]) {
        self.session.answers.lock().unwrap().push((host.into(), addresses.into()));
    }

    #[cfg(test)]
    pub fn live_in(&self, own: &str, shared: u32) {
        self.session.near.lock().unwrap().push((own.parse().unwrap(), shared));
    }

    #[cfg(test)]
    pub fn looked_up(&self) -> Vec<String> {
        std::mem::take(&mut *self.session.looked_up.lock().unwrap())
    }

    /// The networks of this computer. Without them nobody can tell what is private.
    fn near(&self) -> io::Result<Vec<neighbours::Network>> {
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut near = neighbours::networks()?;
        #[cfg(test)]
        {
            let mine = self.session.near.lock().unwrap();
            // A test takes them away with one that shares all of nothing.
            if mine.iter().any(|(_, shared)| *shared == u32::MAX) {
                return Err(Error::other("the networks are not known"));
            }
            near.extend(mine.iter());
        }
        Ok(near)
    }

    /// Every address of a host that belongs to the internet, and to nobody nearby. The second is
    /// how many there are in all.
    pub async fn find(
        &self,
        host: &str,
        port: u16,
        near: &[neighbours::Network],
    ) -> io::Result<(Vec<SocketAddr>, usize)> {
        let mut all = self.look_up(host, port).await?;
        let count = all.len();
        all.retain(|address| is_public(address.ip()) && !neighbours::is_near(address.ip(), near));
        Ok((all, count))
    }

    async fn look_up(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        #[cfg(test)]
        {
            self.session.looked_up.lock().unwrap().push(host.into());
            let mut answers = self.session.answers.lock().unwrap();
            if let Some(at) = answers.iter().position(|(name, _)| name == host) {
                return Ok(answers.remove(at).1);
            }
        }
        Ok(timeout(LONGEST_CONNECT, lookup_host((host, port))).await??.collect())
    }
}

/// The command chooses the name, and it is shown on a screen, so it has to look like one.
fn shown(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || "-._:".contains(letter);
    (!host.is_empty() && host.len() <= LONGEST_NAME && host.chars().all(is_name)).then_some(host)
}

/// Runs as long as this is there. It serves only commands, each by a password of its own.
#[derive(Debug)]
pub struct Proxy {
    task: JoinHandle<()>,
    port: u16,
    callers: Callers,
}

/// What each may reach, by what it sends as its login.
pub type Callers = Arc<Mutex<HashMap<String, Policy>>>;

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    pub fn start(listener: TcpListener) -> io::Result<Self> {
        let port = listener.local_addr()?.port();
        let callers = Callers::default();
        let known = Arc::clone(&callers);
        let task = tokio::spawn(async move {
            // Dropped with this task, which ends them all.
            let mut open = tokio::task::JoinSet::new();
            let room = Arc::new(Semaphore::new(MOST_CONNECTIONS));
            loop {
                while open.try_join_next().is_some() {}
                let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
                match listener.accept().await {
                    Ok((client, _)) => {
                        let callers = Arc::clone(&known);
                        open.spawn(async move {
                            let _place = place;
                            // What went wrong was told to the program that asked.
                            let _ = http(client, &callers).await;
                        });
                    }
                    // Out of files, most likely. Some will be closed soon.
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        });
        Ok(Self { task, port, callers })
    }

    /// Lets one command in, for as long as it has its pass. So a password that it leaves in a file is
    /// of no use to anybody afterwards.
    pub fn admit(&self, policy: Policy) -> io::Result<Pass> {
        let mut random = [0; 16];
        io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut random)?;
        let password: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let login = login(&password);
        let mut callers = self.callers.lock().unwrap_or_else(PoisonError::into_inner);
        callers.insert(login.clone(), policy.clone());
        drop(callers);
        let (callers, login) = (Arc::clone(&self.callers), Secret::new(login));
        Ok(Pass { callers, policy, port: self.port, password: Secret::new(password), login })
    }

    #[cfg(target_os = "macos")]
    pub fn port(&self) -> u16 {
        self.port
    }
}

/// What a command needs to get through the proxy.
#[derive(Debug)]
pub struct Pass {
    callers: Callers,
    policy: Policy,
    port: u16,
    password: Secret,
    login: Secret,
}

impl Pass {
    /// For its variables.
    pub fn address(&self) -> String {
        format!("http://{USER}:{}@127.0.0.1:{}", self.password.expose(), self.port)
    }

    pub fn refused(&self) -> Vec<String> {
        self.policy.refused()
    }

    pub fn unreached(&self) -> Vec<(String, Unreached)> {
        self.policy.unreached()
    }

    /// The password as it stands in the address, and as programs send it.
    pub fn secrets(&self) -> Vec<Secret> {
        let sent = self.login.expose().trim_start_matches("Basic ");
        vec![self.password.clone(), Secret::new(sent)]
    }

    /// It counts no more. What was refused can still be asked for.
    pub fn end(&self) {
        self.callers.lock().unwrap_or_else(PoisonError::into_inner).remove(self.login.expose());
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.end();
    }
}

/// Programs leave out a login without a name.
const USER: &str = "sandbox";

/// What a program sends for it.
pub fn login(password: &str) -> String {
    let both = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{password}"));
    format!("Basic {both}")
}

/// Why a host isn't reached.
#[derive(Debug)]
pub struct No {
    pub why: String,
    /// `None` when the rules decide it.
    unreached: Option<Unreached>,
}

impl No {
    fn by_the_rules(why: String) -> Self {
        Self { why, unreached: None }
    }

    fn answer(why: String) -> Self {
        Self { why, unreached: Some(Unreached::NoAnswer) }
    }
}

/// Finds the address itself and connects to exactly that one, so a name can't lead somewhere
/// else the second time it is looked up. Behind a company's proxy only that one can connect. The
/// second is what to send to whoever answers there, for a page.
pub async fn connect(request: &Request, policy: &Policy) -> Result<(TcpStream, Option<Vec<u8>>), No> {
    let Request { host, port, page, .. } = request;
    if let Some(why) = policy.refusal(host) {
        return Err(No::by_the_rules(why));
    }
    let head = page.as_ref().map(|page| page.head(None));
    #[cfg(test)]
    if let Some(address) = policy.stand_in_of(host) {
        return Ok((TcpStream::connect(address).await.map_err(|error| No::answer(error.to_string()))?, head));
    }
    let failed = |error: Error| No::answer(format!("{host} can't be reached: {error}"));
    let near = policy.near().map_err(failed)?;
    let private = || {
        let why =
            format!("{host} leads to this computer or a private network, which the sandbox never allows");
        No { why, unreached: Some(Unreached::Private) }
    };
    if let Some(upstream) = policy.upstream(request).map_err(No::answer)? {
        // A name that nobody here knows is for the proxy to find. One that is known and leads to
        // a private address stays closed.
        match timeout(LONGEST_LOOK, policy.find(host, *port, &near)).await {
            Ok(Ok((public, count))) if public.len() < count => return Err(private()),
            Ok(Ok((_, 1..))) => {}
            // The proxy may know it inside the company.
            _ if !policy.session.rules.borrow().means(host) => {
                policy.refuse(host);
                return Err(No::by_the_rules(format!(
                    "{host} is not a name of the internet, which is all that `*` allows. Ask the person to \
                     allow this domain"
                )));
            }
            _ => {}
        }
        return match page {
            Some(page) if upstream.takes_requests() => {
                Ok((upstream.reach().await.map_err(No::answer)?, Some(page.head(Some(&upstream)))))
            }
            _ => Ok((upstream.connect(host, *port).await.map_err(No::answer)?, head)),
        };
    }
    let unknown = |error: Error| No {
        why: format!("{host} can't be found: {error}"),
        unreached: Some(Unreached::NotFound),
    };
    let (addresses, _) = policy.find(host, *port, &near).await.map_err(unknown)?;
    if addresses.is_empty() {
        return Err(private());
    }
    let connected = timeout(LONGEST_CONNECT, TcpStream::connect(&*addresses)).await;
    Ok((connected.unwrap_or_else(|late| Err(late.into())).map_err(failed)?, head))
}

pub async fn http(mut client: TcpStream, callers: &Callers) -> io::Result<()> {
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
    let mut first = head.split_off(end + 4);
    let Some(request) = Request::parse(&head) else {
        return refuse(&mut client, "400 Bad Request", "this is not a request to a proxy").await;
    };
    let caller = request
        .login
        .as_ref()
        .and_then(|login| callers.lock().unwrap_or_else(PoisonError::into_inner).get(login).cloned());
    let Some(policy) = caller else {
        let why = "this proxy wants the name and the password that stand in http_proxy";
        return refuse(&mut client, "407 Proxy Authentication Required", why).await;
    };
    let (mut server, head) = match connect(&request, &policy).await {
        Ok(found) => found,
        Err(no) => {
            let status = match no.unreached {
                None | Some(Unreached::Private) => "403 Forbidden",
                Some(Unreached::NotFound | Unreached::NoAnswer) => "502 Bad Gateway",
            };
            policy.note(&request.host, no.unreached);
            return refuse(&mut client, status, &no.why).await;
        }
    };
    policy.note(&request.host, None);
    server.set_nodelay(true)?;
    let mut hosts = vec![request.host];
    match head {
        None => client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?,
        Some(head) => server.write_all(&head).await?,
    }
    if request.page.is_none() {
        // One address can serve many names, and goes by the one in here.
        let hello = tokio::select! {
            hello = first_message(&mut client, &mut server, &mut first) => hello?,
            () = policy.ends(&hosts) => return Ok(()),
        };
        let goes = match &hello {
            Hello::For(name) => policy.refusal(name).is_none(),
            // Whoever allows this one allows all of that network, so nobody is asked about it.
            Hello::Hides(name) => policy.goes_by(name),
            Hello::Silent => true,
            Hello::Unfinished | Hello::Odd => false,
        };
        if !goes {
            client.write_all(hello::REFUSED).await?;
            return client.shutdown().await;
        }
        if let Hello::For(name) | Hello::Hides(name) = hello {
            hosts.push(name);
        }
    }
    server.write_all(&first).await?;
    tokio::select! {
        done = copy_bidirectional(&mut client, &mut server) => done.map(|_| ()),
        () = policy.ends(&hosts) => Ok(()),
    }
}

/// Reads on until it is clear which server the client means, or that it doesn't say, however long
/// that takes. Where the server speaks first, the client hears it.
async fn first_message(
    client: &mut TcpStream,
    server: &mut TcpStream,
    first: &mut Vec<u8>,
) -> io::Result<Hello> {
    let mut said = vec![0; 16 * 1024];
    loop {
        match hello::read(first) {
            Hello::Unfinished if first.len() < hello::LONGEST => {}
            clear => return Ok(clear),
        }
        tokio::select! {
            count = client.read_buf(first) => match count? {
                0 if first.is_empty() => return Ok(Hello::Silent),
                0 => return Ok(Hello::Unfinished),
                _ => {}
            },
            count = server.read(&mut said) => match count? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                count => client.write_all(&said[..count]).await?,
            },
        }
    }
}

async fn refuse(client: &mut TcpStream, status: &str, why: &str) -> io::Result<()> {
    let length = why.len() + 1;
    // Some programs send their login only when they are asked.
    let ask = if status.starts_with("407") { "Proxy-Authenticate: Basic realm=\"sandbox\"\r\n" } else { "" };
    let answer = format!(
        "HTTP/1.1 {status}\r\n{ask}Content-Type: text/plain; charset=utf-8\r\nContent-Length: {length}\r\n\
         X-Blinkcode-Sandbox: {why}\r\nConnection: close\r\n\r\n{why}\n"
    );
    client.write_all(answer.as_bytes()).await?;
    client.shutdown().await
}

pub struct Request {
    pub host: String,
    pub port: u16,
    /// `None` when it only wants a connection.
    pub page: Option<Page>,
    /// What it says to be let in here. It goes no further.
    pub login: Option<String>,
}

/// A request without encryption, for one page.
pub struct Page {
    method: String,
    /// With the port, as it stands in the address.
    name: String,
    path: String,
    version: String,
    headers: String,
}

impl Page {
    /// One request for each connection, and the header names the host we asked about.
    fn head(&self, through: Option<&Upstream>) -> Vec<u8> {
        let Self { method, name, path, version, headers } = self;
        let whole = if through.is_some() { format!("http://{name}") } else { String::new() };
        let login = through.map(Upstream::login).unwrap_or_default();
        format!(
            "{method} {whole}{path} {version}\r\nHost: {name}\r\nConnection: close\r\n{login}{headers}\r\n"
        )
        .into_bytes()
    }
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
        let login = headers.split("\r\n").filter_map(|line| line.split_once(':'));
        let login = login.filter(|(name, _)| name.eq_ignore_ascii_case("proxy-authorization"));
        let login = login.map(|(_, value)| value.trim().to_owned()).next();
        if method == "CONNECT" {
            let (host, port) = authority(target, None)?;
            return Some(Self { host, port, page: None, login });
        }
        let rest =
            target.get(..7).filter(|start| start.eq_ignore_ascii_case("http://")).map(|_| &target[7..])?;
        let path_at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (name, path) = rest.split_at(path_at);
        let (host, port) = authority(name, Some(80))?;
        let slash = if path.starts_with('/') { "" } else { "/" };
        let mut kept = String::new();
        for line in headers.split("\r\n").filter(|line| !line.is_empty()) {
            let name = line.split(':').next()?.trim().to_ascii_lowercase();
            if !matches!(&*name, "host" | "connection" | "keep-alive") && !name.starts_with("proxy-") {
                kept.push_str(line);
                kept.push_str("\r\n");
            }
        }
        let page = Page {
            method: method.to_owned(),
            name: name.to_owned(),
            path: format!("{slash}{path}"),
            version: version.to_owned(),
            headers: kept,
        };
        Some(Self { host, port, page: Some(page), login })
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
    hello::is_name(host).then(|| (host.to_owned(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_goes_to_the_host_it_names() {
        let parse = |head: &str| Request::parse(head.as_bytes());
        let asked = parse(
            "GET http://a.test:81/x?y HTTP/1.1\r\nHost: evil.test\r\nProxy-Connection: x\r\nA: b\r\n\r\n",
        );
        let asked = asked.unwrap();
        assert_eq!((&*asked.host, asked.port), ("a.test", 81));
        let page = asked.page.unwrap();
        let forward = String::from_utf8(page.head(None)).unwrap();
        assert_eq!(forward, "GET /x?y HTTP/1.1\r\nHost: a.test:81\r\nConnection: close\r\nA: b\r\n\r\n");
        let asked = parse("CONNECT [2606:4700::1111]:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((&*asked.host, asked.port, asked.page.is_none()), ("2606:4700::1111", 443, true));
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
        let forward = String::from_utf8(parse(folded).unwrap().page.unwrap().head(None)).unwrap();
        assert!(!forward.contains("evil"), "{forward}");
    }
}
