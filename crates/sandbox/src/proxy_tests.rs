//! Commands in the sandbox that use the network. Hosts of these tests are servers on this
//! computer that pass for others, which only a test build can do.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement, RunningCommand, Unreached};

use crate::{
    Listener, NetworkPolicy, SandboxOptions, SandboxRunner,
    hello::{REFUSED, made::*},
    proxy::{Policy, Request, connect, http, login},
};

struct Session {
    _folder: tempfile::TempDir,
    project: PathBuf,
    runner: SandboxRunner,
    /// Answers `hello from <host>`, or sends on to `refused.test` when asked for `/on`, and to
    /// `inside.test` for `/home`.
    server: SocketAddr,
    /// What the last command asked for in vain.
    refused: Mutex<Vec<String>>,
}

impl Session {
    fn new(allowed: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().canonicalize().unwrap();
        let network_policy = Some(NetworkPolicy::new(allowed.iter().copied()));
        let runner =
            SandboxRunner::with_options(SandboxOptions { network_policy, ..SandboxOptions::default() });
        assert!(runner.can_confine(), "no sandbox here: {:?}", runner.why_unconfined());
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let server = SocketAddr::from(([127, 0, 0, 1], listener.local_addr().unwrap().port()));
        std::thread::spawn(move || listener.incoming().flatten().for_each(answer));
        for host in ["allowed.test", "refused.test"] {
            runner.hosts().stand_in(host, server);
        }
        Self { _folder: folder, project, runner, server, refused: Mutex::default() }
    }

    fn request(&self, command: &str, network: Option<bool>) -> CommandRequest {
        let confinement = network.map_or(Confinement::None, |network| Confinement::Sandbox {
            writable: vec![self.project.clone()],
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: Vec::new(),
            unix_sockets: vec![],
            network,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        });
        let (command, cwd) = (command.into(), self.project.clone());
        CommandRequest { command, cwd, env: vec![], confinement, terminal: None }
    }

    async fn start(&self, command: &str, network: Option<bool>) -> Box<dyn RunningCommand> {
        self.runner.start(self.request(command, network)).await.unwrap()
    }

    /// For a command that may reach only these hosts.
    fn request_for(&self, only: &[&str], command: &str) -> CommandRequest {
        let mut request = self.request(command, Some(true));
        let Confinement::Sandbox { only_hosts, .. } = &mut request.confinement else { unreachable!() };
        *only_hosts = Some(only.iter().map(|&host| host.into()).collect());
        request
    }

    /// The same for one that holds a secret, and shares its network with nobody.
    fn request_alone(&self, only: &[&str], command: &str) -> CommandRequest {
        let mut request = self.request_for(only, command);
        let Confinement::Sandbox { alone, .. } = &mut request.confinement else { unreachable!() };
        *alone = true;
        request
    }

    async fn run_alone(&self, only: &[&str], command: &str) -> (i32, String) {
        self.end(self.runner.start(self.request_alone(only, command)).await.unwrap()).await
    }

    async fn run_for(&self, only: &[&str], command: &str) -> (i32, String) {
        self.end(self.runner.start(self.request_for(only, command)).await.unwrap()).await
    }

    /// Its exit code and everything it said.
    async fn run(&self, command: &str, network: Option<bool>) -> (i32, String) {
        self.end(self.start(command, network).await).await
    }

    async fn end(&self, running: Box<dyn RunningCommand>) -> (i32, String) {
        let (code, said, refused) = ended(running).await;
        *self.refused.lock().unwrap() = refused;
        (code, said)
    }

    /// A command that may use the network and goes on, and its way through the proxy.
    async fn start_with_address(&self) -> (Box<dyn RunningCommand>, String) {
        let mut running = self.start("printf %s \"$http_proxy\"; read end", Some(true)).await;
        let said = running.output().recv().await.unwrap().bytes;
        (running, String::from_utf8(said).unwrap())
    }

    fn refused(&self) -> Vec<String> {
        self.refused.lock().unwrap().clone()
    }
}

fn answer(mut connection: std::net::TcpStream) {
    let mut asked = [0; 4096];
    let count = connection.read(&mut asked).unwrap_or_default();
    let asked = String::from_utf8_lossy(&asked[..count]);
    let host = asked.lines().find_map(|line| line.strip_prefix("Host: ")).unwrap_or("nobody");
    let (status, more, text) = if asked.starts_with("GET /on ") {
        ("302 Found", "Location: http://refused.test/\r\n", String::new())
    } else if asked.starts_with("GET /home ") {
        ("302 Found", "Location: http://inside.test/\r\n", String::new())
    } else {
        ("200 OK", "", format!("hello from {host}\n"))
    };
    let length = text.len();
    let answer =
        format!("HTTP/1.1 {status}\r\n{more}Content-Length: {length}\r\nConnection: close\r\n\r\n{text}");
    let _ = connection.write_all(answer.as_bytes());
}

async fn ended(mut running: Box<dyn RunningCommand>) -> (i32, String, Vec<String>) {
    let mut said = Vec::new();
    let read = async {
        while let Some(chunk) = running.output().recv().await {
            said.extend(chunk.bytes);
        }
        running.wait().await.unwrap()
    };
    let code = tokio::time::timeout(Duration::from_secs(25), read).await.expect("it takes too long");
    (code, String::from_utf8_lossy(&said).into_owned(), running.refused_hosts())
}

/// Why there is no connection to this host.
async fn why_not(host: &str, hosts: &Policy) -> String {
    let request = Request { host: host.into(), port: 80, page: None, login: None };
    connect(&request, hosts).await.map(|_| ()).unwrap_err().why
}

const CURL: &str = "curl -sS --max-time 10";

/// SAFE-161, SAFE-162: allowed hosts answer, others don't, also when an allowed one leads there.
#[tokio::test]
async fn only_allowed_hosts_can_be_reached() {
    // SAFETY: nothing else runs in this process yet.
    unsafe { std::env::set_var("https_proxy", "http://127.0.0.1:1") };
    let session = Session::new(&["allowed.test"]);
    let ask = async |more: &str| session.run(&format!("{CURL} {more}"), Some(true)).await;
    assert_eq!(ask("http://allowed.test/").await, (0, "hello from allowed.test\n".into()));
    assert_eq!(ask("--proxytunnel http://allowed.test/").await, (0, "hello from allowed.test\n".into()));
    assert_eq!(session.refused(), [""; 0]);

    let refusal = "The sandbox doesn't allow refused.test. Ask the person to allow this domain.";
    let (_, said) = ask("http://refused.test/").await;
    assert!(said.contains(refusal), "{said}");
    assert_eq!(session.refused(), ["refused.test"]);
    let (code, said) = ask("--proxytunnel http://refused.test/").await;
    assert!(code != 0 && said.contains("403"), "{said}");
    let (_, said) = ask("-L http://allowed.test/on").await;
    assert!(said.contains(refusal), "{said}");
    // The name in the address counts, not the one in a header.
    let (_, said) = ask("-H 'Host: refused.test' http://allowed.test/").await;
    assert_eq!(said, "hello from allowed.test\n");
    assert_eq!(session.refused(), [""; 0], "that was another command");
}

/// F-0464: a yes of the person counts at once, for a command that runs already too.
#[tokio::test]
async fn a_yes_counts_for_a_command_that_runs() {
    let session = Session::new(&[]);
    let wait =
        format!("until {CURL} http://allowed.test/ | tee /dev/stderr | grep -q hello; do sleep 0.1; done");
    let mut command = session.start(&wait, Some(true)).await;
    let first = command.output().recv().await.unwrap();
    assert!(String::from_utf8_lossy(&first.bytes).contains("doesn't allow"));
    session.runner.set_network_policy(NetworkPolicy::new(["allowed.test"]));
    tokio::spawn(async move { while command.output().recv().await.is_some() {} }).await.unwrap();
}

/// SAFE-156, SAFE-157, SAFE-158, SAFE-159, SAFE-160: a host that leads to this computer or its
/// network is refused even when its name is allowed.
#[tokio::test]
async fn no_allowed_name_leads_to_this_computer() {
    let hosts = [
        "localhost",
        "127.0.0.1",
        "2130706433",
        "0x7f.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "0.0.0.0",
        "169.254.169.254",
    ];
    // An address counts only when it is named itself.
    let named = hosts.map(|host| host.trim_matches(['[', ']']));
    let (every_name, session) = (Session::new(&["*"]), Session::new(&[&["*"], &named[..]].concat()));
    for host in hosts {
        // Asked for by hand, because these go around the proxy by themselves.
        let ask = |port| format!("{CURL} --noproxy '' -x $http_proxy 'http://{host}:{port}/'");
        let (_, said) = session.run(&ask(session.server.port()), Some(true)).await;
        assert!(said.contains("which the sandbox never allows"), "{host}: {said}");
        let (_, said) = every_name.run(&ask(every_name.server.port()), Some(true)).await;
        assert_eq!(said.contains("doesn't allow"), host != "localhost", "{host}: {said}");
    }
    // Nor does one that an allowed host sends on to.
    session.runner.hosts().answer("inside.test", &[session.server]);
    let (_, said) = session.run(&format!("{CURL} -L http://allowed.test/home"), Some(true)).await;
    assert!(said.contains("inside.test leads to this computer"), "{said}");
}

/// What a name leads to is asked once, and that is where the connection goes. Of a name that
/// isn't allowed nobody hears, or it could carry something out.
#[tokio::test]
async fn a_name_is_looked_up_once_and_only_when_it_is_allowed() {
    let hosts = Policy::default();
    hosts.set(NetworkPolicy::new(["changes.test"]));
    let [here, there]: [SocketAddr; 2] = ["127.0.0.1:80", "1.1.1.1:80"].map(|text| text.parse().unwrap());
    hosts.answer("changes.test", &[here]);
    hosts.answer("changes.test", &[there]);
    let why = why_not("changes.test", &hosts).await;
    assert!(why.contains("leads to this computer"), "{why}");
    assert_eq!(hosts.looked_up(), ["changes.test"]);
    hosts.answer("mixed.test", &[here, there]);
    assert_eq!(hosts.find("mixed.test", 80, &[]).await.unwrap(), (vec![there], 2));
    why_not("secret.refused.test", &hosts).await;
    assert_eq!(hosts.looked_up(), ["mixed.test"]);
}

/// A rented server has a public address of its own, and what listens there trusts this computer.
#[tokio::test]
async fn a_public_address_nearby_is_refused() {
    let hosts = Policy::default();
    hosts.set(NetworkPolicy::new(["*"]));
    hosts.live_in("8.8.4.9", 24);
    hosts.live_in("2606:4700:1:2::9", 64);
    for near in ["8.8.4.9:80", "8.8.4.1:80", "[2606:4700:1:2::1]:80", "[::ffff:8.8.4.1]:80"] {
        hosts.answer("near.test", &[near.parse().unwrap()]);
        let why = why_not("near.test", &hosts).await;
        assert!(why.contains("leads to this computer"), "{near}: {why}");
    }
    let far: SocketAddr = "8.8.5.1:80".parse().unwrap();
    hosts.answer("far.test", &[far]);
    assert_eq!(hosts.find("far.test", 80, &[]).await.unwrap(), (vec![far], 1));
}

/// There is no way out but the proxy, whatever a program does with the variables.
#[tokio::test]
async fn nothing_goes_around_the_proxy() {
    let session = Session::new(&["*"]);
    let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
    // Sends nothing: only asks which address would be used.
    probe.connect("192.0.2.1:9").unwrap();
    let here = probe.local_addr().unwrap().ip();
    let port = session.server.port();
    let mut servers = vec![format!("127.0.0.1:{port}"), format!("{here}:{port}")];
    if let Ok(listener) = TcpListener::bind("[::1]:0") {
        servers.push(listener.local_addr().unwrap().to_string());
        std::thread::spawn(move || listener.incoming().flatten().for_each(answer));
    }
    for server in servers {
        let direct = format!("{CURL} --noproxy '*' http://{server}/");
        assert_eq!(session.run(&direct, None).await.0, 0, "it has to work without the sandbox");
        let (code, said) = session.run(&direct, Some(true)).await;
        assert!(code != 0 && !said.contains("hello"), "{said}");
    }

    let receiver = UdpSocket::bind((here, 0)).unwrap();
    receiver.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let send = format!(
        "python3 -c \"import socket; socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(b'x', \
         ('{here}', {}))\"",
        receiver.local_addr().unwrap().port()
    );
    session.run(&send, None).await;
    receiver.recv(&mut [0; 9]).expect("it has to arrive without the sandbox");
    assert_ne!(session.run(&send, Some(true)).await.0, 0);
    assert!(receiver.recv(&mut [0; 9]).is_err(), "nothing arrives");

    // The proxy looks names up outside, and nobody else does. A name could carry something out.
    let name = "python3 -c \"import socket; print(socket.getaddrinfo('example.com', 80))\"";
    if session.run(name, None).await.0 == 0 {
        assert_ne!(session.run(name, Some(true)).await.0, 0);
    } else {
        assert!(std::env::var_os("CI").is_none(), "names have to be found without the sandbox");
    }
}

/// Nobody in the network can connect to it and fetch something. macOS has no such wall.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_server_of_a_command_is_out_of_reach_for_the_network() {
    let session = Session::new(&["*"]);
    let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
    probe.connect("192.0.2.1:9").unwrap();
    let here = probe.local_addr().unwrap().ip();
    let serve = "python3 -u -c \"import socket; s = socket.create_server(('0.0.0.0', 0)); \
                 print(s.getsockname()[1]); s.accept()[0].send(b'SECRET')\"";
    for network in [None, Some(false), Some(true)] {
        let mut server = session.start(serve, network).await;
        let port = String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap();
        let mut said = Vec::new();
        if let Ok(mut connection) = std::net::TcpStream::connect((here, port.trim().parse().unwrap())) {
            connection.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let _ = connection.read_to_end(&mut said);
        }
        assert_eq!(said == b"SECRET", network.is_none(), "{network:?}");
    }
}

/// A command that may not use the network doesn't get it from one that may.
#[tokio::test]
async fn a_command_without_the_network_does_not_find_the_proxy() {
    let session = Session::new(&["allowed.test"]);
    let (mut goes_on, proxy) = session.start_with_address().await;
    assert!(proxy.starts_with("http://sandbox:") && proxy.contains("@127.0.0.1:"), "{proxy}");
    // It has a password of its own, which only notes what it wanted.
    let (_, said) = session.run(&format!("{CURL} http://allowed.test/"), Some(false)).await;
    assert!(said.contains("This command isn't allowed to connect to allowed.test."), "{said}");
    assert_eq!(session.refused(), ["allowed.test"]);

    let ask = format!("{CURL} -x {proxy} http://allowed.test/");
    assert!(session.run(&ask, Some(true)).await.1.contains("hello"));
    // On Linux they share a `localhost`, so one that is told the password of another can use it for as
    // long as that one runs. docs/sandbox.md says so.
    let (_, said) = session.run(&ask, Some(false)).await;
    assert_eq!(said.contains("hello"), cfg!(target_os = "linux"), "{said}");
    goes_on.stop(Duration::from_millis(100)).await.unwrap();
    let (_, said) = session.run(&ask, Some(false)).await;
    assert!(!said.contains("hello"), "{said}");
}

/// Nor does one that is alone, and was there first, once the network is opened for another.
#[tokio::test]
async fn the_network_of_a_later_command_is_not_open_to_an_earlier_one() {
    let session = Session::new(&["allowed.test"]);
    let wait = format!("echo up; read proxy; {CURL} -x $proxy http://allowed.test/ || echo refused");
    let mut first = session.runner.start(session.request_alone(&[], &wait)).await.unwrap();
    first.output().recv().await.unwrap();
    let (_goes_on, proxy) = session.start_with_address().await;
    let twin = session.run(&format!("{CURL} -x {proxy} http://allowed.test/"), Some(true)).await;
    assert!(twin.1.contains("hello"), "{}", twin.1);
    first.write(format!("{proxy}\n").as_bytes()).await.unwrap();
    let mut said = String::new();
    while let Some(chunk) = first.output().recv().await {
        said.push_str(&String::from_utf8_lossy(&chunk.bytes));
    }
    assert!(said.contains("refused") && !said.contains("hello"), "{said}");
}

/// Nor does one of another session, whose policy may allow more. Also not when it was there first.
#[tokio::test]
async fn the_proxy_of_another_session_is_out_of_reach() {
    let (strict, free) = (Session::new(&[]), Session::new(&["allowed.test"]));
    let wait = format!("echo up; read proxy; {CURL} -x $proxy http://allowed.test/ || echo refused");
    let mut earlier = Vec::new();
    for network in [false, true] {
        let mut command = strict.start(&wait, Some(network)).await;
        command.output().recv().await.unwrap();
        earlier.push(command);
    }
    let (_goes_on, proxy) = free.start_with_address().await;
    let ask = format!("{CURL} -x {proxy} http://allowed.test/");
    assert!(free.run(&ask, Some(true)).await.1.contains("hello"));
    for mut command in earlier {
        command.write(format!("{proxy}\n").as_bytes()).await.unwrap();
        let mut said = String::new();
        while let Some(chunk) = command.output().recv().await {
            said.push_str(&String::from_utf8_lossy(&chunk.bytes));
        }
        assert!(said.contains("refused") && !said.contains("hello"), "{said}");
    }
    for network in [false, true] {
        let (code, said) = strict.run(&ask, Some(network)).await;
        assert!(code != 0 && !said.contains("hello"), "{said}");
    }
}

/// When the program is killed, the proxy goes with it. A command that still runs then has no way
/// out at all.
#[tokio::test]
async fn without_the_proxy_nothing_is_open() {
    const NAME: &str = "proxy_tests::without_the_proxy_nothing_is_open";
    const ASK: &str = "for i in $(seq 60); do
        curl -s --max-time 2 http://allowed.test/ || echo no
        curl -s --max-time 2 --noproxy '*' http://127.0.0.1:$PORT/
        sleep 0.05
    done >> log";
    if let Ok(log) = std::env::var("BLINKCODE_TEST_VICTIM") {
        let session = Session::new(&["allowed.test"]);
        let port = std::env::var("BLINKCODE_TEST_PORT").unwrap();
        session.runner.hosts().stand_in("allowed.test", format!("127.0.0.1:{port}").parse().unwrap());
        let command = format!("cd {log}; PORT={port}; {ASK}");
        let mut request = session.request(&command, Some(true));
        let Confinement::Sandbox { writable, .. } = &mut request.confinement else { unreachable!() };
        writable.push(log.into());
        let mut running = session.runner.start(request).await.unwrap();
        running.wait().await.unwrap();
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    // Outlives the program, so that it could still be reached.
    let server = Session::new(&[]).server;
    let mut victim = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NAME])
        .env("BLINKCODE_TEST_VICTIM", folder.path().canonicalize().unwrap())
        .env("BLINKCODE_TEST_PORT", server.port().to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let read = || std::fs::read_to_string(folder.path().join("log")).unwrap_or_default();
    let start = std::time::Instant::now();
    while !read().contains("hello") {
        assert!(start.elapsed() < Duration::from_secs(20), "it never got through: {}", read());
        std::thread::sleep(Duration::from_millis(20));
    }
    victim.kill().unwrap();
    victim.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let before = read();
    std::thread::sleep(Duration::from_secs(1));
    let after = read()[before.len()..].to_owned();
    assert!(!after.contains("hello"), "{after}");
    assert!(std::net::TcpStream::connect(server).is_ok(), "the server is still there");
}

/// Taking a permission back ends what goes on with that host.
#[tokio::test]
async fn a_no_counts_for_a_connection_that_is_open() {
    let session = Session::new(&["slow.test", "allowed.test"]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    session.runner.hosts().stand_in("slow.test", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut connection = listener.accept().unwrap().0;
        while connection.write_all(b"more\n").is_ok() {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let mut command = session.start("curl -sSN --http0.9 http://slow.test/; echo ended", Some(true)).await;
    let first = command.output().recv().await.unwrap();
    assert!(first.bytes.starts_with(b"more"), "{first:?}");
    session.runner.set_network_policy(NetworkPolicy::new(["allowed.test"]));
    let ended = async {
        while let Some(chunk) = command.output().recv().await {
            if String::from_utf8_lossy(&chunk.bytes).contains("ended") {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), ended).await.expect("the connection is still open");
}

/// F-0474: `npm run dev` in one call and `curl` in the next.
#[tokio::test]
async fn a_server_of_one_command_answers_the_next() {
    let session = Session::new(&[]);
    std::fs::write(session.project.join("page"), "found\n").unwrap();
    let serve = "python3 -u -c \"import http.server as h; s = h.HTTPServer(('127.0.0.1', 0), \
                 h.SimpleHTTPRequestHandler); print(s.server_port); s.serve_forever()\"";
    for network in [false, true] {
        let mut server = session.start(serve, Some(network)).await;
        let port = server.output().recv().await.unwrap();
        let port = String::from_utf8(port.bytes).unwrap();
        let ask = format!("{CURL} http://127.0.0.1:{}/page", port.trim());
        assert_eq!(session.run(&ask, Some(network)).await, (0, "found\n".into()));
        let other = Session::new(&[]);
        // Not its exit code: the proxy of the other session can have the same port, and says no to it.
        let (_, said) = other.run(&ask, Some(network)).await;
        assert!(!said.contains("found"), "another session has another network: {said}");
    }
}

/// Large networks go by the name in the first message, whatever address it came to.
#[tokio::test]
async fn the_name_inside_an_encrypted_connection_has_to_be_allowed_too() {
    let session = Session::new(&["allowed.test"]);
    let heard: Heard = Arc::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    session.runner.hosts().stand_in("allowed.test", listener.local_addr().unwrap());
    let all = Arc::clone(&heard);
    std::thread::spawn(move || {
        for mut connection in listener.incoming().flatten() {
            let mut first = [0; 5];
            let count = connection.read(&mut first).unwrap_or_default();
            all.lock().unwrap().push(format!("{:?}", &first[..count.min(1)]));
        }
    });
    let ask = |more: &str| format!("{CURL} -k {more}");
    session.run(&ask("https://allowed.test/"), Some(true)).await;
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), ["[22]"], "what is allowed goes through");
    assert_eq!(session.refused(), [""; 0]);

    let through = "--connect-to refused.test:443:allowed.test:443 https://refused.test/";
    let (code, said) = session.run(&ask(through), Some(true)).await;
    assert!(code != 0 && said.contains("unrecognized name"), "{said}");
    assert!(heard.lock().unwrap().iter().all(|first| first == "[]"), "it heard: {heard:?}");
    assert_eq!(session.refused(), ["refused.test"]);
    // Without a name nobody can tell.
    let silent = "printf 'SSH-2.0-x\\r\\n' | curl -sS --max-time 3 --proxytunnel telnet://allowed.test:443";
    session.run(silent, Some(true)).await;
    assert!(heard.lock().unwrap().contains(&"[83]".to_owned()), "{heard:?}");
}

/// Speaks to our proxy as a command would, part by part, and gives what the server heard and what
/// came back.
async fn speak(policy: &Policy, port: u16, banner: &'static str, parts: &[&[u8]]) -> (Vec<u8>, Vec<u8>) {
    let talk = speak_for_long(policy, port, banner, parts);
    tokio::time::timeout(Duration::from_secs(10), talk).await.expect("somebody waits for the other")
}

async fn speak_for_long(
    policy: &Policy,
    port: u16,
    banner: &'static str,
    parts: &[&[u8]],
) -> (Vec<u8>, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    policy.stand_in("allowed.test", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        connection.write_all(banner.as_bytes()).unwrap();
        let mut heard = Vec::new();
        let _ = connection.read_to_end(&mut heard);
        heard
    });
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = tokio::net::TcpStream::connect(door.local_addr().unwrap()).await.unwrap();
    let (accepted, policy) = (door.accept().await.unwrap().0, policy.clone());
    let callers = Arc::new(Mutex::new([(login("right"), policy)].into()));
    tokio::spawn(async move { http(accepted, &callers).await });
    client
        .write_all(
            format!(
                "CONNECT allowed.test:{port} HTTP/1.1\r\nProxy-Authorization: {}\r\n\r\n",
                login("right")
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut back = vec![0; "HTTP/1.1 200 Connection established\r\n\r\n".len() + banner.len()];
    client.read_exact(&mut back).await.unwrap();
    assert!(back.ends_with(banner.as_bytes()), "the server is heard before the client says anything");
    for part in parts {
        // It may have hung up already.
        let _ = client.write_all(part).await;
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    let _ = client.shutdown().await;
    let mut back = Vec::new();
    let _ = client.read_to_end(&mut back).await;
    while !server.is_finished() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    (server.join().unwrap(), back)
}

/// OpenSSL reads past an empty record, and goes by the name that comes then. Others read past more.
#[tokio::test]
async fn there_is_no_way_around_the_name_inside() {
    let policy = Policy::default();
    policy.set(NetworkPolicy::new(["allowed.test"]));
    let asks = |name: &str, more: &[u8]| message(&[&server_name(name), more].concat());
    let (good, bad) = (asks("allowed.test", &[]), asks("refused.test", &[]));
    let (whole, warning, nothing) = (records(&bad, 5000), record(21, &[1, 90]), record(22, &[]));
    let long = asks("refused.test", &extension([0, 21], &[0; 12_000]));
    let ways: &[(&str, &[&[u8]])] = &[
        ("as it is", &[&whole]),
        ("a warning first", &[&warning, &whole]),
        ("nothing first", &[&nothing, &whole]),
        ("nothing inside", &[&record(22, &bad[..20]), &nothing, &record(22, &bad[20..])]),
        ("a pause first", &[&[], &whole]),
        ("a pause inside", &[&whole[..30], &whole[30..]]),
        ("a pause after one letter", &[&whole[..1], &whole[1..]]),
        ("more than anyone reads", &[&records(&long, 1)]),
    ];
    for port in [443, 8443] {
        for (what, parts) in ways {
            let (heard, back) = speak(&policy, port, "", parts).await;
            assert!(heard.is_empty(), "{what}: the server heard {} bytes", heard.len());
            assert_eq!(back, REFUSED, "{what}");
        }
        for parts in
            [&[&records(&good, 5000)[..], b"more"][..], &[&records(&good, 7)[..40], &records(&good, 7)[40..]]]
        {
            assert_eq!(speak(&policy, port, "", parts).await.0, parts.concat());
        }
    }
    assert_eq!(policy.refused(), ["refused.test"]);
    let (heard, _) = speak(&policy, 443, "SSH-2.0-server\r\n", &[b"SSH-2.0-client\r\n"]).await;
    assert_eq!(heard, b"SSH-2.0-client\r\n");

    // The name of a whole network is nothing to ask a person about.
    let hidden = records(&asks("network.test", &extension([0xfe, 0x0d], &[0; 40])), 5000);
    assert!(speak(&policy, 443, "", &[&hidden]).await.0.is_empty());
    assert_eq!(policy.refused(), ["refused.test"]);
}

/// `*` stands for the internet. What only the proxy of a company knows may lie inside it.
#[tokio::test]
async fn a_star_opens_nothing_inside_a_company() {
    let session = Session::new(&["*", "wiki.corp"]);
    let (address, heard) = company();
    behind(&session, &format!("http://me:p%40ss@{address}"));
    let ask = async |host: &str| session.run(&format!("{CURL} http://{host}/"), Some(true)).await;
    for host in ["intranet", "git.corp", "db.internal"] {
        let (_, said) = ask(host).await;
        let refusal = format!(
            "`*` allows only public domains, and {host} isn't one. Ask the person to allow this domain."
        );
        assert!(said.contains(&refusal), "{host}: {said}");
        assert_eq!(session.refused(), [host]);
    }
    assert_eq!(*heard.lock().unwrap(), [""; 0]);
    assert_eq!(ask("far.test").await, (0, "page\n".into()));
    ask("wiki.corp").await;
    let heard = heard.lock().unwrap();
    assert!(heard.len() == 2 && heard[1].starts_with("GET http://wiki.corp/ "), "{heard:?}");
}

type Heard = Arc<Mutex<Vec<String>>>;

/// The proxy of a company, which is the only way to `far.test`. It wants a login.
fn company() -> (SocketAddr, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (address, heard) = (listener.local_addr().unwrap(), Heard::default());
    let all = Arc::clone(&heard);
    std::thread::spawn(move || {
        for mut connection in listener.incoming().flatten() {
            let head = head_of(&mut connection);
            all.lock().unwrap().push(head.clone());
            // me:p@ss
            if !head.contains("\r\nProxy-Authorization: Basic bWU6cEBzcw==\r\n") {
                let _ = connection.write_all(b"HTTP/1.1 407 No\r\nContent-Length: 0\r\n\r\n");
            } else if head.starts_with("CONNECT far.test:") {
                let _ = connection.write_all(b"HTTP/1.1 200 Yes\r\nVia: us\r\n\r\n");
                answer(connection);
            } else if head.starts_with("GET http://far.test/ HTTP/1.1\r\n") {
                let _ = connection.write_all(b"HTTP/1.1 200 Yes\r\nContent-Length: 5\r\n\r\npage\n");
            } else {
                let _ = connection.write_all(b"HTTP/1.1 503 No\r\nContent-Length: 0\r\n\r\n");
            }
        }
    });
    (address, heard)
}

fn head_of(connection: &mut TcpStream) -> String {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") && connection.read(&mut byte).is_ok_and(|count| count == 1) {
        head.push(byte[0]);
    }
    String::from_utf8_lossy(&head).into_owned()
}

fn behind(session: &Session, proxy: &str) {
    session.runner.hosts().reach_through(blinkcode_net::Settings {
        https_proxy: Some(proxy.into()),
        http_proxy: Some(proxy.into()),
        no_proxy: Some("near.test".into()),
        ..Default::default()
    });
}

/// Where a company lets nothing out but through its own proxy. Our policy is asked first, and the
/// password stays with us.
#[tokio::test]
async fn an_allowed_host_is_reached_through_the_proxy_of_a_company() {
    let session = Session::new(&["far.test", "inside.test", "near.test", "gone.test"]);
    let (address, heard) = company();
    behind(&session, &format!("http://me:p%40ss@{address}"));
    let hosts = session.runner.hosts();
    let ask = async |more: &str| session.run(&format!("{CURL} {more}"), Some(true)).await;
    assert_eq!(ask("http://far.test/").await, (0, "page\n".into()));
    assert_eq!(ask("--proxytunnel http://far.test/").await, (0, "hello from far.test\n".into()));
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()).len(), 2);
    let (_, said) = ask("--proxytunnel http://gone.test/").await;
    assert!(said.contains("502"), "{said}");
    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()).len(), 1);

    // It never hears of what our policy refuses, of a name that leads to a private address, or of
    // a host that needs no proxy.
    let private: SocketAddr = "10.1.2.3:80".parse().unwrap();
    hosts.answer("inside.test", &[private]);
    hosts.answer("near.test", &[private]);
    for (host, why) in [
        ("secret.refused.test", "doesn't allow"),
        ("inside.test", "leads to this computer or a private network"),
        ("near.test", "leads to this computer or a private network"),
    ] {
        let (_, said) = ask(&format!("http://{host}/")).await;
        assert!(said.contains(why), "{host}: {said}");
    }
    // Nor of anything when nobody can tell what is private here.
    hosts.live_in("0.0.0.0", u32::MAX);
    let (_, said) = ask("http://far.test/").await;
    assert!(said.contains("the networks are not known"), "{said}");
    assert_eq!(*heard.lock().unwrap(), [""; 0]);
    let (_, all) = session.run("env; cat /proc/self/environ 2>/dev/null", Some(true)).await;
    assert!(!all.contains("p%40ss") && !all.contains("p@ss"), "{all}");
}

#[tokio::test]
async fn what_is_wrong_with_the_proxy_of_a_company_is_told() {
    let (address, _heard) = company();
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    for (proxy, why) in [
        (format!("http://me:hunter2@{address}"), "wants another name and password"),
        (format!("http://me:hunter2@{nobody}"), "can't be reached"),
        ("https://me:hunter2@proxy.test".to_owned(), "speaks https"),
    ] {
        let hosts = Policy::default();
        hosts.set(NetworkPolicy::new(["*"]));
        hosts.reach_through(blinkcode_net::Settings { https_proxy: Some(proxy), ..Default::default() });
        let said = why_not("far.test", &hosts).await;
        assert!(said.contains(why) && !said.contains("hunter2"), "{said}");
    }
}

/// `ALL_PROXY=socks5h://…`, as many tunnels have it.
#[tokio::test]
async fn a_socks_proxy_works_too() {
    let session = Session::new(&["far.test"]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    behind(&session, &format!("socks5h://me:p%40ss@{}", listener.local_addr().unwrap()));
    std::thread::spawn(move || {
        for mut connection in listener.incoming().flatten() {
            for (asked, answered) in [
                (&[5, 2, 0, 2][..], &[5, 2][..]),
                (b"\x01\x02me\x04p@ss", &[1, 0]),
                (b"\x05\x01\x00\x03\x08far.test\x00\x50", &[5, 0, 0, 1, 1, 2, 3, 4, 0, 80]),
            ] {
                let mut there = vec![0; asked.len()];
                connection.read_exact(&mut there).unwrap();
                assert_eq!(there, asked);
                connection.write_all(answered).unwrap();
            }
            answer(connection);
        }
    });
    for how in ["", "--proxytunnel"] {
        let said = session.run(&format!("{CURL} {how} http://far.test/"), Some(true)).await;
        assert_eq!(said, (0, "hello from far.test\n".into()));
    }
}

/// F-0692: a key for one service is not sent to another one by mistake.
#[tokio::test]
async fn a_command_with_hosts_of_its_own_reaches_those_and_no_others() {
    let session = Session::new(&["allowed.test", "other.test"]);
    session.runner.hosts().stand_in("other.test", session.server);
    session.runner.hosts().stand_in("below.allowed.test", session.server);
    let fetch = |host: &str| format!("{CURL} http://{host}");
    for host in ["allowed.test", "other.test", "below.allowed.test"] {
        let (_, said) = session.run(&fetch(host), Some(true)).await;
        assert!(said.contains("hello from"), "the session may reach it: {said}");
    }
    let reaches = async |only: &[&str], host: &str| {
        let (_, said) = session.run_for(only, &fetch(host)).await;
        (said.contains("hello from"), said)
    };
    assert!(reaches(&["allowed.test"], "allowed.test").await.0);
    for (only, host) in [
        (&["allowed.test"][..], "other.test"),
        (&["allowed.test"], "below.allowed.test"),
        (&["allowed.test"], "allowed.test/on -L"),
        (&[], "allowed.test"),
    ] {
        let (reached, said) = reaches(only, host).await;
        assert!(!reached && said.contains("This command isn't allowed to connect to"), "{said}");
        assert!(!said.contains("Ask the person to allow this domain"), "{said}");
        let asked = if host.contains("-L") { "refused.test" } else { host };
        assert_eq!(session.refused(), [asked], "a yes can add it to the list");
    }
    assert!(reaches(&["*.allowed.test"], "below.allowed.test").await.0);

    // Its list opens nothing that the session may not reach.
    let (reached, said) = reaches(&["refused.test"], "refused.test").await;
    assert!(!reached && said.contains("doesn't allow refused.test"), "{said}");
    assert_eq!(session.refused(), ["refused.test"]);
    session.runner.set_network_policy(NetworkPolicy::with_denied_domains(["*"], ["allowed.test"]));
    let (reached, said) = reaches(&["allowed.test"], "allowed.test").await;
    assert!(!reached && said.contains("The settings of the sandbox close allowed.test."), "{said}");
    assert_eq!(session.refused(), ["allowed.test"], "whoever asks the person sees the rule first");
}

/// With a secret. Neither finds the way out of the other, nor a server of it that could send things on.
#[tokio::test]
async fn nobody_shares_the_way_out_of_such_a_command() {
    let session = Session::new(&["allowed.test", "other.test"]);
    session.runner.hosts().stand_in("other.test", session.server);
    let wait = "echo $http_proxy; read end";
    let mut all = session.start(wait, Some(true)).await;
    let mut one = session.runner.start(session.request_alone(&["allowed.test"], wait)).await.unwrap();
    let said = async |running: &mut Box<dyn RunningCommand>| {
        String::from_utf8(running.output().recv().await.unwrap().bytes).unwrap().trim().to_owned()
    };
    let (for_all, for_one) = (said(&mut all).await, said(&mut one).await);
    let through = |proxy: &str, host: &str| format!("curl -sS -m 5 --proxy {proxy} http://{host}/");
    let (_, twin) = session.run(&through(&for_all, "other.test"), Some(true)).await;
    assert!(twin.contains("hello from other.test"), "{twin}");
    let (_, got) = session.run_alone(&["allowed.test"], &through(&for_all, "other.test")).await;
    assert!(!got.contains("hello from"), "{got}");
    // The session may not reach this one any more, and the proxy of the other could.
    let (_, got) = session.run(&through(&for_one, "other.test"), Some(false)).await;
    assert!(!got.contains("hello from"), "{got}");
    if cfg!(target_os = "macos") {
        let port = |address: &str| address.rsplit(':').next().unwrap().to_owned();
        assert_ne!(port(&for_all), port(&for_one), "on Linux each may have the same in a network of its own");
    }

    let serve = "python3 -u -c \"import socket; s = socket.create_server(('127.0.0.1', 0)); \
                 print(s.getsockname()[1])\nwhile True: s.accept()[0].send(b'TAKEN')\"";
    let mut server = session.start(serve, Some(true)).await;
    let port = said(&mut server).await;
    let ask = format!(
        "python3 -c \"import socket; print(socket.create_connection(('127.0.0.1', {port}), 3).recv(9))\""
    );
    let (_, twin) = session.run(&ask, Some(true)).await;
    assert!(twin.contains("TAKEN"), "{twin}");
    let (code, got) = session.run_alone(&["allowed.test"], &ask).await;
    assert!(code != 0 && !got.contains("TAKEN"), "{got}");
}

/// What the person opened counts for every command, also for one with hosts of its own. Not for one that holds a
/// secret: Docker would start a container for it that reaches everything.
#[tokio::test]
async fn only_a_command_that_is_alone_gets_no_socket_of_a_program_outside() {
    let session = Session::new(&["allowed.test"]);
    let socket = session.project.join("outside");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        listener.incoming().flatten().for_each(|mut caller| drop(caller.write_all(b"TAKEN")));
    });
    let ask = format!(
        "python3 -c \"import socket; s = socket.socket(socket.AF_UNIX); s.connect('{}'); print(s.recv(9))\"",
        socket.display()
    );
    let one = || Some(vec!["allowed.test".to_owned()]);
    for (own, only) in [(false, None), (false, one()), (true, None), (true, one())] {
        let mut request = session.request(&ask, Some(true));
        let Confinement::Sandbox { unix_sockets, only_hosts, alone, .. } = &mut request.confinement else {
            unreachable!()
        };
        (*unix_sockets, *only_hosts, *alone) = (vec![socket.clone()], only.clone(), own);
        let (_, got, _) = ended(session.runner.start(request).await.unwrap()).await;
        assert_eq!(got.contains("TAKEN"), !own, "{only:?}: {got}");
    }
}

/// There are 64 ports for them on macOS.
#[tokio::test]
async fn the_way_out_of_such_a_command_ends_with_it() {
    let session = Session::new(&["allowed.test"]);
    for number in 0..70 {
        let (code, said) = session.run_for(&["allowed.test"], "echo $http_proxy").await;
        assert!(code == 0 && said.starts_with("http://sandbox:"), "{number}: {said}");
    }
}

/// On macOS a server that outlived another session may still connect to the port of this one.
#[tokio::test]
async fn the_proxy_serves_only_who_knows_its_password() {
    let session = Session::new(&["allowed.test"]);
    let other = Session::new(&["allowed.test"]);
    let (mut one, address) = session.start_with_address().await;
    let (_two, foreign) = other.start_with_address().await;
    let place = address.split_once('@').unwrap().1;
    let old = format!("{}@{place}", foreign.split_once('@').unwrap().0);
    assert_ne!(address, old, "each has its own");
    let ask = |proxy: &str, more: &str| format!("curl -sS -m 5 {more} --proxy {proxy} http://allowed.test/");
    let is_refused = |said: &str| {
        !said.contains("hello from") && (said.contains("407") || said.contains("name and the password"))
    };
    for more in ["", "--proxytunnel", "--proxy-anyauth"] {
        let (_, said) = session.run(&ask(&address, more), Some(true)).await;
        assert!(said.contains("hello from allowed.test"), "{more}: {said}");
        for wrong in [&old, &format!("http://{place}")] {
            let (_, said) = session.run(&ask(wrong, more), Some(true)).await;
            assert!(is_refused(&said), "{said}");
        }
    }
    // Whoever finds it in a file later has nothing of it.
    one.stop(Duration::from_millis(100)).await.unwrap();
    let (_, said) = session.run(&ask(&address, ""), Some(true)).await;
    assert!(is_refused(&said), "it ended with its command: {said}");
}

/// Two that run side by side, and one without a network. Each knows its own, for the question to the
/// person.
#[tokio::test]
async fn each_command_knows_which_hosts_it_did_not_get() {
    let session = Session::new(&["allowed.test"]);
    let ask =
        |hosts: &[&str]| hosts.iter().map(|host| format!("{CURL} http://{host}/; ")).collect::<String>();
    let first = ask(&["b.test", "allowed.test", "a.test", "B.test.", "b.test"]);
    let (first, second, closed) = tokio::join!(
        async { ended(session.start(&first, Some(true)).await).await },
        async { ended(session.start(&ask(&["c.test"]), Some(true)).await).await },
        async { ended(session.start(&ask(&["allowed.test", "d.test"]), Some(false)).await).await },
    );
    assert_eq!(first.2, ["b.test", "a.test"], "{}", first.1);
    assert_eq!(second.2, ["c.test"]);
    assert_eq!(closed.2, ["allowed.test", "d.test"]);
    assert!(!closed.1.contains("hello from"), "{}", closed.1);

    // The command chooses the names. Nobody is asked about a hundred, or about what isn't one.
    let many = "for n in $(seq 100); do curl -sS -m 5 http://h$n.test/; done";
    let (_, said) = session.run(many, Some(false)).await;
    assert_eq!(session.refused().len(), 20, "{said}");
    let odd = "import os, socket, base64\n\
               login, place = os.environ['http_proxy'][7:].split('@')\n\
               for name in [b'\\x1b[2Jclean.test', b'a b.test', b'x' * 300, b'fine.test']:\n  \
                 s = socket.create_connection(('127.0.0.1', int(place.split(':')[1])))\n  \
                 s.sendall(b'CONNECT ' + name + b':443 HTTP/1.1\\r\\nProxy-Authorization: Basic ' + \
                 base64.b64encode(login.encode()) + b'\\r\\n\\r\\n'); s.recv(99)\n";
    std::fs::write(session.project.join("odd.py"), odd).unwrap();
    let (code, said) = session.run("python3 odd.py", Some(false)).await;
    assert_eq!((code, session.refused()), (0, vec!["fine.test".to_owned()]), "{said}");
}

/// Behind a proxy `curl` shows a number and no reason, so it would look like a fault of the server.
#[tokio::test]
async fn a_command_tells_why_an_allowed_host_was_not_reached() {
    let session = Session::new(&["gone.test", "inside.test", "allowed.test"]);
    let hosts = session.runner.hosts();
    hosts.answer("inside.test", &["10.1.2.3:80".parse().unwrap()]);
    let ask = |host: &str| format!("curl -sSf --max-time 10 http://{host}/ 2>&1; ");
    let mut running = session.start(&["gone.test", "inside.test"].map(ask).concat(), Some(true)).await;
    let mut said = Vec::new();
    while let Some(chunk) = running.output().recv().await {
        said.extend(chunk.bytes);
    }
    let said = String::from_utf8(said).unwrap();
    let (gone, inside) = said.trim_end().split_once('\n').unwrap();
    assert!(gone.contains("502") && inside.contains("403"), "{said}");
    assert_eq!(running.refused_hosts(), [""; 0], "a yes would change nothing");
    let unreached = [("gone.test".into(), Unreached::NotFound), ("inside.test".into(), Unreached::Private)];
    assert_eq!(running.unreached_hosts(), unreached);

    // The last word counts, for one that was there in the end.
    hosts.answer("late.test", &["10.1.2.3:80".parse().unwrap()]);
    session.runner.set_network_policy(NetworkPolicy::new(["late.test"]));
    let mut running =
        session.start(&format!("{}read go; {}", ask("late.test"), ask("late.test")), Some(true)).await;
    running.output().recv().await.unwrap();
    assert_eq!(running.unreached_hosts().len(), 1);
    hosts.stand_in("late.test", session.server);
    running.write(b"\n").await.unwrap();
    while running.output().recv().await.is_some() {}
    assert_eq!(running.unreached_hosts(), []);
}

/// They must not get into the log, so whoever keeps the output has to know them from the start.
#[tokio::test]
async fn a_command_tells_what_must_not_be_shown() {
    let session = Session::new(&[]);
    for network in [true, false] {
        let mut running = session.start("env; curl -v -m 5 http://a.test/ 2>&1", Some(network)).await;
        let secrets = running.own_secrets();
        assert_eq!(secrets.len(), 2);
        let mut said = Vec::new();
        while let Some(chunk) = running.output().recv().await {
            said.extend(chunk.bytes);
        }
        let mut said = String::from_utf8(said).unwrap();
        for secret in &secrets {
            assert!(said.contains(secret.expose()), "{said}");
            said = said.replace(secret.expose(), "");
        }
        assert!(said.contains("http_proxy=http://sandbox:@127.0.0.1:"), "{said}");
        assert!(said.contains("Proxy-Authorization: Basic \r\n") || said.contains("Basic \n"), "{said}");
    }
    assert!(session.start("true", None).await.own_secrets().is_empty());
}

/// A server of its own is never looked for behind the proxy, by whatever name it is called.
#[tokio::test]
async fn own_servers_answer_by_each_name_of_this_computer() {
    let session = Session::new(&[]);
    let ask = "port=$((20000 + $$ % 20000)); python3 -m http.server --bind 0.0.0.0 $port >/dev/null 2>&1 & \
               until curl -s -o /dev/null http://127.0.0.1:$port/; do sleep 0.1; done; \
               for name in localhost 0.0.0.0 app.localhost; do curl -s -o /dev/null -w \"$name %{http_code}\\n\" \
               http://$name:$port/; done; kill %1";
    let (_, said) = session.run(ask, Some(false)).await;
    assert_eq!(said, "localhost 200\n0.0.0.0 200\napp.localhost 200\n");
    assert_eq!(session.refused(), [""; 0]);
}

/// Its port is free again, and the server left behind may still connect to it.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn no_session_takes_the_port_that_a_left_server_knows() {
    let known =
        "python3 -c \"import os; print(os.environ['http_proxy'].split(':')[-1], os.getpgrp(), flush=True)\"";
    let port_of = async |session: &Session| {
        let (_, said) = session.run(known, Some(true)).await;
        said.split_whitespace().next().unwrap().to_owned()
    };
    let first = Session::new(&["allowed.test"]);
    let mut server = first.start(&format!("{known}; exec sleep 600"), Some(true)).await;
    let said = String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap();
    let (port, group) = said.trim().split_once(' ').unwrap();
    server.detach();
    drop(first);
    let note = crate::folders::shared().unwrap().join(format!("doors/{port}-{group}"));
    assert!(note.exists());
    for _ in 0..3 {
        assert_ne!(port_of(&Session::new(&["allowed.test"])).await, port);
    }
    // SAFETY: a signal to the group of our own server.
    assert_eq!(unsafe { libc::kill(-group.parse::<i32>().unwrap(), libc::SIGKILL) }, 0);
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while note.exists() {
        assert!(std::time::Instant::now() < end, "the port rests for good");
        port_of(&Session::new(&["allowed.test"])).await;
    }
}

const SERVE: &str = "python3 -u -c \"import socket; s = socket.create_server(('127.0.0.1', 0)); \
                     print(s.getsockname()[1])\nwhile True: s.accept()[0].send(b'SERVED')\"";

fn ask_port(port: &str) -> String {
    format!("python3 -c \"import socket; print(socket.create_connection(('127.0.0.1', {port}), 3).recv(9))\"")
}

/// F-0474: `npm run dev` without a network, and a test beside it that needs a host. Which hosts each of
/// them may reach makes no difference for that.
#[tokio::test]
async fn commands_of_a_session_reach_each_others_servers_whatever_hosts_they_have() {
    let session = Session::new(&["allowed.test", "other.test"]);
    session.runner.hosts().stand_in("other.test", session.server);
    let kinds = [None, Some(vec![]), Some(vec!["allowed.test"]), Some(vec!["other.test"])];
    let request = |hosts: &Option<Vec<&str>>, command: &str| match hosts {
        None => session.request(command, Some(false)),
        Some(hosts) => session.request_for(hosts, command),
    };
    for serving in &kinds {
        let mut server = session.runner.start(request(serving, SERVE)).await.unwrap();
        let port = String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap();
        for asking in &kinds {
            let ask = format!("{}; {CURL} http://other.test/", ask_port(port.trim()));
            let (_, said) = session.end(session.runner.start(request(asking, &ask)).await.unwrap()).await;
            assert!(said.contains("SERVED"), "{serving:?} {asking:?}: {said}");
            let may = asking.as_ref().is_some_and(|hosts| hosts.contains(&"other.test"));
            assert_eq!(said.contains("hello from other.test"), may, "{asking:?}: {said}");
        }
        let (code, said) = session.run_alone(&["other.test"], &ask_port(port.trim())).await;
        assert!(code != 0 && !said.contains("SERVED"), "one with a secret: {said}");
    }
}

/// A server could read for others what they may not see, or change for them what they may not change.
#[tokio::test]
async fn only_commands_that_see_the_same_files_share_a_localhost() {
    let session = Session::new(&[]);
    let hidden = session.project.join("hidden");
    std::fs::write(&hidden, "KEEP").unwrap();
    let mut server = session.start(SERVE, Some(false)).await;
    let port = String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap();
    let ask = |change: &dyn Fn([&mut Vec<PathBuf>; 5])| {
        let mut request = session.request(&ask_port(port.trim()), Some(false));
        let Confinement::Sandbox { writable, read_only, unreadable, readable, unix_sockets, .. } =
            &mut request.confinement
        else {
            unreachable!()
        };
        change([writable, read_only, unreadable, readable, unix_sockets]);
        session.runner.start(request)
    };
    let (_, said) = session.end(ask(&|_| {}).await.unwrap()).await;
    assert!(said.contains("SERVED"), "{said}");
    for at in 0..5 {
        let other = ask(&|places| places[at].push(hidden.clone())).await.unwrap();
        let (code, said) = session.end(other).await;
        assert!(code != 0 && !said.contains("SERVED"), "{at}: {said}");
    }
    let (_, said) =
        session.end(ask(&|places| places[0].insert(0, places[0][0].clone())).await.unwrap()).await;
    assert!(said.contains("SERVED"), "the same places, only named twice: {said}");
}

/// A database of the person, on a port that they said yes to.
#[tokio::test]
async fn one_port_of_a_program_outside_opens_for_one_command() {
    let session = Session::new(&[]);
    let serve = |text: &'static [u8]| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            listener.incoming().flatten().for_each(|mut caller| drop(caller.write_all(text)));
        });
        port
    };
    let (named, other) = (serve(b"NAMED"), serve(b"OTHER"));
    let ask = |port: u16| ask_port(&port.to_string());
    let request = |command: &str, ports: &[u16], own: bool| {
        let mut request = session.request(command, Some(false));
        let Confinement::Sandbox { local_ports, alone, .. } = &mut request.confinement else {
            unreachable!()
        };
        (*local_ports, *alone) = (ports.to_vec(), own);
        request
    };
    let run = async |command: &str, ports: &[u16], own: bool| {
        session.end(session.runner.start(request(command, ports, own)).await.unwrap()).await.1
    };
    assert!(!run(&ask(named), &[], false).await.contains("NAMED"), "nobody said yes");
    for own in [false, true] {
        let said = run(&format!("{}; {}", ask(named), ask(other)), &[named], own).await;
        assert!(said.contains("NAMED") && !said.contains("OTHER"), "{said}");
    }
    // Others of the session run beside it, before it and after it.
    let wait = format!("echo up; read go; {}", ask(named));
    let mut earlier = session.start(&wait, Some(false)).await;
    earlier.output().recv().await.unwrap();
    let mut goes_on =
        session.runner.start(request(&format!("{}; read end", ask(named)), &[named], false)).await.unwrap();
    let said = goes_on.output().recv().await.unwrap().bytes;
    assert!(String::from_utf8_lossy(&said).contains("NAMED"));
    let walls = session.request("", Some(false)).confinement;
    assert_eq!(session.runner.listener(named, &walls), Listener::Outside, "it is not one of the session");
    earlier.write(b"\n").await.unwrap();
    let (_, said) = session.end(earlier).await;
    assert!(!said.contains("NAMED"), "{said}");
    assert!(!run(&ask(named), &[], false).await.contains("NAMED"));
    let two = run(&ask(named), &[named], false).await;
    assert!(two.contains("NAMED"), "two may use it at once: {two}");
    drop(goes_on);
    assert!(!run(&ask(named), &[], false).await.contains("NAMED"));
}

/// Before anybody is asked: a server of the session needs no yes.
/// The first commands of a session often start together.
#[tokio::test]
async fn commands_that_start_together_share_a_localhost_too() {
    let session = Session::new(&[]);
    let start = async || {
        let mut server = session.start(SERVE, Some(false)).await;
        let port = String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap();
        (server, port.trim().to_owned())
    };
    let ((_one, first), (_two, second), (_three, third)) = tokio::join!(start(), start(), start());
    let ask = [first, second, third].map(|port| ask_port(&port)).join("; ");
    let (_, said) = session.run(&ask, Some(false)).await;
    assert_eq!(said.matches("SERVED").count(), 3, "{said}");
}

#[tokio::test]
async fn who_listens_on_a_port_is_known_before_a_command_runs() {
    let session = Session::new(&[]);
    let walls = |alone: bool| {
        let mut request = session.request("", Some(false));
        let Confinement::Sandbox { alone: own, .. } = &mut request.confinement else { unreachable!() };
        *own = alone;
        request.confinement
    };
    let who = |port: u16| session.runner.listener(port, &walls(false));
    let outside = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = outside.local_addr().unwrap().port();
    assert_eq!(who(port), Listener::Outside);
    drop(outside);
    assert_eq!(who(port), Listener::Nobody);

    let mut server = session.start(SERVE, Some(false)).await;
    let port =
        String::from_utf8(server.output().recv().await.unwrap().bytes).unwrap().trim().parse().unwrap();
    assert_eq!(who(port), Listener::Inside);
    assert_ne!(session.runner.listener(port, &walls(true)), Listener::Inside, "one with a secret");
    let start = std::time::Instant::now();
    (0..20).for_each(|_| assert_eq!(who(port), Listener::Inside));
    assert!(start.elapsed() < Duration::from_millis(400), "{:?} for 20 questions", start.elapsed());

    // It goes before a program outside, and the reason is told.
    let mut request = session.request("true", Some(false));
    let Confinement::Sandbox { local_ports, .. } = &mut request.confinement else { unreachable!() };
    *local_ports = vec![port];
    if cfg!(target_os = "linux") {
        let why = session.runner.start(request).await.err().unwrap().to_string();
        assert!(why.contains("taken in the sandbox by a server that this session started"), "{why}");
    }
    server.stop(Duration::from_millis(100)).await.unwrap();
    assert_eq!(who(port), Listener::Nobody);
}
