use blinkcode_net::{FailureKind, Net, NetError, Settings};
use blinkcode_testkit::{FakeModel, Reply};
use tokio::net::TcpListener;

async fn get(net: &Net, url: &str) -> Result<u16, NetError> {
    let response = net.client(url).await?.get(url).send().await.map_err(|e| net.explain(url, &e))?;
    net.redirected(&response).map_or(Ok(response.status().as_u16()), Err)
}

fn proxied(address: &str) -> Settings {
    Settings {
        http_proxy: Some(address.to_owned()),
        https_proxy: Some(address.to_owned()),
        ..Settings::default()
    }
}

/// MODEL-068, MODEL-070: the proxy gets the request, with the decoded password.
#[tokio::test]
async fn requests_go_through_the_proxy() {
    let proxy = FakeModel::start([Reply::text("hi")]).await.unwrap();
    let address = proxy.url().replace("http://", "http://user:p%40ss@");
    let status = get(&Net::new(proxied(&address)), "http://model.invalid/v1/models").await.unwrap();
    assert_eq!(status, 200);
    let request = &proxy.requests()[0];
    assert_eq!(request.path, "http://model.invalid/v1/models");
    assert_eq!(request.header("proxy-authorization"), Some("Basic dXNlcjpwQHNz"));
    assert!(request.header("user-agent").unwrap().starts_with("blink-code/"));
}

/// MODEL-071: a proxy without a scheme is an http proxy.
#[tokio::test]
async fn a_proxy_may_come_without_a_scheme() {
    let proxy = FakeModel::start([Reply::text("hi")]).await.unwrap();
    let address = proxy.url().replace("http://", "");
    assert_eq!(get(&Net::new(proxied(&address)), "http://model.invalid/").await, Ok(200));
}

/// MODEL-069
#[tokio::test]
async fn this_machine_and_excepted_hosts_are_reached_directly() {
    let model = FakeModel::start([Reply::text("hi")]).await.unwrap();
    let net = Net::new(proxied("http://127.0.0.1:9"));
    assert_eq!(get(&net, model.url()).await, Ok(200));

    let excepted =
        Net::new(Settings { no_proxy: Some(".corp.invalid".into()), ..proxied("http://127.0.0.1:9") });
    let error = get(&excepted, "http://api.corp.invalid/").await.unwrap_err();
    assert!(error.message.contains("Couldn't find api.corp.invalid"), "{error}");
}

/// MODEL-070, MODEL-071
#[tokio::test]
async fn a_broken_proxy_is_named_without_its_password() {
    let error = get(&Net::new(proxied("http://me:hunter2@[bad")), "http://model.invalid/").await.unwrap_err();
    assert_eq!(error.kind, FailureKind::Settings);
    assert!(error.message.contains("https_proxy") && !error.message.contains("hunter2"), "{error}");
}

/// MODEL-062, MODEL-063
#[tokio::test]
async fn a_dead_or_wrong_address_is_named() {
    // Nobody is at port 9. One that was just closed can be given to the caller itself, who then reads its own
    // request as the answer.
    let address = "http://127.0.0.1:9/v1";
    let net = Net::new(Settings::default());
    let error = get(&net, address).await.unwrap_err();
    assert_eq!(error.kind, FailureKind::Unreachable);
    assert!(error.message.contains(address), "{error}");

    for wrong in ["", "example.com/v1", "ftp://example.com"] {
        assert_eq!(get(&net, wrong).await.unwrap_err().kind, FailureKind::Settings, "{wrong}");
    }
}

/// MODEL-064, MODEL-076
#[tokio::test]
async fn a_redirect_is_reported_and_not_followed() {
    let other = FakeModel::start([]).await.unwrap();
    let model = FakeModel::start([
        Reply::error(307, "".into()).with_header("location", &format!("{}/login?token=abc", other.url()))
    ])
    .await
    .unwrap();
    let error = get(&Net::new(Settings::default()), model.url()).await.unwrap_err();
    assert_eq!(error.kind, FailureKind::Redirect);
    assert!(error.message.contains(model.url()) && error.message.contains(other.url()), "{error}");
    assert!(!error.message.contains("abc"), "{error}");
    assert!(other.requests().is_empty());
}

/// MODEL-072
#[tokio::test]
async fn a_certificate_file_that_is_missing_or_empty_is_named() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("roots.pem");
    let net = |path: &std::path::Path| {
        Net::new(Settings { extra_certificates: vec![path.to_owned()], ..Settings::default() })
    };
    let missing = get(&net(&file), "https://model.invalid/").await.unwrap_err();
    assert!(missing.message.contains("roots.pem"), "{missing}");
    std::fs::write(&file, "not a certificate").unwrap();
    let empty = get(&net(&file), "https://model.invalid/").await.unwrap_err();
    assert!(empty.message.contains("Couldn't read a certificate"), "{empty}");
}

/// A TLS server with a certificate from an authority nobody knows. Returns its address and
/// the authority's PEM.
#[allow(clippy::unwrap_used)]
async fn private_server(name: &str) -> (String, String) {
    private_server_until(name, 4096).await
}

/// The same, with a certificate that ends in a year of our choice.
#[allow(clippy::unwrap_used)]
async fn private_server_until(name: &str, year: i32) -> (String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let mut ca = rcgen::CertificateParams::new(Vec::new()).unwrap();
    // Windows takes a certificate for self-signed when it is named like its issuer.
    ca.distinguished_name.push(rcgen::DnType::CommonName, "A company nobody knows");
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let ca_pem = ca.self_signed(&ca_key).unwrap().pem();
    let issuer = rcgen::Issuer::new(ca, ca_key);
    let key = rcgen::KeyPair::generate().unwrap();
    let mut leaf = rcgen::CertificateParams::new(vec![name.to_owned()]).unwrap();
    leaf.not_after = rcgen::date_time_ymd(year, 1, 1);
    let leaf = leaf.signed_by(&key, &issuer).unwrap();
    let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![leaf.der().clone()],
        tokio_rustls::rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap(),
    )
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            // A refused handshake is what some of these tests are about.
            let Ok(mut stream) = acceptor.accept(stream).await else { continue };
            let mut request = [0; 4096];
            if stream.read(&mut request).await.is_err() {
                continue;
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .await
                .ok();
            stream.shutdown().await.ok();
        }
    });
    (format!("https://localhost:{port}/"), ca_pem)
}

/// MODEL-072, MODEL-074: unknown issuers are refused with a way out, and a named file is trusted.
#[tokio::test]
async fn a_private_authority_is_trusted_only_when_named() {
    let (url, ca) = private_server("localhost").await;
    let refused = get(&Net::new(Settings::default()), &url).await.unwrap_err();
    assert_eq!(refused.kind, FailureKind::Certificate, "{refused}");
    assert!(!refused.may_retry());

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("roots.pem");
    std::fs::write(&file, format!("# our company\n{ca}")).unwrap();
    let net = Net::new(Settings { extra_certificates: vec![file], ..Settings::default() });
    assert_eq!(get(&net, &url).await, Ok(200));
}

#[tokio::test]
async fn a_certificate_for_another_name_is_refused() {
    let (url, ca) = private_server("other.example").await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("roots.pem");
    std::fs::write(&file, ca).unwrap();
    let net = Net::new(Settings { extra_certificates: vec![file], ..Settings::default() });
    assert_eq!(get(&net, &url).await.unwrap_err().kind, FailureKind::Certificate);
}

/// MODEL-074
#[tokio::test]
async fn an_expired_certificate_is_told_apart_and_not_retried() {
    let (url, ca) = private_server_until("localhost", 2001).await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("roots.pem");
    std::fs::write(&file, ca).unwrap();
    let net = Net::new(Settings { extra_certificates: vec![file], ..Settings::default() });
    let expired = get(&net, &url).await.unwrap_err();
    assert_eq!(expired.kind, FailureKind::Certificate, "{expired}");
    assert!(expired.message.contains("has expired") && !expired.may_retry(), "{expired}");
}

/// MODEL-070: a proxy that wants a login we don't have is the cause, not the host behind it.
#[tokio::test]
async fn a_proxy_that_refuses_is_named_as_the_cause() {
    let refusal = Reply::error(407, serde_json::Value::Null).with_header("proxy-authenticate", "Negotiate");
    let proxy = FakeModel::start([refusal]).await.unwrap();
    let refused = get(&Net::new(proxied(proxy.url())), "https://model.invalid/").await.unwrap_err();
    assert_eq!(refused.kind, FailureKind::Proxy, "{refused}");
    assert!(refused.message.contains("Basic authentication, the only method supported"), "{refused}");
}

#[tokio::test]
async fn a_server_that_says_nothing_can_be_asked_again() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let net = Net::new(Settings::default());
    let request = net.client(&url).await.unwrap().get(&url).timeout(std::time::Duration::from_millis(50));
    let silent = net.explain(&url, &request.send().await.unwrap_err());
    assert!(silent.message.contains("didn't respond in time") && silent.may_retry(), "{silent}");
}
