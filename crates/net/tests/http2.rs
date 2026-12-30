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
        let leaf = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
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
