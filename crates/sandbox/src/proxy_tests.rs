//! Commands in the sandbox that use the network. Hosts of these tests are servers on this
//! computer that pass for others, which only a test build can do.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, UdpSocket},
    path::PathBuf,
    time::Duration,
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement, RunningCommand};

use crate::{NetworkPolicy, SandboxOptions, SandboxRunner};

struct Session {
    _folder: tempfile::TempDir,
    project: PathBuf,
    runner: SandboxRunner,
    /// Answers `hello from <host>`, or sends on to `refused.test` when asked for `/on`, and to
    /// `inside.test` for `/home`.
    server: SocketAddr,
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
        Self { _folder: folder, project, runner, server }
    }

    fn request(&self, command: &str, network: Option<bool>) -> CommandRequest {
        let confinement = network.map_or(Confinement::None, |network| Confinement::Sandbox {
            writable: vec![self.project.clone()],
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            unix_sockets: vec![],
            network,
        });
        let (command, cwd) = (command.into(), self.project.clone());
        CommandRequest { command, cwd, env: vec![], confinement, terminal: None }
    }

    async fn start(&self, command: &str, network: Option<bool>) -> Box<dyn RunningCommand> {
        self.runner.start(self.request(command, network)).await.unwrap()
    }

    /// Its exit code and everything it said.
    async fn run(&self, command: &str, network: Option<bool>) -> (i32, String) {
        let mut running = self.start(command, network).await;
        let mut said = Vec::new();
        let read = async {
            while let Some(chunk) = running.output().recv().await {
                said.extend(chunk.bytes);
            }
            running.wait().await.unwrap()
        };
        let code = tokio::time::timeout(Duration::from_secs(25), read).await.expect("it takes too long");
        (code, String::from_utf8_lossy(&said).into_owned())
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
    assert_eq!(session.runner.take_refused_hosts(), [""; 0]);

    let (_, said) = ask("http://refused.test/").await;
    assert!(said.contains("doesn't allow refused.test"), "{said}");
    let (code, said) = ask("--proxytunnel http://refused.test/").await;
    assert!(code != 0 && said.contains("403"), "{said}");
    let (_, said) = ask("-L http://allowed.test/on").await;
    assert!(said.contains("doesn't allow refused.test"), "{said}");
    // The name in the address counts, not the one in a header.
    let (_, said) = ask("-H 'Host: refused.test' http://allowed.test/").await;
    assert_eq!(said, "hello from allowed.test\n");
    assert_eq!(session.runner.take_refused_hosts(), ["refused.test"]);
    assert_eq!(session.runner.take_refused_hosts(), [""; 0], "told once");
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
    let hosts = crate::proxy::Policy::default();
    hosts.set(NetworkPolicy::new(["changes.test"]));
    let [here, there]: [SocketAddr; 2] = ["127.0.0.1:80", "1.1.1.1:80"].map(|text| text.parse().unwrap());
    hosts.answer("changes.test", &[here]);
    hosts.answer("changes.test", &[there]);
    let why = crate::proxy::connect("changes.test", 80, &hosts).await.unwrap_err();
    assert!(why.contains("leads to this computer"), "{why}");
    assert_eq!(hosts.looked_up(), ["changes.test"]);
    hosts.answer("mixed.test", &[here, there]);
    assert_eq!(hosts.find("mixed.test", 80).await.unwrap(), [there]);
    crate::proxy::connect("secret.refused.test", 80, &hosts).await.unwrap_err();
    assert_eq!(hosts.looked_up(), ["mixed.test"]);
}

/// A rented server has a public address of its own, and what listens there trusts this computer.
#[tokio::test]
async fn a_public_address_nearby_is_refused() {
    let hosts = crate::proxy::Policy::default();
    hosts.set(NetworkPolicy::new(["*"]));
    hosts.live_in("8.8.4.9", 24);
    hosts.live_in("2606:4700:1:2::9", 64);
    for near in ["8.8.4.9:80", "8.8.4.1:80", "[2606:4700:1:2::1]:80", "[::ffff:8.8.4.1]:80"] {
        hosts.answer("near.test", &[near.parse().unwrap()]);
        let why = crate::proxy::connect("near.test", 80, &hosts).await.unwrap_err();
        assert!(why.contains("leads to this computer"), "{near}: {why}");
    }
    let far: SocketAddr = "8.8.5.1:80".parse().unwrap();
    hosts.answer("far.test", &[far]);
    assert_eq!(hosts.find("far.test", 80).await.unwrap(), [far]);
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
    let (_, proxy) = session.run("printf %s \"$http_proxy\"", Some(true)).await;
    assert!(proxy.starts_with("http://127.0.0.1:"), "{proxy}");
    let ask = format!("{CURL} -x {proxy} http://allowed.test/");
    assert_eq!(session.run(&ask, Some(true)).await.0, 0);
    let (code, said) = session.run(&ask, Some(false)).await;
    assert!(code != 0 && !said.contains("hello"), "{said}");
    assert_eq!(session.run("env | grep -ci '_proxy='", Some(false)).await.1, "0\n");
}

/// Nor does one that was there first, once the network is opened for another.
#[tokio::test]
async fn the_network_of_a_later_command_is_not_open_to_an_earlier_one() {
    let session = Session::new(&["allowed.test"]);
    let wait = format!("echo up; read proxy; {CURL} -x $proxy http://allowed.test/ || echo refused");
    let mut first = session.start(&wait, Some(false)).await;
    first.output().recv().await.unwrap();
    let (_, proxy) = session.run("printf %s \"$http_proxy\"", Some(true)).await;
    assert_eq!(session.run(&format!("{CURL} -x {proxy} http://allowed.test/"), Some(true)).await.0, 0);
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
    let (_, proxy) = free.run("printf %s \"$http_proxy\"", Some(true)).await;
    let ask = format!("{CURL} -x {proxy} http://allowed.test/");
    assert_eq!(free.run(&ask, Some(true)).await.0, 0);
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
        assert_ne!(other.run(&ask, Some(network)).await.0, 0, "another session has another network");
    }
}
