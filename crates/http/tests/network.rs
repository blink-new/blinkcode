//! The client against real sockets: a proxy, a private certificate, and nobody at home.
#![allow(clippy::unwrap_used)]

use std::{collections::HashMap, sync::Arc, time::Duration};

use blinkcode_http::{HttpOptions, Problem, client, problem};
use blinkcode_testkit::{FakeModel, Reply};
use rcgen::{CertificateParams, Issuer, KeyPair};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::{TlsAcceptor, rustls};

fn options(pairs: &[(&str, &str)]) -> HttpOptions {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    HttpOptions::from_lookup(|name| map.get(name).cloned())
}

/// MODEL-068, MODEL-069, MODEL-070
#[tokio::test]
async fn a_proxy_gets_the_login_and_local_servers_are_reached_directly() {
    let proxy = FakeModel::start([Reply::text("from the proxy")]).await.unwrap();
    let local = FakeModel::start([Reply::text("from here")]).await.unwrap();
    let address = proxy.url().replace("http://", "http://user:p%40ss@");
    let client =
        client(&options(&[("ALL_PROXY", &address), ("NO_PROXY", ".corp.example,10.0.0.0/8")])).unwrap();

    let far = client.get("http://model.example/v1").send().await.unwrap().text().await.unwrap();
    assert!(far.contains("proxy"));
    let seen = &proxy.requests()[0];
    assert_eq!(seen.path, "http://model.example/v1");
    assert_eq!(seen.header("proxy-authorization"), Some("Basic dXNlcjpwQHNz"), "user:p@ss");

    let near = client.get(local.url()).send().await.unwrap().text().await.unwrap();
    assert!(near.contains("here"));
    assert_eq!(proxy.requests().len(), 1);
    assert_eq!(local.requests()[0].header("user-agent").unwrap().split('/').next(), Some("blink-code"));
}

/// MODEL-070
#[tokio::test]
async fn a_proxy_that_refuses_is_named_as_the_cause() {
    let refusal = Reply::error(407, serde_json::Value::Null).with_header("proxy-authenticate", "Negotiate");
    let proxy = FakeModel::start([refusal]).await.unwrap();
    let client = client(&options(&[("HTTPS_PROXY", proxy.url())])).unwrap();
    let error = client.get("https://model.example/").send().await.unwrap_err();
    let problem = problem(&error);
    assert!(matches!(problem, Problem::Proxy(_)), "{problem:?}");
    assert!(!problem.is_worth_a_retry());
    assert!(problem.message("model.example").contains("Check HTTPS_PROXY"));
}

/// MODEL-072, MODEL-074
#[tokio::test]
async fn a_private_certificate_is_refused_until_it_is_named() {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::new()).unwrap();
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let ca_pem = ca.self_signed(&ca_key).unwrap().pem();
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .signed_by(&key, &Issuer::new(ca, ca_key))
        .unwrap();
    let port = tls_server(leaf.der().clone(), key).await;
    let url = format!("https://localhost:{port}/");

    let refused = client(&options(&[])).unwrap().get(&url).send().await.unwrap_err();
    let refused = problem(&refused);
    assert!(matches!(refused, Problem::Certificate(_)), "{refused:?}");
    assert!(!refused.is_worth_a_retry());
    assert!(refused.message("localhost").contains("NODE_EXTRA_CA_CERTS"));

    let file = std::env::temp_dir().join(format!("blinkcode-ca-{}.pem", std::process::id()));
    std::fs::write(&file, ca_pem).unwrap();
    let trusted = client(&options(&[("NODE_EXTRA_CA_CERTS", file.to_str().unwrap())])).unwrap();
    let answer = trusted.get(&url).send().await.map_err(|error| problem(&error)).unwrap();
    assert_eq!(answer.text().await.unwrap(), "private");
    let wrong_name = trusted.get(format!("https://127.0.0.1:{port}/")).send().await.unwrap_err();
    assert!(matches!(problem(&wrong_name), Problem::Certificate(_)), "{wrong_name:?}");
    std::fs::remove_file(file).unwrap();
}

async fn tls_server(certificate: rustls::pki_types::CertificateDer<'static>, key: KeyPair) -> u16 {
    let config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(mut stream) = acceptor.accept(stream).await else { continue };
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 7\r\nconnection: close\r\n\r\nprivate")
                .await;
            let _ = stream.shutdown().await;
        }
    });
    port
}

#[tokio::test]
async fn nobody_there_and_no_answer_are_told_apart() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = listener.local_addr().unwrap();
    let client = client(&options(&[])).unwrap();
    let slow = client.get(format!("http://{silent}/")).timeout(Duration::from_millis(50)).send().await;
    assert_eq!(problem(&slow.unwrap_err()), Problem::TimedOut);
    drop(listener);
    let refused = client.get(format!("http://{silent}/")).send().await.unwrap_err();
    assert!(matches!(problem(&refused), Problem::Unreachable(_)));
    assert!(problem(&refused).is_worth_a_retry());
}
