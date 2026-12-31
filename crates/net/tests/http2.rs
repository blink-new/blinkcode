//! How HTTP/2 connections end, and what the next request does then.
#![allow(clippy::unwrap_used)]

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

use blinkcode_net::{FailureKind, Net, NetError, Settings, reqwest};
use bytes::Bytes;
use h2::{Reason, server::SendResponse};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
};
use tokio_rustls::{TlsAcceptor, rustls, server::TlsStream};

/// Takes connections with HTTP/2 and gives each to `serve` with its number.
struct Server {
    url: String,
    net: Net,
    connections: Arc<AtomicUsize>,
    _folder: tempfile::TempDir,
}

impl Server {
    async fn start<F, S>(serve: S) -> Self
    where
        S: Fn(usize, TlsStream<TcpStream>) -> F + Send + 'static,
        F: Future<Output = ()> + Send + 'static,
    {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut ca = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name.push(rcgen::DnType::CommonName, "Only for this test");
        let pem = ca.self_signed(&key).unwrap().pem();
        let own = rcgen::KeyPair::generate().unwrap();
        let names = vec!["localhost".to_owned(), "far.example".to_owned()];
        let leaf = rcgen::CertificateParams::new(names).unwrap();
        let leaf = leaf.signed_by(&own, &rcgen::Issuer::new(ca, key)).unwrap();
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let mut config = rustls::ServerConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![leaf.der().clone()], own.serialize_der().try_into().unwrap())
            .unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://localhost:{}/", listener.local_addr().unwrap().port());
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(stream) = acceptor.accept(stream).await else { continue };
                tokio::spawn(serve(count.fetch_add(1, SeqCst), stream));
            }
        });
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("ca.pem");
        std::fs::write(&file, pem).unwrap();
        let net = Net::new(Settings { extra_certificates: vec![file], ..Settings::default() });
        Self { url, net, connections, _folder: folder }
    }

    async fn ask(&self) -> Result<String, NetError> {
        let broken = |error: &reqwest::Error| self.net.explain(&self.url, error);
        let answer = self.net.client(&self.url).await?.get(&self.url).send().await;
        answer.map_err(|error| broken(&error))?.text().await.map_err(|error| broken(&error))
    }

    fn connections(&self) -> usize {
        self.connections.load(SeqCst)
    }
}

fn answer(mut to: SendResponse<Bytes>) {
    let mut body = to.send_response(http::Response::new(()), false).unwrap();
    body.send_data(Bytes::from_static(b"ok"), true).unwrap();
}

/// A server that goes away says up to which request it worked.
async fn say_goodbye(mut stream: TlsStream<TcpStream>) {
    // The preface, and whatever came with it.
    assert!(stream.read(&mut [0; 4_096]).await.unwrap() > 0);
    let settings = [0, 0, 0, 4, 0, 0, 0, 0, 0];
    let goodbye = [0, 0, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    stream.write_all(&[&settings[..], &goodbye].concat()).await.unwrap();
    stream.shutdown().await.ok();
}

/// MODEL-058: what the server never worked on is sent again at once, and nobody notices. What
/// broke in the middle is an error that may be tried again.
#[tokio::test]
async fn a_goodbye_or_a_refusal_is_no_failure_but_a_broken_answer_is() {
    let server = Server::start(|number, stream| async move {
        if number == 0 {
            return say_goodbye(stream).await;
        }
        let mut connection = h2::server::handshake(stream).await.unwrap();
        let mut asked = 0;
        while let Some(Ok((_, mut to))) = connection.accept().await {
            asked += 1;
            match asked {
                1 => to.send_reset(Reason::REFUSED_STREAM),
                3 => {
                    let mut body = to.send_response(http::Response::new(()), false).unwrap();
                    body.send_data(Bytes::from_static(b"half of"), false).unwrap();
                    body.send_reset(Reason::INTERNAL_ERROR);
                }
                _ => answer(to),
            }
        }
    })
    .await;
    assert_eq!(server.ask().await.unwrap(), "ok", "after a goodbye and after a refusal");
    assert_eq!(server.connections(), 2);
    let error = server.ask().await.unwrap_err();
    assert!(error.kind == FailureKind::Network && error.may_retry(), "{error}");
    assert_eq!(server.ask().await.unwrap(), "ok");
}

/// MODEL-059: fifty answers share a connection when it dies. Each says so, and fifty new
/// requests are answered.
#[tokio::test(flavor = "multi_thread")]
async fn one_dead_connection_leaves_nobody_waiting() {
    const MANY: usize = 50;
    let server = Server::start(|number, stream| async move {
        let mut connection = h2::server::handshake(stream).await.unwrap();
        let mut open = Vec::new();
        let mut is_first = number == 0;
        while let Some(Ok((_, mut to))) = connection.accept().await {
            if number > 0 || std::mem::take(&mut is_first) {
                answer(to);
                continue;
            }
            let mut body = to.send_response(http::Response::new(()), false).unwrap();
            body.send_data(Bytes::from_static(b"half of"), false).unwrap();
            open.push(body);
            if open.len() == MANY {
                // The line is gone without a goodbye.
                return;
            }
        }
    })
    .await;
    // Whoever comes first opens the line. Fifty at once would open several, and share none.
    assert_eq!(server.ask().await.unwrap(), "ok");
    let server = Arc::new(server);
    let asked: Vec<_> = (0..MANY)
        .map(|_| {
            let server = Arc::clone(&server);
            tokio::spawn(async move {
                let first = server.ask().await;
                server.net.renew().await;
                (first, server.ask().await)
            })
        })
        .collect();
    for both in asked {
        let (first, second) = both.await.unwrap();
        assert!(first.unwrap_err().may_retry());
        assert_eq!(second.unwrap(), "ok");
    }
}

/// MODEL-054, MODEL-055: the line is dead and nobody says so. Whoever gave up on an answer gets
/// a new connection, though the old one still looks alive.
#[tokio::test]
async fn after_a_silence_the_next_request_takes_a_new_connection() {
    let was_asked = Arc::new(Notify::new());
    let tell = Arc::clone(&was_asked);
    let server = Server::start(move |number, stream| {
        let tell = Arc::clone(&tell);
        async move {
            let mut connection = h2::server::handshake(stream).await.unwrap();
            let mut held = Vec::new();
            while let Some(Ok((_, to))) = connection.accept().await {
                if number == 0 {
                    held.push(to);
                    tell.notify_one();
                } else {
                    answer(to);
                }
            }
        }
    })
    .await;
    tokio::select! {
        _ = server.ask() => panic!("nobody answers there"),
        () = was_asked.notified() => {}
    }
    server.net.renew().await;
    assert_eq!(server.ask().await.unwrap(), "ok");
    assert_eq!(server.connections(), 2);
}

/// A proxy whose first way out opens only when `first` says so, and every later one when `later` does.
/// Gives its address, and how many ways were asked for.
async fn slow_proxy(
    to: String,
    first: Arc<Notify>,
    later: Arc<Notify>,
) -> (String, tokio::sync::watch::Receiver<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (count, asked) = tokio::sync::watch::channel(0);
    tokio::spawn(async move {
        let mut number = 0;
        while let Ok((mut near, _)) = listener.accept().await {
            number += 1;
            count.send_replace(number);
            let (gate, to) = (Arc::clone(if number == 1 { &first } else { &later }), to.clone());
            tokio::spawn(async move {
                assert!(near.read(&mut [0; 4_096]).await.unwrap() > 0);
                gate.notified().await;
                let mut far = TcpStream::connect(to).await.unwrap();
                near.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.ok();
                tokio::io::copy_bidirectional(&mut near, &mut far).await.ok();
            });
        }
    });
    (address, asked)
}

/// A way to the server that isn't this machine, so that [`Net::send`] may open a second one.
fn from_afar(server: &Server, proxy: String) -> (Net, String) {
    let port = server.url.trim_end_matches('/').rsplit(':').next().unwrap();
    let settings = Settings {
        extra_certificates: vec![server._folder.path().join("ca.pem")],
        https_proxy: Some(proxy),
        ..Settings::default()
    };
    (Net::new(settings), format!("https://far.example:{port}/"))
}

fn port_of(server: &Server) -> String {
    server.url.trim_start_matches("https://localhost").trim_end_matches('/').replace(':', "127.0.0.1:")
}

async fn send(net: Net, url: String, body: Vec<u8>) -> Result<String, NetError> {
    let request = reqwest::Client::new().post(&url).body(body).build().unwrap();
    let answer = net.send(request).await?;
    answer.text().await.map_err(|error| net.explain(&url, &error))
}

/// MODEL-054: the first connection doesn't get ready, so a second one is opened beside it. Whichever
/// is ready first carries the request, and it arrives once.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_goes_out_once_over_the_connection_that_is_ready_first() {
    for second_is_quicker in [true, false] {
        let count = Arc::new(AtomicUsize::new(0));
        let counts = Arc::clone(&count);
        let server = Server::start(move |_, stream| {
            let count = Arc::clone(&counts);
            async move {
                let mut connection = h2::server::handshake(stream).await.unwrap();
                while let Some(Ok((_, to))) = connection.accept().await {
                    count.fetch_add(1, SeqCst);
                    answer(to);
                }
            }
        })
        .await;
        let (first, later) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (proxy, mut asked) = slow_proxy(port_of(&server), Arc::clone(&first), Arc::clone(&later)).await;
        let (net, url) = from_afar(&server, proxy);
        let ask = |net: Net| {
            let answer = send(net, url.clone(), b"pay once".to_vec());
            tokio::spawn(async move { answer.await.unwrap() })
        };
        let answered = ask(net.clone());
        asked.wait_for(|asked| *asked == 2).await.unwrap();
        assert!(net.is_opening() && net.connections() == 2);
        if second_is_quicker {
            later.notify_one()
        } else {
            first.notify_one()
        }
        assert_eq!(answered.await.unwrap(), "ok");
        assert_eq!(count.load(SeqCst), 1);
        // The other one gets ready too, and nobody uses it.
        if second_is_quicker {
            first.notify_one()
        } else {
            later.notify_one()
        }
        // The next request finds the connection that won.
        assert_eq!(ask(net.clone()).await.unwrap(), "ok");
        assert_eq!((count.load(SeqCst), net.connections()), (2, 2), "second quicker: {second_is_quicker}");
    }
}

fn open_gates() -> (Arc<Notify>, Arc<Notify>) {
    let gates = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    gates.0.notify_one();
    gates.1.notify_one();
    gates
}

/// MODEL-058: the same for a request to a model, whose body is handed over piece by piece.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_nobody_looked_at_goes_out_again() {
    let server = Server::start(|_, stream| async move {
        let mut connection = h2::server::handshake(stream).await.unwrap();
        let mut asked = 0;
        while let Some(Ok((_, mut to))) = connection.accept().await {
            asked += 1;
            match asked {
                1 => to.send_reset(Reason::REFUSED_STREAM),
                3 => to.send_reset(Reason::INTERNAL_ERROR),
                _ => answer(to),
            }
        }
    })
    .await;
    let (first, later) = open_gates();
    let (proxy, _asked) = slow_proxy(port_of(&server), first, later).await;
    let (net, url) = from_afar(&server, proxy);
    assert_eq!(send(net.clone(), url.clone(), vec![b'x'; 100]).await.unwrap(), "ok");
    // This one may have been worked on, and paid.
    let error = send(net.clone(), url.clone(), vec![b'x'; 100]).await.unwrap_err();
    assert!(error.may_retry(), "{error}");
    assert_eq!((send(net, url, vec![b'x'; 100]).await.unwrap(), server.connections()), ("ok".into(), 1));
}

/// MODEL-054: a connection stands still in the middle of a long request. A second one is opened, and
/// whichever goes on first carries it. The other never gets the end.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_got_stuck_on_its_way_goes_out_whole_once() {
    const LONG: usize = 200_000;
    for second_goes_on in [true, false] {
        let (whole, broken) = (Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
        let gates = [Arc::new(Notify::new()), Arc::new(Notify::new())];
        let begun = Arc::new(tokio::sync::Semaphore::new(0));
        let for_server = (Arc::clone(&whole), Arc::clone(&broken), gates.clone(), Arc::clone(&begun));
        let server = Server::start(move |number, stream| {
            let (whole, broken, gates, begun) = for_server.clone();
            async move {
                let mut connection = h2::server::handshake(stream).await.unwrap();
                while let Some(Ok((request, to))) = connection.accept().await {
                    let (whole, broken) = (Arc::clone(&whole), Arc::clone(&broken));
                    let (gate, begun) = (Arc::clone(&gates[number]), Arc::clone(&begun));
                    tokio::spawn(async move {
                        let mut body = request.into_body();
                        let first = body.data().await.unwrap().unwrap();
                        begun.add_permits(1);
                        // Until then the window stays full, as if nothing came through.
                        gate.notified().await;
                        body.flow_control().release_capacity(first.len()).unwrap();
                        let mut length = first.len();
                        while let Some(piece) = body.data().await {
                            let Ok(piece) = piece else { return broken.notify_one() };
                            body.flow_control().release_capacity(piece.len()).unwrap();
                            length += piece.len();
                        }
                        assert_eq!(length, LONG);
                        whole.fetch_add(1, SeqCst);
                        answer(to);
                    });
                }
            }
        })
        .await;
        let (first, later) = open_gates();
        let (proxy, _asked) = slow_proxy(port_of(&server), first, later).await;
        let (net, url) = from_afar(&server, proxy);
        let answered = tokio::spawn(send(net.clone(), url, vec![b'x'; LONG]));
        // Both have the beginning.
        begun.acquire_many(2).await.unwrap().forget();
        gates[usize::from(second_goes_on)].notify_one();
        assert_eq!(answered.await.unwrap().unwrap(), "ok");
        // The other one is told, and what it has can't be read.
        gates[usize::from(!second_goes_on)].notify_one();
        broken.notified().await;
        assert_eq!((whole.load(SeqCst), net.connections()), (1, 2), "second goes on: {second_goes_on}");
    }
}

/// The connection is there before the first request, which goes out over it. Only the front page was asked
/// for, without anything of the request.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_request_finds_an_open_connection() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let look = Arc::clone(&seen);
    let server = Server::start(move |_, stream| {
        let look = Arc::clone(&look);
        async move {
            let mut connection = h2::server::handshake(stream).await.unwrap();
            while let Some(Ok((request, to))) = connection.accept().await {
                look.lock().unwrap().push((request.method().to_string(), request.uri().path().to_owned()));
                answer(to);
            }
        }
    })
    .await;
    let (first, later) = open_gates();
    let (proxy, _asked) = slow_proxy(port_of(&server), first, later).await;
    let (net, url) = from_afar(&server, proxy);
    let url = format!("{url}v1/chat?key=secret");
    net.open_early(&url).await;
    net.open_early(&url).await;
    assert_eq!(send(net.clone(), url, b"hi".to_vec()).await.unwrap(), "ok");
    let front = ("HEAD".to_owned(), "/".to_owned());
    assert_eq!(*seen.lock().unwrap(), [front, ("POST".to_owned(), "/v1/chat".to_owned())]);
    assert_eq!((server.connections(), net.connections()), (1, 1));
}
